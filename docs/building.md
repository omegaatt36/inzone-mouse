# Building

Building leaves the programs in `target/`, not on your `PATH`. From the
repository, run them with `cargo run -p inzone-cli -- <arguments>` and
`cargo run -p inzone-gui -- <arguments>`. To type `inzone` and `inzone-gui`
from anywhere, install them into `~/.cargo/bin`, which rustup adds to `PATH`:

```sh
cargo install --locked --path crates/inzone-cli   # installs inzone
cargo install --locked --path crates/inzone-gui   # installs inzone-gui
```

Run these again after pulling changes. The command line tool needs Rust 1.88, the
desktop app 1.100.

## Linux

```sh
# libudev headers are for hidapi
sudo apt install libudev-dev
cargo build --release -p inzone-cli

# The GUI also needs these, and Rust 1.100 or newer:
sudo apt install pkg-config libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
  libfontconfig-dev libfreetype-dev libx11-xcb-dev libxcb1-dev libvulkan-dev
cargo build --release -p inzone-gui
```

Install `packaging/linux/70-inzone-mouse.rules` so your user can open the mouse
without sudo. The commands are in the file and in the [README](../README.md#install).

## macOS

Both programs have been built and opened on a Mac with the fake mouse. The real
mouse has not been tried there. [macos.md](macos.md) lists what has been seen
working and what is still a guess.

```sh
xcode-select --install          # C compiler and macOS SDK, if not there yet
rustup update stable            # the GUI needs Rust 1.100 or newer

cargo run -p inzone-cli -- --fake wired info
cargo run -p inzone-gui -- --fake dongle
```

No Homebrew packages and no udev rule are needed, and the full Xcode app should
not be either. The fake mouse needs no permission. With a real mouse, macOS may
ask for Input Monitoring for the app you start the tool from, such as Terminal.

## Windows

Untried. hidapi and GPUI both support it.

## Crates

| crate | role |
|---|---|
| `inzone-core` | frame layout, value types, decoders. No IO, unit tested. |
| `inzone-transport` | request/answer over a `Port`, and `FakeMouse` for tests and `--fake`. No HID library. |
| `inzone-hid` | finds and opens a real mouse through hidapi. |
| `inzone-picture` | draws the mouse in 3D into a plain pixel buffer. No window, no GPU, no dependencies. |
| `inzone-backup` | keeps backups of all four profiles as files in a folder. Never touches the mouse. |
| `inzone-transaction` | shared backup checkpoints, write/save execution, and verified restore operations for CLI and GUI. |
| `inzone-cli` | the `inzone` binary. |
| `inzone-gui` | the `inzone-gui` desktop app (GPUI with GPUI Kit components). |

## The picture of the mouse

The mouse is our own model, with no Sony images, 3D files or logos. Its size is
the published 119.8 x 64.2 x 40.8 mm; the outline and the places of the buttons,
the wheel and the LED were measured from published photos. The curves between
the outlines, the colours and the finish are by eye. Side 1 is the rear side
button, as on the real mouse.

GPUI has no 3D, so `inzone-picture` draws the mouse on the CPU, off the UI
thread, and the window shows the result as an image. Nothing is drawn while
nothing changes. To see how fast that is on your machine:

```sh
cargo run --release -p inzone-picture --example speed
```

## GPUI Kit

The window uses [GPUI Kit](https://github.com/longbridge/gpui-kit) for its
components (tabs, button groups, switches, slider, selects, theme). GPUI Kit
1.1 is built against GPUI 0.3.0, which is pre-1.0 and changes its API between
minor releases, so `gpui-kit` is pinned to an exact version (`=1.1.0`) and
brings the matching GPUI with it. Upgrading is a deliberate change to the
workspace `Cargo.toml`, not something `cargo update` does by itself.
