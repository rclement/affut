// swift-tools-version: 6.0

import PackageDescription

let package = Package(
    name: "Affut",
    platforms: [.iOS(.v15)],
    products: [
        // xtool expects exactly one library product: the app.
        .library(name: "Affut", targets: ["Affut"]),
    ],
    targets: [
        .target(name: "CAffut"),
        .target(
            name: "Affut",
            dependencies: ["CAffut"],
            linkerSettings: [
                // Built by ../build.sh.
                .unsafeFlags(["-L\(Context.packageDirectory)/lib"]),
                .linkedLibrary("affut_ffi"),
                .linkedFramework("CoreFoundation"),
            ]
        ),
    ],
    swiftLanguageModes: [.v5]
)
