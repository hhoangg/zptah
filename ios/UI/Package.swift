// swift-tools-version: 5.9
import PackageDescription

// The interface of the iPhone app, apart from the link.
//   ZptahUI          design system, screens, and the `Backend` protocol they read through. No Rust, no network.
//   ZptahSampleData  a `Backend` with invented data, for previews, screenshots and tests. Only the ZptahSample
//                    app links it, and it does not compile in a release build.
let package = Package(
    name: "ZptahUI",
    platforms: [.iOS(.v17)],
    products: [
        .library(name: "ZptahUI", targets: ["ZptahUI"]),
        .library(name: "ZptahSampleData", targets: ["ZptahSampleData"]),
    ],
    targets: [
        .target(name: "ZptahUI", resources: [.process("Resources")]),
        .target(name: "ZptahSampleData", dependencies: ["ZptahUI"]),
        .testTarget(name: "ZptahUITests", dependencies: ["ZptahUI", "ZptahSampleData"]),
    ]
)
