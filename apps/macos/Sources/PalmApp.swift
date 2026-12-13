import AppKit
import Combine
import SwiftUI

/// Drives `PopoverView` dynamically inside an `NSPopover` so max-height updates
/// smoothly whenever the popover opens on a different screen.
@MainActor
final class PopoverLayoutState: ObservableObject {
    @Published var maxHeight: CGFloat = 720
}

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate, NSPopoverDelegate {
    private let model = ServerModel()
    private let layoutState = PopoverLayoutState()

    private var statusItem: NSStatusItem!
    private var popover: NSPopover!
    private var hostingController: NSHostingController<PopoverView>!
    private var settingsWindow: NSWindow?
    private var cancellables: Set<AnyCancellable> = []
    private var globalClickMonitor: Any?
    private var localEventMonitor: Any?
    private var resignActiveObserver: NSObjectProtocol?
    private var lastContentHeight: CGFloat = 320
    private var pendingHeightUpdate = false

    func applicationDidFinishLaunching(_ notification: Notification) {
        // Pure menu bar companion by default (no Dock clutter).
        NSApp.setActivationPolicy(.accessory)

        setupStatusItem()
        setupPopover()
        observeStatusSymbol()
    }

    func applicationWillTerminate(_ notification: Notification) {
        removeDismissMonitors()
        model.cleanupOnExit()
    }

    // MARK: - Status Item & Popover Setup

    private func setupStatusItem() {
        statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
        guard let button = statusItem.button else { return }
        button.target = self
        button.action = #selector(togglePopover(_:))
        button.sendAction(on: [.leftMouseDown, .rightMouseDown])
        updateStatusIcon(symbolName: model.menuBarSymbol)
    }

    private func setupPopover() {
        let rootView = PopoverView(
            model: model,
            layoutState: layoutState,
            onOpenSettings: { [weak self] in
                self?.openSettingsWindow()
            },
            onHeightChange: { [weak self] height in
                self?.applyPopoverHeight(height)
            }
        )

        hostingController = NSHostingController(rootView: rootView)
        // Let NSPopover + measured SwiftUI height own the exact window dimensions
        // instead of competing Auto Layout constraints from NSHostingView.
        hostingController.sizingOptions = []

        popover = NSPopover()
        // Manage outside-click / Esc / resign-active dismissal explicitly so clicking
        // the status bar icon cleanly toggles closed (never bounces back open) and
        // Picker menus inside the popover never get dismissed prematurely.
        popover.behavior = .applicationDefined
        popover.animates = true
        popover.delegate = self
        popover.contentViewController = hostingController
        popover.contentSize = NSSize(width: PopoverView.width, height: lastContentHeight)
    }

    private func observeStatusSymbol() {
        model.$snapshot
            .receive(on: RunLoop.main)
            .sink { [weak self] _ in
                guard let self else { return }
                self.updateStatusIcon(symbolName: self.model.menuBarSymbol)
            }
            .store(in: &cancellables)
    }

    private func updateStatusIcon(symbolName: String) {
        guard let button = statusItem?.button else { return }
        if let image = NSImage(systemSymbolName: symbolName, accessibilityDescription: "Palm") {
            image.isTemplate = true
            button.image = image
        }
    }

    @objc private func togglePopover(_ sender: AnyObject?) {
        if popover.isShown {
            popover.performClose(sender)
            return
        }
        guard let button = statusItem.button else { return }

        // Adapt max popover height to whichever display hosts the clicked menu bar icon.
        let screenHeight = button.window?.screen?.visibleFrame.height
            ?? NSScreen.main?.visibleFrame.height
            ?? 840
        layoutState.maxHeight = max(420, min(760, floor(screenHeight - 48)))

        let clampedInitial = min(lastContentHeight, layoutState.maxHeight)
        popover.contentSize = NSSize(width: PopoverView.width, height: clampedInitial)

        NSApp.activate(ignoringOtherApps: true)
        popover.show(relativeTo: button.bounds, of: button, preferredEdge: .minY)
        popover.contentViewController?.view.window?.makeKey()
        installDismissMonitors()
    }

    private func applyPopoverHeight(_ measuredHeight: CGFloat) {
        let clamped = max(180, min(ceil(measuredHeight), layoutState.maxHeight))
        lastContentHeight = clamped

        guard !pendingHeightUpdate else { return }
        pendingHeightUpdate = true

        // Coalesce header/middle/footer measurements from the same layout pass and
        // apply popover.contentSize outside NSHostingView's active layout cycle.
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.pendingHeightUpdate = false
            let target = NSSize(width: PopoverView.width, height: self.lastContentHeight)
            guard abs(self.popover.contentSize.height - target.height) > 0.5
                || abs(self.popover.contentSize.width - target.width) > 0.5 else {
                return
            }
            self.popover.contentSize = target
        }
    }

    // MARK: - NSPopoverDelegate & Outside-Click Dismiss

    func popoverDidClose(_ notification: Notification) {
        removeDismissMonitors()
    }

    private func installDismissMonitors() {
        removeDismissMonitors()

        globalClickMonitor = NSEvent.addGlobalMonitorForEvents(
            matching: [.leftMouseDown, .rightMouseDown]
        ) { [weak self] _ in
            Task { @MainActor [weak self] in
                guard let self, self.popover.isShown else { return }
                self.popover.performClose(nil)
            }
        }

        localEventMonitor = NSEvent.addLocalMonitorForEvents(
            matching: [.keyDown, .leftMouseDown, .rightMouseDown]
        ) { [weak self] event in
            guard let self, self.popover.isShown else { return event }
            if event.type == .keyDown && event.keyCode == 53 { // Escape
                self.popover.performClose(nil)
                return nil
            }
            if (event.type == .leftMouseDown || event.type == .rightMouseDown),
               let win = event.window,
               let settingsWin = self.settingsWindow,
               win === settingsWin {
                self.popover.performClose(nil)
            }
            return event
        }

        resignActiveObserver = NotificationCenter.default.addObserver(
            forName: NSApplication.didResignActiveNotification,
            object: NSApp,
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor [weak self] in
                guard let self, self.popover.isShown else { return }
                self.popover.performClose(nil)
            }
        }
    }

    private func removeDismissMonitors() {
        if let monitor = globalClickMonitor {
            NSEvent.removeMonitor(monitor)
            globalClickMonitor = nil
        }
        if let monitor = localEventMonitor {
            NSEvent.removeMonitor(monitor)
            localEventMonitor = nil
        }
        if let observer = resignActiveObserver {
            NotificationCenter.default.removeObserver(observer)
            resignActiveObserver = nil
        }
    }

    // MARK: - Settings Window

    private func openSettingsWindow() {
        popover.performClose(nil)

        if settingsWindow == nil {
            let controller = NSHostingController(rootView: SettingsView(model: model))
            let win = NSWindow(contentViewController: controller)
            win.title = "Palm 偏好设置"
            win.styleMask = [.titled, .closable, .miniaturizable, .resizable]
            win.isReleasedWhenClosed = false
            win.minSize = NSSize(width: 460, height: 540)
            win.setContentSize(NSSize(width: 480, height: 640))
            win.center()
            settingsWindow = win
        }

        NSApp.activate(ignoringOtherApps: true)
        settingsWindow?.makeKeyAndOrderFront(nil)
    }
}

@main
struct PalmApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var appDelegate

    var body: some Scene {
        Settings {
            EmptyView()
        }
    }
}
