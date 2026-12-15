import AVFoundation
import SwiftUI
import UIKit

struct ScannerView: View {
    let onScanned: (String) -> Void
    let onClose: () -> Void

    @Environment(\.palmPalette) private var palette
    @State private var authStatus: AVAuthorizationStatus = AVCaptureDevice.authorizationStatus(for: .video)
    @State private var torchOn: Bool = false
    @State private var cameraUnavailable: Bool = false

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()

            if authStatus == .authorized && !cameraUnavailable {
                QRScannerRepresentable(
                    torchOn: torchOn,
                    onScanned: onScanned,
                    onUnavailable: { cameraUnavailable = true }
                )
                .ignoresSafeArea()

                // Viewfinder reticle overlay
                ViewfinderOverlay()
                    .allowsHitTesting(false)
            } else {
                permissionFallbackView
            }

            // Top bar controls (Close + Torch)
            VStack {
                HStack {
                    Button {
                        onClose()
                    } label: {
                        Image(systemName: "xmark")
                            .font(.system(size: 16, weight: .semibold))
                            .foregroundColor(.white)
                            .frame(width: 40, height: 40)
                            .background(Color.black.opacity(0.55))
                            .clipShape(Circle())
                    }
                    .accessibilityLabel("关闭扫码")

                    Spacer()

                    if authStatus == .authorized && !cameraUnavailable && hasTorch {
                        Button {
                            torchOn.toggle()
                        } label: {
                            Image(systemName: torchOn ? "flashlight.on.fill" : "flashlight.off.fill")
                                .font(.system(size: 16, weight: .semibold))
                                .foregroundColor(torchOn ? .yellow : .white)
                                .frame(width: 40, height: 40)
                                .background(Color.black.opacity(0.55))
                                .clipShape(Circle())
                        }
                        .accessibilityLabel(torchOn ? "关闭手电筒" : "打开手电筒")
                    }
                }
                .padding(.horizontal, 18)
                .padding(.top, 14)

                Spacer()

                if authStatus == .authorized && !cameraUnavailable {
                    Text("将电脑端 Palm 配对二维码置于框内")
                        .font(.system(size: 13.5, weight: .medium))
                        .foregroundColor(.white)
                        .padding(.horizontal, 16)
                        .padding(.vertical, 9)
                        .background(Color.black.opacity(0.60))
                        .clipShape(Capsule())
                        .padding(.bottom, 36)
                }
            }
        }
        .onAppear {
            checkAndRequestCamera()
        }
    }

    private var hasTorch: Bool {
        AVCaptureDevice.default(for: .video)?.hasTorch == true
    }

    private var permissionFallbackView: some View {
        VStack(spacing: 16) {
            Image(systemName: cameraUnavailable ? "camera.fill" : "camera.badge.ellipsis")
                .font(.system(size: 40))
                .foregroundColor(palette.textSecondary)

            Text(cameraUnavailable ? "当前设备无可用相机" : "需要相机权限以扫描二维码")
                .font(.system(size: 17, weight: .semibold))
                .foregroundColor(.white)

            Text(cameraUnavailable
                 ? "你可以返回上一页通过局域网自动发现或手动输入地址进行配对。"
                 : "请在系统设置中允许 Palm 访问相机，仅用于扫描电脑端配对二维码。")
                .font(.system(size: 13.5))
                .foregroundColor(.white.opacity(0.72))
                .multilineTextAlignment(.center)
                .padding(.horizontal, 32)

            if !cameraUnavailable && (authStatus == .denied || authStatus == .restricted) {
                Button {
                    if let url = URL(string: UIApplication.openSettingsURLString) {
                        UIApplication.shared.open(url)
                    }
                } label: {
                    Text("前往系统设置")
                        .font(.system(size: 15, weight: .semibold))
                        .foregroundColor(.white)
                        .padding(.horizontal, 22)
                        .padding(.vertical, 11)
                        .background(palette.accent)
                        .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                }
                .padding(.top, 4)
            }
        }
    }

    private func checkAndRequestCamera() {
        let status = AVCaptureDevice.authorizationStatus(for: .video)
        authStatus = status
        if status == .notDetermined {
            AVCaptureDevice.requestAccess(for: .video) { granted in
                DispatchQueue.main.async {
                    authStatus = granted ? .authorized : .denied
                }
            }
        }
    }
}

private struct ViewfinderOverlay: View {
    var body: some View {
        GeometryReader { geo in
            let side = min(geo.size.width, geo.size.height) * 0.66
            let clamped = min(max(side, 210), 290)
            ZStack {
                Color.black.opacity(0.45)
                    .mask(
                        Rectangle()
                            .overlay(
                                RoundedRectangle(cornerRadius: 20, style: .continuous)
                                    .frame(width: clamped, height: clamped)
                                    .blendMode(.destinationOut)
                            )
                            .compositingGroup()
                    )
                    .ignoresSafeArea()

                RoundedRectangle(cornerRadius: 20, style: .continuous)
                    .strokeBorder(Color.white.opacity(0.9), lineWidth: 2.5)
                    .frame(width: clamped, height: clamped)
            }
        }
    }
}

private struct QRScannerRepresentable: UIViewControllerRepresentable {
    let torchOn: Bool
    let onScanned: (String) -> Void
    let onUnavailable: () -> Void

    func makeUIViewController(context: Context) -> QRScannerViewController {
        let vc = QRScannerViewController()
        vc.onScanned = onScanned
        vc.onUnavailable = onUnavailable
        return vc
    }

    func updateUIViewController(_ uiViewController: QRScannerViewController, context: Context) {
        uiViewController.onScanned = onScanned
        uiViewController.setTorch(torchOn)
    }
}

private final class QRScannerViewController: UIViewController, AVCaptureMetadataOutputObjectsDelegate {
    var onScanned: ((String) -> Void)?
    var onUnavailable: (() -> Void)?

    private let session = AVCaptureSession()
    private let sessionQueue = DispatchQueue(label: "io.palm.client.camera")
    private var previewLayer: AVCaptureVideoPreviewLayer?
    private var didEmit = false
    private var isConfigured = false

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .black

        let layer = AVCaptureVideoPreviewLayer(session: session)
        layer.videoGravity = .resizeAspectFill
        layer.frame = view.bounds
        view.layer.addSublayer(layer)
        previewLayer = layer

        configureSession()
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        previewLayer?.frame = view.bounds
        updateVideoOrientation()
    }

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        sessionQueue.async { [weak self] in
            guard let self, self.isConfigured, !self.session.isRunning else { return }
            self.session.startRunning()
        }
    }

    override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        setTorch(false)
        sessionQueue.async { [weak self] in
            guard let self, self.session.isRunning else { return }
            self.session.stopRunning()
        }
    }

    func setTorch(_ on: Bool) {
        sessionQueue.async {
            guard let device = AVCaptureDevice.default(for: .video), device.hasTorch else { return }
            do {
                try device.lockForConfiguration()
                device.torchMode = on ? .on : .off
                device.unlockForConfiguration()
            } catch {}
        }
    }

    private func configureSession() {
        sessionQueue.async { [weak self] in
            guard let self else { return }
            guard let device = AVCaptureDevice.default(for: .video),
                  let input = try? AVCaptureDeviceInput(device: device) else {
                DispatchQueue.main.async { self.onUnavailable?() }
                return
            }

            self.session.beginConfiguration()
            guard self.session.canAddInput(input) else {
                self.session.commitConfiguration()
                DispatchQueue.main.async { self.onUnavailable?() }
                return
            }
            self.session.addInput(input)

            let output = AVCaptureMetadataOutput()
            guard self.session.canAddOutput(output) else {
                self.session.commitConfiguration()
                DispatchQueue.main.async { self.onUnavailable?() }
                return
            }
            self.session.addOutput(output)
            output.setMetadataObjectsDelegate(self, queue: .main)
            if output.availableMetadataObjectTypes.contains(.qr) {
                output.metadataObjectTypes = [.qr]
            }
            self.session.commitConfiguration()
            self.isConfigured = true
            self.session.startRunning()
            DispatchQueue.main.async {
                self.updateVideoOrientation()
            }
        }
    }

    private func updateVideoOrientation() {
        guard let conn = previewLayer?.connection, conn.isVideoOrientationSupported else { return }
        let orientation = view.window?.windowScene?.interfaceOrientation ?? .portrait
        switch orientation {
        case .landscapeLeft: conn.videoOrientation = .landscapeLeft
        case .landscapeRight: conn.videoOrientation = .landscapeRight
        case .portraitUpsideDown: conn.videoOrientation = .portraitUpsideDown
        default: conn.videoOrientation = .portrait
        }
    }

    func metadataOutput(
        _ output: AVCaptureMetadataOutput,
        didOutput metadataObjects: [AVMetadataObject],
        from connection: AVCaptureConnection
    ) {
        guard !didEmit else { return }
        for obj in metadataObjects {
            if let readable = obj as? AVMetadataMachineReadableCodeObject,
               let value = readable.stringValue?.trimmingCharacters(in: .whitespacesAndNewlines),
               !value.isEmpty {
                didEmit = true
                let generator = UINotificationFeedbackGenerator()
                generator.notificationOccurred(.success)
                sessionQueue.async { [weak self] in
                    self?.session.stopRunning()
                }
                onScanned?(value)
                return
            }
        }
    }
}
