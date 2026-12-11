import AppKit
import SwiftUI

final class AppDelegate: NSObject, NSApplicationDelegate {
    func applicationDidFinishLaunching(_ notification: Notification) {
        // Pure menu bar companion by default (no giant window, no Dock clutter).
        NSApp.setActivationPolicy(.accessory)
    }
}

@main
struct PalmApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var appDelegate
    @StateObject private var model = ServerModel()

    var body: some Scene {
        MenuBarExtra {
            PopoverView(model: model)
        } label: {
            Image(systemName: model.menuBarSymbol)
                .symbolRenderingMode(.monochrome)
        }
        .menuBarExtraStyle(.window)

        Window("Palm 偏好设置", id: "settings") {
            SettingsView(model: model)
        }
        .windowResizability(.contentSize)
    }
}
