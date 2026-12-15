import Combine
import SwiftUI

struct ConnectSheet: View {
    @ObservedObject var connection: PalmConnection
    @ObservedObject var discovery: BonjourDiscovery
    @ObservedObject var prefsStore: PrefsStore
    let onDismiss: () -> Void

    @Environment(\.palmPalette) private var palette

    @State private var showManual = false
    @State private var manualInput = ""
    @State private var manualError: String?
    @State private var showCodeInput = false
    @State private var codeInput = ""
    @State private var showScanner = false
    @State private var hostToDelete: PairedHost?
    @State private var nowDate = Date()

    private let countdownTimer = Timer.publish(every: 1, on: .main, in: .common).autoconnect()

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    if case .pendingApproval(let hostName, _, let code, let expiresAt) = connection.state {
                        pendingApprovalCard(hostName: hostName, code: code, expiresAt: expiresAt)
                    } else {
                        normalConnectionContent
                    }
                }
                .padding(.horizontal, 18)
                .padding(.vertical, 14)
            }
            .background(palette.canvas.ignoresSafeArea())
            .navigationTitle("连接电脑")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button("完成") { onDismiss() }
                        .fontWeight(.semibold)
                }
            }
        }
        .onAppear {
            discovery.start()
        }
        .onDisappear {
            discovery.stop()
        }
        .onReceive(countdownTimer) { tick in
            nowDate = tick
        }
        .onChange(of: connection.state) { newState in
            if case .connected = newState {
                onDismiss()
            }
        }
        .fullScreenCover(isPresented: $showScanner) {
            ScannerView(
                onScanned: { raw in
                    showScanner = false
                    if let target = PairUriParser.parse(raw) {
                        connection.connectWithTarget(target)
                    } else {
                        manualInput = raw
                        showManual = true
                        manualError = "二维码内容不是有效的 Palm 配对链接"
                    }
                },
                onClose: { showScanner = false }
            )
        }
        .confirmationDialog(
            "取消配对并移除电脑？",
            isPresented: Binding(
                get: { hostToDelete != nil },
                set: { if !$0 { hostToDelete = nil } }
            ),
            titleVisibility: .visible
        ) {
            if let host = hostToDelete {
                Button("移除「\(host.name)」", role: .destructive) {
                    if connection.targetServerId == host.serverId {
                        connection.disconnect()
                    }
                    prefsStore.removeHost(serverId: host.serverId)
                    hostToDelete = nil
                }
            }
            Button("取消", role: .cancel) { hostToDelete = nil }
        } message: {
            Text("移除后再次连接该电脑需要重新确认配对。")
        }
    }

    // MARK: - Pending Approval Card (AirDrop-style 6-digit code)

    private func pendingApprovalCard(hostName: String, code: String, expiresAt: Date) -> some View {
        let remaining = max(0, Int(ceil(expiresAt.timeIntervalSince(nowDate))))

        return VStack(spacing: 16) {
            VStack(spacing: 6) {
                Text("等待电脑确认配对")
                    .font(.system(size: 18, weight: .semibold))
                    .foregroundColor(palette.textPrimary)
                Text("请在「\(hostName)」上核对下方验证码并点击允许")
                    .font(.system(size: 13.5))
                    .foregroundColor(palette.textSecondary)
                    .multilineTextAlignment(.center)
            }

            VStack(spacing: 8) {
                Text(ProtocolV2.formatCode6(code))
                    .font(.system(size: 34, weight: .bold, design: .monospaced))
                    .tracking(4)
                    .foregroundColor(palette.accent)
                Text(remaining > 0 ? "验证码剩余 \(remaining) 秒有效" : "验证码可能已过期，可取消重试")
                    .font(.system(size: 12))
                    .foregroundColor(remaining > 0 ? palette.textMuted : palette.warning)
            }
            .frame(maxWidth: .infinity)
            .padding(.vertical, 20)
            .background(palette.surface)
            .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: 16, style: .continuous)
                    .strokeBorder(palette.accent.opacity(0.45), lineWidth: 1)
            )

            // Collapsible manual 6-digit code submission
            VStack(alignment: .leading, spacing: 10) {
                Button {
                    withAnimation(.easeInOut(duration: 0.2)) {
                        showCodeInput.toggle()
                    }
                } label: {
                    HStack {
                        Text(showCodeInput ? "收起手动验证码输入" : "电脑未弹窗？输入电脑显示的 6 位验证码")
                            .font(.system(size: 13, weight: .medium))
                            .foregroundColor(palette.accent)
                        Spacer()
                        Image(systemName: showCodeInput ? "chevron.up" : "chevron.down")
                            .font(.system(size: 12, weight: .semibold))
                            .foregroundColor(palette.textMuted)
                    }
                }
                .buttonStyle(.plain)

                if showCodeInput {
                    HStack(spacing: 8) {
                        TextField("6 位数字验证码", text: $codeInput)
                            .keyboardType(.numberPad)
                            .font(.system(size: 16, weight: .semibold, design: .monospaced))
                            .padding(.horizontal, 12)
                            .padding(.vertical, 10)
                            .background(palette.surface)
                            .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                            .overlay(
                                RoundedRectangle(cornerRadius: 12, style: .continuous)
                                    .strokeBorder(palette.hairline, lineWidth: 1)
                            )
                            .onChange(of: codeInput) { val in
                                let filtered = String(val.filter(\.isNumber).prefix(6))
                                if filtered != val { codeInput = filtered }
                            }

                        Button {
                            connection.submitPairCode(codeInput)
                        } label: {
                            Text("提交")
                                .font(.system(size: 14, weight: .semibold))
                                .foregroundColor(.white)
                                .padding(.horizontal, 18)
                                .padding(.vertical, 11)
                                .background(codeInput.count == 6 ? palette.accent : palette.textMuted)
                                .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                        }
                        .disabled(codeInput.count != 6)
                    }
                }
            }
            .padding(14)
            .background(palette.surfaceElevated.opacity(0.6))
            .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))

            Button(role: .destructive) {
                connection.cancelPendingPair()
            } label: {
                Text("取消配对")
                    .font(.system(size: 15, weight: .medium))
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 12)
                    .background(palette.surface)
                    .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 12, style: .continuous)
                            .strokeBorder(palette.hairline, lineWidth: 1)
                    )
            }
        }
    }

    // MARK: - Discovery, Paired Hosts, Manual & QR

    private var normalConnectionContent: some View {
        let pairedIds = Set(prefsStore.pairedHosts.map(\.serverId))
        let discoveredById = Dictionary(uniqueKeysWithValues: discovery.hosts.map { ($0.serverId, $0) })
        let nearbyNew = discovery.hosts.filter { !pairedIds.contains($0.serverId) }

        return VStack(alignment: .leading, spacing: 18) {
            // Current status banner if offline / busy / connecting
            statusNoticeBanner

            // Primary action buttons: QR scan + Manual address
            HStack(spacing: 10) {
                Button {
                    showScanner = true
                } label: {
                    HStack(spacing: 7) {
                        Image(systemName: "qrcode.viewfinder")
                            .font(.system(size: 16, weight: .semibold))
                        Text("扫码配对")
                            .font(.system(size: 14.5, weight: .semibold))
                    }
                    .foregroundColor(.white)
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 12)
                    .background(palette.accent)
                    .clipShape(RoundedRectangle(cornerRadius: 13, style: .continuous))
                }
                .buttonStyle(.plain)

                Button {
                    withAnimation(.easeInOut(duration: 0.2)) {
                        showManual.toggle()
                    }
                } label: {
                    HStack(spacing: 7) {
                        Image(systemName: "network")
                            .font(.system(size: 15, weight: .semibold))
                        Text("手动输入")
                            .font(.system(size: 14.5, weight: .medium))
                    }
                    .foregroundColor(palette.textPrimary)
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 12)
                    .background(palette.surface)
                    .clipShape(RoundedRectangle(cornerRadius: 13, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 13, style: .continuous)
                            .strokeBorder(showManual ? palette.accent.opacity(0.6) : palette.hairline, lineWidth: 1)
                    )
                }
                .buttonStyle(.plain)
            }

            // Collapsible manual entry
            if showManual {
                VStack(alignment: .leading, spacing: 10) {
                    TextField("例如 192.168.1.10:8787 或 palm://pair?…", text: $manualInput)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .keyboardType(.URL)
                        .font(.system(size: 14.5))
                        .padding(.horizontal, 12)
                        .padding(.vertical, 11)
                        .background(palette.surfaceElevated)
                        .clipShape(RoundedRectangle(cornerRadius: 11, style: .continuous))
                        .onChange(of: manualInput) { _ in manualError = nil }

                    if let manualError {
                        Text(manualError)
                            .font(.system(size: 12))
                            .foregroundColor(palette.danger)
                    }

                    Button {
                        if let target = PairUriParser.parse(manualInput) {
                            connection.connectWithTarget(target)
                        } else {
                            manualError = "请输入有效的 ip:port 或 palm://pair 配对链接"
                        }
                    } label: {
                        Text("连接")
                            .font(.system(size: 14.5, weight: .semibold))
                            .foregroundColor(.white)
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 11)
                            .background(palette.accent)
                            .clipShape(RoundedRectangle(cornerRadius: 11, style: .continuous))
                    }
                    .buttonStyle(.plain)
                }
                .padding(14)
                .background(palette.surface)
                .clipShape(RoundedRectangle(cornerRadius: 15, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 15, style: .continuous)
                        .strokeBorder(palette.hairline, lineWidth: 1)
                )
            }

            // Section 1: Saved paired computers
            if !prefsStore.pairedHosts.isEmpty {
                VStack(alignment: .leading, spacing: 8) {
                    Text("已配对电脑")
                        .font(.system(size: 12.5, weight: .semibold))
                        .foregroundColor(palette.textSecondary)
                        .padding(.leading, 4)

                    ForEach(prefsStore.pairedHosts) { host in
                        let onlineHost = discoveredById[host.serverId]
                        let isActive = connection.state.connectedServerId == host.serverId
                        let displayAddr = onlineHost?.address ?? host.address
                        let badgeText = isActive ? "已连接" : (onlineHost != nil ? "在线" : "已保存")
                        let badgeColor = isActive ? palette.success : (onlineHost != nil ? palette.accent : palette.textMuted)

                        hostRow(
                            title: onlineHost?.displayName ?? host.name,
                            subtitle: displayAddr,
                            os: host.os,
                            badge: badgeText,
                            badgeColor: badgeColor,
                            highlighted: isActive,
                            onDelete: { hostToDelete = host },
                            onTap: {
                                if isActive {
                                    onDismiss()
                                } else if let onlineHost {
                                    connection.connectDiscovered(onlineHost)
                                } else {
                                    connection.connectToPaired(host)
                                }
                            }
                        )
                    }
                }
            }

            // Section 2: Nearby Bonjour computers
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 7) {
                    Image(systemName: "wifi")
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundColor(palette.accent)
                    Text(prefsStore.pairedHosts.isEmpty ? "附近电脑（局域网自动发现）" : "附近新电脑")
                        .font(.system(size: 12.5, weight: .semibold))
                        .foregroundColor(palette.textSecondary)
                    if discovery.scanning {
                        ProgressView()
                            .scaleEffect(0.7)
                    }
                }
                .padding(.leading, 4)

                if nearbyNew.isEmpty {
                    Text("正在扫描局域网中的 Palm 电脑… 请确保手机与电脑连在同一 Wi-Fi，且电脑已运行 Palm。")
                        .font(.system(size: 12.5))
                        .foregroundColor(palette.textMuted)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(14)
                        .background(palette.surface)
                        .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
                        .overlay(
                            RoundedRectangle(cornerRadius: 14, style: .continuous)
                                .strokeBorder(palette.hairline, lineWidth: 1)
                        )
                } else {
                    ForEach(nearbyNew) { host in
                        let isActive = connection.state.connectedServerId == host.serverId
                        hostRow(
                            title: host.displayName,
                            subtitle: host.address,
                            os: host.os,
                            badge: isActive ? "已连接" : "轻点配对",
                            badgeColor: isActive ? palette.success : palette.accent,
                            highlighted: isActive,
                            onDelete: nil,
                            onTap: { connection.connectDiscovered(host) }
                        )
                    }
                }
            }

            if connection.state.isConnected {
                Button(role: .destructive) {
                    connection.disconnect()
                } label: {
                    HStack(spacing: 6) {
                        Image(systemName: "link.badge.plus")
                        Text("断开当前连接")
                    }
                    .font(.system(size: 14.5, weight: .medium))
                    .foregroundColor(palette.danger)
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 12)
                    .background(palette.surface)
                    .clipShape(RoundedRectangle(cornerRadius: 13, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 13, style: .continuous)
                            .strokeBorder(palette.danger.opacity(0.3), lineWidth: 1)
                    )
                }
                .buttonStyle(.plain)
            }
        }
    }

    @ViewBuilder
    private var statusNoticeBanner: some View {
        switch connection.state {
        case .connecting(let label):
            HStack(spacing: 10) {
                ProgressView()
                Text("正在连接「\(label)」…")
                    .font(.system(size: 13.5, weight: .medium))
                    .foregroundColor(palette.textPrimary)
                Spacer()
                Button("取消") { connection.disconnect() }
                    .font(.system(size: 13, weight: .medium))
                    .foregroundColor(palette.textSecondary)
            }
            .padding(12)
            .background(palette.accentSoft)
            .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))

        case .offline(let message):
            HStack(spacing: 8) {
                Image(systemName: "exclamationmark.triangle.fill")
                    .foregroundColor(palette.danger)
                Text(message)
                    .font(.system(size: 13))
                    .foregroundColor(palette.textPrimary)
                Spacer()
            }
            .padding(12)
            .background(palette.danger.opacity(0.14))
            .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))

        case .busy(let holder):
            HStack(spacing: 8) {
                Image(systemName: "person.fill.xmark")
                    .foregroundColor(palette.warning)
                Text(holder)
                    .font(.system(size: 13))
                    .foregroundColor(palette.textPrimary)
                Spacer()
            }
            .padding(12)
            .background(palette.warning.opacity(0.14))
            .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))

        default:
            EmptyView()
        }
    }

    private func hostRow(
        title: String,
        subtitle: String,
        os: String,
        badge: String,
        badgeColor: Color,
        highlighted: Bool,
        onDelete: (() -> Void)?,
        onTap: @escaping () -> Void
    ) -> some View {
        HStack(spacing: 12) {
            Image(systemName: osIcon(for: os))
                .font(.system(size: 18, weight: .medium))
                .foregroundColor(highlighted ? palette.accent : palette.textSecondary)
                .frame(width: 36, height: 36)
                .background(highlighted ? palette.accentSoft : palette.surfaceElevated)
                .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))

            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .font(.system(size: 15, weight: .semibold))
                    .foregroundColor(palette.textPrimary)
                    .lineLimit(1)
                Text(subtitle)
                    .font(.system(size: 12))
                    .foregroundColor(palette.textSecondary)
                    .lineLimit(1)
            }

            Spacer()

            Text(badge)
                .font(.system(size: 11.5, weight: .semibold))
                .foregroundColor(badgeColor)
                .padding(.horizontal, 9)
                .padding(.vertical, 4)
                .background(badgeColor.opacity(0.14))
                .clipShape(Capsule())

            if let onDelete {
                Button(action: onDelete) {
                    Image(systemName: "trash")
                        .font(.system(size: 14))
                        .foregroundColor(palette.textMuted)
                        .frame(width: 30, height: 30)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("移除电脑")
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 11)
        .background(palette.surface)
        .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(highlighted ? palette.accent.opacity(0.55) : palette.hairline, lineWidth: 1)
        )
        .contentShape(Rectangle())
        .onTapGesture(perform: onTap)
    }

    private func osIcon(for os: String) -> String {
        switch os.lowercased() {
        case "macos": return "laptopcomputer"
        case "windows": return "desktopcomputer"
        default: return "display"
        }
    }
}
