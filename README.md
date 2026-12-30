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
| `crates/core` | Protocol client, no UI. Command ids are in `protocol.rs`. |
| `crates/cli` | The `birdcam` binary. |
| `crates/web` | Local web server and static frontend (no build step). |
| `crates/mock` | Fake camera replaying captured replies. |
| `crates/ble` | WiFi on/off over Bluetooth (BlueZ). |

`cargo test` runs against the fake camera.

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
