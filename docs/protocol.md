# INZONE Mouse-A HID protocol

This describes how Sony's INZONE Hub for web (inzone-hub-for-web.sony.net)
talks to the INZONE Mouse-A over WebHID, written from reading the site's
JavaScript on 2026-12-22. No Sony code is copied here.

Every statement below is one of:

- **Seen**: the web app's code does exactly this.
- **Real mouse**: watched on one Mouse-A, model Standard, firmware `1.1.1.0`
  for mouse and dongle, on Linux on 2026-12-26.
- **Inferred**: a reading of the code or the UI that has not been checked on a device.
- **Unknown**: not covered by the web app.

On that mouse, by cable and through the dongle, `get` 0, 1, 2, 4, 5, 6, 7 and 9
answered in the layouts below, `get` 3 through the dongle too, and every `set`
that `inzone` can send was acknowledged and did what the tables say, apart from
what [Single-value sets](#single-value-sets) describes. What is still open is
under [Gaps](#gaps-to-fill-on-a-real-device).

## Devices

| What | VID | PID | Status |
|---|---|---|---|
| Mouse-A on USB-C cable | `054c` | `0fae` | Seen |
| Mouse-A 2.4 GHz dongle (YY2994) | `054c` | `0faf` | Seen |
| INZONE KBD-H75 keyboard | `054c` | `0fb0` | Seen, out of scope |

The web app requests all three IDs and then keeps the HID interface whose
single top-level collection has exactly one input report and one output
report (Seen). Its usage page is not in the code. On Linux it is an interface of
its own, apart from the ones for the pointer, the keyboard and media keys (Real
mouse):

| What | interface | usage page | usage |
|---|---|---|---|
| Cable | 2 | `FF00` | `0001` |
| Dongle | 2 | `FF90` | `FF00` |

## Transport

- Requests are 64-byte **output reports with report ID 0** (no report ID)
  (Seen).
- Answers come back as 64-byte **input reports** (Seen). Feature reports are
  not used.
- One request at a time. The app waits 40 ms before each packet to the mouse,
  gives up on an answer after 1 s, and resends up to 3 times (Seen).
- An input report is the answer when its command and index bytes match the
  request; anything else is ignored, except notifications (Seen).
- An answer repeats the packet byte of its request, also in parts of a name and
  of a save (Real mouse). Whether a refusal does is Unknown.

## Frame

```
offset  size  field
0       1     command
1       1     index      (which value, see tables below)
2       1     packet     high nibble: profile 1..4, or 0 for device-wide
                         low nibble: part number in a multi-part message
3       1     data_len   0..60, in bytes except in parts of a profile name
4       60    data       zero padded
```

| command | value | direction |
|---|---|---|
| get | `0xA0` | host -> mouse, answer carries the data |
| set | `0x20` | host -> mouse, answer is an ack |
| notification | `0x99` | mouse -> host, unsolicited |

All Seen.

### Ack and refusal

- Accepted set: answer data is `EC AC` (`data_len` 2) (Seen).
- Refused request: answer data is `EC FA <code>` (`data_len` 3) (Seen).
  `<code>`: 0 command, 1 key, 2 index, 3 length, 4 data (Seen; the names are
  Sony's, the meaning of "key" is Unknown).

## Get requests (command `0xA0`)

A get carries no data (`data_len` 0). Per-profile reads put the profile in the
packet high nibble.

| index | name | profile? | answer data | Status |
|---|---|---|---|---|
| 0 | device information | no | 18 bytes, below | Seen |
| 1 | profile enable | no | 1 byte bitmask, bit 0 = profile 1 | Seen |
| 2 | profile name | yes | multi-part, below | Seen |
| 3 | wireless status | no | `CC` connected, `DD` not connected | Seen |
| 4 | battery | no | 0 low, 1 moderate, 2 good, 3 high (UI: 20/50/70/100 %) | Seen |
| 5 | profile function | yes | 10 bytes, below | Seen |
| 6 | button remap targets | yes | 15 bytes, 3 per button | Seen |
| 7 | button modes | yes | 5 bytes, 1 per button | Seen |
| 8 | button factory defaults | yes | 15 bytes, same layout as 6 | Seen |
| 9 | charge status | no | 0 not charging, 1 charging | Seen |

Wireless status only makes sense through the dongle (Inferred: the UI only
uses it when not on the cable). `CC` has been seen there; `DD` has not.

### Device information (get 0)

```
0..2   PID, little endian
2..4   VID, little endian
4..8   mouse firmware
8..12  USB dongle firmware
12..16 RF dongle firmware
16     active profile 1..4
17     model: 0 standard, 1 Fnatic edition
```

With the mouse switched off or on its cable, the dongle answers this request with
`data_len` 0. The bytes after it still name the dongle: PID and VID, zeros for the
mouse firmware, the two dongle firmwares, and 0 for the active profile. (Real
mouse.) What it answers to other requests in that state,
`get` 3 included, has not been seen.

Firmware versions print as the four bytes in reverse order, each in hex,
joined by dots (Seen). The UI labels model 1 as the "FNATIC model" (Seen).

### Profile function (get 5)

```
0     polling rate: 0=500 1=1000 2=2000 3=4000 4=8000 Hz
1     angle snap (Sony code: sensorSnap) 0/1
2     lift-off distance: 0 short, 1 middle, 2 long (UI: 0.7, 1 and 2 mm)
3..5  DPI: (dpi / 50) - 1, little endian u16; DPI is 100..30000 in steps of 50
5     motion sync 0/1
6     LED brightness 0..100 (Sony code: alpha)
7..10 LED red, green, blue
```

All Seen. The UI offers every polling rate in both modes, and says that on the
cable the mouse switches to 1000 Hz by itself when a higher one is set (Seen, not
measured). Through the dongle, a saved 4000 Hz reads back as such (Real mouse).
The web app has no control for the LED brightness: a new colour goes out with 100
(Seen).

### Buttons (get 6, 7, 8)

Button order everywhere: left, right, middle, side1, side2 (Seen). `side1` is the
rear side button, nearer the palm, and `side2` the front one (Real mouse).

The sixth button, on the bottom, is not remappable in the web app (Inferred from
the UI only listing five). A short press changes the profile. Held for about two
seconds with the cable out, it switches the mouse off, and held again, on (Real
mouse).

Mode byte (get 7): `FF` default, `00` off, `40` remapped (Seen).

Remap target, 3 bytes (get 6 and 8):

| byte 0 | meaning | bytes 1..3 |
|---|---|---|
| `FF` | none | `FF FF` |
| `00` | mouse button | button 1..5, `00` (see below) |
| `01` | keyboard key | modifier bitmask (bit 0 LCtrl, 1 LShift, 2 LAlt, 3 LGUI, 4 RCtrl, 5 RShift, 6 RAlt, 7 RGUI), HID keyboard usage |
| `02` | media key | HID consumer usage, little endian (`CD` play/pause, `B7` stop, `B6` previous, `B5` next, `E2` mute, `EA` volume down, `E9` volume up) |

All Seen. For a mouse button the web app sends `00` as the last byte, in set
button and in save profile, and ignores that byte when it reads a target (Seen).
What the mouse itself reports there is Unknown; an earlier version of this table
said `FF`.

### Profile name (get 2)

The mouse answers one request with several input reports (Seen):

- part 0: `data_len` 1, data[0] = name length in characters (max 64).
- parts 1..5: up to 15 characters each; `data_len` counts characters and each
  character sits in its own 4-byte slot as UTF-8, zero padded. A full part has
  `data_len` 15, not 60.

A set of the name has the same parts (Seen). The app sends nothing when the name
was left empty (Seen), so whether the mouse takes an empty one is Unknown.

## Notifications (command `0x99`)

| index | meaning | data |
|---|---|---|
| 0 | active profile changed | 1 byte, 1..4 |
| 1 | wireless status changed | 1 byte, non-zero = connected |
| 2 | charge status changed | as get 9 |
| 3 | battery changed | as get 4 |

All Seen. Through the dongle, wireless status came when the mouse was switched
off and on, and charge status when it was put on a charger (Real mouse).

## Set commands (command `0x20`)

`inzone set` and `inzone save` build these, except dongle pairing and firmware
update. Each answer is the `EC AC` ack.

| index | name | data | Status |
|---|---|---|---|
| 0 | switch active profile | 1 byte, 1..4 (packet nibble 0) | Seen |
| 1 | enable profiles | 1 byte bitmask | Seen |
| 2 | profile name | same parts as in the answer to get 2 | Seen |
| 3 | lift-off | 1 byte | Seen |
| 4 | dongle pairing | ? | Unknown: in the index table, never sent by the app |
| 5 | LED | 4 bytes: brightness, R, G, B | Seen |
| 6 | angle snap | 1 byte | Seen |
| 7 | DPI | 2 bytes, same encoding as above | Seen |
| 8 | motion sync | 1 byte | Seen |
| 9 | one button | 7 bytes: button 1..5, mode, 0, 0, then the 3-byte target | Seen |
| 16 (`0x10`) | polling rate | 1 byte code | Seen |
| 80 (`0x50`) | save profile | 3 parts, below | Seen |
| 110 (`0x6E`) | firmware update | ? | Unknown: in the index table, never sent by the app |

Per-profile sets put the profile in the packet high nibble (Seen).

The web app sends the single-value sets (3, 5..9, 16) while the user moves a
control, and sends **save profile** when the user presses Save (Seen).

### Single-value sets

What the mouse does with them (Real mouse, by cable; through the dongle, only a
polling rate and DPI were sent without a save):

- It acknowledges each of them, but `get` 5, 6 and 7 go on answering with what
  the last save profile stored. A program that builds a save from those answers
  has to fold in what it has just sent, and cannot learn about changes that were
  sent before it started.
- DPI (7) and buttons (9) of the profile in use work at once.
- A DPI set for a profile that is not in use leaves the cursor as it is.
- The LED (5) keeps its colour until the profile is saved.
- What lift-off (3), angle snap (6), motion sync (8) and polling rate (16) do
  before a save has not been measured. Saved, they show in `get`.
- Switching the mouse off and on brings back the saved DPI. Pulling the cable
  does not: the mouse goes on running on its battery.
- Active profile (0), enabled profiles (1) and names (2) show in `get` without a
  save. Whether they outlast switching the mouse off has not been checked.

A save profile of the profile in use is applied at once, not only stored, and
replaces what single-value sets had changed (Real mouse, through the dongle). With
1600 DPI stored, an unsaved 400 slowed the cursor down; a save profile holding the
stored 1600 put it back to 1600 at once. This was watched with the DPI only. The LED
also takes its new colour from a save, see above; that the other settings do the same
is Inferred.

Not known: whether an unsaved set for a profile that is not in use takes effect once
that profile is switched to, and whether settings other than the DPI leave the profile
in use alone too.

### Save profile

Save profile is three packets with part numbers 0, 1, 2 (Seen):

- part 0: the 10-byte profile function block
- part 1: the 5 button mode bytes
- part 2: the 15 bytes of button remap targets

Each part is acknowledged after about 21 ms, a single-value set after about 2 ms.

### Commands the CLI must never send

- `0x6E` firmware update and `0x04` dongle pairing: the web app has no code
  for them, so their payloads are unknown and a wrong one could brick the
  mouse or unpair the dongle. Firmware updates stay with Sony's tools.
- Any index not in the tables above.

## Gaps to fill on a real device

1. The interface on macOS and Windows: `inzone list`. On macOS it also decides
   whether Input Monitoring is needed, see [macos.md](macos.md).
2. What the web app shows for a profile that `inzone` wrote, and the other way
   round.
3. The button factory defaults (`get` 8), and what `get` 6 and 7 answer once a
   remapped button is saved. The remaps were only tried without a save. For a
   mouse button target, the last byte may be `00` or `FF`.
4. What a refusal looks like, its packet byte included. If it repeats that of the
   request like other answers do, comparing it would tell a late answer to an
   earlier request apart from the one being waited for, and the wait after a
   resend could go.
5. Whether the polling rate on the cable really stays at 1000 Hz.
6. Through the dongle with the mouse switched off, what comes back for anything
   but `get` 0.
7. The open questions at the end of
   [Single-value sets](#single-value-sets).

`inzone --log <file>` keeps the bytes of a run even when nothing can be decoded.
With the profile names changed to something harmless, such a log can be
committed and played back through `inzone_transport::recording::ReplayPort`, so
tests check the decoders against a real mouse. A name's characters are in the
answers to get 2, and its length in part 0.