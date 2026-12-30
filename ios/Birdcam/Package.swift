// swift-tools-version: 6.0

import PackageDescription

let package = Package(
    name: "Birdcam",
    platforms: [.iOS(.v15)],
    products: [
        // xtool expects exactly one library product: the app.
        .library(name: "Birdcam", targets: ["Birdcam"]),
    ],
    targets: [
        .target(name: "CBirdcam"),
        .target(
            name: "Birdcam",
            dependencies: ["CBirdcam"],
            linkerSettings: [
                // Built by ../build.sh.
                .unsafeFlags(["-L\(Context.packageDirectory)/lib"]),
                .linkedLibrary("birdcam_ffi"),
                .linkedFramework("CoreFoundation"),
            ]
        ),
    ],
    swiftLanguageModes: [.v5]
)
