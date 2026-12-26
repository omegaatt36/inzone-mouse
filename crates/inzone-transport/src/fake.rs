//! A pretend Mouse-A that answers frames the way the protocol doc says the
//! real one does.
//!
//! State is kept as raw wire bytes, not decoded values, so the fake does not
//! lean on the decoders it is used to test. Its answers follow
//! `docs/protocol.md`, so passing against the fake proves that the code matches
//! the doc, not that it matches the mouse.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::time::Duration;

use inzone_core::frame::{Command, Frame, Packet, FRAME_LEN};
use inzone_core::ids::{self, Link};

use crate::{Mouse, Port, PortError};

const ACK: [u8; 2] = [0xec, 0xac];
const NAK_INDEX: [u8; 3] = [0xec, 0xfa, 2];
const NAK_LENGTH: [u8; 3] = [0xec, 0xfa, 3];
const NAK_DATA: [u8; 3] = [0xec, 0xfa, 4];

/// What a profile has in onboard memory, which is what `get` answers with.
#[derive(Debug, Clone)]
pub struct FakeProfile {
    /// The 10-byte profile function block (get 5).
    pub function: [u8; 10],
    /// Button modes (get 7).
    pub button_modes: [u8; 5],
    /// Remap targets (get 6).
    pub remap: [u8; 15],
    pub name: String,
}

/// The settings a profile works with, as far as they are known to differ from
/// onboard memory. `get` does not show them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Live {
    pub function: [u8; 10],
    pub button_modes: [u8; 5],
    pub remap: [u8; 15],
}

impl Live {
    fn of(profile: &FakeProfile) -> Self {
        Self {
            function: profile.function,
            button_modes: profile.button_modes,
            remap: profile.remap,
        }
    }
}

/// Something that goes wrong with one request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fault {
    /// The answer comes this long after the request.
    Late(Duration),
    /// The request is lost: it changes nothing and gets no answer.
    Lost,
    /// The mouse refuses the request with this NAK code.
    Refused(u8),
    /// This report comes instead of an answer.
    Garbage(Vec<u8>),
    /// The device goes away. Every call fails from here on.
    Unplugged,
}

#[derive(Debug, Clone)]
pub struct FakeState {
    pub link: Link,
    pub firmware: [u8; 4],
    pub dongle_firmware: [u8; 4],
    pub active_profile: u8,
    pub profile_enable: u8,
    pub battery: u8,
    pub charging: bool,
    /// Whether the dongle sees the mouse. Ignored on the cable.
    pub wireless_connected: bool,
    pub profiles: [FakeProfile; 4],
    /// Factory button targets (get 8), the same for every profile.
    pub button_defaults: [u8; 15],
    /// Push a battery notification ahead of every answer, to exercise the
    /// code that has to skip unsolicited frames.
    pub noisy: bool,
    /// Unsolicited notifications delivered when no reply is waiting.
    pub queued_notifications: VecDeque<Frame>,
    /// Profiles that got the last part of a save, in order.
    pub saved: Vec<u8>,
    /// Multi-part profile name write currently in progress: (profile, expected chars, buffer).
    pending_name: Option<(u8, u8, String)>,
    /// What happens to the next requests, one entry each; `None` lets one
    /// through. Requests after the last entry are answered normally.
    pub faults: VecDeque<Option<Fault>>,
}

impl FakeState {
    pub fn new(link: Link) -> Self {
        let defaults = [
            0x00, 1, 0xff, 0x00, 2, 0xff, 0x00, 3, 0xff, 0x00, 4, 0xff, 0x00, 5, 0xff,
        ];
        let profile = |dpi: u16, name: &str| {
            let [lo, hi] = (dpi / 50 - 1).to_le_bytes();
            FakeProfile {
                function: [1, 0, 0, lo, hi, 1, 100, 0xff, 0xff, 0xff],
                button_modes: [0xff; 5],
                remap: [0xff; 15],
                name: name.to_owned(),
            }
        };
        Self {
            link,
            firmware: [0x04, 0x03, 0x02, 0x01],
            dongle_firmware: [0x00, 0x00, 0x01, 0x00],
            active_profile: 1,
            profile_enable: 0b1111,
            battery: 2,
            charging: false,
            wireless_connected: true,
            profiles: [
                profile(800, "Fake 800"),
                profile(1600, "Fake 1600"),
                profile(3200, "日本語の名前はとても長いので二つに分かれます"),
                profile(400, ""),
            ],
            button_defaults: defaults,
            noisy: false,
            queued_notifications: VecDeque::new(),
            saved: Vec::new(),
            pending_name: None,
            faults: VecDeque::new(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[error("the fake mouse was unplugged")]
struct Unplugged;

/// A [`Port`] backed by [`FakeState`].
///
/// It runs on a clock of its own that only moves when a read waits, so a late
/// answer or a timeout takes no real time.
pub struct FakeMouse {
    state: RefCell<FakeState>,
    live: RefCell<[Live; 4]>,
    now: Cell<Duration>,
    /// Reports on their way to the host and when each arrives, soonest first.
    pending: RefCell<VecDeque<(Duration, Vec<u8>)>>,
    unplugged: Cell<bool>,
    /// Every frame the host sent, oldest first.
    sent: RefCell<Vec<[u8; FRAME_LEN]>>,
}

impl FakeMouse {
    pub fn new(state: FakeState) -> Self {
        Self {
            live: RefCell::new(state.profiles.each_ref().map(Live::of)),
            state: RefCell::new(state),
            now: Cell::new(Duration::ZERO),
            pending: RefCell::new(VecDeque::new()),
            unplugged: Cell::new(false),
            sent: RefCell::new(Vec::new()),
        }
    }

    /// A ready [`Mouse`] with no pause between requests.
    pub fn mouse(link: Link) -> Mouse<FakeMouse> {
        Self::mouse_with(FakeState::new(link))
    }

    pub fn mouse_with(state: FakeState) -> Mouse<FakeMouse> {
        let link = state.link;
        Mouse::new(Self::new(state), "fake", Some(link)).with_send_gap(Duration::ZERO)
    }

    pub fn state(&self) -> std::cell::Ref<'_, FakeState> {
        self.state.borrow()
    }

    /// What each profile works with, saved or not.
    pub fn live(&self) -> [Live; 4] {
        self.live.borrow().clone()
    }

    pub fn sent(&self) -> Vec<[u8; FRAME_LEN]> {
        self.sent.borrow().clone()
    }

    /// How long the host has waited so far, on the fake's own clock.
    pub fn clock(&self) -> Duration {
        self.now.get()
    }

    pub fn push_notification(&self, frame: Frame) {
        self.state
            .borrow_mut()
            .queued_notifications
            .push_back(frame);
    }

    fn check_plugged_in(&self) -> Result<(), PortError> {
        if self.unplugged.get() {
            return Err(Unplugged.into());
        }
        Ok(())
    }

    fn encoded_answers(&self, request: &Frame) -> Result<Vec<Vec<u8>>, PortError> {
        self.answer(request)
            .iter()
            .map(|f| Ok(f.encode_answer()?.to_vec()))
            .collect()
    }

    fn answer(&self, request: &Frame) -> Vec<Frame> {
        let state = self.state.borrow();
        let reply = |data: Vec<u8>| Frame {
            command: request.command,
            index: request.index,
            packet: request.packet,
            data,
        };
        if state.link == Link::Dongle && !state.wireless_connected {
            return match (request.command, request.index) {
                (0xa0, 0) => vec![reply(Vec::new())],
                (0xa0, 3) => vec![reply(vec![0xdd])],
                // What a real dongle says to the rest is not known. Silence is
                // the worst it can do, so nothing gets to rely on more.
                _ => Vec::new(),
            };
        }
        if request.command == Command::Set as u8 {
            drop(state);
            return vec![reply(self.apply_set(request))];
        }
        let profile = request.packet.profile();
        let per_profile = (1..=4)
            .contains(&profile)
            .then(|| &state.profiles[usize::from(profile - 1)]);
        let frames = match (request.index, per_profile) {
            (0, _) => {
                let (pid, dongle_fw) = match state.link {
                    Link::Wired => (ids::PID_WIRED, [0; 4]),
                    Link::Dongle => (ids::PID_DONGLE, state.dongle_firmware),
                };
                let mut d = Vec::with_capacity(18);
                d.extend(pid.to_le_bytes());
                d.extend(ids::SONY_VID.to_le_bytes());
                d.extend(state.firmware);
                d.extend(dongle_fw);
                d.extend(dongle_fw);
                d.extend([state.active_profile, 0]);
                vec![reply(d)]
            }
            (1, _) => vec![reply(vec![state.profile_enable])],
            (3, _) => vec![reply(vec![0xcc])],
            (4, _) => vec![reply(vec![state.battery])],
            (9, _) => vec![reply(vec![u8::from(state.charging)])],
            (2, Some(p)) => name_frames(request, &p.name),
            (5, Some(p)) => vec![reply(p.function.to_vec())],
            (6, Some(p)) => vec![reply(p.remap.to_vec())],
            (7, Some(p)) => vec![reply(p.button_modes.to_vec())],
            (8, Some(_)) => vec![reply(state.button_defaults.to_vec())],
            _ => vec![reply(NAK_INDEX.to_vec())],
        };

        let mut out = Vec::new();
        if state.noisy {
            out.push(Frame {
                command: Command::Notification as u8,
                index: 3,
                packet: Packet(0),
                data: vec![state.battery],
            });
        }
        out.extend(frames);
        out
    }
}

impl FakeMouse {
    /// Applies a set the way the doc describes and returns the answer data.
    ///
    /// A single set changes the live setting only, and one of the LED changes
    /// nothing. A save changes onboard memory and the LED. On a real mouse it
    /// makes the DPI of the profile in use live as well, and the other
    /// settings most likely too. The fake leaves that out, so that nothing
    /// gets to rely on it.
    fn apply_set(&self, request: &Frame) -> Vec<u8> {
        let mut state = self.state.borrow_mut();
        let d = request.data.as_slice();
        let profile = request.packet.profile();

        // Device-wide sets carry profile 0 in the packet byte.
        match (request.index, d) {
            (0x00, [p]) if (1..=4).contains(p) => {
                state.active_profile = *p;
                return ACK.to_vec();
            }
            (0x00, [_]) => return NAK_DATA.to_vec(),
            (0x01, [bits]) if *bits <= 0x0f => {
                state.profile_enable = *bits;
                return ACK.to_vec();
            }
            (0x00 | 0x01, _) => return NAK_LENGTH.to_vec(),
            _ => {}
        }

        if !(1..=4).contains(&profile) {
            return NAK_INDEX.to_vec();
        }
        if request.index == 0x02 {
            let part = request.packet.part();
            if part == 0 {
                let [len] = d else {
                    return NAK_LENGTH.to_vec();
                };
                if *len > 64 {
                    return NAK_DATA.to_vec();
                }
                if *len == 0 {
                    state.pending_name = None;
                    state.profiles[usize::from(profile - 1)].name.clear();
                    return ACK.to_vec();
                }
                state.pending_name = Some((profile, *len, String::new()));
                return ACK.to_vec();
            }
            if !(1..=5).contains(&part) || !d.len().is_multiple_of(4) {
                return NAK_LENGTH.to_vec();
            }
            let Some((target_profile, expected, mut buf)) = state.pending_name.take() else {
                return NAK_DATA.to_vec();
            };
            if target_profile != profile {
                return NAK_DATA.to_vec();
            }
            for slot in d.chunks(4) {
                let end = slot.iter().position(|&b| b == 0).unwrap_or(slot.len());
                let Ok(s) = std::str::from_utf8(&slot[..end]) else {
                    return NAK_DATA.to_vec();
                };
                buf.push_str(s);
            }
            let count = buf.chars().count();
            if count > usize::from(expected) {
                return NAK_DATA.to_vec();
            }
            if count == usize::from(expected) {
                state.profiles[usize::from(profile - 1)].name = buf;
            } else {
                state.pending_name = Some((target_profile, expected, buf));
            }
            return ACK.to_vec();
        }
        let i = usize::from(profile - 1);
        let p = &mut state.profiles[i];
        let live = &mut self.live.borrow_mut()[i];
        let ok = match (request.index, d) {
            (0x03, [v]) if *v <= 2 => {
                live.function[2] = *v;
                true
            }
            (0x05, [b, _, _, _]) if *b <= 100 => true,
            (0x06, [v]) if *v <= 1 => {
                live.function[1] = *v;
                true
            }
            (0x07, [lo, hi]) if valid_dpi(*lo, *hi) => {
                live.function[3..5].copy_from_slice(&[*lo, *hi]);
                true
            }
            (0x08, [v]) if *v <= 1 => {
                live.function[5] = *v;
                true
            }
            (0x10, [v]) if *v <= 4 => {
                live.function[0] = *v;
                true
            }
            (0x09, [b, mode, 0, 0, target @ ..])
                if (1..=5).contains(b) && valid_mode(*mode) && valid_target(target) =>
            {
                let i = usize::from(b - 1);
                live.button_modes[i] = *mode;
                live.remap[i * 3..i * 3 + 3].copy_from_slice(target);
                true
            }
            (0x50, _) => match (request.packet.part(), d.len()) {
                (0, 10) if valid_function(d) => {
                    p.function.copy_from_slice(d);
                    live.function[6..].copy_from_slice(&d[6..]);
                    true
                }
                (1, 5) if d.iter().all(|&m| valid_mode(m)) => {
                    p.button_modes.copy_from_slice(d);
                    true
                }
                (2, 15) if d.chunks(3).all(valid_target) => {
                    p.remap.copy_from_slice(d);
                    state.saved.push(profile);
                    true
                }
                (0, 10) | (1, 5) | (2, 15) => false,
                _ => return NAK_LENGTH.to_vec(),
            },
            (0x03 | 0x05..=0x10, _) => false,
            // Anything else, including dongle pairing (4) and firmware
            // update (0x6E), is refused.
            _ => return NAK_INDEX.to_vec(),
        };
        if ok {
            ACK.to_vec()
        } else {
            NAK_DATA.to_vec()
        }
    }
}

fn valid_function(function: &[u8]) -> bool {
    let [0..=4, 0..=1, 0..=2, lo, hi, 0..=1, 0..=100, _, _, _] = *function else {
        return false;
    };
    valid_dpi(lo, hi)
}

fn valid_dpi(lo: u8, hi: u8) -> bool {
    (1..=599).contains(&u16::from_le_bytes([lo, hi]))
}

fn valid_mode(mode: u8) -> bool {
    matches!(mode, 0xff | 0x00 | 0x40)
}

/// Takes only the target bytes that the web app sends, so that a test fails
/// when an encoder strays from the doc.
fn valid_target(target: &[u8]) -> bool {
    matches!(
        target,
        [0xff, 0xff, 0xff] | [0x00, 1..=5, 0x00] | [0x01, _, _] | [0x02, _, 0x00]
    )
}

/// The name answer: part 0 holds the length, then 15 characters per part,
/// each character in a zero-padded 4-byte slot.
fn name_frames(request: &Frame, name: &str) -> Vec<Frame> {
    let chars: Vec<char> = name.chars().collect();
    let profile = request.packet.profile();
    let frame = |part: u8, data: Vec<u8>| Frame {
        command: request.command,
        index: request.index,
        packet: Packet::new(profile, part),
        data,
    };
    let mut out = vec![frame(0, vec![chars.len() as u8])];
    for (i, chunk) in chars.chunks(15).enumerate() {
        let mut data = Vec::with_capacity(chunk.len() * 4);
        for c in chunk {
            let mut slot = [0u8; 4];
            c.encode_utf8(&mut slot);
            data.extend(slot);
        }
        out.push(frame(i as u8 + 1, data));
    }
    out
}

impl Port for FakeMouse {
    fn write(&self, frame: &[u8; FRAME_LEN]) -> Result<(), PortError> {
        let fault = self.state.borrow_mut().faults.pop_front().flatten();
        if fault == Some(Fault::Unplugged) {
            self.unplugged.set(true);
        }
        self.check_plugged_in()?;
        self.sent.borrow_mut().push(*frame);

        // A frame the fake cannot parse gets no answer, like a real device
        // ignoring garbage; the caller then times out.
        let Ok(request) = Frame::decode_request(frame) else {
            return Ok(());
        };
        let mut delay = Duration::ZERO;
        let answers = match fault {
            Some(Fault::Lost) => return Ok(()),
            Some(Fault::Garbage(report)) => vec![report],
            Some(Fault::Refused(code)) => vec![Frame {
                data: vec![0xec, 0xfa, code],
                ..request
            }
            .encode_answer()?
            .to_vec()],
            Some(Fault::Late(by)) => {
                delay = by;
                self.encoded_answers(&request)?
            }
            Some(Fault::Unplugged) | None => self.encoded_answers(&request)?,
        };
        let mut pending = self.pending.borrow_mut();
        // One request at a time: an answer never overtakes an earlier one.
        let earliest = pending.back().map_or(Duration::ZERO, |&(due, _)| due);
        let due = earliest.max(self.now.get() + delay);
        pending.extend(answers.into_iter().map(|a| (due, a)));
        Ok(())
    }

    fn read(&self, timeout: Duration) -> Result<Option<Vec<u8>>, PortError> {
        self.check_plugged_in()?;
        let give_up = self.now.get() + timeout;
        let mut pending = self.pending.borrow_mut();
        match pending.front() {
            Some(&(due, _)) if due <= give_up => {
                self.now.set(self.now.get().max(due));
                Ok(pending.pop_front().map(|(_, report)| report))
            }
            _ => {
                drop(pending);
                if let Some(notif) = self.state.borrow_mut().queued_notifications.pop_front() {
                    return Ok(Some(notif.encode_answer()?.to_vec()));
                }
                self.now.set(give_up);
                Ok(None)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use inzone_core::capture::decode_hex;

    use super::*;

    /// Sends the start of a frame, without its zero padding, and returns
    /// whether the fake took it. Refusing must change nothing.
    fn takes(mouse: &FakeMouse, request: &str) -> bool {
        let mut frame = [0; FRAME_LEN];
        let bytes = decode_hex(request).unwrap();
        frame[..bytes.len()].copy_from_slice(&bytes);
        let before = format!("{:?}", mouse.state().profiles);
        let switches = (mouse.state().active_profile, mouse.state().profile_enable);

        mouse.write(&frame).unwrap();
        let answer = mouse.read(Duration::ZERO).unwrap().unwrap();
        assert_eq!(answer[..3], frame[..3], "{request}");
        match answer[3..7] {
            [2, 0xec, 0xac, 0] => true,
            [3, 0xec, 0xfa, 1..=4] => {
                assert_eq!(format!("{:?}", mouse.state().profiles), before, "{request}");
                let now = (mouse.state().active_profile, mouse.state().profile_enable);
                assert_eq!(now, switches, "{request}");
                false
            }
            ref other => panic!("{request}: {other:02x?}"),
        }
    }

    /// Written by hand from the set table in `docs/protocol.md`. A fake that
    /// takes everything would hide a mistake in the encoders.
    #[test]
    fn it_takes_what_the_doc_describes_and_refuses_the_rest() {
        let name = |part: &str| format!("20 02 {part}");
        let taken = [
            "20 00 00 01 01",
            "20 00 00 01 04",
            "20 01 00 01 0f",
            "20 03 10 01 02",
            "20 05 10 04 64 ff ff ff",
            "20 06 10 01 01",
            "20 07 10 02 01 00",
            "20 07 10 02 57 02",
            "20 08 10 01 01",
            "20 10 10 01 04",
            "20 09 10 07 01 ff 00 00 ff ff ff",
            "20 09 10 07 05 00 00 00 ff ff ff",
            "20 09 10 07 05 40 00 00 00 05 00",
            "20 09 10 07 05 40 00 00 01 01 06",
            "20 09 10 07 05 40 00 00 02 cd 00",
            "20 50 10 0a 04 01 02 57 02 01 64 ff ff ff",
            "20 50 11 05 ff 00 40 ff ff",
            "20 50 12 0f ff ff ff ff ff ff 00 01 00 ff ff ff ff ff ff",
        ];
        let refused = [
            // Profile 0 and 5, and the mask of a fifth profile.
            "20 00 00 01 00",
            "20 00 00 01 05",
            "20 00 00 02 01 01",
            "20 01 00 01 10",
            "20 01 00 02 0f 00",
            // A setting without a profile, and in one that does not exist.
            "20 07 00 02 0f 00",
            "20 07 50 02 0f 00",
            // One past the last value, and the wrong length.
            "20 03 10 01 03",
            "20 05 10 04 65 ff ff ff",
            "20 05 10 03 64 ff ff",
            "20 06 10 01 02",
            "20 07 10 02 00 00",
            "20 07 10 02 58 02",
            "20 07 10 01 0f",
            "20 08 10 01 02",
            "20 10 10 01 05",
            // Buttons: number, mode, the two zeros, and each part of a target.
            "20 09 10 07 00 ff 00 00 ff ff ff",
            "20 09 10 07 06 ff 00 00 ff ff ff",
            "20 09 10 07 01 41 00 00 ff ff ff",
            "20 09 10 07 01 ff 01 00 ff ff ff",
            "20 09 10 07 01 40 00 00 00 06 00",
            "20 09 10 07 01 40 00 00 00 01 ff",
            "20 09 10 07 01 40 00 00 02 cd 01",
            "20 09 10 07 01 40 00 00 03 00 00",
            // Save: a fourth part, a short one, a bad mode and a bad target,
            // and each setting one past its last value.
            "20 50 13 01 00",
            "20 50 10 0a 05 00 00 0f 00 00 64 ff ff ff",
            "20 50 10 0a 00 02 00 0f 00 00 64 ff ff ff",
            "20 50 10 0a 00 00 03 0f 00 00 64 ff ff ff",
            "20 50 10 0a 00 00 00 58 02 00 64 ff ff ff",
            "20 50 10 0a 00 00 00 0f 00 02 64 ff ff ff",
            "20 50 10 0a 00 00 00 0f 00 00 65 ff ff ff",
            "20 50 10 09 04 01 02 57 02 01 64 ff ff",
            "20 50 11 05 ff 00 40 ff 01",
            "20 50 12 0f ff ff ff ff ff ff 00 09 00 ff ff ff ff ff ff",
            // Dongle pairing, firmware update, and one that is in no table.
            "20 04 00 01 01",
            "20 6e 00 01 01",
            "20 51 10 01 01",
        ];
        let mouse = FakeMouse::new(FakeState::new(Link::Wired));
        for request in taken {
            assert!(takes(&mouse, request), "{request}");
        }
        for request in refused {
            assert!(!takes(&mouse, request), "{request}");
        }

        // A name: its length, then that many characters.
        assert!(takes(&mouse, &name("10 01 40")));
        assert!(!takes(&mouse, &name("10 01 41")));
        assert!(!takes(&mouse, &name("10 02 01 00")));
        assert!(takes(&mouse, &name("10 01 02")));
        assert!(takes(&mouse, &name("11 02 41 00 00 00 e6 97 a5")));
        assert_eq!(mouse.state().profiles[0].name, "A日");
        // Characters with no length before them, more than announced, for
        // another profile, not UTF-8, and in a sixth part.
        assert!(!takes(&mouse, &name("11 01 41")));
        for part in ["11 02 41 00 00 00 41", "21 01 41", "11 01 ff", "16 01 41"] {
            assert!(takes(&mouse, &name("10 01 01")));
            assert!(!takes(&mouse, &name(part)), "{part}");
        }
        assert_eq!(mouse.state().profiles[0].name, "A日");
    }
}
