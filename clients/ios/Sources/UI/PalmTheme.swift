import SwiftUI
import UIKit

public struct PalmPalette: Equatable {
    public let isDark: Bool
    public let canvas: Color
    public let trackpad: Color
    public let trackpadDot: Color
    public let surface: Color
    public let surfaceElevated: Color
    public let hairline: Color
    public let textPrimary: Color
    public let textSecondary: Color
    public let textMuted: Color
    public let accent: Color
    public let accentSoft: Color
    public let success: Color
    public let warning: Color
    public let danger: Color

    // UIKit mirrors for high-frequency CoreGraphics rendering
    public let trackpadDotUI: UIColor
    public let accentUI: UIColor
    public let accentSoftUI: UIColor
    public let hairlineUI: UIColor
    public let textSecondaryUI: UIColor
    public let textMutedUI: UIColor

    public static let dark = PalmPalette(
        isDark: true,
        canvas: Color(argb: 0xFF0A0B0E),
        trackpad: Color(argb: 0xFF111318),
        trackpadDot: Color(argb: 0x11FFFFFF),
        surface: Color(argb: 0xFF161920),
        surfaceElevated: Color(argb: 0xFF1E222C),
        hairline: Color(argb: 0x16FFFFFF),
        textPrimary: Color(argb: 0xFFF1F3F7),
        textSecondary: Color(argb: 0xFF9AA3B5),
        textMuted: Color(argb: 0xFF5D6677),
        accent: Color(argb: 0xFF3B82F6),
        accentSoft: Color(argb: 0x263B82F6),
        success: Color(argb: 0xFF22C55E),
        warning: Color(argb: 0xFFF59E0B),
        danger: Color(argb: 0xFFEF4444),
        trackpadDotUI: UIColor(argb: 0x11FFFFFF),
        accentUI: UIColor(argb: 0xFF3B82F6),
        accentSoftUI: UIColor(argb: 0x263B82F6),
        hairlineUI: UIColor(argb: 0x16FFFFFF),
        textSecondaryUI: UIColor(argb: 0xFF9AA3B5),
        textMutedUI: UIColor(argb: 0xFF5D6677)
    )

    public static let light = PalmPalette(
        isDark: false,
        canvas: Color(argb: 0xFFEEF0F4),
        trackpad: Color(argb: 0xFFFAFAFC),
        trackpadDot: Color(argb: 0x140F172A),
        surface: Color(argb: 0xFFFFFFFF),
        surfaceElevated: Color(argb: 0xFFE6EAF0),
        hairline: Color(argb: 0x180F172A),
        textPrimary: Color(argb: 0xFF111827),
        textSecondary: Color(argb: 0xFF5B6475),
        textMuted: Color(argb: 0xFF94A3B8),
        accent: Color(argb: 0xFF2563EB),
        accentSoft: Color(argb: 0x1F2563EB),
        success: Color(argb: 0xFF16A34A),
        warning: Color(argb: 0xFFD97706),
        danger: Color(argb: 0xFFDC2626),
        trackpadDotUI: UIColor(argb: 0x140F172A),
        accentUI: UIColor(argb: 0xFF2563EB),
        accentSoftUI: UIColor(argb: 0x1F2563EB),
        hairlineUI: UIColor(argb: 0x180F172A),
        textSecondaryUI: UIColor(argb: 0xFF5B6475),
        textMutedUI: UIColor(argb: 0xFF94A3B8)
    )
}

private struct PalmPaletteKey: EnvironmentKey {
    static let defaultValue: PalmPalette = .dark
}

public extension EnvironmentValues {
    var palmPalette: PalmPalette {
        get { self[PalmPaletteKey.self] }
        set { self[PalmPaletteKey.self] = newValue }
    }
}

private struct PalmPaletteInjector: ViewModifier {
    @Environment(\.colorScheme) private var colorScheme

    func body(content: Content) -> some View {
        let palette: PalmPalette = colorScheme == .dark ? .dark : .light
        content
            .environment(\.palmPalette, palette)
            .tint(palette.accent)
    }
}

public extension View {
    func palmThemed() -> some View {
        modifier(PalmPaletteInjector())
    }
}

public extension ThemeMode {
    var preferredColorScheme: ColorScheme? {
        switch self {
        case .system: return nil
        case .dark: return .dark
        case .light: return .light
        }
    }
}

public extension Color {
    init(argb: UInt32) {
        let a = Double((argb >> 24) & 0xFF) / 255.0
        let r = Double((argb >> 16) & 0xFF) / 255.0
        let g = Double((argb >> 8) & 0xFF) / 255.0
        let b = Double(argb & 0xFF) / 255.0
        self.init(.sRGB, red: r, green: g, blue: b, opacity: a)
    }
}

public extension UIColor {
    convenience init(argb: UInt32) {
        let a = CGFloat((argb >> 24) & 0xFF) / 255.0
        let r = CGFloat((argb >> 16) & 0xFF) / 255.0
        let g = CGFloat((argb >> 8) & 0xFF) / 255.0
        let b = CGFloat(argb & 0xFF) / 255.0
        self.init(red: r, green: g, blue: b, alpha: a)
    }
}
