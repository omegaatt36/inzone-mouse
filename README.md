# inzone-mouse

Change the settings of a Sony INZONE Mouse-A (MSE-G500) without a browser, from
the command line or from a desktop app.

Sony's own tools are a web page for Chromium browsers and a Windows app. This
project talks to the mouse directly, by cable or through its dongle. It sets DPI,
polling rate, lift-off, motion sync, angle snap, the status LED, the five buttons
and the four profiles, keeps a backup before every write, and can put it back.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/inzone-gui-dark.png">
  <img src="docs/images/inzone-gui-light.png" alt="The inzone-gui window with a simulated mouse: a 3D picture of the mouse with its five buttons labelled, and the profile, DPI, polling rate, lift-off and LED settings beside it">
</picture>

It is unofficial: not made, endorsed or sponsored by Sony. Read the
[disclaimer](#disclaimer) before writing to a mouse.

## What works

| | |
|---|---|
| Linux | Checked on one real mouse, model Standard, firmware 1.1.1.0, by cable and through the dongle: reading, writing, saving, backup and restore. |
| macOS | Builds and opens, tried with the simulated mouse only. See [docs/macos.md](docs/macos.md). |
| Windows | Never tried. The libraries support it. |
| Other firmware, Fnatic edition | Never tried. |

Compared with INZONE Hub for web, Sony's page:

- **The same:** every mouse setting we know the page to have.
- **Only here:** automatic backups, LED brightness, scripting, a preview of the
  bytes, and no browser.
- **Only there:** export and import of a single profile, and translations.
- **In neither:** firmware updates, which need Sony's Windows app.

[docs/feature-parity.md](docs/feature-parity.md) goes through it line by line,
with what has been checked on a real mouse.

## Install

There are no ready-made programs yet, so you need [Rust](https://rustup.rs) and
a clone of this repository.

```sh
# Debian and Ubuntu; the command line tool needs only the first package
sudo apt install libudev-dev \
  pkg-config libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
  libfontconfig-dev libfreetype-dev libx11-xcb-dev libxcb1-dev libvulkan-dev

cargo install --locked --path crates/inzone-cli   # installs inzone
cargo install --locked --path crates/inzone-gui   # installs inzone-gui, needs Rust 1.100
```

On Linux, allow your user to open the mouse without sudo:

```sh
sudo cp packaging/linux/70-inzone-mouse.rules /etc/udev/rules.d/
sudo udevadm control --reload && sudo udevadm trigger
```

[docs/building.md](docs/building.md) has macOS and running without installing.

## First use

Look first. None of these changes anything on the mouse:

```sh
inzone info       # firmware, battery, active profile, profile names
inzone get        # DPI, polling rate, lift-off, LED, buttons
inzone backup     # keep all four profiles in a file
inzone-gui        # the same in a window
```

Then change something. Without `--allow-write` you only see what would be sent:

```sh
inzone set dpi 1600                         # prints the bytes, sends nothing
inzone set --allow-write --save dpi 1600    # sends it and stores it in the mouse
inzone set --allow-write --save led ff8000 --brightness 60
inzone set --allow-write --save button side2 media:play-pause
inzone restore --allow-write                # back to how it was before the last write
```

Leave out `--save` only to try something: the mouse forgets the change when it is
switched off or the profile is saved, and `inzone get` does not show it.

In the window, start with `inzone-gui --allow-write` to let **Apply** send, and
use **Put back** to undo it.

No mouse at hand? Add `--fake wired` or `--fake dongle` to try either program on a
simulated one.

## Safety

- **Writes are off** until you add `--allow-write`.
- **A backup comes first.** Every write puts the state of all four profiles in a
  new file. If the mouse holds something that could not be put back, nothing is
  sent.
- **You keep a left click.** A change that would leave a profile without one stops
  and shows how to undo it.
- **Firmware updates and dongle pairing cannot be sent at all.** A wrong one could
  leave the mouse unusable.

What it cannot rule out is a mistake in our reading of the protocol, which has
been checked on a single mouse.

## Read more

| page | what is in it |
|---|---|
| [Command line](docs/command-line.md) | every command, saving, backups, no left click, logs |
| [Desktop app](docs/desktop-app.md) | the window, unsaved changes, shortcuts, theme |
| [Feature parity](docs/feature-parity.md) | compared with INZONE Hub, and what was checked |
| [Building](docs/building.md) | Linux and macOS, the crates, the libraries |
| [macOS](docs/macos.md) | what was tried there, Input Monitoring, errors |
| [Protocol](docs/protocol.md) | the HID protocol, and what is still open |
| [AGENTS.md](AGENTS.md) | rules for contributing that the code does not show |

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

The desktop app's colours are [Flexoki](https://stephango.com/flexoki) by Steph
Ango, which has its own MIT licence: [licenses/flexoki.txt](licenses/flexoki.txt).
