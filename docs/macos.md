# Running on macOS

Both programs run on a Mac with the fake mouse. Nothing has been tried there
with a real one. Apart from the list below, this page was read from the sources
and docs of the libraries, on 2026-12-23. Each point says whether it is
**documented** (a source states it) or **inferred** (it follows from a source,
but nobody has watched it happen here).

## What has been tried

Seen working on one Mac on 2026-12-23, with `--fake wired`:

- `inzone-cli` compiles and links, hidapi's C code included, and `inzone info`
  prints the fake mouse's details.
- `inzone-gui` compiles, opens its window and draws every section down to the
  button list, including a Japanese profile name. Writes were locked.

Not tried on macOS yet:

- the real mouse, by cable or dongle, and so any real HID traffic;
- the Input Monitoring prompt;
- using the window's controls, and Apply with `--allow-write`;
- the other CLI commands.

## Build requirements

| need | CLI | GUI | basis |
|---|---|---|---|
| Rust | 1.88 | 1.100 | `rust-version` in the crates |
| Xcode Command Line Tools | yes | yes | inferred: hidapi compiles a C file against IOKit and AppKit |
| Full Xcode with the Metal compiler | no | no | inferred, see below |
| Homebrew packages | none | none | inferred: no build script in the macOS dependency tree looks for one |
| macOS version | 11 on Apple silicon | probably 12 | see below |

**Metal compiler.** GPUI can compile its shaders during the build with
`xcrun metal`, which comes with Xcode, or at start-up with its
`runtime_shaders` feature. GPUI Kit 1.1.0 turns `runtime_shaders` on, and
GPUI's build script then skips `xcrun`. If a build still stops at
`unable to find utility "metal"`, [Zed's macOS
notes](https://zed.dev/docs/development/macos) have the fix: install Xcode,
select it with `xcode-select --switch`, and on macOS 26 run
`xcodebuild -downloadComponent MetalToolchain`.

**macOS version.** GPUI 0.3.0 states no minimum. Zed, which is built on it,
documents macOS 12, and GPUI's build script also targets 12.0 when it
precompiles shaders. Rust itself targets macOS 11 on Apple silicon.

## Try it with the fake mouse

```sh
cargo run -p inzone-cli -- --fake wired info
cargo run -p inzone-cli -- --fake wired get
cargo run -p inzone-gui -- --fake dongle
```

Run these from the repository. For plain `inzone` and `inzone-gui` commands,
install them first, see [Build](../README.md#build).

The fake never opens a HID device, so no permission prompt should appear. The
app sets up no menu bar yet, so Cmd+Q probably does nothing; closing the window
quits it (inferred).

## Real mouse

### Paths

`inzone list` prints paths like `DevSrvsID:4294969000`, not `/dev/...`
(documented in hidapi's macOS backend). The number is the system's registry ID
for the interface, so expect a new one after replugging. One interface with
several usages shows up as several lines with the same path.

### Input Monitoring

macOS guards an interface with the Input Monitoring permission when it declares
itself a keyboard, a mouse or a touchpad. Opening any other interface needs no
permission. Documented in Apple's
[IOHIDFamily source](https://github.com/apple-oss-distributions/IOHIDFamily)
(2238.100.59: `IOHIDDevice.cpp` sets the flag, `IOHIDDeviceClass.m` checks it).

On Linux the Mouse-A has the configuration reports on an interface of their own,
by cable and through the dongle, so no prompt is expected (inferred). Were they on
the same interface as the mouse or its keyboard function, macOS would ask on first
open, and refuse until you allow it.

`inzone list` only reads names and IDs, so it should work either way
(inferred). If one path has both a `[vendor page]` line and a line with
`page 0001 usage 0002` (mouse) or `usage 0006` (keyboard), expect the prompt.

To allow it, open System Settings > Privacy & Security > Input Monitoring. The
entry is most likely the app you start the tool from, such as Terminal or
iTerm, because macOS [usually holds the parent app
responsible](https://developer.apple.com/forums/thread/805245) (inferred for
this tool). Reopen that app if the error stays.

### Shared access

hidapi opens devices exclusively on macOS by default, which takes the interface
away from the system while it is open. If the configuration reports share an
interface with the pointer, the pointer would stop. This project turns on
hidapi's `macos-shared-device` feature instead. Chromium's WebHID, which Sony's
own page runs on, also opens devices without exclusive access.

Close the INZONE Hub tab first anyway: with shared access both programs may
receive each other's answers.

### Errors

| in the error message | meaning | what to do |
|---|---|---|
| `0xE00002E2` | not permitted | allow Input Monitoring, see above |
| `0xE00002C5` | another program has the interface exclusively | quit that program |
| `no INZONE Mouse-A configuration interface found` | no Mouse-A interface on a vendor page | run `inzone list --all` and check that the mouse is there |

## Please report back

These answers would replace the guesses above:

1. Do both crates build with only the Command Line Tools, without full Xcode?
2. With the real mouse: the output of `inzone list`, and whether macOS asked
   for Input Monitoring on `inzone info`.
