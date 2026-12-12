// swift-tools-version:5.9
import PackageDescription

let package = Package(
    name: "TachyonKit",
    platforms: [.iOS(.v17), .tvOS(.v17), .macOS(.v14), .watchOS(.v10)],
    products: [
        .library(name: "TachyonKit", targets: ["TachyonKit"]),
    ],
    targets: [
        .target(name: "TachyonKit"),
    ]
)
