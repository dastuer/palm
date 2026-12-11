// Palm 隐藏 IME 输入框（§5.1）：整句上屏 + 空文本退格透出。
//
// 系统键盘的退格在文本为空时不会触发 editingChanged（没有可删的字符），
// 单靠 deleteBackward 也不保证被 UIKit 调用。这里在输入框里常驻一个零宽空格哨兵：
// 字段永远非空 → 退格必然删掉点什么 → editingChanged 一定能感知。
// - 内容被删空 → 空文本退格 → onBackspace（服务端 backspace 帧）
// - 输入了内容（含中文 IME 上屏后的整句）→ onCommit(s)，随后复位哨兵
// 输入框本身在屏幕外且 alpha≈0，哨兵无视觉影响。

import UIKit

final class ImeTextField: UITextField {
    /// 整句文本上屏
    var onCommit: ((String) -> Void)?
    /// 输入框为空时按下退格
    var onBackspace: (() -> Void)?

    private static let sentinel = "\u{200B}" // zero-width space
    private var resetting = false

    override init(frame: CGRect) {
        super.init(frame: frame)
        setup()
    }

    required init?(coder: NSCoder) {
        super.init(coder: coder)
        setup()
    }

    private func setup() {
        text = Self.sentinel
        addTarget(self, action: #selector(changed), for: .editingChanged)
    }

    /// 当前用户内容（不含哨兵）
    var plainText: String {
        (text ?? "").replacingOccurrences(of: Self.sentinel, with: "")
    }

    /// 复位成只含哨兵的空状态（清空后继续可检测退格）
    func reset() {
        guard text != Self.sentinel else { return }
        resetting = true
        text = Self.sentinel
        if let end = position(from: endOfDocument, offset: 0) {
            selectedTextRange = textRange(from: end, to: end)
        }
        resetting = false
    }

    @objc private func changed() {
        if resetting { return }
        guard markedTextRange == nil else { return } // 组词中，等上屏
        if plainText.isEmpty {
            // 只有哨兵被删掉才算真的按了退格
            if text != Self.sentinel { onBackspace?() }
            reset()
            return
        }
        onCommit?(plainText)
        reset()
    }
}
