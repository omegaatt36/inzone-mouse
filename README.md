# inzone-mouse

Read (and later change) the settings of a Sony INZONE Mouse-A without Chrome.

Sony's own tool is a WebHID page that only runs in Chromium browsers. This is
a Rust CLI that speaks the same HID protocol through hidapi, so it works on
Linux, macOS and Windows. A GPUI desktop app on top of the same core crate is
planned.

**Status:** reads and writes are implemented, but nothing has been checked on a
real mouse yet. Write commands print the frames they would send unless you add
`--allow-write`. The protocol is in [docs/protocol.md](docs/protocol.md).

## Crates

| crate | role |
|---|---|
| `inzone-core` | frame layout, value types, decoders. No IO, unit tested. |
| `inzone-transport` | request/answer over a `Port`: hidapi for real devices, `FakeMouse` for tests and `--fake`. |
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

# writes: print only, until --allow-write
inzone set dpi 1600
inzone set --profile 2 polling-rate 4000
inzone set led ff8000 --brightness 60
inzone set button side1 key:ctrl+c
inzone set button side2 media:play-pause
inzone set --allow-write --save dpi 1600   # send, then store in onboard memory
inzone save --profile 2 --allow-write
inzone set active-profile 3 --allow-write
```

A single `set` most likely changes only the live setting; `--save` (or
`inzone save`) writes the profile to onboard memory the way Sony's Save button
does. Firmware update and dongle pairing are not implemented and cannot be
sent.

Add `--fake wired` or `--fake dongle` to `info` or `get` to run against a
simulated mouse. It answers the way `docs/protocol.md` describes, so it shows
the CLI works end to end without hardware, but not that the doc matches the
real mouse.

`capture` reads logs from `tools/webhid-logger.js`, a snippet to paste into the
DevTools console of INZONE Hub for web that records every HID report.
