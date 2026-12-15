import Combine
import Foundation
import UniformTypeIdentifiers

// MARK: - File Transfer Models

public enum TransferDirection: Equatable, Sendable {
    case upload
    case download
}

public struct ActiveTransferProgress: Equatable, Sendable {
    public let direction: TransferDirection
    public let fileName: String
    public let currentIndex: Int
    public let totalCount: Int
    public let bytesTransferred: Int64
    public let totalBytes: Int64
    public let bytesPerSec: Int64

    public var fraction: Double? {
        guard totalBytes > 0 else { return nil }
        return min(max(Double(bytesTransferred) / Double(totalBytes), 0.0), 1.0)
    }
}

public enum OfferTransferState: Equatable {
    case pending
    case downloading(progress: Double)
    case saved(fileURL: URL)
    case failed(reason: String)
}

public struct HostFileOfferItem: Identifiable, Equatable {
    public let id: String
    public let name: String
    public let size: Int64
    public let mime: String
    public let createdAt: Int64
    public var remoteStatus: String
    public var state: OfferTransferState

    public init(
        id: String,
        name: String,
        size: Int64,
        mime: String,
        createdAt: Int64,
        remoteStatus: String = "pending",
        state: OfferTransferState = .pending
    ) {
        self.id = id
        self.name = name
        self.size = size
        self.mime = mime
        self.createdAt = createdAt
        self.remoteStatus = remoteStatus
        self.state = state
    }
}

public struct SentFileRecord: Identifiable, Equatable, Sendable {
    public let id: String
    public let name: String
    public let size: Int64
    public let mime: String
    public let sentAtMs: Int64
}

public struct StagedUploadFile: Sendable {
    public let tempURL: URL
    public let fileName: String
    public let mime: String
    public let size: Int64

    public init(tempURL: URL, fileName: String, mime: String, size: Int64) {
        self.tempURL = tempURL
        self.fileName = fileName
        self.mime = mime
        self.size = size
    }
}

// MARK: - FileTransferManager

@MainActor
public final class FileTransferManager: ObservableObject {
    @Published public private(set) var offers: [HostFileOfferItem] = []
    @Published public private(set) var sentHistory: [SentFileRecord] = []
    @Published public private(set) var activeTransfer: ActiveTransferProgress?
    @Published public private(set) var bannerOffer: HostFileOfferItem?
    @Published public private(set) var refreshing: Bool = false

    public var pendingOfferCount: Int {
        offers.filter {
            if case .pending = $0.state, $0.remoteStatus != "downloaded" {
                return true
            }
            return false
        }.count
    }

    public let eventsPublisher = PassthroughSubject<String, Never>()

    private let connection: PalmConnection
    private let delegateProxy = TransferSessionDelegate()
    private var session: URLSession!
    private var cancellables = Set<AnyCancellable>()

    private var activeTask: Task<Void, Never>?
    private var activeURLTask: URLSessionTask?

    private struct FilesListResponse: Decodable {
        let offers: [FileOffer]?
        let received: [FileReceived]?
    }

    private struct UploadResponse: Decodable {
        let ok: Bool?
        let id: String?
        let name: String?
        let size: Int64?
        let message: String?
    }

    public init(connection: PalmConnection) {
        self.connection = connection

        let config = URLSessionConfiguration.default
        config.waitsForConnectivity = false
        config.timeoutIntervalForRequest = 30
        config.timeoutIntervalForResource = 60 * 15
        self.session = URLSession(configuration: config, delegate: delegateProxy, delegateQueue: nil)

        bindConnection()
    }

    deinit {
        activeTask?.cancel()
        activeURLTask?.cancel()
    }

    private func bindConnection() {
        Publishers.CombineLatest(connection.$targetAddress, connection.$fileToken)
            .removeDuplicates { $0.0 == $1.0 && $0.1 == $1.1 }
            .sink { [weak self] addr, token in
                guard let self else { return }
                if let addr, !addr.isEmpty, let token, !token.isEmpty {
                    Task { @MainActor [weak self] in
                        await self?.refreshOffersInternal(address: addr, token: token)
                    }
                } else {
                    self.bannerOffer = nil
                }
            }
            .store(in: &cancellables)

        connection.fileOfferPublisher
            .sink { [weak self] offer in
                guard let self else { return }
                let item = HostFileOfferItem(
                    id: offer.id,
                    name: offer.name,
                    size: offer.size,
                    mime: offer.mime,
                    createdAt: offer.createdAt,
                    remoteStatus: offer.status,
                    state: .pending
                )
                self.offers = [item] + self.offers.filter { $0.id != item.id }
                self.bannerOffer = item
            }
            .store(in: &cancellables)

        connection.fileRemovedPublisher
            .sink { [weak self] removedId in
                guard let self else { return }
                self.offers.removeAll { item in
                    guard item.id == removedId else { return false }
                    if case .saved = item.state { return false }
                    return true
                }
                if self.bannerOffer?.id == removedId {
                    self.bannerOffer = nil
                }
            }
            .store(in: &cancellables)
    }

    // MARK: - Public Actions

    public func dismissBanner() {
        bannerOffer = nil
    }

    public func dismissOffer(id: String) {
        connection.sendFileAck(id: id, status: "dismissed")
        offers.removeAll { $0.id == id }
        if bannerOffer?.id == id {
            bannerOffer = nil
        }
    }

    public func refreshOffers() {
        guard connection.state.isConnected,
              let addr = connection.targetAddress, !addr.isEmpty,
              let token = connection.fileToken, !token.isEmpty else {
            return
        }
        Task { @MainActor [weak self] in
            await self?.refreshOffersInternal(address: addr, token: token)
        }
    }

    public func cancelActiveTransfer() {
        activeURLTask?.cancel()
        activeURLTask = nil
        activeTask?.cancel()
        activeTask = nil
        activeTransfer = nil
    }

    /// Imports security-scoped URLs returned by `.fileImporter`, staging copies safely before streaming upload.
    public func importSecurityScopedURLs(_ urls: [URL]) {
        guard !urls.isEmpty else { return }
        guard validateUploadPreconditions() else { return }

        var staged: [StagedUploadFile] = []
        let fm = FileManager.default
        let stagingDir = fm.temporaryDirectory.appendingPathComponent("palm-upload-\(UUID().uuidString)", isDirectory: true)
        try? fm.createDirectory(at: stagingDir, withIntermediateDirectories: true)

        for url in urls {
            let accessed = url.startAccessingSecurityScopedResource()
            defer {
                if accessed { url.stopAccessingSecurityScopedResource() }
            }
            let originalName = url.lastPathComponent.isEmpty ? "file" : url.lastPathComponent
            let destURL = stagingDir.appendingPathComponent("\(UUID().uuidString)_\(originalName)")
            do {
                try fm.copyItem(at: url, to: destURL)
                let attrs = try? fm.attributesOfItem(atPath: destURL.path)
                let size = (attrs?[.size] as? NSNumber)?.int64Value ?? 0
                let mime = Self.mimeType(for: url)
                staged.append(StagedUploadFile(tempURL: destURL, fileName: originalName, mime: mime, size: size))
            } catch {
                eventsPublisher.send("无法读取文件「\(originalName)」")
            }
        }

        guard !staged.isEmpty else {
            try? fm.removeItem(at: stagingDir)
            return
        }
        uploadStagedFiles(staged, cleanupDirectory: stagingDir)
    }

    /// Uploads pre-staged temporary files (for example exported from `PhotosPicker`).
    public func uploadStagedFiles(_ files: [StagedUploadFile], cleanupDirectory: URL? = nil) {
        guard !files.isEmpty else { return }
        guard validateUploadPreconditions(),
              let addr = connection.targetAddress,
              let token = connection.fileToken else {
            cleanupTempFiles(files, dir: cleanupDirectory)
            return
        }

        activeTask = Task { @MainActor [weak self] in
            guard let self else { return }
            defer {
                self.activeURLTask = nil
                self.activeTransfer = nil
                self.activeTask = nil
                self.cleanupTempFiles(files, dir: cleanupDirectory)
            }

            var successCount = 0
            var lastSavedName = ""

            for (idx, file) in files.enumerated() {
                if Task.isCancelled {
                    self.eventsPublisher.send("已取消发送")
                    return
                }
                do {
                    let savedName = try await self.uploadSingleFile(
                        address: addr,
                        token: token,
                        file: file,
                        index: idx + 1,
                        totalCount: files.count
                    )
                    successCount += 1
                    lastSavedName = savedName
                } catch is CancellationError {
                    self.eventsPublisher.send("已取消发送")
                    return
                } catch let urlErr as URLError where urlErr.code == .cancelled {
                    self.eventsPublisher.send("已取消发送")
                    return
                } catch {
                    self.eventsPublisher.send("发送失败：\(error.localizedDescription)")
                    return
                }
            }

            if successCount == 1 {
                self.eventsPublisher.send("已发送「\(lastSavedName)」到电脑")
            } else if successCount > 1 {
                self.eventsPublisher.send("已发送 \(successCount) 个文件到电脑下载目录")
            }
        }
    }

    /// Streams a host-offered file into `Documents/Palm/` (exposed in iOS Files app).
    public func downloadOffer(id offerId: String) {
        guard connection.state.isConnected,
              let addr = connection.targetAddress, !addr.isEmpty,
              let token = connection.fileToken, !token.isEmpty else {
            eventsPublisher.send("连接已断开，请重连电脑后下载")
            return
        }
        guard let offer = offers.first(where: { $0.id == offerId }) else { return }
        guard activeTask == nil else {
            eventsPublisher.send("当前有文件正在传输，请稍候")
            return
        }

        activeTask = Task { @MainActor [weak self] in
            guard let self else { return }
            defer {
                self.activeURLTask = nil
                self.activeTransfer = nil
                self.activeTask = nil
            }

            self.updateOfferState(id: offerId, state: .downloading(progress: 0.0))
            do {
                let savedURL = try await self.downloadSingleOffer(address: addr, token: token, offer: offer)
                self.updateOfferState(id: offerId, state: .saved(fileURL: savedURL), remoteStatus: "downloaded")
                if self.bannerOffer?.id == offerId {
                    self.bannerOffer = nil
                }
                self.connection.sendFileAck(id: offerId, status: "downloaded")
                self.eventsPublisher.send("已保存到「文件 / Palm」：\(savedURL.lastPathComponent)")
            } catch is CancellationError {
                self.updateOfferState(id: offerId, state: .pending)
                self.eventsPublisher.send("已取消下载")
            } catch let urlErr as URLError where urlErr.code == .cancelled {
                self.updateOfferState(id: offerId, state: .pending)
                self.eventsPublisher.send("已取消下载")
            } catch {
                self.updateOfferState(id: offerId, state: .failed(reason: error.localizedDescription))
                self.eventsPublisher.send("下载失败：\(error.localizedDescription)")
            }
        }
    }

    // MARK: - Internal Transfer Logic

    private func validateUploadPreconditions() -> Bool {
        guard connection.state.isConnected, let addr = connection.targetAddress, !addr.isEmpty else {
            eventsPublisher.send("尚未连接到电脑，请先连接")
            return false
        }
        guard let token = connection.fileToken, !token.isEmpty else {
            eventsPublisher.send("电脑端版本较旧，请更新电脑端 Palm 以支持文件互传")
            return false
        }
        guard activeTask == nil else {
            eventsPublisher.send("当前有文件正在传输，请稍候")
            return false
        }
        return true
    }

    private func refreshOffersInternal(address: String, token: String) async {
        guard let url = URL(string: "http://\(address)/api/files") else { return }
        refreshing = true
        defer { refreshing = false }

        var req = URLRequest(url: url)
        req.httpMethod = "GET"
        req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")

        do {
            let (data, resp) = try await session.data(for: req)
            guard let http = resp as? HTTPURLResponse, (200...299).contains(http.statusCode) else { return }
            let decoded = try JSONDecoder().decode(FilesListResponse.self, from: data)

            let existingById = Dictionary(uniqueKeysWithValues: offers.map { ($0.id, $0) })
            let mergedOffers: [HostFileOfferItem] = (decoded.offers ?? []).map { remote in
                if let prev = existingById[remote.id] {
                    switch prev.state {
                    case .saved, .downloading:
                        return HostFileOfferItem(
                            id: remote.id,
                            name: remote.name,
                            size: remote.size,
                            mime: remote.mime,
                            createdAt: remote.createdAt,
                            remoteStatus: remote.status,
                            state: prev.state
                        )
                    default:
                        break
                    }
                }
                return HostFileOfferItem(
                    id: remote.id,
                    name: remote.name,
                    size: remote.size,
                    mime: remote.mime,
                    createdAt: remote.createdAt,
                    remoteStatus: remote.status,
                    state: .pending
                )
            }

            let remoteSent = (decoded.received ?? []).map { rec in
                SentFileRecord(
                    id: rec.id,
                    name: rec.name,
                    size: rec.size,
                    mime: rec.mime,
                    sentAtMs: rec.createdAt * 1000
                )
            }

            offers = mergedOffers
            if sentHistory.isEmpty && !remoteSent.isEmpty {
                sentHistory = Array(remoteSent.prefix(30))
            }

            if let curBanner = bannerOffer {
                bannerOffer = mergedOffers.first { $0.id == curBanner.id }
            } else {
                bannerOffer = mergedOffers.first {
                    if case .pending = $0.state, $0.remoteStatus == "pending" { return true }
                    return false
                }
            }
        } catch {
            // Silent on background refresh; user can manually refresh.
        }
    }

    private func uploadSingleFile(
        address: String,
        token: String,
        file: StagedUploadFile,
        index: Int,
        totalCount: Int
    ) async throws -> String {
        guard let url = URL(string: "http://\(address)/api/files/upload") else {
            throw TransferError.message("地址格式无效")
        }

        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        req.setValue(ProtocolV2.encodeFilenameRfc3986(file.fileName), forHTTPHeaderField: "X-Palm-Filename")
        req.setValue(file.mime, forHTTPHeaderField: "X-Palm-Mime")
        req.setValue(file.mime, forHTTPHeaderField: "Content-Type")

        let startSec = ProcessInfo.processInfo.systemUptime
        activeTransfer = ActiveTransferProgress(
            direction: .upload,
            fileName: file.fileName,
            currentIndex: index,
            totalCount: totalCount,
            bytesTransferred: 0,
            totalBytes: file.size,
            bytesPerSec: 0
        )

        let task = session.uploadTask(with: req, fromFile: file.tempURL)
        activeURLTask = task

        let (data, response) = try await delegateProxy.runUpload(task: task) { [weak self] sent, expected in
            let elapsed = max(ProcessInfo.processInfo.systemUptime - startSec, 0.001)
            let speed = Int64(Double(sent) / elapsed)
            let total = expected > 0 ? expected : max(file.size, sent)
            Task { @MainActor [weak self] in
                self?.activeTransfer = ActiveTransferProgress(
                    direction: .upload,
                    fileName: file.fileName,
                    currentIndex: index,
                    totalCount: totalCount,
                    bytesTransferred: sent,
                    totalBytes: total,
                    bytesPerSec: speed
                )
            }
        }

        guard let http = response as? HTTPURLResponse else {
            throw TransferError.message("服务器响应无效")
        }
        let decoded = try? JSONDecoder().decode(UploadResponse.self, from: data)
        guard (200...299).contains(http.statusCode) else {
            let errMsg = decoded?.message?.trimmingCharacters(in: .whitespacesAndNewlines)
            throw TransferError.message((errMsg?.isEmpty == false ? errMsg! : nil) ?? "HTTP \(http.statusCode)")
        }

        let savedId = (decoded?.id?.isEmpty == false ? decoded?.id : nil) ?? "\(Int64(Date().timeIntervalSince1970 * 1000))"
        let savedName = (decoded?.name?.isEmpty == false ? decoded?.name : nil) ?? file.fileName
        let savedSize = max(0, decoded?.size ?? file.size)

        let rec = SentFileRecord(
            id: savedId,
            name: savedName,
            size: savedSize,
            mime: file.mime,
            sentAtMs: Int64(Date().timeIntervalSince1970 * 1000)
        )
        sentHistory = Array(([rec] + sentHistory).prefix(30))
        return savedName
    }

    private func downloadSingleOffer(
        address: String,
        token: String,
        offer: HostFileOfferItem
    ) async throws -> URL {
        guard let encodedId = offer.id.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed),
              let url = URL(string: "http://\(address)/api/files/\(encodedId)") else {
            throw TransferError.message("下载地址无效")
        }

        var req = URLRequest(url: url)
        req.httpMethod = "GET"
        req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")

        let startSec = ProcessInfo.processInfo.systemUptime
        activeTransfer = ActiveTransferProgress(
            direction: .download,
            fileName: offer.name,
            currentIndex: 1,
            totalCount: 1,
            bytesTransferred: 0,
            totalBytes: offer.size,
            bytesPerSec: 0
        )

        let task = session.downloadTask(with: req)
        activeURLTask = task

        let (tempURL, response) = try await delegateProxy.runDownload(task: task) { [weak self] written, expected in
            let elapsed = max(ProcessInfo.processInfo.systemUptime - startSec, 0.001)
            let speed = Int64(Double(written) / elapsed)
            let total = expected > 0 ? expected : max(offer.size, written)
            let progress = total > 0 ? min(max(Double(written) / Double(total), 0.0), 1.0) : 0.0
            Task { @MainActor [weak self] in
                guard let self else { return }
                self.activeTransfer = ActiveTransferProgress(
                    direction: .download,
                    fileName: offer.name,
                    currentIndex: 1,
                    totalCount: 1,
                    bytesTransferred: written,
                    totalBytes: total,
                    bytesPerSec: speed
                )
                self.updateOfferState(id: offer.id, state: .downloading(progress: progress))
            }
        }

        defer {
            try? FileManager.default.removeItem(at: tempURL)
        }

        guard let http = response as? HTTPURLResponse else {
            throw TransferError.message("服务器响应无效")
        }
        guard (200...299).contains(http.statusCode) else {
            throw TransferError.message("HTTP \(http.statusCode)")
        }

        let destDir = try Self.palmDocumentsDirectory()
        let destURL = Self.uniqueDestinationURL(in: destDir, rawFileName: offer.name)
        try FileManager.default.moveItem(at: tempURL, to: destURL)
        return destURL
    }

    private func updateOfferState(id: String, state: OfferTransferState, remoteStatus: String? = nil) {
        guard let idx = offers.firstIndex(where: { $0.id == id }) else { return }
        offers[idx].state = state
        if let remoteStatus {
            offers[idx].remoteStatus = remoteStatus
        }
    }

    private func cleanupTempFiles(_ files: [StagedUploadFile], dir: URL?) {
        let fm = FileManager.default
        if let dir {
            try? fm.removeItem(at: dir)
        } else {
            for f in files {
                try? fm.removeItem(at: f.tempURL)
            }
        }
    }

    // MARK: - File Path Helpers

    public static func palmDocumentsDirectory() throws -> URL {
        let fm = FileManager.default
        guard let docs = fm.urls(for: .documentDirectory, in: .userDomainMask).first else {
            throw TransferError.message("无法访问应用文档目录")
        }
        let palmDir = docs.appendingPathComponent("Palm", isDirectory: true)
        if !fm.fileExists(atPath: palmDir.path) {
            try fm.createDirectory(at: palmDir, withIntermediateDirectories: true)
        }
        return palmDir
    }

    public static func uniqueDestinationURL(in directory: URL, rawFileName: String) -> URL {
        let sanitized = sanitizeFileName(rawFileName)
        let fm = FileManager.default
        let candidate = directory.appendingPathComponent(sanitized)
        if !fm.fileExists(atPath: candidate.path) {
            return candidate
        }

        let ns = sanitized as NSString
        let ext = ns.pathExtension
        let stem = ext.isEmpty ? sanitized : ns.deletingPathExtension

        for n in 1...9999 {
            let name = ext.isEmpty ? "\(stem) (\(n))" : "\(stem) (\(n)).\(ext)"
            let url = directory.appendingPathComponent(name)
            if !fm.fileExists(atPath: url.path) {
                return url
            }
        }
        let fallback = ext.isEmpty ? "\(stem)_\(UUID().uuidString)" : "\(stem)_\(UUID().uuidString).\(ext)"
        return directory.appendingPathComponent(fallback)
    }

    public static func sanitizeFileName(_ raw: String) -> String {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        let base = (trimmed as NSString).lastPathComponent
        let cleaned = base
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "\\", with: "_")
            .replacingOccurrences(of: "\0", with: "")
            .trimmingCharacters(in: CharacterSet(charactersIn: ". "))
        return cleaned.isEmpty ? "file" : cleaned
    }

    public static func mimeType(for url: URL) -> String {
        if let type = UTType(filenameExtension: url.pathExtension), let mime = type.preferredMIMEType {
            return mime
        }
        return "application/octet-stream"
    }
}

private enum TransferError: LocalizedError {
    case message(String)
    var errorDescription: String? {
        switch self {
        case .message(let m): return m
        }
    }
}

// MARK: - URLSession Streaming Delegate

private final class TransferSessionDelegate: NSObject, URLSessionDataDelegate, URLSessionDownloadDelegate {
    private let lock = NSLock()

    private struct UploadEntry {
        var data = Data()
        let onProgress: (Int64, Int64) -> Void
        var continuation: CheckedContinuation<(Data, URLResponse), Error>?
    }

    private struct DownloadEntry {
        var movedTempURL: URL?
        let onProgress: (Int64, Int64) -> Void
        var continuation: CheckedContinuation<(URL, URLResponse), Error>?
    }

    private var uploads: [Int: UploadEntry] = [:]
    private var downloads: [Int: DownloadEntry] = [:]

    func runUpload(
        task: URLSessionUploadTask,
        onProgress: @escaping (Int64, Int64) -> Void
    ) async throws -> (Data, URLResponse) {
        try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { cont in
                lock.lock()
                uploads[task.taskIdentifier] = UploadEntry(onProgress: onProgress, continuation: cont)
                lock.unlock()
                task.resume()
            }
        } onCancel: {
            task.cancel()
        }
    }

    func runDownload(
        task: URLSessionDownloadTask,
        onProgress: @escaping (Int64, Int64) -> Void
    ) async throws -> (URL, URLResponse) {
        try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { cont in
                lock.lock()
                downloads[task.taskIdentifier] = DownloadEntry(onProgress: onProgress, continuation: cont)
                lock.unlock()
                task.resume()
            }
        } onCancel: {
            task.cancel()
        }
    }

    func urlSession(
        _ session: URLSession,
        task: URLSessionTask,
        didSendBodyData bytesSent: Int64,
        totalBytesSent: Int64,
        totalBytesExpectedToSend: Int64
    ) {
        lock.lock()
        let cb = uploads[task.taskIdentifier]?.onProgress
        lock.unlock()
        cb?(totalBytesSent, totalBytesExpectedToSend)
    }

    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
        lock.lock()
        uploads[dataTask.taskIdentifier]?.data.append(data)
        lock.unlock()
    }

    func urlSession(
        _ session: URLSession,
        downloadTask: URLSessionDownloadTask,
        didWriteData bytesWritten: Int64,
        totalBytesWritten: Int64,
        totalBytesExpectedToWrite: Int64
    ) {
        lock.lock()
        let cb = downloads[downloadTask.taskIdentifier]?.onProgress
        lock.unlock()
        cb?(totalBytesWritten, totalBytesExpectedToWrite)
    }

    func urlSession(
        _ session: URLSession,
        downloadTask: URLSessionDownloadTask,
        didFinishDownloadingTo location: URL
    ) {
        // Must synchronously relocate the temp file before returning from this delegate callback!
        let preserved = FileManager.default.temporaryDirectory
            .appendingPathComponent("palm-dl-\(UUID().uuidString)")
        do {
            try FileManager.default.moveItem(at: location, to: preserved)
            lock.lock()
            downloads[downloadTask.taskIdentifier]?.movedTempURL = preserved
            lock.unlock()
        } catch {
            lock.lock()
            let entry = downloads.removeValue(forKey: downloadTask.taskIdentifier)
            lock.unlock()
            entry?.continuation?.resume(throwing: error)
        }
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        let tid = task.taskIdentifier

        lock.lock()
        let uploadEntry = uploads.removeValue(forKey: tid)
        let downloadEntry = downloads.removeValue(forKey: tid)
        lock.unlock()

        if let uploadEntry, let cont = uploadEntry.continuation {
            if let error {
                cont.resume(throwing: error)
            } else if let response = task.response {
                cont.resume(returning: (uploadEntry.data, response))
            } else {
                cont.resume(throwing: TransferError.message("上传未收到响应"))
            }
            return
        }

        if let downloadEntry, let cont = downloadEntry.continuation {
            if let error {
                if let temp = downloadEntry.movedTempURL {
                    try? FileManager.default.removeItem(at: temp)
                }
                cont.resume(throwing: error)
            } else if let temp = downloadEntry.movedTempURL, let response = task.response {
                cont.resume(returning: (temp, response))
            } else {
                cont.resume(throwing: TransferError.message("下载未产生临时文件"))
            }
        }
    }
}
