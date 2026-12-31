# Birdcam

A local client for a WiFi access-point bird-feeder camera (tested on a ZX5470,
firmware `ZX-5470CLSF_20240129`). No cloud, no account.

## Use

The camera's WiFi is off until asked for over Bluetooth. Wake it, join
`CAM_xxxx`, then use the other commands:

```sh
cargo run -- scan                        # cameras in Bluetooth range
cargo run -- wake                        # add --camera ADDRESS if several
nmcli connection up CAM_a8f8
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
nix-shell --run 'cargo run -- --trace serve' 2> birdcam.log
```

## Layout

| Path | Content |
|---|---|
| `crates/core` | The `Camera` trait, the model list and one module per protocol. No UI. |
| `crates/rpc` | Camera operations as JSON calls, shared by the web and iOS apps. |
| `crates/stream` | H.264 over RTSP in pure Rust, for devices without ffmpeg. |
| `crates/ffi` | C interface for mobile apps. |
| `crates/ble` | WiFi on/off over Bluetooth on Linux (BlueZ). |
| `crates/cli` | The `birdcam` binary. |
| `crates/web` | Local web server and static frontend (no build step). |
| `crates/mock` | Fake camera speaking the `novatek` protocol. |
| `ios` | SwiftUI app using `crates/ffi`. |

`cargo test` runs against the fake camera.

## Adding a camera

`birdcam models` lists what is supported; pick one with `--model`.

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

## Hardware findings

These override `SPEC.md` where they differ.

| Topic | Observed |
|---|---|
| Bluetooth | Advertises as `GCBT41`. Writing `open` / `close` to characteristic `ff11` switches the WiFi. No pairing. The network appears after about 15 s and vanishes about 35 s after `close`. |
| Ports | 80, 443, 554 |
| Settings | `3031` gives choices only; current values are the pairs in `3014`. Choice order is not value order. |
| WiFi info | `8200` returns the password in clear text. |
| Modes | `3001` `par=1` works. `par=0` answers status `-36`. |
| Live view | `rtsp://192.168.1.254/xxx.mov`, H.264, 848x480, 30 fps, no audio track. |
| Photo stream | `2019` advertises `http://192.168.1.254:8192`; the port stayed closed. |
| Without a card | Photo answers `-11`, record `-26`, file list is empty. |
| Resolution list | `3030` answers `-256` (unsupported). |

## Not verified yet

Needs a card in the camera: photo, recording, file list format, thumbnails,
download (and `Range`), delete, card sizes and states. The file list in the fake
camera is made up.

Never run against the camera: format, factory reset, WiFi rename, password
change, WiFi restart.

Also unknown: the battery scale, playback mode, idle sleep behaviour.

## Icon

The source is [assets/icon.svg](assets/icon.svg). The web favicon
(`crates/web/static/favicon.svg`) is the same drawing cropped to the lens, with
light and dark colours that follow the system (the iOS icon has one look), kept
as a separate file. After changing the source, render the iOS icon again:

```sh
nix-shell -p librsvg --run 'rsvg-convert -w 1024 -h 1024 assets/icon.svg -o ios/Birdcam/Resources/AppIcon.png'
```
