# inzone-mouse

Read (and later change) the settings of a Sony INZONE Mouse-A without Chrome.

Sony's own tool is a WebHID page that only runs in Chromium browsers. This is
a Rust CLI that speaks the same HID protocol through hidapi, plus a GPUI
desktop app on top of the same crates. Both libraries support Linux, macOS and
Windows. This project has been built and run on Linux and, with the fake mouse
only, on [macOS](#macos). Windows is untried.

**Status:** reads, writes, backup and restore have been checked on one real mouse
(model Standard, firmware 1.1.1.0) on Linux, by cable and through the dongle.
Other firmware, the Fnatic edition, macOS and Windows have not. Write commands
print the frames they would send unless you add `--allow-write`. The protocol,
and what is still open about it, is in [docs/protocol.md](docs/protocol.md).

**Unofficial:** this project is not made, endorsed or sponsored by Sony. Read the
[disclaimer](#disclaimer) before writing to a mouse.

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

## Build

Building leaves the programs in `target/`, not on your `PATH`. From the
repository, run them with `cargo run -p inzone-cli -- <arguments>` and
`cargo run -p inzone-gui -- <arguments>`. To type `inzone` and `inzone-gui`
from anywhere, as the examples under [Use](#use) do, install them into
`~/.cargo/bin`, which rustup adds to `PATH`:

```sh
cargo install --locked --path crates/inzone-cli   # installs inzone
cargo install --locked --path crates/inzone-gui   # installs inzone-gui
```

Run these again after pulling changes. The build needs of each system follow.

### Linux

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
without sudo.

### macOS

Both programs have been built and opened on a Mac with the fake mouse. The real
mouse has not been tried there. [docs/macos.md](docs/macos.md) lists what has
been seen working and what is still a guess.

```sh
xcode-select --install          # C compiler and macOS SDK, if not there yet
rustup update stable            # the GUI needs Rust 1.100 or newer

cargo run -p inzone-cli -- --fake wired info
cargo run -p inzone-gui -- --fake dongle
```

No Homebrew packages and no udev rule are needed, and the full Xcode app should
not be either. The fake mouse needs no permission. With a real mouse, macOS may
ask for Input Monitoring for the app you start the tool from, such as Terminal.

## Use

```sh
inzone list                 # Sony HID interfaces (--all for every device)
inzone descriptor /dev/hidraw3   # path from list; DevSrvsID:<number> on macOS
inzone info                 # firmware, battery, active profile, profile names
inzone get                  # DPI, polling rate, lift-off, LED, buttons
inzone get --profile 2
inzone capture inzone-capture.jsonl --diff

# writes: print only, until --allow-write
inzone set dpi 1600
inzone set --profile 2 polling-rate 4000
inzone set led ff8000 --brightness 60
inzone set button side1 key:ctrl+c         # key:cmd+c on a Mac
inzone set button side2 media:play-pause
inzone set --allow-write --save dpi 1600   # send, then store in onboard memory
inzone save --profile 2 --allow-write
inzone set active-profile 3 --allow-write
inzone set --profile 2 profile-name "FPS"
inzone set --profile 2 profile-enable off

inzone backup               # keep all four profiles in a file; only reads
inzone backups              # list them, and show the folder
inzone restore --allow-write        # back to how it was before the last write
inzone restore <file> --allow-write
```

Without `--save`, a `set` of DPI or a button works at once, but `get` goes on
showing the saved value, and that value is back once the mouse has been switched
off (seen with the DPI). The LED does not change at all. `--save` also writes
the profile to onboard memory, the way Sony's Save button does. The mouse does
not report changes that are not saved, so `inzone save` on its own cannot store
them: repeat the `set` with `--save`. The active profile, names and the enabled
switches are not part of a save; the mouse reports them at once. Firmware update
and dongle pairing are not implemented and cannot be sent.

Before anything is sent, the settings, names and switches of all four profiles
go into a new file, unless the newest backup already holds the same. If that
fails, or the mouse holds something that could not be put back later, such as a
key Sony's web app does not offer, nothing is sent; `--no-backup` goes on
without it. `restore` sends every setting of all four profiles, because a change
that was not saved does not show in what the mouse reports. It saves only the
profiles that differ to onboard memory, and then reads the mouse again to check.
It makes a backup first too, so running it twice brings you back to where you
were.

The files are in `~/.local/share/inzone-mouse/backups` on Linux and
`~/Library/Application Support/inzone-mouse/backups` on macOS, or wherever
`--backup-dir` says. None is ever deleted. The fake mouse has a folder of its
own, `fake-backups`. A backup holds the bytes that the mouse answered with, and
your profile names. Firmware and pairing are not in it.

If a change would leave a profile where no button left-clicks, `set` and `save`
stop and print the command that undoes it, since the mouse itself could no
longer click its way back. The same goes for switching to such a profile. Add
`--allow-no-left-click` if that is what you want. Without `--allow-write` you
only get the warning.

Through the dongle, a mouse that is switched off or on its cable cannot be
reached: `info` says `mouse not seen`, and every other command stops before it
sends anything. To switch the Mouse-A on or off, hold the button on its bottom
for about two seconds while it is unplugged; a short press changes the profile.

Add `--fake wired` or `--fake dongle` to `info` or `get` to run against a
simulated mouse, or `--fake dongle-off` for a dongle whose mouse is off. It
answers the way `docs/protocol.md` describes, so it shows the CLI works end to
end without hardware, but not that the doc matches the real mouse.

`capture` reads logs from `tools/webhid-logger.js`, a snippet to paste into the
DevTools console of INZONE Hub for web that records every HID report. Add
`--log <file>` to `info`, `get`, `set` or `save` to record this program's own
traffic in the same format:

```sh
inzone --log info.jsonl info
inzone capture info.jsonl
```

A log holds everything the mouse said, your profile names included, so look
through it before you share it or commit it. Git ignores `*.jsonl` in the top
folder and everything in `captures/`.

## Desktop app

```sh
inzone-gui --fake wired          # simulated mouse on the cable
inzone-gui --fake dongle         # simulated mouse through the dongle
inzone-gui                       # the real mouse
inzone-gui --allow-write         # let Apply send to the mouse
```

It shows the mouse in 3D, lit in the colour of its status LED. Drag it, or
focus it and use the arrow keys, to turn it; **Angled**, **Top** and **Side**
jump to fixed angles. Click a button on it, or its label, and choose what the
button does under the picture: the default, nothing, another mouse button, a
media key, or a keyboard shortcut. Enable **Test buttons** to watch live clicks
push in the matching button. Profile name and enabled
state, DPI (direct numeric entry, logarithmic slider and presets), polling
rate, lift-off, motion sync, angle snap and the status LED (presets and full
24-bit RGB picker) sit beside the picture; a narrow window stacks everything
and scrolls.

Edits stay in the window until you press Apply and are marked in amber until
then, with per-field revert buttons, an expandable change list, and per-profile
Undo/Redo (`Ctrl+Z` / `Ctrl+Shift+Z`, or `Cmd+Z` / `Cmd+Shift+Z` on macOS). Each
profile keeps its own unsaved changes, so you can look at another profile or
press Reload (`Ctrl/Cmd+R`) without losing them. Live `0x99` notifications from
the mouse (battery level, charging and active profile) update the window in
place without discarding pending edits. When the dongle cannot see the mouse,
also at the start, the window says so, and reads the mouse again once it is
back. Closing the window with unsaved changes asks for confirmation first.

Before anything is sent, the window makes the same backup as the CLI. **Put
back** beside the message about a write restores it in one click. **Backups**
lists all of them, with what each would change on the mouse as it is now.

Writes follow the same rule as the CLI: without `--allow-write`, Apply
(`Ctrl/Cmd+Enter`) previews the frames it would send and lets you copy them.
With "Also save to onboard memory" on, as it is at the start, Apply then writes
the profile the way `inzone set --save` does. With it off, the changes stay
marked, because the mouse goes on reporting the saved values, and the next save
takes them along.

When no button would left-click any more, the window says so (with a Copy
command button for the CLI undo command), and Apply or Make active asks once
more before sending. The question works from the keyboard: Enter or Esc goes
back, Tab then Enter sends.

The colours are [Flexoki](https://stephango.com/flexoki) by Steph Ango, light or
dark with the system's setting. `--theme light` or `--theme dark` picks one at
startup, and the header theme button cycles System, Light and Dark at runtime.

Recording a shortcut assumes a US keyboard layout and stores the left Ctrl,
Shift, Alt or Cmd; pressing Esc cancels recording and a dedicated **Bind Esc**
button binds Escape explicitly. For combinations the OS intercepts (such as
Alt+Tab), right-side modifiers, or numpad keys, open **Pick manually** right
beside the recorder.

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

The protocol has one DPI value per profile, not a list of DPI stages, so the
window shows one DPI for the selected profile.

The window uses [GPUI Kit](https://github.com/longbridge/gpui-kit) for its
components (tabs, button groups, switches, slider, selects, theme). GPUI Kit
1.1 is built against GPUI 0.3.0, which is pre-1.0 and changes its API between
minor releases, so `gpui-kit` is pinned to an exact version (`=1.1.0`) and
brings the matching GPUI with it. Upgrading is a deliberate change to the
workspace `Cargo.toml`, not something `cargo update` does by itself.

## Disclaimer

This is an independent, unofficial project. It is not affiliated with, endorsed
by or sponsored by Sony. "Sony" and "INZONE" are trademarks of Sony Group
Corporation or its affiliates. They are used here only to say which mouse the
software works with.

- **No warranty.** The software is provided as is, and you use it at your own
  risk. It has been checked on one mouse with firmware 1.1.1.0 only, so a write
  may leave yours misconfigured or not working. Using unofficial tools may also affect
  its warranty.
- **Writes are off by default.** Nothing that changes a setting is sent without
  `--allow-write`. Firmware update and dongle pairing cannot be sent at all.
- **How the protocol was worked out.** By reading the JavaScript that INZONE
  Hub for web sends to the browser, so that the mouse can also be used without
  Chrome. No access control was bypassed. [docs/protocol.md](docs/protocol.md)
  describes the result in our own words and marks what is still a guess.
- **No Sony material.** This repository contains no Sony code, firmware, images
  or logos. The docs and comments mention a few of Sony's names for fields, to
  identify them. Please keep it that way when contributing, and do not attach
  Sony's files to issues or pull requests.

For supported software and firmware updates, use Sony's own INZONE Hub.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in this project by you, as defined in the Apache-2.0 license,
shall be dual licensed as above, without any additional terms or conditions.

Dependencies keep their own licenses; anyone who distributes built programs has
to include the notices those licenses ask for.

The desktop app's colours come from Flexoki, which has its own MIT licence:
[licenses/flexoki.txt](licenses/flexoki.txt).
