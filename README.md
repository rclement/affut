<p align="center">
  <img src="assets/icon.svg" width="160" alt="Affût logo: a long-tailed tit in a camera lens">
</p>

# Affût

A local client for WiFi access-point trail cameras (tested on a ZX5470 in a bird feeder,
firmware `ZX-5470CLSF_20240129`). No cloud, no account.

## Screenshots

The web app, against the built-in fake camera with a drawn picture:

| Live view | Settings |
|---|---|
| ![Live view with shutter and video buttons](docs/screenshots/live.png) | ![Settings panel](docs/screenshots/settings.png) |

## Supported cameras

| Model | Id | Tested firmware | Protocol notes |
|---|---|---|---|
| VisorTech ZX5470 bird feeder | `zx5470` | `ZX-5470CLSF_20240129` | [zx5470.md](protocols/zx5470.md) |

Photos, recording and files on an SD card are not yet tested. Have another
camera that works, or nearly works? Please open an issue with its model and
firmware version. Leave your Wi-Fi password out of any logs you attach.

## Use

The camera's WiFi is off until asked for over Bluetooth. Wake it, join
`CAM_xxxx`, then use the other commands:

```sh
cargo run -- scan                        # cameras in Bluetooth range
cargo run -- wake                        # add --camera ADDRESS if several
nmcli connection up CAM_xxxx
cargo run -- status
cargo run -- settings list
cargo run -- settings set PIR_SENSITIVITY medium
cargo run -- sync-clock
cargo run -- files list
cargo run -- files download --all
nix-shell --run 'cargo run -- live snapshot frame.jpg'
nix-shell --run 'cargo run -- live play'
nix-shell --run 'cargo run -- serve'     # web app on http://127.0.0.1:8787
```

`--trace` prints every request and reply. `--help` lists all commands.
Destructive commands need `--yes`. Firmware update is deliberately not
implemented.

Without the camera, run a fake one and point the client at it:

```sh
cargo run -- mock                              # terminal 1
cargo run -- --host 127.0.0.1:8254 status      # terminal 2
```

Frontend work: `serve --assets crates/web/static`, then just reload the page.

## If the camera stops answering

`Peer disconnected` on every request while ping still works has been seen once:
the camera's control service hung, and its video service stopped describing the
stream. Power-cycle the camera, then `wake` it. To record what led up to it:

```sh
nix-shell --run 'cargo run -- --trace serve' 2> affut.log
```

## Layout

| Path | Content |
|---|---|
| `crates/core` | The `Camera` trait, the model list and one module per protocol. No UI. |
| `crates/rpc` | Camera operations as JSON calls, shared by the web and iOS apps. |
| `crates/stream` | H.264 over RTSP in pure Rust, for devices without ffmpeg. |
| `crates/ffi` | C interface for mobile apps. |
| `crates/ble` | WiFi on/off over Bluetooth on Linux (BlueZ). |
| `crates/cli` | The `affut` binary. |
| `crates/web` | Local web server and static frontend (no build step). |
| `crates/mock` | Fake camera speaking the `novatek` protocol. |
| `ios` | SwiftUI app using `crates/ffi`. |

`cargo test` runs against the fake camera.

## Adding a camera

`affut models` lists what is supported; pick one with `--model`.

- **Same protocol:** add an entry to `MODELS` in `crates/core/src/models.rs`
  (address, network name and, if it has one, the Bluetooth wake profile). The
  command ids are in `crates/core/src/protocols/novatek/commands.rs`; if the new
  camera numbers them differently, they need to become part of the model.
- **New protocol:** add a module under `crates/core/src/protocols` implementing
  `Camera`, a `Protocol` variant, and a mock for it. Operations it does not
  implement answer "not supported".

## iOS app

Built from Linux with the Swift and xtool shell of `../test-ios-linux` (set
`XTOOL_FLAKE` if it lives elsewhere), after its one-time SDK setup:

```sh
./ios/build.sh            # build
./ios/build.sh install    # sign and install on a plugged-in iPhone
```

The first time, choose your camera from the Bluetooth list; the app remembers it
and wakes it when opened. Join its WiFi in iOS Settings, return to the app and
allow local network access: the live picture starts by itself; tap it to pause,
which saves battery. Files and settings
are behind the two buttons at the top. Turn the camera's WiFi off from Settings
in the app when you are done.

The shutter and video buttons save the live picture to Photos, so no card is
needed. They have the stream's size (848x480). Pinch or double tap to zoom; turn
the phone for full screen. Captures carry the date and camera model, and the
location if you switch on "Add location" in Settings (off by default).

Settings also lists what the camera lets you change. "Administration" renames
its network, changes the password, restarts its WiFi, erases the card or resets
it; each asks for confirmation first.

## Camera protocols

What each supported camera speaks, and what has been verified on it, is in
[protocols/](protocols/README.md).

## Icon

The source is [assets/icon.svg](assets/icon.svg). The web favicon
(`crates/web/static/favicon.svg`) is the same drawing cropped to the lens, with
light and dark colours that follow the system (the iOS icon has one look), kept
as a separate file. After changing the source, render the iOS icon again:

```sh
nix-shell -p librsvg --run 'rsvg-convert -w 1024 -h 1024 assets/icon.svg -o ios/Affut/Resources/AppIcon.png'
```

## CI

Every push to `main` and every pull request is formatted, linted and tested, and
dependencies are checked for advisories and licenses (also weekly). The CLI with
its web app is built on Linux, and the unsigned iOS app on macOS. Nothing is
published. To run the main checks locally:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
nix-shell -p cargo-deny --run 'cargo deny check'
```

[Renovate](renovate.json) updates crates, actions and the Rust version in
[rust-toolchain.toml](rust-toolchain.toml), once releases are a week old.

## Security

- **The camera has no authentication.** Anyone who joins its Wi-Fi can change
  its settings, erase its card or reset it, and requests are not encrypted.
  Change the factory Wi-Fi password (`affut wifi-password`; not yet tested on a
  real camera).
- **The web app has no login**, so it only listens on your own computer. Do not
  put it, or the camera, behind a proxy or tunnel that others can reach.

## Disclaimer

Affût is an independent project, not affiliated with or endorsed by any camera
maker or vendor. It was written for personal use and interoperability, from a
study of how the camera and its app talk over the local network, checked against
a real camera. It contains no vendor code or assets. Product names belong to
their owners. Use it at your own risk.

## License

Copyright (C) 2026 Romain Clement

Affût is free software: you can redistribute it and/or modify it under the terms
of the GNU Affero General Public License, version 3 or (at your option) any later
version. It comes without any warranty. See [LICENSE](LICENSE).
