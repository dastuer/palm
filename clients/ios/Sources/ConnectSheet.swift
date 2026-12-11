// 连接面板（底部弹层）：已配对设备列表 + 在线状态 + 扫码/手动输入 + PIN 输入。
// 样式与主界面一致（深色卡片、圆角、主色蓝），不用 UIAlertController。

import UIKit

final class ConnectSheet: UIViewController {
    /// 当前连接状态（由 ViewController 传入，面板打开期间实时更新）
    struct ConnStatus {
        var address: String?
        var state: String? // connecting/pending/paired/offline/busy/need_token；nil = 未连接
        var name: String?

        var paired: Bool { state == "paired" }
    }

    var devices: [PairedDevice] = []
    var status = ConnStatus(address: nil, state: nil, name: nil)

    var onConnect: ((PairedDevice) -> Void)?
    /// 点的就是当前已连接的那台：只关闭面板并提示，不重连
    var onAlreadyConnected: ((PairedDevice) -> Void)?
    var onPair: ((String, String?) -> Void)?
    var onSubmitPin: ((String) -> Void)?
    var onScan: (() -> Void)?
    var onRemoveDevice: ((PairedDevice) -> Void)?
    var onDismiss: (() -> Void)?

    // ---- 颜色（与主界面一致）----
    private let cBG = UIColor(red: 0.086, green: 0.102, blue: 0.129, alpha: 1)
    private let cCard = UIColor(red: 0.118, green: 0.137, blue: 0.176, alpha: 1)
    private let cFG = UIColor(red: 0.91, green: 0.92, blue: 0.94, alpha: 1)
    private let cDim = UIColor(red: 0.55, green: 0.58, blue: 0.64, alpha: 1)
    private let cAccent = UIColor(red: 0.36, green: 0.55, blue: 1.0, alpha: 1)
    private let cOK = UIColor(red: 0.2, green: 0.78, blue: 0.35, alpha: 1)

    private enum Mode { case list, manual, pin }
    private var mode: Mode = .list

    private var dim: UIControl!
    private var sheet: UIView!
    private var sheetBottom: NSLayoutConstraint!
    private var listBox: UIStackView!
    private var manualBox: UIStackView!
    private var pinBox: UIStackView!
    private var deviceStack: UIStackView!
    private var emptyBox: UIStackView!
    private var subtitleLabel: UILabel!
    private var titleLabel: UILabel!
    private var addrField: UITextField!
    private var linkField: UITextField!
    private var pinField: UITextField!

    // ---- 展示/关闭 ----

    /// 从指定控制器弹出（overFullScreen 自带遮罩与动画，不依赖 presentationController）
    func present(from host: UIViewController) {
        modalPresentationStyle = .overFullScreen
        modalTransitionStyle = .crossDissolve
        host.present(self, animated: false)
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .clear
        buildUI()
        refreshDevices()
        if pendingPin {
            pendingPin = false
            setMode(.pin)
        }
        applyPendingToken()
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        animateIn()
        probeAll()
    }

    private var didAnimateIn = false
    private func animateIn() {
        guard !didAnimateIn else { return }
        didAnimateIn = true
        sheet.transform = CGAffineTransform(translationX: 0, y: sheet.bounds.height)
        dim.alpha = 0
        UIView.animate(withDuration: 0.32, delay: 0, usingSpringWithDamping: 0.9, initialSpringVelocity: 0.4) {
            self.sheet.transform = .identity
            self.dim.alpha = 1
        }
    }

    private func dismissSheet(then: (() -> Void)? = nil) {
        UIView.animate(withDuration: 0.22, animations: {
            self.sheet.transform = CGAffineTransform(translationX: 0, y: self.sheet.bounds.height + 20)
            self.dim.alpha = 0
        }) { _ in
            self.dismiss(animated: false) { then?() }
        }
    }

    override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        onDismiss?()
    }

    /// 扫码得到的 token：直接进手动输入模式预填，用户确认地址即可连接
    func prefillToken(_ token: String) {
        pendingToken = token
        guard isViewLoaded else { return } // 视图未加载时由 viewDidLoad 消费
        applyPendingToken()
    }

    private var pendingToken: String?

    private func applyPendingToken() {
        guard let token = pendingToken else { return }
        pendingToken = nil
        setMode(.manual)
        addrField.text = status.address
        linkField.text = "#/t=\(token)"
        titleLabel.text = "扫码结果"
        subtitleLabel.text = "确认电脑地址后点击连接（token 已填好）"
    }

    // ---- 构建 ----

    private func buildUI() {
        dim = UIControl()
        dim.backgroundColor = UIColor(white: 0, alpha: 0.58)
        dim.addTarget(self, action: #selector(backdropTapped), for: .touchUpInside)
        dim.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(dim)
        NSLayoutConstraint.activate([
            dim.topAnchor.constraint(equalTo: view.topAnchor),
            dim.bottomAnchor.constraint(equalTo: view.bottomAnchor),
            dim.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            dim.trailingAnchor.constraint(equalTo: view.trailingAnchor),
        ])

        sheet = UIView()
        sheet.backgroundColor = cBG
        sheet.layer.cornerRadius = 22
        sheet.layer.cornerCurve = .continuous
        sheet.layer.maskedCorners = [.layerMinXMinYCorner, .layerMaxXMinYCorner]
        sheet.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(sheet)
        sheetBottom = sheet.bottomAnchor.constraint(equalTo: view.bottomAnchor)
        NSLayoutConstraint.activate([
            sheet.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            sheet.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            sheetBottom,
        ])

        let grabber = UIView()
        grabber.backgroundColor = UIColor(red: 0.28, green: 0.32, blue: 0.39, alpha: 1)
        grabber.layer.cornerRadius = 2.5
        grabber.translatesAutoresizingMaskIntoConstraints = false
        grabber.widthAnchor.constraint(equalToConstant: 38).isActive = true
        grabber.heightAnchor.constraint(equalToConstant: 5).isActive = true

        titleLabel = UILabel()
        titleLabel.text = "连接电脑"
        titleLabel.textColor = cFG
        titleLabel.font = .systemFont(ofSize: 20, weight: .semibold)

        subtitleLabel = UILabel()
        subtitleLabel.text = "选择已配对的电脑，或扫码添加新电脑"
        subtitleLabel.textColor = cDim
        subtitleLabel.font = .systemFont(ofSize: 13)
        subtitleLabel.numberOfLines = 0

        let head = UIStackView(arrangedSubviews: [titleLabel, subtitleLabel])
        head.axis = .vertical
        head.spacing = 4

        // —— 列表模式 ——
        let devicesHeader = sectionHeader("已配对设备")
        deviceStack = UIStackView()
        deviceStack.axis = .vertical
        deviceStack.spacing = 8

        emptyBox = buildEmptyState()

        let deviceScroll = UIScrollView()
        deviceScroll.showsVerticalScrollIndicator = false
        deviceScroll.alwaysBounceVertical = false
        let deviceHolder = UIStackView(arrangedSubviews: [deviceStack, emptyBox])
        deviceHolder.axis = .vertical
        deviceHolder.spacing = 0
        deviceHolder.translatesAutoresizingMaskIntoConstraints = false
        deviceScroll.addSubview(deviceHolder)
        NSLayoutConstraint.activate([
            deviceHolder.topAnchor.constraint(equalTo: deviceScroll.contentLayoutGuide.topAnchor),
            deviceHolder.bottomAnchor.constraint(equalTo: deviceScroll.contentLayoutGuide.bottomAnchor),
            deviceHolder.leadingAnchor.constraint(equalTo: deviceScroll.contentLayoutGuide.leadingAnchor),
            deviceHolder.trailingAnchor.constraint(equalTo: deviceScroll.contentLayoutGuide.trailingAnchor),
            deviceHolder.widthAnchor.constraint(equalTo: deviceScroll.frameLayoutGuide.widthAnchor),
        ])
        let fit = deviceScroll.heightAnchor.constraint(equalTo: deviceScroll.contentLayoutGuide.heightAnchor)
        fit.priority = .defaultLow
        fit.isActive = true
        deviceScroll.heightAnchor.constraint(lessThanOrEqualToConstant: 310).isActive = true

        let scanBtn = actionButton("📷 扫码配对", primary: true) { [weak self] in
            guard let self else { return }
            self.dismissSheet { self.onScan?() }
        }
        let manualBtn = actionButton("⌨️ 手动输入地址", primary: false) { [weak self] in
            self?.setMode(.manual)
        }
        let addRow = UIStackView(arrangedSubviews: [scanBtn, manualBtn])
        addRow.axis = .horizontal
        addRow.spacing = 10
        addRow.distribution = .fillEqually

        let hint = UILabel()
        hint.text = "在电脑端运行 palm，扫终端里的二维码即可。"
        hint.textColor = cDim
        hint.font = .systemFont(ofSize: 12)
        hint.textAlignment = .center
        hint.numberOfLines = 0

        listBox = UIStackView(arrangedSubviews: [devicesHeader, deviceScroll, addRow, hint])
        listBox.axis = .vertical
        listBox.spacing = 12

        // —— 手动输入模式 ——
        manualBox = buildManual()
        manualBox.isHidden = true

        // —— PIN 模式 ——
        pinBox = buildPin()
        pinBox.isHidden = true

        let content = UIStackView(arrangedSubviews: [listBox, manualBox, pinBox])
        content.axis = .vertical
        content.spacing = 0
        content.translatesAutoresizingMaskIntoConstraints = false

        let top = UIStackView(arrangedSubviews: [grabber, head, content])
        top.axis = .vertical
        top.spacing = 14
        top.setCustomSpacing(16, after: grabber)
        top.translatesAutoresizingMaskIntoConstraints = false
        sheet.addSubview(top)
        NSLayoutConstraint.activate([
            top.topAnchor.constraint(equalTo: sheet.topAnchor, constant: 10),
            top.leadingAnchor.constraint(equalTo: sheet.leadingAnchor, constant: 18),
            top.trailingAnchor.constraint(equalTo: sheet.trailingAnchor, constant: -18),
            top.bottomAnchor.constraint(equalTo: sheet.safeAreaLayoutGuide.bottomAnchor, constant: -14),
        ])

        // 下拉关闭
        let pan = UIPanGestureRecognizer(target: self, action: #selector(handlePan(_:)))
        sheet.addGestureRecognizer(pan)
    }

    private func sectionHeader(_ text: String) -> UILabel {
        let l = UILabel()
        l.text = text
        l.textColor = cDim
        l.font = .systemFont(ofSize: 12, weight: .medium)
        return l
    }

    private func actionButton(_ title: String, primary: Bool, action: @escaping () -> Void) -> UIButton {
        let b = UIButton(type: .system)
        b.setTitle(title, for: .normal)
        b.setTitleColor(primary ? .white : cFG, for: .normal)
        b.backgroundColor = primary ? cAccent : cCard
        b.titleLabel?.font = .systemFont(ofSize: 15, weight: .medium)
        b.layer.cornerRadius = 12
        b.heightAnchor.constraint(equalToConstant: 46).isActive = true
        b.addAction(UIAction { _ in action() }, for: .touchUpInside)
        return b
    }

    private func buildEmptyState() -> UIStackView {
        let icon = UILabel()
        icon.text = "🐾"
        icon.font = .systemFont(ofSize: 34)
        icon.textAlignment = .center
        let t = UILabel()
        t.text = "还没有配对过电脑"
        t.textColor = cFG
        t.font = .systemFont(ofSize: 15, weight: .medium)
        t.textAlignment = .center
        let s = UILabel()
        s.text = "先点击下方「扫码配对」，或手动输入电脑地址"
        s.textColor = cDim
        s.font = .systemFont(ofSize: 13)
        s.textAlignment = .center
        s.numberOfLines = 0
        let box = UIStackView(arrangedSubviews: [icon, t, s])
        box.axis = .vertical
        box.spacing = 6
        box.isLayoutMarginsRelativeArrangement = true
        box.layoutMargins = UIEdgeInsets(top: 18, left: 8, bottom: 18, right: 8)
        return box
    }

    private func fieldLabel(_ text: String) -> UILabel {
        let l = UILabel()
        l.text = text
        l.textColor = cDim
        l.font = .systemFont(ofSize: 12)
        return l
    }

    private func darkField(_ placeholder: String, keyboard: UIKeyboardType = .default) -> UITextField {
        let f = UITextField()
        f.placeholder = placeholder
        f.textColor = cFG
        f.backgroundColor = cCard
        f.layer.cornerRadius = 12
        f.font = .systemFont(ofSize: 15)
        f.keyboardType = keyboard
        f.autocorrectionType = .no
        f.autocapitalizationType = .none
        f.spellCheckingType = .no
        f.leftView = UIView(frame: CGRect(x: 0, y: 0, width: 14, height: 1))
        f.leftViewMode = .always
        f.heightAnchor.constraint(equalToConstant: 46).isActive = true
        f.attributedPlaceholder = NSAttributedString(
            string: placeholder,
            attributes: [.foregroundColor: cDim.withAlphaComponent(0.7)]
        )
        return f
    }

    private func buildManual() -> UIStackView {
        let back = UIButton(type: .system)
        back.setTitle("‹ 返回设备列表", for: .normal)
        back.setTitleColor(cAccent, for: .normal)
        back.titleLabel?.font = .systemFont(ofSize: 14)
        back.contentHorizontalAlignment = .leading
        back.addAction(UIAction { [weak self] _ in self?.setMode(.list) }, for: .touchUpInside)

        let title = UILabel()
        title.text = "手动输入电脑地址"
        title.textColor = cFG
        title.font = .systemFont(ofSize: 18, weight: .semibold)

        addrField = darkField("192.168.1.5:8787")
        linkField = darkField("可选：粘贴电脑端配对链接（含 #/t=…）")

        let tip = UILabel()
        tip.text = "只填地址会走免配对码直连；粘贴完整链接可完成首次配对。"
        tip.textColor = cDim
        tip.font = .systemFont(ofSize: 12)
        tip.numberOfLines = 0

        let go = actionButton("连接", primary: true) { [weak self] in self?.submitManual() }

        let box = UIStackView(arrangedSubviews: [
            back, title, fieldLabel("地址"), addrField, fieldLabel("配对链接 / Token"), linkField, tip, go,
        ])
        box.axis = .vertical
        box.spacing = 8
        box.setCustomSpacing(12, after: title)
        box.setCustomSpacing(6, after: fieldLabel("地址"))
        box.setCustomSpacing(14, after: tip)
        return box
    }

    private func buildPin() -> UIStackView {
        let title = UILabel()
        title.text = "输入配对 PIN"
        title.textColor = cFG
        title.font = .systemFont(ofSize: 18, weight: .semibold)

        let sub = UILabel()
        sub.text = "电脑端 palm.toml 里 [pairing] pin 的值"
        sub.textColor = cDim
        sub.font = .systemFont(ofSize: 13)
        sub.numberOfLines = 0

        pinField = darkField("4 位数字", keyboard: .numberPad)

        let go = actionButton("确认", primary: true) { [weak self] in self?.submitPin() }
        let cancel = actionButton("取消", primary: false) { [weak self] in
            self?.setMode(.list)
            self?.dismissSheet()
        }

        let box = UIStackView(arrangedSubviews: [title, sub, pinField, go, cancel])
        box.axis = .vertical
        box.spacing = 10
        box.setCustomSpacing(14, after: sub)
        return box
    }

    // ---- 状态与交互 ----

    private func setMode(_ m: Mode) {
        guard m != mode else { return }
        mode = m
        let boxes: [Mode: UIView] = [.list: listBox, .manual: manualBox, .pin: pinBox]
        for (k, v) in boxes { v.isHidden = k != m }
        switch m {
        case .list:
            titleLabel.text = "连接电脑"
            subtitleLabel.text = "选择已配对的电脑，或扫码添加新电脑"
            refreshDevices()
            probeAll()
        case .manual:
            titleLabel.text = "添加电脑"
            subtitleLabel.text = "输入电脑在局域网中的地址"
            addrField.text = status.address
            linkField.text = nil
            DispatchQueue.main.async { self.addrField.becomeFirstResponder() }
        case .pin:
            titleLabel.text = "配对确认"
            subtitleLabel.text = "电脑端开启了 PIN 二次确认"
            pinField.text = nil
            DispatchQueue.main.async { self.pinField.becomeFirstResponder() }
        }
        UIView.animate(withDuration: 0.18) { self.view.layoutIfNeeded() }
    }

    /// 打开面板时展示 PIN 输入（服务端要求 PIN 时由宿主调用）
    func showPinEntry() {
        if isViewLoaded { setMode(.pin) } else { pendingPin = true }
    }
    private var pendingPin = false

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        if pendingPin {
            pendingPin = false
            setMode(.pin)
        }
    }

    private func refreshDevices() {
        for v in deviceStack.arrangedSubviews { v.removeFromSuperview() }
        devices = SettingsStore.shared.devices
        emptyBox.isHidden = !devices.isEmpty
        deviceStack.isHidden = devices.isEmpty
        for d in devices {
            let row = DeviceRowView(device: d, palette: (cCard, cFG, cDim, cAccent, cOK))
            row.statusText = statusText(for: d)
            row.statusColor = statusColor(for: d)
            row.addAction(UIAction { [weak self] _ in self?.connect(d) }, for: .touchUpInside)
            row.addInteraction(UIContextMenuInteraction(delegate: self))
            deviceStack.addArrangedSubview(row)
        }
    }

    /// 设备列表实时状态：当前设备显示连接态，其它设备显示探测结果
    private func statusText(for d: PairedDevice) -> String {
        if d.address == status.address {
            switch status.state {
            case "paired": return "已连接"
            case "connecting": return "连接中…"
            case "pending": return "配对中…"
            case "offline": return "离线"
            case "busy": return "被占用"
            default: break
            }
        }
        switch probeStates[d.address] {
        case .online: return "在线"
        case .offline: return "离线"
        case .checking, .none: return "检测中…"
        }
    }

    private func statusColor(for d: PairedDevice) -> UIColor {
        if d.address == status.address, status.paired { return cOK }
        switch probeStates[d.address] {
        case .online: return cOK
        case .offline: return cDim.withAlphaComponent(0.55)
        default: return UIColor(red: 1.0, green: 0.8, blue: 0, alpha: 1)
        }
    }

    private enum ProbeState { case checking, online, offline }
    private var probeStates: [String: ProbeState] = [:]

    /// 探测各设备是否在线（打开面板/切换回列表时各一次，避免持续打扰服务端）
    private func probeAll() {
        for d in devices {
            probeStates[d.address] = .checking
            PalmWs.probe(d.address) { [weak self] ok in
                guard let self else { return }
                self.probeStates[d.address] = ok ? .online : .offline
                self.updateRows()
            }
        }
        updateRows()
    }

    private func updateRows() {
        guard deviceStack != nil else { return }
        for v in deviceStack.arrangedSubviews {
            guard let row = v as? DeviceRowView else { continue }
            row.statusText = statusText(for: row.device)
            row.statusColor = statusColor(for: row.device)
            // 当前连接的那台加主色描边，一眼看出"我正在用这台"
            let isCurrent = row.device.address == status.address && status.paired
            row.layer.borderWidth = isCurrent ? 1 : 0
            row.layer.borderColor = cAccent.cgColor
        }
    }

    /// 宿主在连接状态变化时调用，面板打开期间同步设备列表
    func update(status newStatus: ConnStatus, devices newDevices: [PairedDevice]? = nil) {
        status = newStatus
        if let newDevices { devices = newDevices }
        if isViewLoaded {
            if newDevices != nil { refreshDevices() } else { updateRows() }
        }
    }

    private func connect(_ d: PairedDevice) {
        // 已经是当前连接：不重连（会把正在用的会话踢掉），直接关面板
        if d.address == status.address && status.paired {
            dismissSheet { [weak self] in self?.onAlreadyConnected?(d) }
            return
        }
        dismissSheet { [weak self] in self?.onConnect?(d) }
    }

    private func submitManual() {
        let addrRaw = addrField.text?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        let linkRaw = linkField.text?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        var address: String?
        var token: String?
        if !addrRaw.isEmpty {
            let p = PalmWs.parseLink(addrRaw)
            address = p.address ?? (addrRaw.contains(":") ? addrRaw : nil)
            token = p.token
        }
        if !linkRaw.isEmpty {
            let p = PalmWs.parseLink(linkRaw)
            address = p.address ?? address
            token = p.token ?? token
        }
        guard let addr = address else {
            showInlineError("地址格式应为 ip:port，例如 192.168.1.5:8787")
            return
        }
        dismissSheet { [weak self] in self?.onPair?(addr, token) }
    }

    private func submitPin() {
        let pin = pinField.text?.trimmingCharacters(in: .whitespaces) ?? ""
        guard pin.count == 4, pin.allSatisfy(\.isNumber) else {
            showInlineError("PIN 为 4 位数字")
            return
        }
        onSubmitPin?(pin)
        dismissSheet()
    }

    private func showInlineError(_ msg: String) {
        let l = UILabel()
        l.text = msg
        l.textColor = UIColor(red: 1.0, green: 0.42, blue: 0.42, alpha: 1)
        l.font = .systemFont(ofSize: 13)
        l.textAlignment = .center
        l.numberOfLines = 0
        let box = UIStackView(arrangedSubviews: [l])
        box.isLayoutMarginsRelativeArrangement = true
        box.layoutMargins = UIEdgeInsets(top: 10, left: 0, bottom: 0, right: 0)
        let which = mode == .pin ? pinBox : manualBox
        which?.addArrangedSubview(box)
        UIView.animate(withDuration: 0.2) { self.view.layoutIfNeeded() }
        DispatchQueue.main.asyncAfter(deadline: .now() + 2.6) {
            box.removeFromSuperview()
            UIView.animate(withDuration: 0.2) { self.view.layoutIfNeeded() }
        }
    }

    @objc private func backdropTapped() {
        dismissSheet()
    }

    // ---- 下拉关闭 ----

    private var panStart: CGFloat = 0
    @objc private func handlePan(_ g: UIPanGestureRecognizer) {
        let y = g.translation(in: view).y
        switch g.state {
        case .began:
            panStart = y
        case .changed:
            let dy = max(0, y - panStart)
            sheet.transform = CGAffineTransform(translationX: 0, y: dy)
            dim.alpha = max(0.2, 1 - dy / 300)
        case .ended, .cancelled:
            let dy = g.translation(in: view).y
            let v = g.velocity(in: view).y
            if dy > 110 || v > 800 {
                dismissSheet()
            } else {
                panStart = 0
                UIView.animate(withDuration: 0.25, delay: 0, usingSpringWithDamping: 0.9, initialSpringVelocity: 0.5) {
                    self.sheet.transform = .identity
                    self.dim.alpha = 1
                }
            }
        default:
            break
        }
    }
}

// MARK: - 设备行

extension ConnectSheet: UIContextMenuInteractionDelegate {
    func contextMenuInteraction(
        _ interaction: UIContextMenuInteraction,
        configurationForMenuAtLocation location: CGPoint
    ) -> UIContextMenuConfiguration? {
        guard let row = interaction.view as? DeviceRowView else { return nil }
        let dev = row.device
        return UIContextMenuConfiguration(identifier: nil, previewProvider: nil) { [weak self] _ in
            UIMenu(title: dev.name, children: [
                UIAction(title: "移除配对", image: UIImage(systemName: "trash"), attributes: .destructive) { _ in
                    guard let self else { return }
                    self.confirmRemove(dev)
                },
            ])
        }
    }

    /// 移除配对会丢凭证、必须重新扫码：二次确认
    private func confirmRemove(_ dev: PairedDevice) {
        let a = UIAlertController(
            title: "移除配对",
            message: "将从本机移除「\(dev.name.isEmpty ? dev.address : dev.name)」的配对信息。之后需要重新扫码才能连接。",
            preferredStyle: .alert
        )
        a.addAction(UIAlertAction(title: "移除", style: .destructive) { [weak self] _ in
            guard let self else { return }
            SettingsStore.shared.removeDevice(address: dev.address)
            self.onRemoveDevice?(dev)
            self.refreshDevices()
        })
        a.addAction(UIAlertAction(title: "取消", style: .cancel))
        present(a, animated: true)
    }
}

// MARK: - 设备行视图

/// 一台已配对电脑：状态点 + 名称/地址 + 右侧状态文字。
private final class DeviceRowView: UIControl {
    let device: PairedDevice
    private let dot = UIView()
    private let statusLabel = UILabel()

    var statusText: String = "" {
        didSet { statusLabel.text = statusText }
    }
    var statusColor: UIColor = .gray {
        didSet { dot.backgroundColor = statusColor; statusLabel.textColor = statusColor }
    }

    init(device: PairedDevice, palette: (card: UIColor, fg: UIColor, dim: UIColor, accent: UIColor, ok: UIColor)) {
        self.device = device
        super.init(frame: .zero)

        backgroundColor = palette.card
        layer.cornerRadius = 12
        layer.cornerCurve = .continuous

        dot.layer.cornerRadius = 4
        dot.translatesAutoresizingMaskIntoConstraints = false
        dot.widthAnchor.constraint(equalToConstant: 8).isActive = true
        dot.heightAnchor.constraint(equalToConstant: 8).isActive = true

        let name = UILabel()
        name.text = device.name.isEmpty ? device.address : device.name
        name.textColor = palette.fg
        name.font = .systemFont(ofSize: 15, weight: .medium)

        let addr = UILabel()
        addr.text = device.address
        addr.textColor = palette.dim
        addr.font = .systemFont(ofSize: 12)
        // 名称缺失/与地址相同时不重复显示两行
        addr.isHidden = name.text == device.address

        let texts = UIStackView(arrangedSubviews: [name, addr])
        texts.axis = .vertical
        texts.spacing = 2

        statusLabel.text = "检测中…"
        statusLabel.textColor = palette.dim
        statusLabel.font = .systemFont(ofSize: 12)
        statusLabel.setContentHuggingPriority(.required, for: .horizontal)

        let chevron = UIImageView(image: UIImage(systemName: "chevron.right"))
        chevron.tintColor = palette.dim.withAlphaComponent(0.5)
        chevron.contentMode = .scaleAspectFit
        chevron.translatesAutoresizingMaskIntoConstraints = false
        chevron.widthAnchor.constraint(equalToConstant: 7).isActive = true

        let row = UIStackView(arrangedSubviews: [dot, texts, statusLabel, chevron])
        row.axis = .horizontal
        row.alignment = .center
        row.spacing = 10
        row.isUserInteractionEnabled = false
        row.translatesAutoresizingMaskIntoConstraints = false
        addSubview(row)
        NSLayoutConstraint.activate([
            row.topAnchor.constraint(equalTo: topAnchor, constant: 12),
            row.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -12),
            row.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 12),
            row.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -12),
        ])
        isAccessibilityElement = true
        accessibilityLabel = "\(device.name)，\(device.address)"
        accessibilityTraits = .button
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override var isHighlighted: Bool {
        didSet { alpha = isHighlighted ? 0.7 : 1 }
    }
}
