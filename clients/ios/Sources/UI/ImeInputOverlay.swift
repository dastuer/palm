import SwiftUI
import UIKit

/// Native iOS IME input overlay docked above the system keyboard.
struct ImeInputOverlay: View {
    let liveMode: Bool
    let clipboardEnabled: Bool
    let modifiers: ModifierState
    let isCompactLandscape: Bool
    let onToggleLiveMode: (Bool) -> Void
    let onTapModifier: (ModKey, Bool) -> Void
    let onKeyTap: (String) -> Void
    let onSendText: (String) -> Void
    let onBackspace: () -> Void
    let onPastePhoneClipboard: () -> Void
    let onClose: () -> Void

    @Environment(\.palmPalette) private var palette
    @State private var draftText: String = ""
    @State private var lastLiveEcho: String = ""
    @State private var isLiveComposing: Bool = false
    @FocusState private var draftFocused: Bool

    var body: some View {
        VStack(spacing: isCompactLandscape ? 5 : 8) {
            // Row 1: Scrollable accessory key bar
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    accessoryTextKey("Esc") { onKeyTap("esc") }
                    accessoryTextKey("Tab") { onKeyTap("tab") }
                    if clipboardEnabled {
                        accessoryTextKey("粘贴") { onPastePhoneClipboard() }
                    }

                    ForEach(ModKey.allCases, id: \.self) { key in
                        ModifierChipView(
                            symbol: key.symbol,
                            state: modifiers.state(for: key),
                            minWidth: 38,
                            onAction: { lock in onTapModifier(key, lock) }
                        )
                    }

                    accessoryIconKey("chevron.left", label: "左") { onKeyTap("left") }
                    accessoryIconKey("chevron.up", label: "上") { onKeyTap("up") }
                    accessoryIconKey("chevron.down", label: "下") { onKeyTap("down") }
                    accessoryIconKey("chevron.right", label: "右") { onKeyTap("right") }
                    HoldRepeatBackspaceButton(onBackspace: onBackspace)
                }
            }

            // Row 2: [直出 / 草稿] toggle + Live or Draft input + Close
            HStack(spacing: 8) {
                Button {
                    onToggleLiveMode(!liveMode)
                } label: {
                    Text(liveMode ? "直出" : "草稿")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundColor(liveMode ? palette.accent : palette.textSecondary)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 9)
                        .background(liveMode ? palette.accentSoft : palette.surfaceElevated)
                        .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                }
                .buttonStyle(.plain)

                if liveMode {
                    ZStack(alignment: .leading) {
                        if !isLiveComposing {
                            Text(lastLiveEcho.isEmpty ? "直接打字或语音输入（自动上屏）" : "已发：\(lastLiveEcho)")
                                .font(.system(size: 13.5))
                                .foregroundColor(palette.textMuted)
                                .lineLimit(1)
                                .allowsHitTesting(false)
                        }
                        LiveImeTextField(
                            textColor: UIColor(palette.textPrimary),
                            tintColor: palette.accentUI,
                            onComposingChanged: { composing in
                                isLiveComposing = composing
                            },
                            onCommit: { committed in
                                isLiveComposing = false
                                lastLiveEcho = String(committed.suffix(18))
                                onSendText(committed)
                            },
                            onBackspace: {
                                isLiveComposing = false
                                if !lastLiveEcho.isEmpty {
                                    lastLiveEcho.removeLast()
                                }
                                onBackspace()
                            },
                            onEnter: {
                                isLiveComposing = false
                                lastLiveEcho = ""
                                onKeyTap("enter")
                            }
                        )
                        .frame(height: isCompactLandscape ? 30 : 36)
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 3)
                    .background(palette.surfaceElevated)
                    .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 12, style: .continuous)
                            .strokeBorder(palette.hairline, lineWidth: 1)
                    )
                } else {
                    TextField(
                        "",
                        text: $draftText,
                        prompt: Text("编辑整段文字后点发送…").foregroundColor(palette.textMuted),
                        axis: .vertical
                    )
                    .lineLimit(1...(isCompactLandscape ? 1 : 3))
                    .font(.system(size: 14))
                    .foregroundColor(palette.textPrimary)
                    .focused($draftFocused)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 9)
                    .background(palette.surfaceElevated)
                    .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 12, style: .continuous)
                            .strokeBorder(palette.hairline, lineWidth: 1)
                    )

                    Button {
                        guard !draftText.isEmpty else { return }
                        onSendText(draftText)
                        draftText = ""
                    } label: {
                        Image(systemName: "paperplane.fill")
                            .font(.system(size: 15, weight: .semibold))
                            .foregroundColor(draftText.isEmpty ? palette.textMuted : .white)
                            .frame(width: 40, height: 38)
                            .background(draftText.isEmpty ? palette.surfaceElevated : palette.accent)
                            .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                    }
                    .buttonStyle(.plain)
                    .disabled(draftText.isEmpty)
                }

                Button {
                    dismissKeyboard()
                    onClose()
                } label: {
                    Image(systemName: "xmark")
                        .font(.system(size: 15, weight: .semibold))
                        .foregroundColor(palette.textSecondary)
                        .frame(width: 34, height: 34)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("收起键盘")
            }
        }
        .padding(.horizontal, 10)
        .padding(.vertical, isCompactLandscape ? 5 : 8)
        .background(palette.surface)
        .overlay(alignment: .top) {
            Rectangle()
                .fill(palette.hairline)
                .frame(height: 1)
        }
        .onAppear {
            if !liveMode {
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.08) {
                    draftFocused = true
                }
            }
        }
        .onChange(of: liveMode) { isLive in
            if !isLive {
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.08) {
                    draftFocused = true
                }
            } else {
                draftFocused = false
            }
        }
    }

    private func accessoryTextKey(_ title: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .font(.system(size: 12.5, weight: .medium))
                .foregroundColor(palette.textPrimary)
                .padding(.horizontal, 11)
                .frame(height: 34)
                .background(palette.surfaceElevated)
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
        }
        .buttonStyle(.plain)
    }

    private func accessoryIconKey(_ systemName: String, label: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: systemName)
                .font(.system(size: 14, weight: .semibold))
                .foregroundColor(palette.textPrimary)
                .frame(width: 36, height: 34)
                .background(palette.surfaceElevated)
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
    }

    private func dismissKeyboard() {
        UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
    }
}

// MARK: - Hold-to-Repeat Backspace Button (360ms delay, 70ms repeat)

private struct HoldRepeatBackspaceButton: View {
    let onBackspace: () -> Void

    @Environment(\.palmPalette) private var palette
    @State private var isPressed = false
    @State private var repeatTask: Task<Void, Never>?

    var body: some View {
        Image(systemName: "delete.left")
            .font(.system(size: 14.5, weight: .medium))
            .foregroundColor(isPressed ? .white : palette.textPrimary)
            .frame(width: 40, height: 34)
            .background(isPressed ? palette.accent : palette.surfaceElevated)
            .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
            .gesture(
                DragGesture(minimumDistance: 0)
                    .onChanged { _ in
                        guard !isPressed else { return }
                        isPressed = true
                        onBackspace()
                        repeatTask?.cancel()
                        repeatTask = Task { @MainActor in
                            try? await Task.sleep(nanoseconds: 360_000_000)
                            while !Task.isCancelled {
                                onBackspace()
                                try? await Task.sleep(nanoseconds: 70_000_000)
                            }
                        }
                    }
                    .onEnded { _ in
                        isPressed = false
                        repeatTask?.cancel()
                        repeatTask = nil
                    }
            )
            .onDisappear {
                repeatTask?.cancel()
                repeatTask = nil
            }
            .accessibilityLabel("退格")
    }
}

// MARK: - LiveImeTextField (UIKit UITextField with Zero-Width Space Sentinel)

private struct LiveImeTextField: UIViewRepresentable {
    let textColor: UIColor
    let tintColor: UIColor
    let onComposingChanged: (Bool) -> Void
    let onCommit: (String) -> Void
    let onBackspace: () -> Void
    let onEnter: () -> Void

    func makeCoordinator() -> Coordinator {
        Coordinator(self)
    }

    func makeUIView(context: Context) -> SentinelTextField {
        let tf = SentinelTextField()
        tf.borderStyle = .none
        tf.backgroundColor = .clear
        tf.font = .systemFont(ofSize: 14)
        tf.textColor = textColor
        tf.tintColor = tintColor
        tf.returnKeyType = .send
        tf.autocapitalizationType = .none
        tf.smartQuotesType = .no
        tf.smartDashesType = .no
        tf.smartInsertDeleteType = .no
        tf.spellCheckingType = .no
        tf.delegate = context.coordinator
        tf.onEmptyDeleteBackward = { [weak coordinator = context.coordinator] in
            coordinator?.handleEmptyDeleteBackward()
        }
        tf.addTarget(context.coordinator, action: #selector(Coordinator.editingChanged(_:)), for: .editingChanged)
        tf.resetToSentinel()

        DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) {
            if tf.window != nil {
                tf.becomeFirstResponder()
            }
        }
        return tf
    }

    func updateUIView(_ uiView: SentinelTextField, context: Context) {
        context.coordinator.parent = self
        uiView.textColor = textColor
        uiView.tintColor = tintColor
    }

    final class Coordinator: NSObject, UITextFieldDelegate {
        var parent: LiveImeTextField
        private var isResetting = false
        private var consumedBackspaceInDeleteBackward = false

        init(_ parent: LiveImeTextField) {
            self.parent = parent
        }

        func handleEmptyDeleteBackward() {
            consumedBackspaceInDeleteBackward = true
            parent.onComposingChanged(false)
            parent.onBackspace()
        }

        @objc func editingChanged(_ textField: SentinelTextField) {
            guard !isResetting else { return }

            if textField.markedTextRange != nil {
                consumedBackspaceInDeleteBackward = false
                parent.onComposingChanged(true)
                return
            }

            let raw = textField.text ?? ""
            let cleaned = raw.replacingOccurrences(of: SentinelTextField.sentinel, with: "")

            if cleaned.isEmpty {
                let deletedSentinel = raw.isEmpty
                if deletedSentinel && !consumedBackspaceInDeleteBackward {
                    parent.onBackspace()
                }
                consumedBackspaceInDeleteBackward = false
                parent.onComposingChanged(false)
                if raw != SentinelTextField.sentinel {
                    isResetting = true
                    textField.resetToSentinel()
                    isResetting = false
                }
                return
            }

            consumedBackspaceInDeleteBackward = false
            isResetting = true
            textField.resetToSentinel()
            isResetting = false

            parent.onComposingChanged(false)
            parent.onCommit(cleaned)
        }

        func textFieldShouldReturn(_ textField: UITextField) -> Bool {
            if textField.markedTextRange != nil {
                return true
            }
            parent.onEnter()
            return false
        }
    }
}

private final class SentinelTextField: UITextField {
    static let sentinel = "\u{200B}"

    var onEmptyDeleteBackward: (() -> Void)?

    func resetToSentinel() {
        text = Self.sentinel
        if let end = position(from: endOfDocument, offset: 0) {
            selectedTextRange = textRange(from: end, to: end)
        }
    }

    override func deleteBackward() {
        if markedTextRange == nil {
            let cleaned = (text ?? "").replacingOccurrences(of: Self.sentinel, with: "")
            if cleaned.isEmpty {
                onEmptyDeleteBackward?()
                if text != Self.sentinel {
                    resetToSentinel()
                }
                return
            }
        }
        super.deleteBackward()
    }
}

// MARK: - Shared 3-State Modifier Chip

struct ModifierChipView: View {
    let symbol: String
    let state: ModKeyState
    var minWidth: CGFloat? = nil
    var expand: Bool = false
    let onAction: (_ lock: Bool) -> Void

    @Environment(\.palmPalette) private var palette

    var body: some View {
        let bg: Color = {
            switch state {
            case .locked: return palette.accent
            case .sticky: return palette.accentSoft
            case .off: return palette.surfaceElevated
            }
        }()
        let fg: Color = {
            switch state {
            case .locked: return .white
            case .sticky: return palette.accent
            case .off: return palette.textPrimary
            }
        }()
        let border: Color = {
            switch state {
            case .sticky: return palette.accent.opacity(0.65)
            case .locked: return palette.accent
            case .off: return .clear
            }
        }()

        ZStack(alignment: .topTrailing) {
            Text(symbol)
                .font(.system(size: 14.5, weight: .semibold))
                .foregroundColor(fg)
                .frame(maxWidth: expand ? .infinity : nil)
                .frame(minWidth: minWidth)
                .frame(height: 34)
                .padding(.horizontal, expand ? 0 : 8)
                .background(bg)
                .clipShape(RoundedRectangle(cornerRadius: 9, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 9, style: .continuous)
                        .strokeBorder(border, lineWidth: 1)
                )

            if state == .locked {
                Circle()
                    .fill(Color.white)
                    .frame(width: 4.5, height: 4.5)
                    .padding(.top, 5)
                    .padding(.trailing, 5)
            }
        }
        .contentShape(Rectangle())
        .onTapGesture(count: 2) {
            onAction(true)
        }
        .onTapGesture(count: 1) {
            onAction(false)
        }
        .onLongPressGesture(minimumDuration: 0.35) {
            onAction(true)
        }
    }
}
