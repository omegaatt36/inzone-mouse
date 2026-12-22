//! A pretend Mouse-A that answers frames the way the protocol doc says the
//! real one does.
//!
//! State is kept as raw wire bytes, not decoded values, so the fake does not
//! lean on the decoders it is used to test. Its answers follow
//! `docs/protocol.md`; until that is checked on a device, passing against the
//! fake proves the code matches the doc, not that it matches the mouse.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::time::Duration;

use inzone_core::frame::{Command, Frame, Packet, FRAME_LEN};
use inzone_core::ids::{self, Link};

use crate::{Mouse, Port, TransportError};

const NAK_INDEX: [u8; 3] = [0xec, 0xfa, 2];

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
        }
    }
}

/// A [`Port`] backed by [`FakeState`].
pub struct FakeMouse {
    state: RefCell<FakeState>,
    pending: RefCell<VecDeque<[u8; FRAME_LEN]>>,
    /// Every frame the host sent, oldest first.
    sent: RefCell<Vec<[u8; FRAME_LEN]>>,
}

impl FakeMouse {
    pub fn new(state: FakeState) -> Self {
        Self {
            state: RefCell::new(state),
            pending: RefCell::new(VecDeque::new()),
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

    pub fn sent(&self) -> Vec<[u8; FRAME_LEN]> {
        self.sent.borrow().clone()
    }

    fn answer(&self, request: &Frame) -> Vec<Frame> {
        let state = self.state.borrow();
        let reply = |data: Vec<u8>| Frame {
            command: request.command,
            index: request.index,
            packet: request.packet,
            data,
        };
        if request.command != Command::Get as u8 {
            // Set commands are not modelled yet; refuse them like an unknown
            // command so nothing pretends to have been written.
            return vec![reply(vec![0xec, 0xfa, 0])];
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
            (3, _) => vec![reply(vec![if state.wireless_connected {
                0xcc
            } else {
                0xdd
            }])],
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
    fn write(&self, frame: &[u8; FRAME_LEN]) -> Result<(), TransportError> {
        self.sent.borrow_mut().push(*frame);
        // A frame the fake cannot parse gets no answer, like a real device
        // ignoring garbage; the caller then times out.
        if let Ok(request) = Frame::decode(frame) {
            let mut pending = self.pending.borrow_mut();
            for f in self.answer(&request) {
                pending.push_back(f.encode()?);
            }
        }
        Ok(())
    }

    fn read(&self, _timeout: Duration) -> Result<Option<Vec<u8>>, TransportError> {
        Ok(self.pending.borrow_mut().pop_front().map(|f| f.to_vec()))
    }
}
