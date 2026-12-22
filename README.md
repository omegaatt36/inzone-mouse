# inzone-mouse

Read (and later change) the settings of a Sony INZONE Mouse-A without Chrome.

Sony's own tool is a WebHID page that only runs in Chromium browsers. This is
a Rust CLI that speaks the same HID protocol through hidapi, so it works on
Linux, macOS and Windows. A GPUI desktop app on top of the same core crate is
planned.

**Status:** read-only. Write commands come after the read path has been checked
on a real mouse. The protocol is in [docs/protocol.md](docs/protocol.md).

## Crates

| crate | role |
|---|---|
| `inzone-core` | frame layout, value types, decoders. No IO, unit tested. |
| `inzone-transport` | hidapi: find the mouse, send get requests, read answers. |
| `inzone-cli` | the `inzone` binary. |

## Build

```sh
# Linux needs libudev headers for hidapi
sudo apt install libudev-dev
cargo build --release
```

On Linux, install `packaging/linux/70-inzone-mouse.rules` so your user can
open the mouse without sudo.

## Use

```sh
inzone list                 # Sony HID interfaces (--all for every device)
inzone descriptor /dev/hidraw3
inzone info                 # firmware, battery, active profile, profile names
inzone get                  # DPI, polling rate, lift-off, LED, buttons
inzone get --profile 2
inzone capture inzone-capture.jsonl --diff
```

`capture` reads logs from `tools/webhid-logger.js`, a snippet to paste into the
DevTools console of INZONE Hub for web that records every HID report.
