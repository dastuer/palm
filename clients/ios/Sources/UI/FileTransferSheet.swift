import PhotosUI
import QuickLook
import SwiftUI
import UniformTypeIdentifiers

struct FileTransferSheet: View {
    @ObservedObject var manager: FileTransferManager
    @ObservedObject var connection: PalmConnection
    let onChooseComputer: () -> Void
    let onDismiss: () -> Void

    @Environment(\.palmPalette) private var palette
    @State private var showFileImporter = false
    @State private var selectedPhotoItems: [PhotosPickerItem] = []
    @State private var previewURL: URL?

    private var isConnected: Bool { connection.state.isConnected }
    private var hasFileToken: Bool {
        if let t = connection.fileToken, !t.isEmpty { return true }
        return false
    }
    private var readyForTransfer: Bool { isConnected && hasFileToken && manager.activeTransfer == nil }

    private var hostLabel: String {
        switch connection.state {
        case .connected(_, let name, _): return name
        case .connecting: return "正在连接…"
        case .pendingApproval: return "等待确认…"
        default: return "未连接电脑"
        }
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    // Header connection status + refresh
                    HStack {
                        HStack(spacing: 8) {
                            Circle()
                                .fill(isConnected ? palette.success : palette.textMuted)
                                .frame(width: 8, height: 8)
                            Text(hostLabel)
                                .font(.system(size: 14, weight: .semibold))
                                .foregroundColor(palette.textPrimary)
                        }
                        Spacer()
                        if isConnected {
                            Button {
                                manager.refreshOffers()
                            } label: {
                                if manager.refreshing {
                                    ProgressView().scaleEffect(0.75)
                                } else {
                                    Label("刷新", systemImage: "arrow.clockwise")
                                        .font(.system(size: 13, weight: .medium))
                                        .foregroundColor(palette.accent)
                                }
                            }
                            .buttonStyle(.plain)
                        } else {
                            Button("选择电脑") {
                                onDismiss()
                                onChooseComputer()
                            }
                            .font(.system(size: 13.5, weight: .semibold))
                            .foregroundColor(palette.accent)
                        }
                    }
                    .padding(13)
                    .background(palette.surface)
                    .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 14, style: .continuous)
                            .strokeBorder(palette.hairline, lineWidth: 1)
                    )

                    // Send actions: Files + Photos/Videos
                    HStack(spacing: 10) {
                        Button {
                            showFileImporter = true
                        } label: {
                            HStack(spacing: 7) {
                                Image(systemName: "doc.badge.arrow.up")
                                    .font(.system(size: 15, weight: .semibold))
                                Text("发送文件")
                                    .font(.system(size: 14.5, weight: .semibold))
                            }
                            .foregroundColor(.white)
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 12)
                            .background(readyForTransfer ? palette.accent : palette.textMuted)
                            .clipShape(RoundedRectangle(cornerRadius: 13, style: .continuous))
                        }
                        .buttonStyle(.plain)
                        .disabled(!readyForTransfer)

                        PhotosPicker(
                            selection: $selectedPhotoItems,
                            maxSelectionCount: 20,
                            matching: .any(of: [.images, .videos])
                        ) {
                            HStack(spacing: 7) {
                                Image(systemName: "photo.on.rectangle.angled")
                                    .font(.system(size: 15, weight: .semibold))
                                Text("照片与视频")
                                    .font(.system(size: 14.5, weight: .medium))
                            }
                            .foregroundColor(readyForTransfer ? palette.textPrimary : palette.textMuted)
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 12)
                            .background(palette.surface)
                            .clipShape(RoundedRectangle(cornerRadius: 13, style: .continuous))
                            .overlay(
                                RoundedRectangle(cornerRadius: 13, style: .continuous)
                                    .strokeBorder(palette.hairline, lineWidth: 1)
                            )
                        }
                        .disabled(!readyForTransfer)
                    }

                    // Active transfer progress card
                    if let active = manager.activeTransfer {
                        activeTransferCard(active)
                    }

                    // Incoming files from computer
                    VStack(alignment: .leading, spacing: 8) {
                        Text("电脑发来的文件")
                            .font(.system(size: 13, weight: .semibold))
                            .foregroundColor(palette.textSecondary)
                            .padding(.leading, 4)

                        if manager.offers.isEmpty {
                            VStack(alignment: .leading, spacing: 4) {
                                Text("暂无待接收文件")
                                    .font(.system(size: 13.5, weight: .medium))
                                    .foregroundColor(palette.textPrimary)
                                Text("在电脑端将文件拖到 Palm 菜单栏图标或点击「发送文件…」，即可保存到本机「文件 / Palm」目录。")
                                    .font(.system(size: 12))
                                    .foregroundColor(palette.textSecondary)
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(14)
                            .background(palette.surface)
                            .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
                            .overlay(
                                RoundedRectangle(cornerRadius: 14, style: .continuous)
                                    .strokeBorder(palette.hairline, lineWidth: 1)
                            )
                        } else {
                            ForEach(manager.offers) { offer in
                                offerRow(offer)
                            }
                        }
                    }

                    // Sent history
                    if !manager.sentHistory.isEmpty {
                        VStack(alignment: .leading, spacing: 8) {
                            Text("已发送到电脑")
                                .font(.system(size: 13, weight: .semibold))
                                .foregroundColor(palette.textSecondary)
                                .padding(.leading, 4)

                            VStack(spacing: 10) {
                                ForEach(manager.sentHistory.prefix(15)) { rec in
                                    HStack(spacing: 10) {
                                        Image(systemName: "checkmark.circle.fill")
                                            .font(.system(size: 16))
                                            .foregroundColor(palette.success)
                                        VStack(alignment: .leading, spacing: 2) {
                                            Text(rec.name)
                                                .font(.system(size: 13.5, weight: .medium))
                                                .foregroundColor(palette.textPrimary)
                                                .lineLimit(1)
                                            Text("\(ProtocolV2.formatBytes(rec.size)) · 已保存到电脑下载目录")
                                                .font(.system(size: 11.5))
                                                .foregroundColor(palette.textSecondary)
                                        }
                                        Spacer()
                                    }
                                }
                            }
                            .padding(13)
                            .background(palette.surface)
                            .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
                            .overlay(
                                RoundedRectangle(cornerRadius: 14, style: .continuous)
                                    .strokeBorder(palette.hairline, lineWidth: 1)
                            )
                        }
                    }
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 14)
            }
            .background(palette.canvas.ignoresSafeArea())
            .navigationTitle("文件互传")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button("完成") { onDismiss() }
                        .fontWeight(.semibold)
                }
            }
        }
        .fileImporter(
            isPresented: $showFileImporter,
            allowedContentTypes: [.item],
            allowsMultipleSelection: true
        ) { result in
            switch result {
            case .success(let urls):
                manager.importSecurityScopedURLs(urls)
            case .failure(let error):
                manager.eventsPublisher.send("选择文件失败：\(error.localizedDescription)")
            }
        }
        .onChange(of: selectedPhotoItems) { items in
            guard !items.isEmpty else { return }
            let picked = items
            selectedPhotoItems = []
            Task {
                await exportAndUploadPhotos(picked)
            }
        }
        .quickLookPreview($previewURL)
        .onAppear {
            manager.refreshOffers()
        }
    }

    // MARK: - Subviews

    private func activeTransferCard(_ active: ActiveTransferProgress) -> some View {
        let dirLabel = active.direction == .upload ? "正在发送到电脑" : "正在保存到手机"
        let countSuffix = active.totalCount > 1 ? " (\(active.currentIndex)/\(active.totalCount))" : ""
        let speed = ProtocolV2.formatSpeed(active.bytesPerSec)

        return VStack(alignment: .leading, spacing: 8) {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text("\(dirLabel)\(countSuffix)")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundColor(palette.accent)
                    Text(active.fileName)
                        .font(.system(size: 14, weight: .medium))
                        .foregroundColor(palette.textPrimary)
                        .lineLimit(1)
                }
                Spacer()
                Button("取消") {
                    manager.cancelActiveTransfer()
                }
                .font(.system(size: 13, weight: .semibold))
                .foregroundColor(palette.danger)
            }

            if let fraction = active.fraction {
                ProgressView(value: fraction)
                    .tint(palette.accent)
            } else {
                ProgressView()
                    .tint(palette.accent)
            }

            HStack {
                Text("\(ProtocolV2.formatBytes(active.bytesTransferred)) / \(ProtocolV2.formatBytes(active.totalBytes))")
                    .font(.system(size: 11.5))
                    .foregroundColor(palette.textSecondary)
                Spacer()
                if !speed.isEmpty {
                    Text(speed)
                        .font(.system(size: 11.5, weight: .medium))
                        .foregroundColor(palette.accent)
                }
            }
        }
        .padding(14)
        .background(palette.accentSoft)
        .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(palette.accent.opacity(0.4), lineWidth: 1)
        )
    }

    private func offerRow(_ offer: HostFileOfferItem) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 10) {
                Image(systemName: iconForMime(offer.mime))
                    .font(.system(size: 18))
                    .foregroundColor(palette.accent)
                    .frame(width: 36, height: 36)
                    .background(palette.accentSoft)
                    .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))

                VStack(alignment: .leading, spacing: 2) {
                    Text(offer.name)
                        .font(.system(size: 14, weight: .semibold))
                        .foregroundColor(palette.textPrimary)
                        .lineLimit(1)
                    Text(subtitleForOffer(offer))
                        .font(.system(size: 12))
                        .foregroundColor(subtitleColorForOffer(offer))
                        .lineLimit(1)
                }
                Spacer()

                offerActionButtons(offer)
            }

            if case .downloading(let progress) = offer.state {
                ProgressView(value: progress)
                    .tint(palette.accent)
            }
        }
        .padding(12)
        .background(palette.surface)
        .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(palette.hairline, lineWidth: 1)
        )
    }

    @ViewBuilder
    private func offerActionButtons(_ offer: HostFileOfferItem) -> some View {
        switch offer.state {
        case .pending:
            HStack(spacing: 6) {
                Button {
                    manager.downloadOffer(id: offer.id)
                } label: {
                    Text("保存")
                        .font(.system(size: 12.5, weight: .semibold))
                        .foregroundColor(.white)
                        .padding(.horizontal, 12)
                        .padding(.vertical, 6)
                        .background(readyForTransfer ? palette.accent : palette.textMuted)
                        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                }
                .buttonStyle(.plain)
                .disabled(!readyForTransfer)

                Button {
                    manager.dismissOffer(id: offer.id)
                } label: {
                    Image(systemName: "xmark")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundColor(palette.textMuted)
                        .frame(width: 28, height: 28)
                }
                .buttonStyle(.plain)
            }

        case .downloading:
            ProgressView().scaleEffect(0.75)

        case .saved(let fileURL):
            HStack(spacing: 6) {
                Button {
                    previewURL = fileURL
                } label: {
                    Text("预览")
                        .font(.system(size: 12.5, weight: .medium))
                        .foregroundColor(palette.textPrimary)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 6)
                        .background(palette.surfaceElevated)
                        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                }
                .buttonStyle(.plain)

                ShareLink(item: fileURL) {
                    Image(systemName: "square.and.arrow.up")
                        .font(.system(size: 13.5, weight: .semibold))
                        .foregroundColor(palette.accent)
                        .frame(width: 30, height: 28)
                        .background(palette.accentSoft)
                        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                }
            }

        case .failed:
            HStack(spacing: 6) {
                Button {
                    manager.downloadOffer(id: offer.id)
                } label: {
                    Text("重试")
                        .font(.system(size: 12.5, weight: .semibold))
                        .foregroundColor(.white)
                        .padding(.horizontal, 11)
                        .padding(.vertical, 6)
                        .background(readyForTransfer ? palette.accent : palette.textMuted)
                        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                }
                .buttonStyle(.plain)
                .disabled(!readyForTransfer)

                Button {
                    manager.dismissOffer(id: offer.id)
                } label: {
                    Image(systemName: "xmark")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundColor(palette.textMuted)
                        .frame(width: 28, height: 28)
                }
                .buttonStyle(.plain)
            }
        }
    }

    private func subtitleForOffer(_ offer: HostFileOfferItem) -> String {
        let sizeText = ProtocolV2.formatBytes(offer.size)
        switch offer.state {
        case .pending:
            return offer.remoteStatus == "downloaded" ? "\(sizeText) · 已下载过" : sizeText
        case .downloading(let p):
            return "\(sizeText) · 正在保存 \(Int(p * 100))%"
        case .saved:
            return "\(sizeText) · 已保存到「文件 / Palm」"
        case .failed(let reason):
            return "下载失败：\(reason)"
        }
    }

    private func subtitleColorForOffer(_ offer: HostFileOfferItem) -> Color {
        switch offer.state {
        case .saved: return palette.success
        case .failed: return palette.danger
        default: return palette.textSecondary
        }
    }

    private func iconForMime(_ mime: String) -> String {
        let m = mime.lowercased()
        if m.hasPrefix("image/") { return "photo" }
        if m.hasPrefix("video/") { return "film" }
        if m.hasPrefix("audio/") { return "waveform" }
        if m == "application/pdf" { return "doc.richtext" }
        if m.contains("zip") || m.contains("archive") || m.contains("tar") { return "doc.zipper" }
        return "doc"
    }

    // MARK: - PhotosPicker Export

    private func exportAndUploadPhotos(_ items: [PhotosPickerItem]) async {
        let fm = FileManager.default
        let stagingDir = fm.temporaryDirectory.appendingPathComponent("palm-photos-\(UUID().uuidString)", isDirectory: true)
        try? fm.createDirectory(at: stagingDir, withIntermediateDirectories: true)

        var staged: [StagedUploadFile] = []
        for (idx, item) in items.enumerated() {
            let preferredType = item.supportedContentTypes.first ?? .data
            let ext = preferredType.preferredFilenameExtension ?? "bin"
            let mime = preferredType.preferredMIMEType ?? "application/octet-stream"
            let baseName = preferredType.conforms(to: .movie) ? "Video_\(idx + 1).\(ext)" : "Photo_\(idx + 1).\(ext)"
            let destURL = stagingDir.appendingPathComponent("\(UUID().uuidString)_\(baseName)")

            if let imported = try? await item.loadTransferable(type: ExportedMediaFile.self) {
                let actualExt = imported.fileURL.pathExtension.isEmpty ? ext : imported.fileURL.pathExtension
                let finalName = preferredType.conforms(to: .movie) ? "Video_\(idx + 1).\(actualExt)" : "Photo_\(idx + 1).\(actualExt)"
                let finalDest = stagingDir.appendingPathComponent("\(UUID().uuidString)_\(finalName)")
                do {
                    try fm.moveItem(at: imported.fileURL, to: finalDest)
                    let attrs = try? fm.attributesOfItem(atPath: finalDest.path)
                    let size = (attrs?[.size] as? NSNumber)?.int64Value ?? 0
                    staged.append(
                        StagedUploadFile(
                            tempURL: finalDest,
                            fileName: finalName,
                            mime: FileTransferManager.mimeType(for: finalDest),
                            size: size
                        )
                    )
                } catch {}
            } else if let data = try? await item.loadTransferable(type: Data.self) {
                do {
                    try data.write(to: destURL, options: .atomic)
                    staged.append(
                        StagedUploadFile(
                            tempURL: destURL,
                            fileName: baseName,
                            mime: mime,
                            size: Int64(data.count)
                        )
                    )
                } catch {}
            }
        }

        if staged.isEmpty {
            try? fm.removeItem(at: stagingDir)
            manager.eventsPublisher.send("未能读取所选照片或视频")
        } else {
            manager.uploadStagedFiles(staged, cleanupDirectory: stagingDir)
        }
    }
}

private struct ExportedMediaFile: Transferable {
    let fileURL: URL

    static var transferRepresentation: some TransferRepresentation {
        FileRepresentation(importedContentType: .item) { received in
            let ext = received.file.pathExtension
            let copyName = ext.isEmpty ? UUID().uuidString : "\(UUID().uuidString).\(ext)"
            let dest = FileManager.default.temporaryDirectory.appendingPathComponent(copyName)
            try FileManager.default.copyItem(at: received.file, to: dest)
            return ExportedMediaFile(fileURL: dest)
        }
    }
}
