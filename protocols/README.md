# Camera protocols

One file per supported camera, holding what has been observed on real hardware.
Anything not yet tried is listed separately in that file.

| Model | Id in the code | Wake-up | Control | Live view | Spec |
|---|---|---|---|---|---|
| VisorTech ZX5470 bird feeder | `zx5470` | Bluetooth LE | HTTP, XML replies | RTSP | [zx5470.md](zx5470.md) |

## Adding a camera

1. Add its spec here and a row to the table.
2. Add an entry to `crates/core/src/models.rs`. A camera with a different
   control protocol also needs a module in `crates/core/src/protocols`.
3. Save real replies as fixtures for the fake camera in `crates/mock`, with the
   Wi-Fi password removed.
