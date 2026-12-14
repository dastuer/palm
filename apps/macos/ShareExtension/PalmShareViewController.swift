import AppKit
import Foundation
import UniformTypeIdentifiers

/// Native macOS Finder Share Extension (`com.apple.share-services`).
///
/// Appears in Finder Right-Click -> "共享 (Share)" -> "发送到手机 (Palm)" as well as
/// Finder toolbar / Preview / Quick Look share menus. Forwards selected file URLs directly
/// to the parent `Palm.app` bundle via LaunchServices (`NSWorkspace.shared.open`).
@objc(PalmShareViewController)
final class PalmShareViewController: NSViewController {
    private var resolvedURLs: [URL] = []
    private var skippedDirCount = 0

    private let iconView = NSImageView()
    private let titleLabel = NSTextField(labelWithString: "发送到手机 (Palm)")
    private let subtitleLabel = NSTextField(labelWithString: "正在读取选中文件…")
    private let fileListLabel = NSTextField(wrappingLabelWithString: "")
    private let statusLabel = NSTextField(wrappingLabelWithString: "")
    private let cancelButton = NSButton(title: "取消", target: nil, action: nil)
    private let sendButton = NSButton(title: "发送到手机", target: nil, action: nil)

    override func loadView() {
        let root = NSView(frame: NSRect(x: 0, y: 0, width: 344, height: 192))
        self.view = root
        self.preferredContentSize = NSSize(width: 344, height: 192)
        setupUI(in: root)
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        loadSharedAttachments()
    }

    private func setupUI(in root: NSView) {
        // Header row: icon + title/subtitle
        if let appIcon = Bundle.main.image(forResource: "AppIcon")
            ?? NSImage(systemSymbolName: "paperplane.circle.fill", accessibilityDescription: "Palm") {
            iconView.image = appIcon
        }
        iconView.imageScaling = .scaleProportionallyUpOrDown
        iconView.translatesAutoresizingMaskIntoConstraints = false

        titleLabel.font = .systemFont(ofSize: 14, weight: .semibold)
        titleLabel.lineBreakMode = .byTruncatingTail

        subtitleLabel.font = .systemFont(ofSize: 11.5)
        subtitleLabel.textColor = .secondaryLabelColor
        subtitleLabel.lineBreakMode = .byTruncatingTail

        let titleStack = NSStackView(views: [titleLabel, subtitleLabel])
        titleStack.orientation = .vertical
        titleStack.alignment = .leading
        titleStack.spacing = 2

        let headerStack = NSStackView(views: [iconView, titleStack])
        headerStack.orientation = .horizontal
        headerStack.alignment = .centerY
        headerStack.spacing = 10
        headerStack.translatesAutoresizingMaskIntoConstraints = false

        // File list box
        let fileBox = NSView()
        fileBox.wantsLayer = true
        fileBox.layer?.cornerRadius = 9
        fileBox.layer?.backgroundColor = NSColor.labelColor.withAlphaComponent(0.055).cgColor
        fileBox.layer?.borderWidth = 0.75
        fileBox.layer?.borderColor = NSColor.labelColor.withAlphaComponent(0.10).cgColor
        fileBox.translatesAutoresizingMaskIntoConstraints = false

        fileListLabel.font = .systemFont(ofSize: 12)
        fileListLabel.textColor = .labelColor
        fileListLabel.maximumNumberOfLines = 4
        fileListLabel.lineBreakMode = .byTruncatingMiddle
        fileListLabel.translatesAutoresizingMaskIntoConstraints = false
        fileBox.addSubview(fileListLabel)

        // Status / error label
        statusLabel.font = .systemFont(ofSize: 11)
        statusLabel.textColor = .systemOrange
        statusLabel.isHidden = true
        statusLabel.translatesAutoresizingMaskIntoConstraints = false

        // Footer buttons
        cancelButton.bezelStyle = .rounded
        cancelButton.controlSize = .regular
        cancelButton.target = self
        cancelButton.action = #selector(cancelTapped)
        cancelButton.keyEquivalent = "\u{1b}"

        sendButton.bezelStyle = .rounded
        sendButton.controlSize = .regular
        sendButton.keyEquivalent = "\r"
        sendButton.isEnabled = false
        sendButton.target = self
        sendButton.action = #selector(sendTapped)

        let buttonStack = NSStackView(views: [cancelButton, sendButton])
        buttonStack.orientation = .horizontal
        buttonStack.alignment = .centerY
        buttonStack.spacing = 8
        buttonStack.translatesAutoresizingMaskIntoConstraints = false

        root.addSubview(headerStack)
        root.addSubview(fileBox)
        root.addSubview(statusLabel)
        root.addSubview(buttonStack)

        NSLayoutConstraint.activate([
            iconView.widthAnchor.constraint(equalToConstant: 36),
            iconView.heightAnchor.constraint(equalToConstant: 36),

            headerStack.topAnchor.constraint(equalTo: root.topAnchor, constant: 14),
            headerStack.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: 16),
            headerStack.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -16),

            fileBox.topAnchor.constraint(equalTo: headerStack.bottomAnchor, constant: 12),
            fileBox.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: 16),
            fileBox.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -16),
            fileBox.heightAnchor.constraint(greaterThanOrEqualToConstant: 62),

            fileListLabel.topAnchor.constraint(equalTo: fileBox.topAnchor, constant: 9),
            fileListLabel.bottomAnchor.constraint(equalTo: fileBox.bottomAnchor, constant: -9),
            fileListLabel.leadingAnchor.constraint(equalTo: fileBox.leadingAnchor, constant: 10),
            fileListLabel.trailingAnchor.constraint(equalTo: fileBox.trailingAnchor, constant: -10),

            statusLabel.topAnchor.constraint(equalTo: fileBox.bottomAnchor, constant: 6),
            statusLabel.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: 16),
            statusLabel.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -16),

            buttonStack.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -16),
            buttonStack.bottomAnchor.constraint(equalTo: root.bottomAnchor, constant: -14),
        ])
    }

    private func loadSharedAttachments() {
        guard let items = extensionContext?.inputItems as? [NSExtensionItem] else {
            showEmptyState("未接收到共享内容")
            return
        }

        var providers: [NSItemProvider] = []
        for item in items {
            if let attachments = item.attachments {
                providers.append(contentsOf: attachments)
            }
        }
        guard !providers.isEmpty else {
            showEmptyState("未检测到可发送的文件")
            return
        }

        let group = DispatchGroup()
        let lock = NSLock()
        var urls: [URL] = []

        for provider in providers {
            if provider.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) {
                group.enter()
                provider.loadItem(forTypeIdentifier: UTType.fileURL.identifier, options: nil) { item, _ in
                    defer { group.leave() }
                    var extracted: URL?
                    if let url = item as? URL {
                        extracted = url
                    } else if let data = item as? Data {
                        extracted = URL(dataRepresentation: data, relativeTo: nil)
                    } else if let str = item as? String {
                        extracted = URL(string: str)
                    }
                    if let url = extracted, url.isFileURL {
                        lock.lock()
                        urls.append(url)
                        lock.unlock()
                    }
                }
            } else if provider.hasItemConformingToTypeIdentifier(UTType.image.identifier) {
                group.enter()
                provider.loadItem(forTypeIdentifier: UTType.image.identifier, options: nil) { item, _ in
                    defer { group.leave() }
                    if let url = item as? URL, url.isFileURL {
                        lock.lock()
                        urls.append(url)
                        lock.unlock()
                    } else if let img = item as? NSImage,
                              let tiff = img.tiffRepresentation,
                              let rep = NSBitmapImageRep(data: tiff),
                              let png = rep.representation(using: .png, properties: [:]) {
                        let tmp = FileManager.default.temporaryDirectory
                            .appendingPathComponent("PalmShare-\(Int(Date().timeIntervalSince1970)).png")
                        if (try? png.write(to: tmp)) != nil {
                            lock.lock()
                            urls.append(tmp)
                            lock.unlock()
                        }
                    }
                }
            }
        }

        group.notify(queue: .main) { [weak self] in
            self?.finishLoading(urls: urls)
        }
    }

    private func finishLoading(urls: [URL]) {
        let fm = FileManager.default
        var files: [URL] = []
        var dirs = 0
        var totalBytes: Int64 = 0

        for url in urls {
            var isDir: ObjCBool = false
            if fm.fileExists(atPath: url.path, isDirectory: &isDir) {
                if isDir.boolValue {
                    dirs += 1
                } else {
                    files.append(url)
                    if let attrs = try? fm.attributesOfItem(atPath: url.path),
                       let sz = attrs[.size] as? NSNumber {
                        totalBytes += sz.int64Value
                    }
                }
            } else {
                // Keep URL even if sandbox hides parent stat until open; main app handles it cleanly.
                files.append(url)
            }
        }

        self.resolvedURLs = files
        self.skippedDirCount = dirs

        guard !files.isEmpty else {
            showEmptyState(dirs > 0 ? "暂不支持直接发送文件夹，请选择具体文件" : "未找到可发送的文件")
            return
        }

        let sizeStr = totalBytes > 0
            ? ByteCountFormatter.string(fromByteCount: totalBytes, countStyle: .file)
            : ""
        let countDesc = files.count == 1 ? "已选择 1 个文件" : "已选择 \(files.count) 个文件"
        subtitleLabel.stringValue = sizeStr.isEmpty ? countDesc : "\(countDesc) · 共 \(sizeStr)"

        var lines = files.prefix(3).map { "• \($0.lastPathComponent)" }
        if files.count > 3 {
            lines.append("… 以及其余 \(files.count - 3) 个文件")
        }
        fileListLabel.stringValue = lines.joined(separator: "\n")

        if dirs > 0 {
            statusLabel.stringValue = "已自动忽略 \(dirs) 个文件夹"
            statusLabel.isHidden = false
        }
        sendButton.isEnabled = true
    }

    private func showEmptyState(_ message: String) {
        subtitleLabel.stringValue = "无法发送"
        fileListLabel.stringValue = message
        sendButton.isEnabled = false
    }

    private func resolveParentPalmAppURL() -> URL {
        // Palm.app/Contents/PlugIns/PalmShare.appex -> Palm.app
        let candidate = Bundle.main.bundleURL
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
        if candidate.pathExtension.lowercased() == "app" {
            return candidate
        }
        return URL(fileURLWithPath: "/Applications/Palm.app")
    }

    @objc private func sendTapped() {
        guard !resolvedURLs.isEmpty else { return }
        sendButton.isEnabled = false
        cancelButton.isEnabled = false
        subtitleLabel.stringValue = "正在交给 Palm 推送到手机…"

        let hostAppURL = resolveParentPalmAppURL()
        let config = NSWorkspace.OpenConfiguration()
        config.activates = false
        config.createsNewApplicationInstance = false

        NSWorkspace.shared.open(resolvedURLs, withApplicationAt: hostAppURL, configuration: config) { [weak self] _, err in
            DispatchQueue.main.async {
                guard let self else { return }
                if let err {
                    self.sendButton.isEnabled = true
                    self.cancelButton.isEnabled = true
                    self.subtitleLabel.stringValue = "发送失败"
                    self.statusLabel.stringValue = err.localizedDescription
                    self.statusLabel.textColor = .systemRed
                    self.statusLabel.isHidden = false
                } else {
                    self.extensionContext?.completeRequest(returningItems: nil, completionHandler: nil)
                }
            }
        }
    }

    @objc private func cancelTapped() {
        let err = NSError(domain: NSCocoaErrorDomain, code: NSUserCancelledError)
        extensionContext?.cancelRequest(withError: err)
    }
}
