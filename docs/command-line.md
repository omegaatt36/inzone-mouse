# The `inzone` command

`inzone --help` and `inzone <command> --help` list every option. If you have not
installed it, put `cargo run -p inzone-cli --` in place of `inzone`, see
[building.md](building.md).

## Reading

```sh
inzone list                 # Sony HID interfaces (--all for every device)
inzone descriptor /dev/hidraw3   # path from list; DevSrvsID:<number> on macOS
inzone info                 # firmware, battery, active profile, profile names
inzone get                  # DPI, polling rate, lift-off, LED, buttons
inzone get --profile 2
```

With the cable and the dongle both plugged in there are two interfaces, and the
commands ask you to pick one from `inzone list` with `--path`.

Through the dongle, a mouse that is switched off or on its cable cannot be
reached: `info` says `mouse not seen`, and every other command stops before it
sends anything. To switch the Mouse-A on or off, hold the button on its bottom
for about two seconds while it is unplugged; a short press changes the profile.

## Writing

These print the frames they would send. Add `--allow-write` to send them.

```sh
inzone set dpi 1600
inzone set --profile 2 polling-rate 4000
inzone set lift-off short                  # or middle, long
inzone set motion-sync on
inzone set angle-snap off
inzone set led ff8000 --brightness 60
inzone set button side1 key:ctrl+c         # key:cmd+c on a Mac
inzone set button side2 media:play-pause
inzone set button side1 mouse:middle       # or off, default
inzone set --allow-write --save dpi 1600   # send, then store in onboard memory
inzone save --profile 2 --allow-write
inzone set active-profile 3 --allow-write
inzone set --profile 2 profile-name "FPS"
inzone set --profile 2 profile-enable off
```

`side1` is the rear side button and `side2` the front one. Firmware update and
dongle pairing are not implemented and cannot be sent.

### With and without `--save`

`--save` also writes the profile to onboard memory, the way Sony's Save button
does. Without it, a `set` is only good for trying something out:

- DPI or a button changes at once if the profile is the one in use. A new DPI for
  another profile does not touch the cursor. The LED does not change at all.
- `inzone get` goes on showing the saved value, because the mouse does not report
  changes that are not saved.
- The saved value is back once the mouse has been switched off, and also as soon as
  the profile in use is saved. (Both seen with the DPI.)

So `inzone save` on its own cannot store an earlier `set`; it undoes it instead.
The same goes for `set --save` with some other setting. To keep a change, repeat
that `set` with `--save`.

The active profile, names and the enabled switches are not part of a save; the
mouse reports them at once.

### No left click

If a change would leave a profile where no button left-clicks, `set` and `save`
stop and print the command that undoes it, since the mouse itself could no
longer click its way back. The same goes for switching to such a profile. Add
`--allow-no-left-click` if that is what you want. Without `--allow-write` you
only get the warning.

## Backups

```sh
inzone backup               # keep all four profiles in a file; only reads
inzone backups              # list them, and show the folder
inzone restore --allow-write        # back to how it was before the last write
inzone restore <file> --allow-write
```

Before anything is sent, the settings, names and switches of all four profiles
go into a new file, unless the newest backup already holds the same. If that
fails, or the mouse holds something that could not be put back later, such as a
key Sony's web app does not offer, nothing is sent; `--no-backup` goes on
without it.

`restore` sends every setting of all four profiles, because a change that was not
saved does not show in what the mouse reports. It saves only the profiles that
differ to onboard memory, and then reads the mouse again to check. It makes a
backup first too, so running it twice brings you back to where you were.

The files are in `~/.local/share/inzone-mouse/backups` on Linux and
`~/Library/Application Support/inzone-mouse/backups` on macOS, or wherever
`--backup-dir` says. None is ever deleted. The fake mouse has a folder of its
own, `fake-backups`. A backup holds the bytes that the mouse answered with, and
your profile names. Firmware and pairing are not in it.

## Without a mouse

Add `--fake wired` or `--fake dongle` to any command that talks to the mouse to run
it against a simulated one, or `--fake dongle-off` for a dongle whose mouse is off. It answers the way
[protocol.md](protocol.md) describes, so it shows the CLI works end to end without
hardware, but not that the doc matches the real mouse. It starts afresh with every
command.

## Logs of the traffic

Add `--log <file>` to any command that talks to the mouse to record every report,
and `capture` to read the file:

```sh
inzone --log info.jsonl info
inzone capture info.jsonl
inzone capture inzone-capture.jsonl --diff   # which bytes changed
```

`capture` also reads logs from `tools/webhid-logger.js`, a snippet to paste into
the DevTools console of INZONE Hub for web that records every HID report in the
same format.

A log holds everything the mouse said, your profile names included, so look
through it before you share it or commit it. Git ignores `*.jsonl` in the top
folder and everything in `captures/`.
