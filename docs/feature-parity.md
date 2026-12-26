# Feature parity with INZONE Hub

What Sony's tools do for the Mouse-A, whether this project does it too, and whether
that has been watched on a real mouse. Last checked on 2026-12-26.

Sony has two tools with nearly the same name. This page keeps them apart:

- **Hub for web** is INZONE Hub for web, the page at inzone-hub-for-web.sony.net
  that runs in Chrome, Edge or Opera. The tables compare with this one.
- **INZONE Hub for Windows** is the program to install. It is mentioned only where
  it does something that the page does not.

Nobody working on this has used Hub for web with a mouse. What the tables say about
it comes from its JavaScript and texts, and from
[Sony's pages](#sources). See something wrong? Please open an issue.

## Settings

"Checked" means on one Mouse-A, model Standard, firmware 1.1.1.0, on Linux.
*Read back* means that the mouse reported the new value after a save, but nobody
measured the effect.

| | Hub for web | `inzone` | `inzone-gui` | checked on a real mouse |
|---|---|---|---|---|
| DPI, 100 to 30000 in steps of 50 | yes | yes | yes | yes, both programs |
| Polling rate, 500 to 8000 Hz | yes | yes | yes | read back at 500, 1000 and 4000 Hz, CLI |
| Lift-off, three distances | yes | yes | yes | long: read back, CLI |
| Motion sync | yes | yes | yes | read back, CLI |
| Angle snap | yes | yes | yes | read back, CLI |
| Status LED colour for each profile | yes | yes | yes | yes, CLI; sent and put back, GUI |
| Status LED brightness | no, always 100 % | yes | yes | no, only 100 % |

## Buttons

All five buttons that can be changed: left, right, middle and the two on the side.

| | Hub for web | `inzone` | `inzone-gui` | checked on a real mouse |
|---|---|---|---|---|
| Act as another mouse button | yes | yes | yes | rear side button, CLI, not saved |
| Send a key, also with modifiers | yes | yes | yes | rear side button, CLI, not saved |
| Send a media key | yes | yes | yes | mute, rear side button, CLI, not saved |
| Do nothing | yes | yes | yes | rear side button, CLI, not saved |
| Warn when no left click is left | yes | yes | yes | yes, CLI |
| Macros | no, only for the KBD-H75 keyboard | no | no | |

## Profiles

| | Hub for web | `inzone` | `inzone-gui` | checked on a real mouse |
|---|---|---|---|---|
| Switch between the four profiles | yes | yes | yes | yes, CLI |
| Rename a profile | yes | yes | yes | yes, CLI |
| Choose which ones the button on the bottom goes through | yes | yes | yes | CLI: the mouse reported the switch, the button was not tried |
| Save to onboard memory | yes | yes | yes | yes, both programs; the DPI outlasts switching off |
| Try a change without saving it | yes | yes | yes | yes, both programs, for the DPI |
| Export and import one profile as a file | yes | no | no | |
| Back up and restore all four profiles | no | yes | yes | yes, both programs |

A backup of this project is not a profile that Hub for web can import, nor the other
way round.

## Status and the rest

| | Hub for web | `inzone` | `inzone-gui` | checked on a real mouse |
|---|---|---|---|---|
| Battery level and charging | yes | yes | yes | yes, both programs |
| Follow the mouse live: profile, battery, dongle | yes | no | yes | charging and dongle, yes; profile, no |
| Firmware versions of mouse and dongle | yes | yes | yes | yes, both programs |
| Update the firmware | no | no | no | |
| Pair the dongle again | no | no | no | |
| Tie settings to a game or app (App Sync) | no | no | no | |
| Fnatic edition | yes | recognised | recognised | no |
| INZONE KBD-H75 keyboard | yes | no | no | |
| Languages | 17 | English | English | |
| Runs in | Chrome, Edge, Opera | Linux; macOS and Windows not checked with a mouse | the same | Linux only |

Firmware updates and App Sync are in INZONE Hub for Windows, says Sony. That program
also imports and exports profiles. For pairing we found nothing: not in the web
app's code, and not in Sony's help guide for the mouse. This project will not send
either, see [protocol.md](protocol.md#commands-the-cli-must-never-send).

## Only in this project

- No browser needed.
- A backup before every write, and a restore that checks the result.
- A preview of the bytes, with writes off until you allow them.
- Commands to use in scripts.
- **Test buttons** in the window, which shows the button you press.
- A simulated mouse, and logs of the traffic.

We found none of these in Hub for web.

## Sources

- The JavaScript and English texts of Hub for web, as served on 2026-12-26 (last
  changed 2026-04-24). [protocol.md](protocol.md) describes what it sends.
- Sony Japan's support article on
  [customising the Mouse-A](https://support.sony.jp/electronics/support/articles/00363760):
  the settings, import and export, the two tools, and that firmware updates and the
  link with games need the Windows program.
- Sony's help guide,
  [What you can do with "INZONE Hub"](https://helpguide.sony.net/mdr/2991/v1/en/contents/TP1002006136.html):
  the list for the Windows program.
