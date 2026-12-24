// swift-tools-version: 5.9
import PackageDescription

// The interface of the iPhone app, apart from the link.
//   ZptahUI          design system, screens, and the `Backend` protocol they read through. No Rust, no network.
//   ZptahWire        the computer's JSON turned into what the screens show. Pure; the app's LinkBackend uses it.
//   ZptahSampleData  a `Backend` with invented data, for previews, screenshots and tests. Only the ZptahSample
//                    app links it, and it does not compile in a release build.
//   ZptahGroup       the Foundation-only base of what the app and its extensions share: the app group, the shared
//                    Keychain item, the share sheet's sends and what the widgets read. No views, no Rust, no network.
//   ZptahShared      notifications and Live Activities, over ZptahUI. Re-exports ZptahGroup.
let package = Package(
    name: "ZptahUI",
    platforms: [.iOS(.v17)],
    products: [
        .library(name: "ZptahUI", targets: ["ZptahUI"]),
        .library(name: "ZptahWire", targets: ["ZptahWire"]),
        .library(name: "ZptahSampleData", targets: ["ZptahSampleData"]),
        .library(name: "ZptahShared", targets: ["ZptahShared"]),
        .library(name: "ZptahGroup", targets: ["ZptahGroup"]),
    ],
    targets: [
        .target(name: "ZptahUI", dependencies: ["ZptahGroup"], resources: [.process("Resources")]),
        .target(name: "ZptahWire", dependencies: ["ZptahUI"]),
        .target(name: "ZptahSampleData", dependencies: ["ZptahUI", "ZptahGroup"]),
        .target(name: "ZptahShared", dependencies: ["ZptahUI", "ZptahGroup"]),
        .target(name: "ZptahGroup"),
        .testTarget(name: "ZptahUITests", dependencies: ["ZptahUI", "ZptahWire", "ZptahSampleData", "ZptahShared", "ZptahGroup"]),
    ]
)
