#!/bin/zsh
# Build Palm v2 macOS MenuBar Companion App (dist/Palm.app)
# Bundles the SwiftUI native host + Rust palm-server core binary.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

if [[ -d "$ROOT/web" ]] && command -v npm >/dev/null 2>&1; then
  echo "0/5 Building Web PWA v2 (web/dist)..."
  if [[ ! -d "$ROOT/web/node_modules" ]]; then
    (cd "$ROOT/web" && npm install --no-audit --no-fund)
  fi
  (cd "$ROOT/web" && npm run build)
fi

echo "1/5 Building Rust palm-server (release)..."
cargo build --release -p palm-server

echo "2/5 Building SwiftUI Palm MenuBar app (release)..."
(cd apps/macos && swift build -c release)

APP="$ROOT/dist/Palm.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$APP/Contents/PlugIns"

cp "$ROOT/apps/macos/.build/release/Palm" "$APP/Contents/MacOS/Palm"
cp "$ROOT/target/release/palm-server" "$APP/Contents/MacOS/palm-server"
chmod +x "$APP/Contents/MacOS/Palm" "$APP/Contents/MacOS/palm-server"

# Generate clean vector-rendered AppIcon.icns using Swift CoreGraphics + iconutil
echo "3/5 Generating AppIcon.icns..."
ICONSET="$ROOT/dist/AppIcon.iconset"
rm -rf "$ICONSET"
mkdir -p "$ICONSET"
swift - "$ICONSET" <<'SWIFT'
import AppKit
import CoreGraphics
import Foundation

let outDir = CommandLine.arguments[1]
let specs: [(Int, String)] = [
    (16, "icon_16x16.png"),
    (32, "icon_16x16@2x.png"),
    (32, "icon_32x32.png"),
    (64, "icon_32x32@2x.png"),
    (128, "icon_128x128.png"),
    (256, "icon_128x128@2x.png"),
    (256, "icon_256x256.png"),
    (512, "icon_256x256@2x.png"),
    (512, "icon_512x512.png"),
    (1024, "icon_512x512@2x.png"),
]

for (px, name) in specs {
    let rep = NSBitmapImageRep(
        bitmapDataPlanes: nil,
        pixelsWide: px, pixelsHigh: px,
        bitsPerSample: 8, samplesPerPixel: 4,
        hasAlpha: true, isPlanar: false,
        colorSpaceName: .deviceRGB,
        bytesPerRow: 0, bitsPerPixel: 0
    )!
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
    let s = CGFloat(px)
    let ctx = NSGraphicsContext.current!.cgContext

    // Hardware-inspired dark squircle tile with subtle blue touchpad glow
    let inset = s * 0.08
    let rect = CGRect(x: inset, y: inset, width: s - inset * 2, height: s - inset * 2)
    let path = NSBezierPath(roundedRect: rect, xRadius: s * 0.22, yRadius: s * 0.22)

    let colors = [
        NSColor(calibratedRed: 0.11, green: 0.13, blue: 0.17, alpha: 1).cgColor,
        NSColor(calibratedRed: 0.05, green: 0.06, blue: 0.08, alpha: 1).cgColor,
    ] as CFArray
    let grad = CGGradient(colorsSpace: CGColorSpaceCreateDeviceRGB(), colors: colors, locations: [0, 1])!
    ctx.saveGState()
    path.addClip()
    ctx.drawLinearGradient(grad, start: CGPoint(x: 0, y: s), end: CGPoint(x: s, y: 0), options: [])

    // Subtle matte touchpad inner frame
    let padRect = rect.insetBy(dx: s * 0.12, dy: s * 0.15)
    let padPath = NSBezierPath(roundedRect: padRect, xRadius: s * 0.09, yRadius: s * 0.09)
    NSColor(calibratedRed: 0.16, green: 0.19, blue: 0.25, alpha: 0.55).setFill()
    padPath.fill()
    NSColor.white.withAlphaComponent(0.14).setStroke()
    padPath.lineWidth = max(1.0, s * 0.012)
    padPath.stroke()

    // Glowing touch ripple & crisp fingertip dot
    let center = CGPoint(x: s * 0.53, y: s * 0.52)
    for (rMul, alpha): (CGFloat, CGFloat) in [(0.19, 0.16), (0.125, 0.32)] {
        let r = s * rMul
        let ring = NSBezierPath(ovalIn: CGRect(x: center.x - r, y: center.y - r, width: r * 2, height: r * 2))
        NSColor(calibratedRed: 0.23, green: 0.51, blue: 0.96, alpha: alpha).setFill()
        ring.fill()
    }
    let dotR = s * 0.068
    let dot = NSBezierPath(ovalIn: CGRect(x: center.x - dotR, y: center.y - dotR, width: dotR * 2, height: dotR * 2))
    NSColor(calibratedRed: 0.37, green: 0.65, blue: 1.0, alpha: 1).setFill()
    dot.fill()

    // Subtle click divider line at bottom of inner trackpad
    let divY = padRect.minY + padRect.height * 0.24
    let div = NSBezierPath()
    div.move(to: CGPoint(x: padRect.minX + s * 0.05, y: divY))
    div.line(to: CGPoint(x: padRect.maxX - s * 0.05, y: divY))
    NSColor.white.withAlphaComponent(0.14).setStroke()
    div.lineWidth = max(1.0, s * 0.01)
    div.stroke()

    ctx.restoreGState()
    NSGraphicsContext.restoreGraphicsState()

    let png = rep.representation(using: .png, properties: [:])!
    try png.write(to: URL(fileURLWithPath: "\(outDir)/\(name)"))
}
SWIFT
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/AppIcon.icns"
rm -rf "$ICONSET"

cat > "$APP/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key>                   <string>Palm</string>
  <key>CFBundleDisplayName</key>            <string>Palm</string>
  <key>CFBundleIdentifier</key>             <string>io.palm.macos</string>
  <key>CFBundleVersion</key>                <string>10</string>
  <key>CFBundleShortVersionString</key>     <string>2.2.3</string>
  <key>CFBundleExecutable</key>             <string>Palm</string>
  <key>CFBundlePackageType</key>            <string>APPL</string>
  <key>CFBundleIconFile</key>               <string>AppIcon</string>
  <key>LSMinimumSystemVersion</key>         <string>13.0</string>
  <key>LSUIElement</key>                    <true/>
  <key>NSHighResolutionCapable</key>        <true/>
  <key>NSLocalNetworkUsageDescription</key> <string>Palm 在局域网广播服务，供手机自动发现并连接触控板。</string>
  <key>NSBonjourServices</key>
  <array>
    <string>_palm._tcp</string>
  </array>
  <key>CFBundleDocumentTypes</key>
  <array>
    <dict>
      <key>CFBundleTypeName</key>
      <string>发送到手机的文件</string>
      <key>CFBundleTypeRole</key>
      <string>Viewer</string>
      <key>LSHandlerRank</key>
      <string>Alternate</string>
      <key>LSItemContentTypes</key>
      <array>
        <string>public.item</string>
      </array>
    </dict>
  </array>
  <key>NSServices</key>
  <array>
    <dict>
      <key>NSMenuItem</key>
      <dict>
        <key>default</key>
        <string>通过 Palm 发送到手机</string>
      </dict>
      <key>NSMessage</key>
      <string>sendFilesToPhone</string>
      <key>NSPortName</key>
      <string>Palm</string>
      <key>NSSendTypes</key>
      <array>
        <string>public.file-url</string>
      </array>
      <key>NSSendFileTypes</key>
      <array>
        <string>public.item</string>
      </array>
    </dict>
  </array>
</dict>
</plist>
PLIST

echo "4/5 Building macOS Finder Share Extension (PalmShare.appex)..."
ARCH="$(uname -m)"
SHARE_EXT="$APP/Contents/PlugIns/PalmShare.appex"
mkdir -p "$SHARE_EXT/Contents/MacOS" "$SHARE_EXT/Contents/Resources"
cp "$APP/Contents/Resources/AppIcon.icns" "$SHARE_EXT/Contents/Resources/AppIcon.icns"

swiftc -O \
  -parse-as-library \
  -application-extension \
  -target "${ARCH}-apple-macos13.0" \
  "$ROOT/apps/macos/ShareExtension/PalmShareViewController.swift" \
  -o "$SHARE_EXT/Contents/MacOS/PalmShare" \
  -Xlinker -e -Xlinker _NSExtensionMain \
  -framework AppKit \
  -framework Foundation \
  -framework UniformTypeIdentifiers

cat > "$SHARE_EXT/Contents/Info.plist" <<'EXTPLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>      <string>zh_CN</string>
  <key>CFBundleDisplayName</key>            <string>发送到手机 (Palm)</string>
  <key>CFBundleName</key>                   <string>PalmShare</string>
  <key>CFBundleIdentifier</key>             <string>io.palm.macos.share</string>
  <key>CFBundleVersion</key>                <string>10</string>
  <key>CFBundleShortVersionString</key>     <string>2.2.3</string>
  <key>CFBundleExecutable</key>             <string>PalmShare</string>
  <key>CFBundlePackageType</key>            <string>XPC!</string>
  <key>CFBundleIconFile</key>               <string>AppIcon</string>
  <key>LSMinimumSystemVersion</key>         <string>13.0</string>
  <key>NSExtension</key>
  <dict>
    <key>NSExtensionPointIdentifier</key>   <string>com.apple.share-services</string>
    <key>NSExtensionPrincipalClass</key>    <string>PalmShareViewController</string>
    <key>NSExtensionAttributes</key>
    <dict>
      <key>NSExtensionActivationRule</key>
      <dict>
        <key>NSExtensionActivationSupportsFileWithMaxCount</key>
        <integer>50</integer>
        <key>NSExtensionActivationSupportsImageWithMaxCount</key>
        <integer>50</integer>
        <key>NSExtensionActivationSupportsMovieWithMaxCount</key>
        <integer>50</integer>
      </dict>
    </dict>
  </dict>
</dict>
</plist>
EXTPLIST

echo "5/5 Signing Palm.app & PalmShare.appex..."
SHARE_ENTITLEMENTS="$ROOT/apps/macos/ShareExtension/PalmShare.entitlements"
IDENTITY=$(security find-identity -v -p codesigning 2>/dev/null | grep -iE '"(Palm Dev|Apple Development:)' | head -1 | awk -F'"' '{print $2}' || true)
if [[ -n "${IDENTITY:-}" ]]; then
  echo "  Using certificate: $IDENTITY"
  codesign --force --options runtime --entitlements "$SHARE_ENTITLEMENTS" --sign "$IDENTITY" "$SHARE_EXT"
  codesign --force --options runtime --sign "$IDENTITY" "$APP/Contents/MacOS/palm-server"
  codesign --force --options runtime --sign "$IDENTITY" "$APP"
else
  echo "  Using ad-hoc signing"
  codesign --force --entitlements "$SHARE_ENTITLEMENTS" --sign - "$SHARE_EXT"
  codesign --force --sign - "$APP/Contents/MacOS/palm-server"
  codesign --force --sign - "$APP"
fi

echo ""
echo "✅ Built: $APP"
echo "   Run: open $APP"
