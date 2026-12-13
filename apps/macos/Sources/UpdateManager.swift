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
    case downloaded(ReleaseInfo, fileURL: URL)
    case failed(String)
}

private final class DownloadDelegate: NSObject, URLSessionDownloadDelegate {
    var onProgress: ((Double) -> Void)?
    var onComplete: ((Result<URL, Error>) -> Void)?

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
        // Move to a stable temp path before URLSession deletes `location` upon return.
        let staging = FileManager.default.temporaryDirectory
            .appendingPathComponent("palm-update-\(UUID().uuidString).tmp")
        do {
            try FileManager.default.moveItem(at: location, to: staging)
            onComplete?(.success(staging))
        } catch {
            onComplete?(.failure(error))
        }
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        if let error {
            onComplete?(.failure(error))
        }
    }
}

@MainActor
final class UpdateManager: ObservableObject {
    private static let githubLatestURL = "https://api.github.com/repos/dastuer/palm/releases/latest"
    private static let githubReleasesURL = "https://api.github.com/repos/dastuer/palm/releases?per_page=20"
    private static let releasesPageURL = URL(string: "https://github.com/dastuer/palm/releases")!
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

    private var downloadSession: URLSession?
    private var downloadTask: URLSessionDownloadTask?
    private var downloadDelegate: DownloadDelegate?
    private var hasRunStartupCheck = false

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
        (Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String) ?? "2.1.1"
    }

    var visibleBannerRelease: ReleaseInfo? {
        switch state {
        case .available(let info), .downloading(let info, _), .downloaded(let info, _):
            return info.version == ignoredVersion ? nil : info
        default:
            return nil
        }
    }

    var hasUnignoredUpdate: Bool {
        visibleBannerRelease != nil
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

    func checkForUpdates(currentVersion: String, manual: Bool) {
        if case .checking = state { return }
        if case .downloading = state { return }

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
                    state = .available(best)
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

    func downloadUpdate(_ info: ReleaseInfo) {
        guard let url = info.downloadURL else {
            openReleasePage(info)
            return
        }
        cancelDownload()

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
                    let downloadsDir = FileManager.default.urls(for: .downloadsDirectory, in: .userDomainMask).first
                        ?? FileManager.default.temporaryDirectory
                    let fileName = info.assetName ?? "Palm-v\(info.version)-macos.zip"
                    let destURL = downloadsDir.appendingPathComponent(fileName)
                    do {
                        if FileManager.default.fileExists(atPath: destURL.path) {
                            try FileManager.default.removeItem(at: destURL)
                        }
                        try FileManager.default.moveItem(at: stagingURL, to: destURL)
                        self.state = .downloaded(info, fileURL: destURL)
                    } catch {
                        try? FileManager.default.removeItem(at: stagingURL)
                        self.state = .failed("保存安装包失败：\(error.localizedDescription)")
                    }
                case .failure(let error):
                    let nsErr = error as NSError
                    if nsErr.domain == NSURLErrorDomain && nsErr.code == NSURLErrorCancelled {
                        self.state = .available(info)
                    } else {
                        self.state = .failed("下载失败：\(error.localizedDescription)")
                    }
                }
            }
        }

        var req = URLRequest(url: url)
        req.setValue("Palm/\(bundleVersion)", forHTTPHeaderField: "User-Agent")

        self.downloadDelegate = delegate
        self.downloadSession = session
        self.state = .downloading(info, progress: 0)
        let task = session.downloadTask(with: req)
        self.downloadTask = task
        task.resume()
    }

    func cancelDownload() {
        downloadTask?.cancel()
        downloadSession?.invalidateAndCancel()
        downloadTask = nil
        downloadSession = nil
        downloadDelegate = nil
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
