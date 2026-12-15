import AppKit
import ApplicationServices
import Combine
import CoreImage.CIFilterBuiltins
import Foundation
import ServiceManagement
import SwiftUI

@MainActor
final class ServerModel: ObservableObject {
    @Published var snapshot: AdminSnapshot?
    @Published var selectedIp: String = ""
    @Published var customPairUri: String?
    @Published var customWebUrl: String?
    @Published var isStarting: Bool = true
    @Published var lastError: String?
    @Published var launchAtLogin: Bool = false
    @Published var copiedToast: Bool = false
    @Published var fileToast: String?

    let updater = UpdateManager()

    private let socketPath: String
    private let client: UdsClient
    private var serverProcess: Process?
    private var sseTask: Task<Void, Never>?
    private var updaterSub: AnyCancellable?
    private var syncedHostUpdatePrefs = false
    private var lastPendingIds: Set<String> = []
    private var shuttingDown = false

    init() {
        let appSupport = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
            .appendingPathComponent("Palm", isDirectory: true)
        try? FileManager.default.createDirectory(at: appSupport, withIntermediateDirectories: true)
        self.socketPath = appSupport.appendingPathComponent("palm.sock").path
        self.client = UdsClient(socketPath: socketPath)
        self.launchAtLogin = SMAppService.mainApp.status == .enabled

        self.updaterSub = updater.objectWillChange.sink { [weak self] _ in
            self?.objectWillChange.send()
        }

        NotificationCenter.default.addObserver(
            forName: NSApplication.willTerminateNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor in
                self?.cleanupOnExit()
            }
        }

        startDaemonIfNeeded()
        startEventStream()
    }

    var effectivePairUri: String {
        customPairUri ?? snapshot?.pair_uri ?? ""
    }

    var effectiveWebUrl: String {
        customWebUrl ?? snapshot?.web_url ?? ""
    }

    var menuBarSymbol: String {
        guard let snap = snapshot else { return "hand.tap" }
        if !snap.trusted { return "exclamationmark.triangle.fill" }
        if !snap.pending_pairs.isEmpty { return "person.badge.plus" }
        if snap.paused { return "pause.circle" }
        if snap.active != nil { return "hand.tap.fill" }
        return "hand.tap"
    }

    // MARK: - Daemon Lifecycle

    private func locateServerBinary() -> URL? {
        let fm = FileManager.default
        if let bundled = Bundle.main.executableURL?.deletingLastPathComponent().appendingPathComponent("palm-server"),
           fm.isExecutableFile(atPath: bundled.path) {
            return bundled
        }
        // Development fallback relative to repo root
        let cwd = URL(fileURLWithPath: fm.currentDirectoryPath)
        for rel in [
            "target/release/palm-server",
            "target/debug/palm-server",
            "../../target/release/palm-server",
            "../../target/debug/palm-server",
        ] {
            let cand = cwd.appendingPathComponent(rel).standardized
            if fm.isExecutableFile(atPath: cand.path) {
                return cand
            }
        }
        return nil
    }

    private func startDaemonIfNeeded() {
        // Check if an existing daemon is already answering on the UDS socket.
        if let data = try? client.request(method: "GET", path: "/admin/status") {
            let isPackagedApp = Bundle.main.bundleURL.pathExtension.lowercased() == "app"
            if isPackagedApp,
               let snap = try? JSONDecoder().decode(AdminSnapshot.self, from: data),
               snap.version != updater.bundleVersion {
                // After an in-place app update, replace any stale palm-server daemon from an older version.
                _ = try? client.request(method: "POST", path: "/admin/shutdown")
                for _ in 0..<15 {
                    Thread.sleep(forTimeInterval: 0.1)
                    if (try? client.request(method: "GET", path: "/admin/status")) == nil {
                        break
                    }
                }
            } else {
                isStarting = false
                return
            }
        }
        guard let bin = locateServerBinary() else {
            lastError = "未找到 palm-server 核心程序，请先运行 build-macos.sh 构建"
            isStarting = false
            return
        }
        let proc = Process()
        proc.executableURL = bin
        proc.arguments = ["--headless", "--socket", socketPath]
        proc.standardOutput = FileHandle.nullDevice
        proc.standardError = FileHandle.nullDevice
        proc.terminationHandler = { [weak self] _ in
            Task { @MainActor in
                guard let self, !self.shuttingDown else { return }
                self.serverProcess = nil
                self.lastError = "后台服务已停止，正在重试…"
                try? await Task.sleep(nanoseconds: 1_500_000_000)
                if !self.shuttingDown { self.startDaemonIfNeeded() }
            }
        }
        do {
            try proc.run()
            serverProcess = proc
        } catch {
            lastError = "启动后台服务失败：\(error.localizedDescription)"
            isStarting = false
        }
    }

    private func startEventStream() {
        sseTask?.cancel()
        sseTask = Task.detached(priority: .utility) { [weak self] in
            while !Task.isCancelled {
                guard let self else { return }
                do {
                    try self.client.streamStatusEvents(
                        isCancelled: { Task.isCancelled },
                        onSnapshot: { snap in
                            Task { @MainActor in
                                self.applySnapshot(snap)
                            }
                        }
                    )
                } catch {
                    // Wait briefly while daemon starts up or restarts
                }
                try? await Task.sleep(nanoseconds: 600_000_000)
            }
        }
    }

    private func applySnapshot(_ snap: AdminSnapshot) {
        isStarting = false
        lastError = nil

        // Play a gentle system sound whenever a new pairing request arrives from a phone!
        let newPendingIds = Set(snap.pending_pairs.map(\.request_id))
        if !newPendingIds.subtracting(lastPendingIds).isEmpty {
            NSSound(named: "Glass")?.play()
        }
        lastPendingIds = newPendingIds

        if selectedIp.isEmpty || !snap.lan_ips.contains(where: { $0.ip == selectedIp }) {
            selectedIp = snap.lan_ips.first?.ip ?? ""
        }
        // Clear custom pair URI if selected IP is the default primary IP
        if selectedIp == snap.lan_ips.first?.ip {
            customPairUri = nil
            customWebUrl = nil
        }
        snapshot = snap

        if !syncedHostUpdatePrefs {
            syncedHostUpdatePrefs = true
            updater.syncFromHost(
                channel: snap.update_channel,
                autoCheck: snap.auto_check_updates,
                source: snap.update_source
            )
            updater.cleanupObsoleteUpdates(currentVersion: snap.version)
            updater.checkOnStartupIfDue(currentVersion: snap.version)
            updater.startPeriodicAutoChecks { [weak self] in
                self?.currentVersion ?? ""
            }
        }
    }

    var currentVersion: String {
        snapshot?.version ?? updater.bundleVersion
    }

    var serverPID: Int32 {
        if let proc = serverProcess, proc.isRunning {
            return proc.processIdentifier
        }
        return 0
    }

    func checkForUpdates(manual: Bool = true) {
        updater.checkForUpdates(currentVersion: currentVersion, manual: manual)
    }

    func downloadUpdate(_ info: ReleaseInfo) {
        updater.downloadUpdate(info, currentVersion: currentVersion)
    }

    func installReadyUpdate() {
        updater.installPreparedUpdate(serverPID: serverPID) { [weak self] in
            self?.shutdownAndQuit()
        }
    }

    func updateChannelSettings(channel: UpdateChannel, autoCheck: Bool, source: String) {
        let trimmed = source.trimmingCharacters(in: .whitespacesAndNewlines)
        updater.updatePreferences(channel: channel, autoCheck: autoCheck, source: trimmed)
        updateConfig([
            "update_channel": channel.rawValue,
            "auto_check_updates": autoCheck,
            "update_source": trimmed,
        ])
    }

    // MARK: - Actions

    func selectIp(_ ip: String) {
        selectedIp = ip
        Task.detached { [client] in
            let encoded = ip.addingPercentEncoding(withAllowedCharacters: .urlQueryAllowed) ?? ip
            if let data = try? client.request(method: "GET", path: "/admin/status?ip=\(encoded)"),
               let snap = try? JSONDecoder().decode(AdminSnapshot.self, from: data) {
                await MainActor.run {
                    self.customPairUri = snap.pair_uri
                    self.customWebUrl = snap.web_url
                }
            }
        }
    }

    func rotateQr() {
        let ip = selectedIp
        Task.detached { [client] in
            let query = ip.isEmpty ? "" : "?ip=\(ip)"
            if let data = try? client.request(method: "POST", path: "/admin/pair/rotate\(query)"),
               let res = try? JSONDecoder().decode(RotateResponse.self, from: data) {
                await MainActor.run {
                    self.customPairUri = res.pair_uri
                    if let web = res.web_url, !web.isEmpty {
                        self.customWebUrl = web
                    }
                }
            }
        }
    }

    func copyPairUri(_ overrideText: String? = nil) {
        let text = overrideText ?? effectivePairUri
        guard !text.isEmpty else { return }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
        copiedToast = true
        Task {
            try? await Task.sleep(nanoseconds: 1_800_000_000)
            copiedToast = false
        }
    }

    func approvePair(requestId: String) {
        sendPost("/admin/pair/approve", body: ["request_id": requestId])
    }

    func rejectPair(requestId: String) {
        sendPost("/admin/pair/reject", body: ["request_id": requestId])
    }

    func togglePause() {
        let next = !(snapshot?.paused ?? false)
        sendPost("/admin/pause", body: ["paused": next])
    }

    func disconnectActive() {
        sendPost("/admin/disconnect", body: nil)
    }

    func revokeDevice(deviceId: String) {
        let encoded = deviceId.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? deviceId
        sendPost("/admin/devices/\(encoded)/revoke", body: nil)
    }

    func requestTrust() {
        openAccessibilitySettings()
    }

    func openAccessibilitySettings() {
        // Trigger TCC prompt on Palm.app itself so macOS lists the app bundle (with icon) in Accessibility.
        let opts = ["AXTrustedCheckOptionPrompt": true] as CFDictionary
        _ = AXIsProcessTrustedWithOptions(opts)
        // Ask palm-server to immediately re-check and push status updates.
        sendPost("/admin/trust/request", body: nil)
        // Jump straight to System Settings -> Privacy & Security -> Accessibility.
        if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility") {
            NSWorkspace.shared.open(url)
        }
    }

    func revealAppInFinder() {
        NSWorkspace.shared.activateFileViewerSelecting([Bundle.main.bundleURL])
    }

    // MARK: - Bidirectional File Transfer

    func sendFiles(urls: [URL]) {
        let fm = FileManager.default
        var filePaths: [String] = []
        var skippedDirs = 0
        for url in urls where url.isFileURL {
            var isDir: ObjCBool = false
            if fm.fileExists(atPath: url.path, isDirectory: &isDir) {
                if isDir.boolValue {
                    skippedDirs += 1
                } else {
                    filePaths.append(url.path)
                }
            }
        }
        guard !filePaths.isEmpty else {
            showFileToast(skippedDirs > 0 ? "暂不支持直接发送文件夹，请选择具体文件" : "未检测到可发送的文件")
            return
        }

        let isConnected = snapshot?.active != nil
        Task.detached { [client] in
            var lastErr: Error?
            var succeeded = false
            // Retry briefly if Palm.app was just cold-launched from Finder Share / Open With.
            for attempt in 0..<15 {
                do {
                    _ = try client.request(method: "POST", path: "/admin/files/send", jsonBody: ["paths": filePaths])
                    succeeded = true
                    break
                } catch {
                    lastErr = error
                    if attempt < 14 {
                        try? await Task.sleep(nanoseconds: 200_000_000)
                    }
                }
            }
            if succeeded {
                let count = filePaths.count
                let suffix = isConnected ? "到手机" : "（手机连接后可立即下载）"
                let skippedNote = skippedDirs > 0 ? "，已跳过 \(skippedDirs) 个文件夹" : ""
                await MainActor.run {
                    self.showFileToast("已推送 \(count) 个文件\(suffix)\(skippedNote)")
                }
            } else {
                let errMsg = lastErr?.localizedDescription ?? "后台服务未就绪"
                await MainActor.run {
                    self.showFileToast("发送失败：\(errMsg)")
                }
            }
        }
    }

    func removeTransfer(id: String) {
        let encoded = id.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? id
        sendPost("/admin/files/\(encoded)/remove", body: nil)
    }

    func clearCompletedTransfers() {
        sendPost("/admin/files/clear", body: nil)
    }

    func openTransferFile(path: String) {
        let url = URL(fileURLWithPath: path)
        if FileManager.default.fileExists(atPath: url.path) {
            NSWorkspace.shared.open(url)
        } else {
            showFileToast("文件已移动或删除")
        }
    }

    func revealTransferFile(path: String) {
        let url = URL(fileURLWithPath: path)
        if FileManager.default.fileExists(atPath: url.path) {
            NSWorkspace.shared.activateFileViewerSelecting([url])
        } else {
            openDownloadDir()
        }
    }

    func openDownloadDir() {
        let raw = snapshot?.download_dir ?? ""
        let url: URL
        if !raw.isEmpty {
            url = URL(fileURLWithPath: raw, isDirectory: true)
        } else {
            url = FileManager.default.urls(for: .downloadsDirectory, in: .userDomainMask).first
                ?? URL(fileURLWithPath: NSHomeDirectory()).appendingPathComponent("Downloads", isDirectory: true)
        }
        try? FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        NSWorkspace.shared.open(url)
    }

    func chooseDownloadDir(completion: @escaping (String) -> Void) {
        let panel = NSOpenPanel()
        panel.title = "选择手机文件接收目录"
        panel.prompt = "选择此目录"
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.allowsMultipleSelection = false
        panel.canCreateDirectories = true
        if let cur = snapshot?.download_dir, !cur.isEmpty {
            panel.directoryURL = URL(fileURLWithPath: cur, isDirectory: true)
        }
        NSApp.activate(ignoringOtherApps: true)
        if panel.runModal() == .OK, let url = panel.url {
            completion(url.path)
        }
    }

    private func showFileToast(_ msg: String) {
        fileToast = msg
        Task {
            try? await Task.sleep(nanoseconds: 3_200_000_000)
            if self.fileToast == msg {
                self.fileToast = nil
            }
        }
    }

    func updateConfig(_ patch: [String: Any], onDone: ((Bool) -> Void)? = nil) {
        Task.detached { [client] in
            let restart: Bool
            if let data = try? client.request(method: "POST", path: "/admin/config", jsonBody: patch),
               let res = try? JSONDecoder().decode(ConfigUpdateResponse.self, from: data) {
                restart = res.restart_needed
            } else {
                restart = false
            }
            if let onDone {
                await MainActor.run { onDone(restart) }
            }
        }
    }

    func setLaunchAtLogin(_ enabled: Bool) {
        do {
            if enabled {
                try SMAppService.mainApp.register()
            } else {
                try SMAppService.mainApp.unregister()
            }
            launchAtLogin = SMAppService.mainApp.status == .enabled
        } catch {
            lastError = "开机自启设置失败（请将 Palm.app 移至「应用程序」目录）"
            launchAtLogin = SMAppService.mainApp.status == .enabled
        }
    }

    func cleanupOnExit() {
        guard !shuttingDown else { return }
        shuttingDown = true
        sseTask?.cancel()
        _ = try? client.request(method: "POST", path: "/admin/shutdown")
        if let proc = serverProcess, proc.isRunning {
            proc.terminate()
        }
    }

    func shutdownAndQuit() {
        cleanupOnExit()
        NSApp.terminate(nil)
    }

    private func sendPost(_ path: String, body: [String: Any]?) {
        Task.detached { [client] in
            _ = try? client.request(method: "POST", path: path, jsonBody: body)
        }
    }

    // MARK: - Crisp CoreImage QR Rendering

    static func generateQRImage(from text: String) -> NSImage? {
        guard !text.isEmpty else { return nil }
        let context = CIContext()
        let filter = CIFilter.qrCodeGenerator()
        filter.message = Data(text.utf8)
        filter.correctionLevel = "M"
        guard let output = filter.outputImage else { return nil }
        let scaled = output.transformed(by: CGAffineTransform(scaleX: 8, y: 8))
        guard let cgImg = context.createCGImage(scaled, from: scaled.extent) else { return nil }
        return NSImage(cgImage: cgImg, size: NSSize(width: scaled.extent.width, height: scaled.extent.height))
    }
}
