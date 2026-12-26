# The desktop app

`inzone-gui` shows and changes the same settings as [`inzone`](command-line.md).
If you have not installed it, put `cargo run -p inzone-gui --` in place of
`inzone-gui`, see [building.md](building.md).

```sh
inzone-gui --fake wired          # simulated mouse on the cable
inzone-gui --fake dongle         # simulated mouse through the dongle
inzone-gui                       # the real mouse
inzone-gui --allow-write         # let Apply send to the mouse
```

## The mouse and its settings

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

The protocol has one DPI value per profile, not a list of DPI stages, so the
window shows one DPI for the selected profile.

## Changes and Apply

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
takes them along. What works without a save, and what does not, is under
[With and without `--save`](command-line.md#with-and-without---save).

When no button would left-click any more, the window says so (with a Copy
command button for the CLI undo command), and Apply or Make active asks once
more before sending. The question works from the keyboard: Enter or Esc goes
back, Tab then Enter sends.

## Theme

The colours are [Flexoki](https://stephango.com/flexoki) by Steph Ango, light or
dark with the system's setting. `--theme light` or `--theme dark` picks one at
startup, and the header theme button cycles System, Light and Dark at runtime.

## Recording a shortcut

Recording a shortcut assumes a US keyboard layout and stores the left Ctrl,
Shift, Alt or Cmd; pressing Esc cancels recording and a dedicated **Bind Esc**
button binds Escape explicitly. For combinations the OS intercepts (such as
Alt+Tab), right-side modifiers, or numpad keys, open **Pick manually** right
beside the recorder.
