import AppKit
import Foundation

enum UpdateChannel: String, CaseIterable, Identifiable {
    case stable
    case beta

    var id: String { rawValue }

    var label: String {
        switch self {
        case .stable: return "稳定版"
        case .beta: return "预览版"
        }
    }

    var description: String {
        switch self {
        case .stable: return "仅推送正式发布的稳定版本（推荐）"
        case .beta: return "包含最新 Beta / RC 预发布版本与正式版"
        }
    }

    static func parse(_ raw: String) -> UpdateChannel {
        switch raw.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() {
        case "beta", "preview", "prerelease", "pre", "nightly":
            return .beta
        default:
            return .stable
        }
    }
}

enum PreIdent: Comparable, Equatable {
    case num(UInt64)
    case alpha(String)

    static func < (lhs: PreIdent, rhs: PreIdent) -> Bool {
        switch (lhs, rhs) {
        case (.num(let a), .num(let b)): return a < b
        case (.num, .alpha): return true
        case (.alpha, .num): return false
        case (.alpha(let a), .alpha(let b)): return a < b
        }
    }
}

struct SemVer: Comparable, Equatable {
    let major: UInt64
    let minor: UInt64
    let patch: UInt64
    let pre: [PreIdent]

    var isPrerelease: Bool { !pre.isEmpty }

    static func parse(_ raw: String) -> SemVer? {
        var s = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if s.hasPrefix("v") || s.hasPrefix("V") {
            s.removeFirst()
        }
        guard !s.isEmpty else { return nil }
        let noBuild = s.split(separator: "+", maxSplits: 1, omittingEmptySubsequences: false).first.map(String.init) ?? s
        let dashParts = noBuild.split(separator: "-", maxSplits: 1, omittingEmptySubsequences: false)
        let coreStr = String(dashParts[0])
        let preStr = dashParts.count > 1 ? String(dashParts[1]) : ""

        let core = coreStr.split(separator: ".")
        guard core.count >= 2 && core.count <= 3,
              let major = UInt64(core[0]),
              let minor = UInt64(core[1]) else {
            return nil
        }
        let patch: UInt64
        if core.count == 3 {
            guard let p = UInt64(core[2]) else { return nil }
            patch = p
        } else {
            patch = 0
        }

        let pre: [PreIdent]
        if preStr.isEmpty {
            pre = []
        } else {
            pre = preStr.split(separator: ".").map { sub in
                let tok = String(sub)
                if !tok.isEmpty && tok.allSatisfy(\.isASCII) && tok.allSatisfy(\.isNumber),
                   let n = UInt64(tok) {
                    return .num(n)
                }
                return .alpha(tok.lowercased())
            }
        }
        return SemVer(major: major, minor: minor, patch: patch, pre: pre)
    }

    static func < (lhs: SemVer, rhs: SemVer) -> Bool {
        if lhs.major != rhs.major { return lhs.major < rhs.major }
        if lhs.minor != rhs.minor { return lhs.minor < rhs.minor }
        if lhs.patch != rhs.patch { return lhs.patch < rhs.patch }
        switch (lhs.pre.isEmpty, rhs.pre.isEmpty) {
        case (true, true): return false
        case (true, false): return false
        case (false, true): return true
        case (false, false):
            for (a, b) in zip(lhs.pre, rhs.pre) {
                if a != b { return a < b }
            }
            return lhs.pre.count < rhs.pre.count
        }
    }
}

struct ReleaseInfo: Equatable {
    let version: String
    let tag: String
    let prerelease: Bool
    let publishedAt: String
    let notes: String
    let htmlURL: URL
    let assetName: String?
    let downloadURL: URL?
    let assetSize: Int64?
}

enum UpdateState: Equatable {
    case idle
    case checking
    case upToDate(latest: String, checkedAt: Date)
    case available(ReleaseInfo)
    case downloading(ReleaseInfo, progress: Double)
    case preparing(ReleaseInfo)
    case readyToInstall(
        ReleaseInfo,
        preparedAppURL: URL,
        archiveURL: URL,
        canSelfInstall: Bool,
        selfInstallHint: String?
    )
    case installing(ReleaseInfo)
    case failed(String)
}

private final class DownloadDelegate: NSObject, URLSessionDownloadDelegate {
    var onProgress: ((Double) -> Void)?
    var onComplete: ((Result<URL, Error>) -> Void)?

    private let lock = NSLock()
    private var completed = false

    private func emitComplete(_ result: Result<URL, Error>) {
        lock.lock()
        let shouldEmit = !completed
        completed = true
        lock.unlock()
        if shouldEmit {
            onComplete?(result)
        }
    }

    func urlSession(
        _ session: URLSession,
        downloadTask: URLSessionDownloadTask,
        didWriteData bytesWritten: Int64,
        totalBytesWritten: Int64,
        totalBytesExpectedToWrite: Int64
    ) {
        guard totalBytesExpectedToWrite > 0 else { return }
        let pct = min(1.0, max(0.0, Double(totalBytesWritten) / Double(totalBytesExpectedToWrite)))
        onProgress?(pct)
    }

    func urlSession(
        _ session: URLSession,
        downloadTask: URLSessionDownloadTask,
        didFinishDownloadingTo location: URL
    ) {
        if let http = downloadTask.response as? HTTPURLResponse,
           !(200...299).contains(http.statusCode) {
            emitComplete(.failure(NSError(
                domain: "PalmUpdate",
                code: http.statusCode,
                userInfo: [NSLocalizedDescriptionKey: "下载安装包失败（HTTP \(http.statusCode)）"]
            )))
            return
        }

        // Move to a stable temp path before URLSession deletes `location` upon return.
        let staging = FileManager.default.temporaryDirectory
            .appendingPathComponent("palm-update-\(UUID().uuidString).tmp")
        do {
            try FileManager.default.moveItem(at: location, to: staging)
            emitComplete(.success(staging))
        } catch {
            emitComplete(.failure(error))
        }
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        if let error {
            emitComplete(.failure(error))
        }
    }
}

@MainActor
final class UpdateManager: ObservableObject {
    private static let githubLatestURL = "https://api.github.com/repos/dastuer/palm/releases/latest"
    private static let githubReleasesURL = "https://api.github.com/repos/dastuer/palm/releases?per_page=20"
    private static let releasesPageURL = URL(string: "https://github.com/dastuer/palm/releases")!
    private nonisolated static let expectedBundleId = "io.palm.macos"
    private static let autoCheckCooldown: TimeInterval = 12 * 3600

    private enum DefaultsKey {
        static let channel = "palm.update.channel"
        static let autoCheck = "palm.update.autoCheck"
        static let source = "palm.update.source"
        static let ignoredVersion = "palm.update.ignoredVersion"
        static let lastCheckAt = "palm.update.lastCheckAt"
    }

    @Published var channel: UpdateChannel
    @Published var autoCheckEnabled: Bool
    @Published var customSource: String
    @Published var state: UpdateState = .idle
    @Published var ignoredVersion: String

    /// Called when an update package has been downloaded, extracted, and verified,
    /// and is ready to prompt the user for installation confirmation.
    var onReadyToPrompt: ((ReleaseInfo) -> Void)?

    private var downloadSession: URLSession?
    private var downloadTask: URLSessionDownloadTask?
    private var downloadDelegate: DownloadDelegate?
    private var prepareTask: Task<Void, Never>?
    private var periodicCheckTask: Task<Void, Never>?
    private var hasRunStartupCheck = false
    private var lastAutoPromptedVersion: String?

    init() {
        let ud = UserDefaults.standard
        self.channel = UpdateChannel.parse(ud.string(forKey: DefaultsKey.channel) ?? "stable")
        if ud.object(forKey: DefaultsKey.autoCheck) == nil {
            self.autoCheckEnabled = true
        } else {
            self.autoCheckEnabled = ud.bool(forKey: DefaultsKey.autoCheck)
        }
        self.customSource = ud.string(forKey: DefaultsKey.source) ?? ""
        self.ignoredVersion = ud.string(forKey: DefaultsKey.ignoredVersion) ?? ""
    }

    var bundleVersion: String {
        (Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String) ?? "2.2.0"
    }

    var visibleBannerRelease: ReleaseInfo? {
        switch state {
        case .available(let info),
             .downloading(let info, _),
             .preparing(let info),
             .readyToInstall(let info, _, _, _, _),
             .installing(let info):
            return info.version == ignoredVersion ? nil : info
        default:
            return nil
        }
    }

    var hasUnignoredUpdate: Bool {
        visibleBannerRelease != nil
    }

    var isReadyToInstall: Bool {
        if case .readyToInstall(let info, _, _, _, _) = state {
            return info.version != ignoredVersion
        }
        return false
    }

    func syncFromHost(channel rawChannel: String, autoCheck: Bool, source: String) {
        let parsed = UpdateChannel.parse(rawChannel)
        let trimmedSource = source.trimmingCharacters(in: .whitespacesAndNewlines)
        if channel != parsed { channel = parsed }
        if autoCheckEnabled != autoCheck { autoCheckEnabled = autoCheck }
        if customSource != trimmedSource { customSource = trimmedSource }
        persistLocal()
    }

    func updatePreferences(channel: UpdateChannel, autoCheck: Bool, source: String) {
        self.channel = channel
        self.autoCheckEnabled = autoCheck
        self.customSource = source.trimmingCharacters(in: .whitespacesAndNewlines)
        persistLocal()
    }

    func ignoreVersion(_ version: String) {
        ignoredVersion = version
        UserDefaults.standard.set(version, forKey: DefaultsKey.ignoredVersion)
    }

    func cleanupObsoleteUpdates(currentVersion: String) {
        let curVer = currentVersion.isEmpty ? bundleVersion : currentVersion
        Task.detached(priority: .background) {
            Self.removeCachedVersionsNotNewerThan(curVer)
        }
    }

    func checkOnStartupIfDue(currentVersion: String) {
        guard !hasRunStartupCheck else { return }
        hasRunStartupCheck = true
        guard autoCheckEnabled else { return }
        let last = UserDefaults.standard.double(forKey: DefaultsKey.lastCheckAt)
        if last > 0 && Date().timeIntervalSince1970 - last < Self.autoCheckCooldown {
            return
        }
        checkForUpdates(currentVersion: currentVersion, manual: false)
    }

    func startPeriodicAutoChecks(currentVersionProvider: @escaping @MainActor () -> String) {
        guard periodicCheckTask == nil else { return }
        periodicCheckTask = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: UInt64(Self.autoCheckCooldown * 1_000_000_000))
                guard let self, !Task.isCancelled else { break }
                if self.autoCheckEnabled {
                    self.checkForUpdates(currentVersion: currentVersionProvider(), manual: false)
                }
            }
        }
    }

    func checkForUpdates(currentVersion: String, manual: Bool) {
        switch state {
        case .checking, .downloading, .preparing, .installing:
            return
        default:
            break
        }

        let targetChannel = channel
        let source = customSource.trimmingCharacters(in: .whitespacesAndNewlines)
        let curVer = currentVersion.isEmpty ? bundleVersion : currentVersion
        if manual {
            state = .checking
        }

        Task {
            do {
                let (primaryURL, fallbackURL, mirrorPrefix) = try Self.resolveSource(
                    channel: targetChannel,
                    customSource: source
                )
                let data: Data
                do {
                    data = try await Self.fetchJSON(url: primaryURL, userAgent: "Palm/\(curVer)")
                } catch {
                    if let fallbackURL {
                        data = try await Self.fetchJSON(url: fallbackURL, userAgent: "Palm/\(curVer)")
                    } else {
                        throw error
                    }
                }

                let best = try Self.selectBestRelease(
                    from: data,
                    channel: targetChannel,
                    mirrorPrefix: mirrorPrefix
                )
                UserDefaults.standard.set(Date().timeIntervalSince1970, forKey: DefaultsKey.lastCheckAt)

                guard let curSV = SemVer.parse(curVer), let bestSV = SemVer.parse(best.version) else {
                    if manual { state = .failed("版本号格式无法识别") }
                    return
                }

                if bestSV > curSV {
                    if manual && ignoredVersion == best.version {
                        ignoredVersion = ""
                        UserDefaults.standard.set("", forKey: DefaultsKey.ignoredVersion)
                    }

                    // Respect user's ignored version on automatic background checks.
                    if !manual && ignoredVersion == best.version {
                        state = .available(best)
                        return
                    }

                    // Automatically download & verify the macOS package once a new version is found.
                    if best.downloadURL != nil {
                        downloadAndPrepareUpdate(best, currentVersion: curVer, triggeredManually: manual)
                    } else {
                        state = .available(best)
                    }
                } else {
                    state = .upToDate(latest: best.version, checkedAt: Date())
                }
            } catch {
                if manual {
                    state = .failed(error.localizedDescription)
                }
            }
        }
    }

    func downloadUpdate(_ info: ReleaseInfo, currentVersion: String? = nil) {
        let curVer = currentVersion ?? bundleVersion
        downloadAndPrepareUpdate(info, currentVersion: curVer, triggeredManually: true)
    }

    private func downloadAndPrepareUpdate(
        _ info: ReleaseInfo,
        currentVersion: String,
        triggeredManually: Bool
    ) {
        guard let url = info.downloadURL else {
            if triggeredManually {
                openReleasePage(info)
            } else {
                state = .available(info)
            }
            return
        }

        // Reuse already prepared & validated bundle in cache if present.
        if case .readyToInstall(let curInfo, let appURL, _, _, _) = state,
           curInfo.version == info.version,
           FileManager.default.fileExists(atPath: appURL.path) {
            emitPromptIfNeeded(info, force: triggeredManually)
            return
        }

        cancelDownload()

        let fileName = info.assetName ?? "Palm-v\(info.version)-macos.zip"
        state = .preparing(info)

        prepareTask = Task { [weak self] in
            guard let self else { return }

            // Check if a valid extracted bundle already exists in cache from a prior session.
            let cached = await Task.detached(priority: .utility) {
                Self.loadValidatedCachedBundle(
                    version: info.version,
                    fileName: fileName,
                    currentVersion: currentVersion
                )
            }.value

            guard !Task.isCancelled else { return }

            if let (appURL, archiveURL) = cached {
                let target = Self.evaluateInstallTarget()
                self.state = .readyToInstall(
                    info,
                    preparedAppURL: appURL,
                    archiveURL: archiveURL,
                    canSelfInstall: target.canSelfInstall,
                    selfInstallHint: target.hint
                )
                self.emitPromptIfNeeded(info, force: triggeredManually)
                return
            }

            // Otherwise clean stale sibling caches and download fresh archive.
            self.startArchiveDownload(
                url: url,
                info: info,
                fileName: fileName,
                currentVersion: currentVersion,
                triggeredManually: triggeredManually
            )
        }
    }

    private func startArchiveDownload(
        url: URL,
        info: ReleaseInfo,
        fileName: String,
        currentVersion: String,
        triggeredManually: Bool
    ) {
        let delegate = DownloadDelegate()
        let config = URLSessionConfiguration.default
        config.timeoutIntervalForRequest = 30
        config.timeoutIntervalForResource = 600
        let session = URLSession(configuration: config, delegate: delegate, delegateQueue: nil)

        delegate.onProgress = { [weak self] pct in
            Task { @MainActor [weak self] in
                guard let self else { return }
                if case .downloading(let cur, _) = self.state {
                    self.state = .downloading(cur, progress: pct)
                }
            }
        }

        delegate.onComplete = { [weak self] result in
            Task { @MainActor [weak self] in
                guard let self else { return }
                self.downloadSession?.finishTasksAndInvalidate()
                self.downloadSession = nil
                self.downloadTask = nil
                self.downloadDelegate = nil

                switch result {
                case .success(let stagingURL):
                    self.state = .preparing(info)
                    self.prepareTask = Task { [weak self] in
                        guard let self else { return }
                        let prepared = await Task.detached(priority: .utility) { () -> Result<(URL, URL), Error> in
                            do {
                                let res = try Self.extractAndValidateArchive(
                                    stagingURL: stagingURL,
                                    fileName: fileName,
                                    info: info,
                                    currentVersion: currentVersion
                                )
                                return .success(res)
                            } catch {
                                try? FileManager().removeItem(at: stagingURL)
                                return .failure(error)
                            }
                        }.value

                        guard !Task.isCancelled else { return }

                        switch prepared {
                        case .success(let (appURL, archiveURL)):
                            let target = Self.evaluateInstallTarget()
                            self.state = .readyToInstall(
                                info,
                                preparedAppURL: appURL,
                                archiveURL: archiveURL,
                                canSelfInstall: target.canSelfInstall,
                                selfInstallHint: target.hint
                            )
                            self.emitPromptIfNeeded(info, force: triggeredManually)
                        case .failure(let error):
                            if triggeredManually {
                                self.state = .failed("校验安装包失败：\(error.localizedDescription)")
                            } else {
                                self.state = .available(info)
                            }
                        }
                    }

                case .failure(let error):
                    let nsErr = error as NSError
                    if nsErr.domain == NSURLErrorDomain && nsErr.code == NSURLErrorCancelled {
                        self.state = .available(info)
                    } else if triggeredManually {
                        self.state = .failed("下载失败：\(error.localizedDescription)")
                    } else {
                        // On silent background check, fall back cleanly so user can retry manually.
                        self.state = .available(info)
                    }
                }
            }
        }

        var req = URLRequest(url: url)
        req.setValue("Palm/\(currentVersion)", forHTTPHeaderField: "User-Agent")

        self.downloadDelegate = delegate
        self.downloadSession = session
        self.state = .downloading(info, progress: 0)
        let task = session.downloadTask(with: req)
        self.downloadTask = task
        task.resume()
    }

    private func emitPromptIfNeeded(_ info: ReleaseInfo, force: Bool) {
        guard info.version != ignoredVersion else { return }
        if !force && lastAutoPromptedVersion == info.version {
            return
        }
        lastAutoPromptedVersion = info.version
        onReadyToPrompt?(info)
    }

    func cancelDownload() {
        prepareTask?.cancel()
        prepareTask = nil
        downloadTask?.cancel()
        downloadSession?.invalidateAndCancel()
        downloadTask = nil
        downloadSession = nil
        downloadDelegate = nil
        switch state {
        case .downloading(let info, _), .preparing(let info):
            state = .available(info)
        default:
            break
        }
    }

    /// Installs the already downloaded and verified `.app` bundle in-place and restarts Palm.
    /// Calls `onBeforeQuit` once the detached updater helper is successfully running.
    func installPreparedUpdate(serverPID: Int32, onBeforeQuit: () -> Void) {
        guard case .readyToInstall(let info, let preparedAppURL, _, let canSelfInstall, let hint) = state else {
            return
        }
        guard canSelfInstall else {
            state = .failed(hint ?? "当前位置不支持直接替换安装，请打开安装包手动更新")
            return
        }

        let fm = FileManager.default
        guard fm.fileExists(atPath: preparedAppURL.path) else {
            // Cache was purged by the OS; re-download cleanly.
            downloadAndPrepareUpdate(info, currentVersion: bundleVersion, triggeredManually: true)
            return
        }

        let target = Self.evaluateInstallTarget()
        guard target.canSelfInstall else {
            state = .failed(target.hint ?? "当前位置不支持直接替换安装")
            return
        }

        let parentPID = ProcessInfo.processInfo.processIdentifier
        let cleanupDir = Self.versionDir(for: info.version)

        do {
            try Self.launchDetachedInstaller(
                parentPID: parentPID,
                serverPID: serverPID,
                stagedAppURL: preparedAppURL,
                targetAppURL: target.targetAppURL,
                cleanupDirURL: cleanupDir
            )
            state = .installing(info)
            onBeforeQuit()
        } catch {
            state = .failed("启动安装程序失败：\(error.localizedDescription)")
        }
    }

    func openDownloadedFile(_ url: URL) {
        NSWorkspace.shared.open(url)
    }

    func revealDownloadedFile(_ url: URL) {
        NSWorkspace.shared.activateFileViewerSelecting([url])
    }

    func openReleasePage(_ info: ReleaseInfo) {
        NSWorkspace.shared.open(info.htmlURL)
    }

    private func persistLocal() {
        let ud = UserDefaults.standard
        ud.set(channel.rawValue, forKey: DefaultsKey.channel)
        ud.set(autoCheckEnabled, forKey: DefaultsKey.autoCheck)
        ud.set(customSource, forKey: DefaultsKey.source)
    }

    // MARK: - Staging, Verification & Detached Self-Installer

    private nonisolated static var cacheBaseDir: URL {
        let base = FileManager().urls(for: .cachesDirectory, in: .userDomainMask).first
            ?? FileManager().temporaryDirectory
        return base.appendingPathComponent("io.palm.macos", isDirectory: true)
    }

    private nonisolated static var updatesRootDir: URL {
        cacheBaseDir.appendingPathComponent("updates", isDirectory: true)
    }

    private nonisolated static func sanitizedVersionKey(_ version: String) -> String {
        let allowed = CharacterSet(charactersIn: "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789._-+")
        let filtered = String(version.unicodeScalars.map { allowed.contains($0) ? Character($0) : "_" })
        return filtered.isEmpty ? "unknown" : filtered
    }

    private nonisolated static func versionDir(for version: String) -> URL {
        updatesRootDir.appendingPathComponent(sanitizedVersionKey(version), isDirectory: true)
    }

    private nonisolated static func removeCachedVersionsNotNewerThan(_ currentVersion: String) {
        let fm = FileManager()
        guard let curSV = SemVer.parse(currentVersion),
              let entries = try? fm.contentsOfDirectory(
                at: updatesRootDir,
                includingPropertiesForKeys: nil,
                options: [.skipsHiddenFiles]
              ) else {
            return
        }
        for entry in entries {
            let name = entry.lastPathComponent
            if let sv = SemVer.parse(name) {
                if sv <= curSV {
                    try? fm.removeItem(at: entry)
                }
            } else {
                try? fm.removeItem(at: entry)
            }
        }
    }

    private nonisolated static func loadValidatedCachedBundle(
        version: String,
        fileName: String,
        currentVersion: String
    ) -> (URL, URL)? {
        let fm = FileManager()
        let verDir = versionDir(for: version)
        let extractedDir = verDir.appendingPathComponent("extracted", isDirectory: true)
        let archiveURL = verDir.appendingPathComponent(fileName)
        guard fm.fileExists(atPath: archiveURL.path),
              let appURL = findAppBundle(in: extractedDir) else {
            return nil
        }
        do {
            try validateAppBundle(at: appURL, expectedVersion: version, currentVersion: currentVersion)
            return (appURL, archiveURL)
        } catch {
            try? fm.removeItem(at: extractedDir)
            return nil
        }
    }

    private nonisolated static func extractAndValidateArchive(
        stagingURL: URL,
        fileName: String,
        info: ReleaseInfo,
        currentVersion: String
    ) throws -> (URL, URL) {
        let fm = FileManager()
        let root = updatesRootDir
        try fm.createDirectory(at: root, withIntermediateDirectories: true)

        // Remove older cached version directories to keep disk usage tidy.
        let key = sanitizedVersionKey(info.version)
        if let siblings = try? fm.contentsOfDirectory(at: root, includingPropertiesForKeys: nil) {
            for sibling in siblings where sibling.lastPathComponent != key {
                try? fm.removeItem(at: sibling)
            }
        }

        let verDir = versionDir(for: info.version)
        try fm.createDirectory(at: verDir, withIntermediateDirectories: true)

        let archiveURL = verDir.appendingPathComponent(fileName)
        if fm.fileExists(atPath: archiveURL.path) {
            try fm.removeItem(at: archiveURL)
        }
        try fm.moveItem(at: stagingURL, to: archiveURL)

        let tempExtractDir = verDir.appendingPathComponent("extract-\(UUID().uuidString)", isDirectory: true)
        try fm.createDirectory(at: tempExtractDir, withIntermediateDirectories: true)
        defer {
            if fm.fileExists(atPath: tempExtractDir.path) {
                try? fm.removeItem(at: tempExtractDir)
            }
        }

        let dittoRes = try runProcess(
            "/usr/bin/ditto",
            arguments: ["-xk", archiveURL.path, tempExtractDir.path]
        )
        guard dittoRes.status == 0 else {
            throw NSError(
                domain: "PalmUpdate",
                code: 10,
                userInfo: [NSLocalizedDescriptionKey: "解压安装包失败：\(dittoRes.stderr.isEmpty ? "压缩包可能已损坏" : dittoRes.stderr)"]
            )
        }

        guard let extractedApp = findAppBundle(in: tempExtractDir) else {
            throw NSError(
                domain: "PalmUpdate",
                code: 11,
                userInfo: [NSLocalizedDescriptionKey: "安装包中未找到 Palm.app"]
            )
        }

        // Clear quarantine xattr on the extracted bundle if present.
        _ = try? runProcess("/usr/bin/xattr", arguments: ["-dr", "com.apple.quarantine", extractedApp.path])

        try validateAppBundle(at: extractedApp, expectedVersion: info.version, currentVersion: currentVersion)

        let finalExtractDir = verDir.appendingPathComponent("extracted", isDirectory: true)
        if fm.fileExists(atPath: finalExtractDir.path) {
            try fm.removeItem(at: finalExtractDir)
        }
        try fm.moveItem(at: tempExtractDir, to: finalExtractDir)

        guard let finalAppURL = findAppBundle(in: finalExtractDir) else {
            throw NSError(
                domain: "PalmUpdate",
                code: 12,
                userInfo: [NSLocalizedDescriptionKey: "暂存 Palm.app 失败"]
            )
        }
        return (finalAppURL, archiveURL)
    }

    private nonisolated static func findAppBundle(in directory: URL) -> URL? {
        let fm = FileManager()
        let direct = directory.appendingPathComponent("Palm.app")
        var isDir: ObjCBool = false
        if fm.fileExists(atPath: direct.path, isDirectory: &isDir), isDir.boolValue {
            return direct
        }

        guard let items = try? fm.contentsOfDirectory(
            at: directory,
            includingPropertiesForKeys: [.isDirectoryKey],
            options: [.skipsHiddenFiles]
        ) else {
            return nil
        }

        for item in items where item.lastPathComponent != "__MACOSX" {
            if item.pathExtension.lowercased() == "app" {
                return item
            }
        }
        for item in items where item.lastPathComponent != "__MACOSX" {
            let nested = item.appendingPathComponent("Palm.app")
            var nestedDir: ObjCBool = false
            if fm.fileExists(atPath: nested.path, isDirectory: &nestedDir), nestedDir.boolValue {
                return nested
            }
        }
        return nil
    }

    private nonisolated static func validateAppBundle(
        at appURL: URL,
        expectedVersion: String,
        currentVersion: String
    ) throws {
        let fm = FileManager()
        let plistURL = appURL.appendingPathComponent("Contents/Info.plist")
        guard let plistData = fm.contents(atPath: plistURL.path),
              let plistObj = try? PropertyListSerialization.propertyList(from: plistData, format: nil),
              let plist = plistObj as? [String: Any] else {
            throw NSError(
                domain: "PalmUpdate",
                code: 13,
                userInfo: [NSLocalizedDescriptionKey: "安装包 Info.plist 无效"]
            )
        }

        let bundleId = (plist["CFBundleIdentifier"] as? String) ?? ""
        guard bundleId == expectedBundleId else {
            throw NSError(
                domain: "PalmUpdate",
                code: 14,
                userInfo: [NSLocalizedDescriptionKey: "应用标识不匹配（\(bundleId)）"]
            )
        }

        let guiBin = appURL.appendingPathComponent("Contents/MacOS/Palm")
        let serverBin = appURL.appendingPathComponent("Contents/MacOS/palm-server")
        guard fm.isExecutableFile(atPath: guiBin.path),
              fm.isExecutableFile(atPath: serverBin.path) else {
            throw NSError(
                domain: "PalmUpdate",
                code: 15,
                userInfo: [NSLocalizedDescriptionKey: "安装包缺少可执行文件"]
            )
        }

        if let bundledVerStr = plist["CFBundleShortVersionString"] as? String,
           let bundledSV = SemVer.parse(bundledVerStr),
           let currentSV = SemVer.parse(currentVersion),
           bundledSV <= currentSV {
            throw NSError(
                domain: "PalmUpdate",
                code: 16,
                userInfo: [NSLocalizedDescriptionKey: "安装包版本（v\(bundledVerStr)）不高于当前版本（v\(currentVersion)）"]
            )
        }

        let signRes = try runProcess(
            "/usr/bin/codesign",
            arguments: ["--verify", "--deep", "--strict", appURL.path]
        )
        guard signRes.status == 0 else {
            throw NSError(
                domain: "PalmUpdate",
                code: 17,
                userInfo: [NSLocalizedDescriptionKey: "安装包签名校验未通过：\(signRes.stderr)"]
            )
        }
    }

    private nonisolated static func evaluateInstallTarget() -> (
        canSelfInstall: Bool,
        targetAppURL: URL,
        hint: String?
    ) {
        let fm = FileManager()
        let bundleURL = Bundle.main.bundleURL.resolvingSymlinksInPath().standardizedFileURL
        let path = bundleURL.path

        guard bundleURL.pathExtension.lowercased() == "app" else {
            return (false, bundleURL, "当前以开发二进制方式运行，请从已打包的 Palm.app 启动以支持一键安装并重启")
        }
        if path.contains("/AppTranslocation/") {
            return (false, bundleURL, "当前位于 macOS 安全隔离路径运行，请先将 Palm.app 移至「应用程序」目录后再直接安装")
        }
        if path.hasPrefix("/Volumes/") {
            return (false, bundleURL, "当前从只读磁盘映像运行，请先将 Palm.app 拖入「应用程序」目录")
        }
        let parentDir = bundleURL.deletingLastPathComponent()
        guard fm.isWritableFile(atPath: parentDir.path), fm.isWritableFile(atPath: path) else {
            return (false, bundleURL, "当前应用目录无写入权限，请点击「在访达中显示」手动替换 Palm.app")
        }
        return (true, bundleURL, nil)
    }

    private nonisolated static func launchDetachedInstaller(
        parentPID: Int32,
        serverPID: Int32,
        stagedAppURL: URL,
        targetAppURL: URL,
        cleanupDirURL: URL
    ) throws {
        let fm = FileManager()
        try fm.createDirectory(at: cacheBaseDir, withIntermediateDirectories: true)
        let logURL = cacheBaseDir.appendingPathComponent("last-update.log")
        let scriptURL = fm.temporaryDirectory
            .appendingPathComponent("palm-self-update-\(UUID().uuidString).sh")

        let script = """
        #!/bin/sh
        set -eu

        PARENT_PID="$1"
        SERVER_PID="$2"
        STAGED_APP="$3"
        TARGET_APP="$4"
        CLEANUP_DIR="$5"

        SELF_SCRIPT="$0"
        cleanup_self() {
            rm -f "$SELF_SCRIPT" 2>/dev/null || true
        }
        trap cleanup_self EXIT

        # 1. Wait for the running Palm GUI app to quit cleanly (up to 15s)
        i=0
        while [ "$i" -lt 75 ]; do
            if ! kill -0 "$PARENT_PID" 2>/dev/null; then
                break
            fi
            sleep 0.2
            i=$((i + 1))
        done
        if kill -0 "$PARENT_PID" 2>/dev/null; then
            kill -TERM "$PARENT_PID" 2>/dev/null || true
            sleep 1
        fi

        # 2. Ensure the bundled palm-server daemon has exited before replacing the bundle
        if [ -n "$SERVER_PID" ] && [ "$SERVER_PID" != "0" ]; then
            i=0
            while [ "$i" -lt 25 ]; do
                if ! kill -0 "$SERVER_PID" 2>/dev/null; then
                    break
                fi
                sleep 0.2
                i=$((i + 1))
            done
            if kill -0 "$SERVER_PID" 2>/dev/null; then
                kill -TERM "$SERVER_PID" 2>/dev/null || true
                sleep 0.8
                kill -KILL "$SERVER_PID" 2>/dev/null || true
            fi
        fi

        if [ ! -d "$STAGED_APP" ]; then
            echo "Staged app missing: $STAGED_APP"
            exit 1
        fi

        PARENT_DIR="$(dirname "$TARGET_APP")"
        STAGE_DEST="$PARENT_DIR/.Palm.app.update.$$"
        BACKUP_APP="$PARENT_DIR/.Palm.app.backup.$$"

        rm -rf "$STAGE_DEST" "$BACKUP_APP"

        # 3. Copy staged bundle onto the same volume for an atomic rename swap
        /usr/bin/ditto "$STAGED_APP" "$STAGE_DEST"
        /usr/bin/xattr -dr com.apple.quarantine "$STAGE_DEST" 2>/dev/null || true

        # 4. Re-verify signature right before swapping
        if ! /usr/bin/codesign --verify --deep --strict "$STAGE_DEST" 2>/dev/null; then
            echo "Codesign verification failed on staged app"
            rm -rf "$STAGE_DEST"
            /usr/bin/open "$TARGET_APP" 2>/dev/null || true
            exit 1
        fi

        # 5. Atomic swap with rollback on failure
        if [ -e "$TARGET_APP" ]; then
            mv "$TARGET_APP" "$BACKUP_APP"
        fi

        if mv "$STAGE_DEST" "$TARGET_APP"; then
            rm -rf "$BACKUP_APP"
            rm -rf "$CLEANUP_DIR" 2>/dev/null || true
        else
            if [ -e "$BACKUP_APP" ]; then
                mv "$BACKUP_APP" "$TARGET_APP" 2>/dev/null || true
            fi
            rm -rf "$STAGE_DEST" 2>/dev/null || true
            /usr/bin/open "$TARGET_APP" 2>/dev/null || true
            exit 1
        fi

        # 6. Notify LaunchServices of updated bundle and relaunch
        touch "$TARGET_APP" 2>/dev/null || true
        sleep 0.3
        /usr/bin/open "$TARGET_APP"
        """

        try script.write(to: scriptURL, atomically: true, encoding: .utf8)
        try fm.setAttributes([.posixPermissions: 0o700], ofItemAtPath: scriptURL.path)

        // Fork a detached background process via nohup so it survives Palm's exit and gets adopted by launchd.
        let launcher = Process()
        launcher.executableURL = URL(fileURLWithPath: "/bin/sh")
        launcher.arguments = [
            "-c",
            #"nohup /bin/sh "$1" "$2" "$3" "$4" "$5" "$6" </dev/null >"$7" 2>&1 &"#,
            "_",
            scriptURL.path,
            String(parentPID),
            String(serverPID),
            stagedAppURL.path,
            targetAppURL.path,
            cleanupDirURL.path,
            logURL.path,
        ]
        launcher.standardInput = FileHandle.nullDevice
        launcher.standardOutput = FileHandle.nullDevice
        launcher.standardError = FileHandle.nullDevice
        try launcher.run()
        launcher.waitUntilExit()

        guard launcher.terminationStatus == 0 else {
            try? fm.removeItem(at: scriptURL)
            throw NSError(
                domain: "PalmUpdate",
                code: 20,
                userInfo: [NSLocalizedDescriptionKey: "后台更新脚本启动失败（退出码 \(launcher.terminationStatus)）"]
            )
        }
    }

    private nonisolated static func runProcess(
        _ executable: String,
        arguments: [String]
    ) throws -> (status: Int32, stderr: String) {
        let proc = Process()
        proc.executableURL = URL(fileURLWithPath: executable)
        proc.arguments = arguments
        proc.standardInput = FileHandle.nullDevice
        proc.standardOutput = FileHandle.nullDevice
        let errPipe = Pipe()
        proc.standardError = errPipe
        try proc.run()
        let errData = errPipe.fileHandleForReading.readDataToEndOfFile()
        proc.waitUntilExit()
        let errText = String(data: errData, encoding: .utf8)?
            .trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        return (proc.terminationStatus, errText)
    }

    // MARK: - Networking & Parsing

    private static func resolveSource(
        channel: UpdateChannel,
        customSource: String
    ) throws -> (primary: URL, fallback: URL?, mirrorPrefix: String?) {
        let trimmed = customSource.trimmingCharacters(in: .whitespacesAndNewlines)
        let defaultPrimary = URL(string: channel == .stable ? githubLatestURL : githubReleasesURL)!
        let defaultFallback = channel == .stable ? URL(string: githubReleasesURL)! : nil

        if trimmed.isEmpty {
            return (defaultPrimary, defaultFallback, nil)
        }
        let lower = trimmed.lowercased()
        guard lower.hasPrefix("https://") || lower.hasPrefix("http://"),
              let url = URL(string: trimmed) else {
            throw NSError(
                domain: "PalmUpdate",
                code: 1,
                userInfo: [NSLocalizedDescriptionKey: "自定义更新源必须以 https:// 或 http:// 开头"]
            )
        }

        if lower.hasSuffix(".json") || lower.contains("/releases") {
            return (url, nil, nil)
        }

        let prefix = trimmed.hasSuffix("/") ? trimmed : "\(trimmed)/"
        return (defaultPrimary, defaultFallback, prefix)
    }

    private static func fetchJSON(url: URL, userAgent: String) async throws -> Data {
        var req = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 12)
        req.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")
        req.setValue(userAgent, forHTTPHeaderField: "User-Agent")
        let (data, resp) = try await URLSession.shared.data(for: req)
        if let http = resp as? HTTPURLResponse, !(200...299).contains(http.statusCode) {
            throw NSError(
                domain: "PalmUpdate",
                code: http.statusCode,
                userInfo: [NSLocalizedDescriptionKey: "更新服务器返回 HTTP \(http.statusCode)"]
            )
        }
        return data
    }

    private static func rewriteDownloadURL(_ raw: String, mirrorPrefix: String?) -> URL? {
        if let prefix = mirrorPrefix,
           (raw.hasPrefix("https://github.com/") || raw.hasPrefix("https://raw.githubusercontent.com/")),
           let mirrored = URL(string: prefix + raw) {
            return mirrored
        }
        return URL(string: raw)
    }

    private static func parseReleaseObject(
        _ dict: [String: Any],
        channel: UpdateChannel,
        mirrorPrefix: String?
    ) -> (SemVer, ReleaseInfo)? {
        if (dict["draft"] as? Bool) == true { return nil }
        guard let rawTag = (dict["tag_name"] as? String) ?? (dict["version"] as? String) else {
            return nil
        }
        let tag = rawTag.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let sv = SemVer.parse(tag) else { return nil }
        let prerelease = ((dict["prerelease"] as? Bool) == true) || sv.isPrerelease
        if channel == .stable && prerelease { return nil }

        var cleanVersion = tag
        if cleanVersion.hasPrefix("v") || cleanVersion.hasPrefix("V") {
            cleanVersion.removeFirst()
        }
        let htmlURL = ((dict["html_url"] as? String) ?? (dict["url"] as? String)).flatMap(URL.init(string:))
            ?? releasesPageURL
        let notes = (((dict["body"] as? String) ?? (dict["notes"] as? String)) ?? "")
            .trimmingCharacters(in: .whitespacesAndNewlines)
        let publishedAt = (dict["published_at"] as? String) ?? ""

        var assetName: String?
        var downloadURL: URL?
        var assetSize: Int64?

        if let assets = dict["assets"] as? [[String: Any]] {
            for asset in assets {
                let name = (asset["name"] as? String) ?? ""
                let lower = name.lowercased()
                if lower.contains("macos") && lower.hasSuffix(".zip"),
                   let dl = asset["browser_download_url"] as? String {
                    assetName = name
                    downloadURL = rewriteDownloadURL(dl, mirrorPrefix: mirrorPrefix)
                    assetSize = (asset["size"] as? NSNumber)?.int64Value
                    break
                }
            }
        } else if let assetMap = dict["assets"] as? [String: Any],
                  let dl = assetMap["macos"] as? String {
            downloadURL = rewriteDownloadURL(dl, mirrorPrefix: mirrorPrefix)
            assetName = dl.split(separator: "/").last.map(String.init)
        }

        let info = ReleaseInfo(
            version: cleanVersion,
            tag: tag,
            prerelease: prerelease,
            publishedAt: publishedAt,
            notes: notes,
            htmlURL: htmlURL,
            assetName: assetName,
            downloadURL: downloadURL,
            assetSize: assetSize
        )
        return (sv, info)
    }

    private static func selectBestRelease(
        from data: Data,
        channel: UpdateChannel,
        mirrorPrefix: String?
    ) throws -> ReleaseInfo {
        let obj = try JSONSerialization.jsonObject(with: data)
        var candidates: [(SemVer, ReleaseInfo)] = []

        if let arr = obj as? [[String: Any]] {
            for item in arr {
                if let parsed = parseReleaseObject(item, channel: channel, mirrorPrefix: mirrorPrefix) {
                    candidates.append(parsed)
                }
            }
        } else if let dict = obj as? [String: Any] {
            if dict["stable"] != nil || dict["beta"] != nil {
                if let sObj = dict["stable"] as? [String: Any],
                   let parsed = parseReleaseObject(sObj, channel: channel, mirrorPrefix: mirrorPrefix) {
                    candidates.append(parsed)
                }
                if channel == .beta,
                   let bObj = dict["beta"] as? [String: Any],
                   let parsed = parseReleaseObject(bObj, channel: channel, mirrorPrefix: mirrorPrefix) {
                    candidates.append(parsed)
                }
            } else if let parsed = parseReleaseObject(dict, channel: channel, mirrorPrefix: mirrorPrefix) {
                candidates.append(parsed)
            }
        }

        guard let best = candidates.max(by: { $0.0 < $1.0 }) else {
            throw NSError(
                domain: "PalmUpdate",
                code: 2,
                userInfo: [NSLocalizedDescriptionKey: "当前渠道（\(channel.label)）暂无可用版本"]
            )
        }
        return best.1
    }
}
