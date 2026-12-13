import AppKit
import SwiftUI

struct UpdatePromptView: View {
    @ObservedObject var model: ServerModel
    var onClose: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            switch model.updater.state {
            case .readyToInstall(let info, _, let archiveURL, let canSelfInstall, let hint):
                header(info: info, subtitle: "安装包已自动下载并校验完成")
                notesBox(info: info)

                if canSelfInstall {
                    Text("确认安装后将自动替换当前应用并重启 Palm，已配对设备与辅助功能权限将保留。")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)

                    HStack(spacing: 8) {
                        Button("忽略此版本") {
                            model.updater.ignoreVersion(info.version)
                            onClose()
                        }
                        .buttonStyle(.plain)
                        .font(.system(size: 12))
                        .foregroundStyle(.secondary)

                        Spacer()

                        Button("稍后") {
                            onClose()
                        }
                        .keyboardShortcut(.cancelAction)

                        Button("立即安装并重启") {
                            model.installReadyUpdate()
                        }
                        .buttonStyle(.borderedProminent)
                        .keyboardShortcut(.defaultAction)
                    }
                } else {
                    if let hint, !hint.isEmpty {
                        HStack(alignment: .top, spacing: 8) {
                            Image(systemName: "exclamationmark.triangle.fill")
                                .foregroundStyle(.orange)
                                .font(.system(size: 13))
                            Text(hint)
                                .font(.caption)
                                .foregroundStyle(.secondary)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        .padding(10)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(Color.orange.opacity(0.10), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                    }

                    HStack(spacing: 8) {
                        Button("忽略此版本") {
                            model.updater.ignoreVersion(info.version)
                            onClose()
                        }
                        .buttonStyle(.plain)
                        .font(.system(size: 12))
                        .foregroundStyle(.secondary)

                        Spacer()

                        Button("稍后") {
                            onClose()
                        }
                        .keyboardShortcut(.cancelAction)

                        Button("在访达中显示") {
                            model.updater.revealDownloadedFile(archiveURL)
                        }

                        Button("打开安装包") {
                            model.updater.openDownloadedFile(archiveURL)
                            onClose()
                        }
                        .buttonStyle(.borderedProminent)
                    }
                }

            case .installing(let info):
                header(info: info, subtitle: "正在安装更新并重启 Palm…")
                HStack(spacing: 10) {
                    ProgressView()
                        .controlSize(.small)
                    Text("正在退出旧版服务、替换应用包并重新启动，请稍候…")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                }
                .padding(.vertical, 8)

            case .failed(let message):
                HStack(spacing: 10) {
                    Image(systemName: "exclamationmark.circle.fill")
                        .font(.system(size: 28))
                        .foregroundStyle(.red)
                    VStack(alignment: .leading, spacing: 3) {
                        Text("更新失败")
                            .font(.system(size: 15, weight: .semibold))
                        Text(message)
                            .font(.callout)
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                HStack {
                    Spacer()
                    Button("关闭") {
                        onClose()
                    }
                    .buttonStyle(.borderedProminent)
                }

            default:
                VStack(spacing: 10) {
                    Text("当前没有待安装的更新")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                    Button("关闭") {
                        onClose()
                    }
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 12)
            }
        }
        .padding(20)
        .frame(width: 440)
    }

    private func header(info: ReleaseInfo, subtitle: String) -> some View {
        HStack(spacing: 12) {
            Image(nsImage: NSApp.applicationIconImage)
                .resizable()
                .frame(width: 48, height: 48)

            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 6) {
                    Text("是否安装 Palm v\(info.version)？")
                        .font(.system(size: 15, weight: .semibold))
                    if info.prerelease {
                        Text("预览版")
                            .font(.system(size: 10, weight: .semibold))
                            .foregroundStyle(.blue)
                            .padding(.horizontal, 6)
                            .padding(.vertical, 1)
                            .background(Color.blue.opacity(0.14), in: Capsule())
                    }
                }
                HStack(spacing: 6) {
                    Text("当前 v\(model.currentVersion) → v\(info.version)")
                    Text("·")
                    Text("\(model.updater.channel.label)渠道")
                    if let size = info.assetSize, size > 0 {
                        Text("·")
                        Text(ByteCountFormatter.string(fromByteCount: size, countStyle: .file))
                    }
                }
                .font(.caption)
                .foregroundStyle(.secondary)

                Text(subtitle)
                    .font(.caption)
                    .foregroundStyle(.green)
            }
            Spacer()
        }
    }

    @ViewBuilder
    private func notesBox(info: ReleaseInfo) -> some View {
        if !info.notes.isEmpty {
            VStack(alignment: .leading, spacing: 4) {
                Text("更新内容")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(.secondary)
                ScrollView(.vertical) {
                    Text(info.notes)
                        .font(.system(size: 12))
                        .foregroundStyle(.primary.opacity(0.88))
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .textSelection(.enabled)
                }
                .frame(maxHeight: 160)
                .padding(10)
                .background(Color.primary.opacity(0.045), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
            }
        }
    }
}
