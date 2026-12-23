//! Talking to the mouse.
//!
//! [`Mouse`] runs the request/answer protocol over a [`Port`]. Two ports
//! exist: [`hid::HidPort`] for a real device through hidapi, and
//! [`fake::FakeMouse`], which answers like the mouse so the CLI and tests run
//! without hardware.
//!
//! Writes are locked by default: [`Mouse::set`] refuses until
//! [`Mouse::allow_writes`] is called, because a wrong write changes the
//! onboard profiles and the set layouts have not been checked on a device.

pub mod fake;
pub mod hid;

use std::thread;
use std::time::{Duration, Instant};

use hidapi::HidError;
use inzone_core::frame::{Frame, FrameError, GetIndex, RejectedField, FRAME_LEN};
use inzone_core::ids::Link;
use inzone_core::read::{self, DecodeError};
use thiserror::Error;

pub use hid::{DeviceInfo, Hid};

/// Gap before each request. Sony's web app waits 40 ms between packets to the
/// mouse (5 ms for its keyboard); going faster has not been tested.
const SEND_GAP: Duration = Duration::from_millis(40);
/// How long to wait for an answer before sending again. Matches the web app.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(1);
const ATTEMPTS: u32 = 3;

#[derive(Debug, Error)]
pub enum TransportError {
    #[error("start hidapi: {0}")]
    Init(#[source] HidError),
    #[error("open {path}: {source}")]
    Open {
        path: String,
        #[source]
        source: HidError,
    },
    #[error("read report descriptor of {path}: {source}")]
    Descriptor {
        path: String,
        #[source]
        source: HidError,
    },
    #[error("no INZONE Mouse-A configuration interface found (is the mouse or its dongle plugged in? `inzone list` shows what the system sees)")]
    NotFound,
    #[error("more than one Mouse-A interface matches; pick one with --path: {0:?}")]
    Ambiguous(Vec<String>),
    #[error("write request: {0}")]
    Write(#[source] HidError),
    #[error("read response: {0}")]
    Read(#[source] HidError),
    #[error("no answer after {ATTEMPTS} attempts")]
    Timeout,
    #[error("mouse refused the request ({0:?} field)")]
    Rejected(RejectedField),
    #[error("encode request: {0}")]
    Frame(#[from] FrameError),
    #[error("writes are locked; pass --allow-write to send set commands")]
    WritesLocked,
    #[error("mouse answered a set with {0:02x?} instead of an ack")]
    NotAcked(Vec<u8>),
    #[error("decode answer: {0}")]
    Decode(#[from] DecodeError),
}

/// A channel that carries 64-byte frames to and from the mouse.
pub trait Port {
    /// Sends one frame as an output report.
    fn write(&self, frame: &[u8; FRAME_LEN]) -> Result<(), TransportError>;
    /// Waits up to `timeout` for one input report. `None` means nothing came.
    fn read(&self, timeout: Duration) -> Result<Option<Vec<u8>>, TransportError>;
}

pub struct Mouse<P> {
    port: P,
    path: String,
    link: Option<Link>,
    send_gap: Duration,
    writes_allowed: bool,
}

impl<P: Port> Mouse<P> {
    pub fn new(port: P, path: impl Into<String>, link: Option<Link>) -> Self {
        Self {
            port,
            path: path.into(),
            link,
            send_gap: SEND_GAP,
            writes_allowed: false,
        }
    }

    /// Sets the pause before each request. Only tests and the fake device
    /// should go below the default.
    pub fn with_send_gap(mut self, gap: Duration) -> Self {
        self.send_gap = gap;
        self
    }

    /// Unlocks [`Mouse::set`].
    pub fn allow_writes(mut self) -> Self {
        self.writes_allowed = true;
        self
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn link(&self) -> Option<Link> {
        self.link
    }

    pub fn port(&self) -> &P {
        &self.port
    }

    /// Sends one get request and returns its single answer's data.
    pub fn get(&self, index: GetIndex, profile: u8) -> Result<Vec<u8>, TransportError> {
        let mut frames = self.get_until(index, profile, |got| !got.is_empty())?;
        Ok(frames.remove(0).data)
    }

    /// Sends one get request and collects answers until `done` says the set is
    /// complete. Some answers span several frames (profile names), told apart
    /// by the low nibble of the packet byte.
    pub fn get_until(
        &self,
        index: GetIndex,
        profile: u8,
        done: impl Fn(&[Frame]) -> bool,
    ) -> Result<Vec<Frame>, TransportError> {
        self.exchange(&Frame::get(index, profile), done)
    }

    /// Sends set frames one at a time, each waiting for its ack. Stops at the
    /// first refusal, so a multi-part save never runs past a part the mouse
    /// rejected.
    pub fn set(&self, frames: &[Frame]) -> Result<(), TransportError> {
        if !self.writes_allowed {
            return Err(TransportError::WritesLocked);
        }
        for frame in frames {
            let got = self.exchange(frame, |got| !got.is_empty())?;
            if !got[0].is_ack() {
                return Err(TransportError::NotAcked(got[0].data.clone()));
            }
        }
        Ok(())
    }

    fn exchange(
        &self,
        request: &Frame,
        done: impl Fn(&[Frame]) -> bool,
    ) -> Result<Vec<Frame>, TransportError> {
        let encoded = request.encode()?;

        for _ in 0..ATTEMPTS {
            thread::sleep(self.send_gap);
            self.port.write(&encoded)?;
            let mut got = Vec::new();
            let deadline = Instant::now() + ANSWER_TIMEOUT;
            while let Some(left) = deadline.checked_duration_since(Instant::now()) {
                let Some(raw) = self.port.read(left)? else {
                    break;
                };
                // Skip anything that is not a valid frame, as the web app does.
                let Ok(frame) = Frame::decode(&raw) else {
                    continue;
                };
                if !frame.answers(request) {
                    continue;
                }
                if let Some(field) = frame.rejection() {
                    return Err(TransportError::Rejected(field));
                }
                got.push(frame);
                if done(&got) {
                    return Ok(got);
                }
            }
        }
        Err(TransportError::Timeout)
    }

    /// Reads a profile name. The first answer (part 0) holds the length in
    /// characters; the name follows in parts 1.. of up to 15 characters each.
    pub fn profile_name(&self, profile: u8) -> Result<String, TransportError> {
        let expected = |frames: &[Frame]| -> Option<usize> {
            let head = frames.iter().find(|f| f.packet.part() == 0)?;
            let len = usize::from(read::profile_name_len(&head.data).ok()?);
            Some(1 + len.div_ceil(15))
        };
        let mut frames = self.get_until(GetIndex::ProfileName, profile, |got| {
            expected(got).is_some_and(|want| got.len() >= want)
        })?;
        frames.sort_by_key(|f| f.packet.part());
        let mut name = String::new();
        for f in frames.iter().filter(|f| f.packet.part() > 0) {
            name.push_str(&read::profile_name_chunk(&f.data)?);
        }
        Ok(name)
    }
}

#[cfg(test)]
mod tests {
    use inzone_core::frame::GetIndex;
    use inzone_core::read::{self, BatteryLevel, Model};

    use super::*;
    use crate::fake::{FakeMouse, FakeState};

    #[test]
    fn reads_device_info_over_the_fake() {
        let mouse = FakeMouse::mouse(Link::Dongle);
        let info = read::device_info(&mouse.get(GetIndex::DeviceInformation, 0).unwrap()).unwrap();
        assert_eq!(info.pid, inzone_core::ids::PID_DONGLE);
        assert_eq!(info.firmware.to_string(), "1.2.3.4");
        assert_eq!(info.model, Model::Standard);
    }

    #[test]
    fn get_request_bytes_match_the_doc() {
        let mouse = FakeMouse::mouse(Link::Wired);
        mouse.get(GetIndex::ProfileFunction, 3).unwrap();
        let sent = mouse.port().sent();
        assert_eq!(sent.len(), 1);
        assert_eq!(&sent[0][..4], &[0xa0, 0x05, 0x30, 0x00]);
    }

    #[test]
    fn skips_notifications_before_the_answer() {
        let mut state = FakeState::new(Link::Dongle);
        state.noisy = true;
        state.battery = 3;
        let mouse = FakeMouse::mouse_with(state);
        let data = mouse.get(GetIndex::ProfileFunction, 2).unwrap();
        assert_eq!(read::profile_function(&data).unwrap().dpi.get(), 1600);
        assert_eq!(
            read::battery(&mouse.get(GetIndex::Battery, 0).unwrap()).unwrap(),
            BatteryLevel::High
        );
    }

    #[test]
    fn refusal_becomes_an_error() {
        let mouse = FakeMouse::mouse(Link::Wired);
        // Profile function needs a profile; 0 is refused.
        let err = mouse.get(GetIndex::ProfileFunction, 0).unwrap_err();
        assert!(matches!(
            err,
            TransportError::Rejected(RejectedField::Index)
        ));
    }

    #[test]
    fn profile_names_join_parts() {
        let mouse = FakeMouse::mouse(Link::Wired);
        assert_eq!(mouse.profile_name(1).unwrap(), "Fake 800");
        assert_eq!(mouse.profile_name(4).unwrap(), "");
        let long = mouse.profile_name(3).unwrap();
        assert_eq!(long, "日本語の名前はとても長いので二つに分かれます");
        assert!(long.chars().count() > 15);
    }

    #[test]
    fn writes_are_locked_by_default() {
        use inzone_core::settings::{Dpi, ProfileSlot};
        use inzone_core::write;
        let mouse = FakeMouse::mouse(Link::Wired);
        let frame = write::dpi(ProfileSlot::new(1).unwrap(), Dpi::new(1200).unwrap());
        assert!(matches!(
            mouse.set(&[frame]),
            Err(TransportError::WritesLocked)
        ));
        assert!(mouse.port().sent().is_empty());
    }

    #[test]
    fn set_then_get_reads_back() {
        use inzone_core::settings::{Dpi, ProfileSlot};
        use inzone_core::write;
        let mouse = FakeMouse::mouse(Link::Wired).allow_writes();
        let slot = ProfileSlot::new(2).unwrap();
        mouse
            .set(&[write::dpi(slot, Dpi::new(1200).unwrap())])
            .unwrap();
        let pf = read::profile_function(&mouse.get(GetIndex::ProfileFunction, 2).unwrap()).unwrap();
        assert_eq!(pf.dpi.get(), 1200);
    }

    #[test]
    fn save_sends_three_acked_parts() {
        use inzone_core::read::{ButtonMode, KeyAction};
        use inzone_core::settings::ProfileSlot;
        use inzone_core::write;
        let mut state = FakeState::new(Link::Dongle);
        state.noisy = true;
        let mouse = FakeMouse::mouse_with(state).allow_writes();
        let pf = read::profile_function(&mouse.get(GetIndex::ProfileFunction, 1).unwrap()).unwrap();
        let modes = [
            ButtonMode::Default,
            ButtonMode::Default,
            ButtonMode::Off,
            ButtonMode::Default,
            ButtonMode::Remapped,
        ];
        let targets = [KeyAction::None; 4]
            .into_iter()
            .chain([KeyAction::Media(0xcd)])
            .collect::<Vec<_>>();
        let frames = write::save_profile(
            ProfileSlot::new(1).unwrap(),
            &pf,
            &modes,
            &targets.try_into().unwrap(),
        )
        .unwrap();
        mouse.set(&frames).unwrap();
        assert_eq!(mouse.port().state().saved, vec![1]);
        let back = read::button_modes(&mouse.get(GetIndex::ButtonsType, 1).unwrap()).unwrap();
        assert_eq!(back, modes);
    }

    #[test]
    fn refused_set_is_reported() {
        let mouse = FakeMouse::mouse(Link::Wired).allow_writes();
        // Active profile 7 does not exist; the fake refuses it as bad data.
        let frame = Frame::set(
            inzone_core::frame::SetIndex::ActiveProfile,
            inzone_core::frame::Packet(0),
            vec![7],
        );
        assert!(matches!(
            mouse.set(&[frame]),
            Err(TransportError::Rejected(RejectedField::Data))
        ));
    }
}
