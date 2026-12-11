// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "PalmMenuBar",
    platforms: [
        .macOS(.v13),
    ],
    products: [
        .executable(name: "Palm", targets: ["PalmMenuBar"]),
    ],
    targets: [
        .executableTarget(
            name: "PalmMenuBar",
            path: "Sources"
        ),
    ]
)
