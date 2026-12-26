//! Talking to the mouse.
//!
//! [`Mouse`] runs the request/answer protocol over a [`Port`]. The port for a
//! real device lives in `inzone-hid`, so nothing here needs a HID library or
//! its system packages. [`fake::FakeMouse`] answers like the mouse, so the
//! programs and tests run without hardware.
//!
//! Writes are locked by default: [`Mouse::set`] refuses until
//! [`Mouse::allow_writes`] is called, because a wrong write changes the
//! onboard profiles and the set layouts have not been checked on a device.

pub mod fake;
pub mod recording;

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fmt;
use std::rc::Rc;
use std::thread;
use std::time::{Duration, Instant};

use inzone_core::backup::{Backup, SavedProfile};
use inzone_core::capture;
use inzone_core::frame::{Frame, FrameError, GetIndex, RejectedField, FRAME_LEN};
use inzone_core::ids::Link;
use inzone_core::profile::ProfileSettings;
use inzone_core::read::{self, ButtonMode, DecodeError, KeyAction, Notification};
use inzone_core::settings::ProfileSlot;
use inzone_core::write::{self, EncodeError};
use thiserror::Error;

/// Gap before each request. Sony's web app waits 40 ms between packets to the
/// mouse (5 ms for its keyboard); going faster has not been tested.
const SEND_GAP: Duration = Duration::from_millis(40);
/// How long to wait for an answer before sending again. Matches the web app.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(1);
const ATTEMPTS: u32 = 3;
/// How long an answer may still be on its way. A mouse that is slow rather
/// than deaf answers every copy of a request, so after sending one again the
/// next request waits until all answers are in or this long nothing came.
/// An answer later than this can pass for the answer to another request.
const LATEST_ANSWER: Duration = Duration::from_secs(3);
/// Most reports thrown away in one go, so that a device that never stops
/// sending cannot hold up a request forever. Linux queues 64 per open device.
const MAX_DISCARDED: usize = 64;

/// Why a [`Port`] could not carry a report. Each port has its own causes, so
/// they are boxed here.
pub type PortError = Box<dyn std::error::Error + Send + Sync>;

/// Reports that came while waiting for an answer but were none. When the
/// protocol is not what `docs/protocol.md` says, this is the only trace of what
/// the mouse sends instead. Notifications are not counted.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ignored {
    pub count: usize,
    pub first: Vec<u8>,
}

impl Ignored {
    fn add(&mut self, report: &[u8]) {
        if self.count == 0 {
            self.first = report.to_vec();
        }
        self.count += 1;
    }
}

impl fmt::Display for Ignored {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const SHOWN: usize = 16;
        if self.count == 0 {
            return Ok(());
        }
        let shown = &self.first[..self.first.len().min(SHOWN)];
        write!(
            f,
            "; ignored {} report(s) that were no answer, the first {} bytes long: {}{}",
            self.count,
            self.first.len(),
            capture::encode_hex(shown),
            if self.first.len() > SHOWN { " ..." } else { "" }
        )
    }
}

#[derive(Debug, Error)]
pub enum TransportError {
    #[error("write request: {0}")]
    Write(#[source] PortError),
    #[error("read response: {0}")]
    Read(#[source] PortError),
    #[error("no answer after {ATTEMPTS} attempts{0}")]
    Timeout(Ignored),
    #[error(
        "the dongle cannot see the mouse; it is switched off, out of range or on its USB cable"
    )]
    MouseNotSeen,
    #[error("mouse refused the request ({0:?} field)")]
    Rejected(RejectedField),
    #[error("encode request: {0}")]
    Frame(#[from] FrameError),
    #[error(
        "refusing to send command {command:#04x} with index {index:#04x}: not a known set request"
    )]
    UnknownSet { command: u8, index: u8 },
    #[error("writes are locked; pass --allow-write to send set commands")]
    WritesLocked,
    #[error("cannot disable the active profile {0}")]
    DisableActive(u8),
    #[error("cannot disable the last enabled profile")]
    DisableLast,
    #[error("mouse answered a set with {0:02x?} instead of an ack")]
    NotAcked(Vec<u8>),
    #[error(transparent)]
    Decode(#[from] DecodeError),
    #[error(transparent)]
    Encode(#[from] EncodeError),
}

/// A channel that carries 64-byte frames to and from the mouse.
pub trait Port {
    /// Sends one frame as an output report.
    fn write(&self, frame: &[u8; FRAME_LEN]) -> Result<(), PortError>;
    /// Waits up to `timeout` for one input report. `None` means nothing came.
    fn read(&self, timeout: Duration) -> Result<Option<Vec<u8>>, PortError>;
}

impl<P: Port + ?Sized> Port for Box<P> {
    fn write(&self, frame: &[u8; FRAME_LEN]) -> Result<(), PortError> {
        (**self).write(frame)
    }

    fn read(&self, timeout: Duration) -> Result<Option<Vec<u8>>, PortError> {
        (**self).read(timeout)
    }
}

impl<P: Port + ?Sized> Port for Rc<P> {
    fn write(&self, frame: &[u8; FRAME_LEN]) -> Result<(), PortError> {
        (**self).write(frame)
    }

    fn read(&self, timeout: Duration) -> Result<Option<Vec<u8>>, PortError> {
        (**self).read(timeout)
    }
}

/// A mouse whose port is picked at run time, real or fake.
pub type AnyMouse = Mouse<Box<dyn Port>>;

pub struct Mouse<P> {
    port: P,
    path: String,
    link: Option<Link>,
    send_gap: Duration,
    writes_allowed: bool,
    port_failed: Cell<bool>,
    notifications: RefCell<VecDeque<Notification>>,
}

impl<P: Port> Mouse<P> {
    pub fn new(port: P, path: impl Into<String>, link: Option<Link>) -> Self {
        Self {
            port,
            path: path.into(),
            link,
            send_gap: SEND_GAP,
            writes_allowed: false,
            port_failed: Cell::new(false),
            notifications: RefCell::new(VecDeque::new()),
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

    /// Swaps the port for one built from it, such as a recording one.
    pub fn map_port<Q: Port>(self, f: impl FnOnce(P) -> Q) -> Mouse<Q> {
        Mouse {
            port: f(self.port),
            path: self.path,
            link: self.link,
            send_gap: self.send_gap,
            writes_allowed: self.writes_allowed,
            port_failed: self.port_failed,
            notifications: self.notifications,
        }
    }

    pub fn boxed(self) -> AnyMouse
    where
        P: 'static,
    {
        self.map_port(|port| Box::new(port) as Box<dyn Port>)
    }

    /// Whether the port itself has failed, which is what unplugging looks
    /// like. The mouse then has to be opened again. A refusal or a missing
    /// answer does not count.
    pub fn port_failed(&self) -> bool {
        self.port_failed.get()
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn link(&self) -> Option<Link> {
        self.link
    }

    /// Only for tests: whoever has the port can write to the mouse without
    /// asking [`Mouse::set`].
    #[cfg(test)]
    fn port(&self) -> &P {
        &self.port
    }

    /// Sends one get request and returns its single answer's data.
    pub fn get(&self, index: GetIndex, profile: u8) -> Result<Vec<u8>, TransportError> {
        let mut frames = self.get_until(index, profile, |got| !got.is_empty())?;
        let data = frames.remove(0).data;
        // Every answer the mouse gives has data. One without comes from the
        // dongle, which has no mouse to ask.
        if data.is_empty() && self.link == Some(Link::Dongle) {
            return Err(TransportError::MouseNotSeen);
        }
        Ok(data)
    }

    /// Fails if this is a dongle that says it has no mouse. On the cable the
    /// mouse is there, so nothing is asked.
    ///
    /// Only device information has been seen answered in that state, so ask
    /// this before anything else. Any other trouble is left for the next
    /// request to run into.
    pub fn check_seen(&self) -> Result<(), TransportError> {
        if self.link == Some(Link::Dongle) {
            if let Err(TransportError::MouseNotSeen) = self.get(GetIndex::DeviceInformation, 0) {
                return Err(TransportError::MouseNotSeen);
            }
        }
        Ok(())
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
    ///
    /// Nothing is sent if any frame is not one of the known set requests.
    /// Every write goes through here, so this is what keeps dongle pairing and
    /// firmware update from ever reaching the mouse.
    pub fn set(&self, frames: &[Frame]) -> Result<(), TransportError> {
        if !self.writes_allowed {
            return Err(TransportError::WritesLocked);
        }
        if let Some(frame) = frames.iter().find(|f| !f.is_known_set()) {
            return Err(TransportError::UnknownSet {
                command: frame.command,
                index: frame.index,
            });
        }
        for frame in frames {
            let got = self.exchange(frame, |got| !got.is_empty())?;
            if !got[0].is_ack() {
                return Err(TransportError::NotAcked(got[0].data.clone()));
            }
        }
        Ok(())
    }

    /// Sends `request` until it is answered.
    ///
    /// An answer names its command and index but not which request it belongs
    /// to, so one left over from an earlier request would pass for the answer
    /// to a similar one, such as the next part of a save or the same setting
    /// of another profile. Whatever is still waiting or on its way is therefore
    /// thrown away, also after giving up.
    fn exchange(
        &self,
        request: &Frame,
        done: impl Fn(&[Frame]) -> bool,
    ) -> Result<Vec<Frame>, TransportError> {
        let encoded = request.encode()?;
        let mut ignored = Ignored::default();

        for attempt in 1..=ATTEMPTS {
            thread::sleep(self.send_gap);
            self.discard_waiting();
            self.port.write(&encoded).map_err(|err| {
                self.port_failed.set(true);
                TransportError::Write(err)
            })?;
            let Some(answer) = self.collect(request, &done, &mut ignored).transpose() else {
                continue;
            };
            // Every earlier copy may have an answer coming, as long as this one.
            let owed = match &answer {
                Ok(frames) => frames.len() * (attempt as usize - 1),
                Err(_) if attempt > 1 => usize::MAX,
                Err(_) => 0,
            };
            self.discard_late_answers(request, owed);
            return answer;
        }
        self.discard_late_answers(request, usize::MAX);
        Err(TransportError::Timeout(ignored))
    }

    /// Reads answers to one copy of `request` until `done`. `None` means that
    /// they did not come in time.
    fn collect(
        &self,
        request: &Frame,
        done: impl Fn(&[Frame]) -> bool,
        ignored: &mut Ignored,
    ) -> Result<Option<Vec<Frame>>, TransportError> {
        let mut got = Vec::new();
        let deadline = Instant::now() + ANSWER_TIMEOUT;
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            let raw = self.port.read(left).map_err(|err| {
                self.port_failed.set(true);
                TransportError::Read(err)
            })?;
            let Some(raw) = raw else {
                break;
            };
            // Skip anything that is not a valid frame, as the web app does.
            let Ok(frame) = Frame::decode(&raw) else {
                ignored.add(&raw);
                continue;
            };
            if !frame.answers(request) {
                if frame.is_notification() {
                    self.keep_notification(&frame);
                } else {
                    ignored.add(&raw);
                }
                continue;
            }
            if let Some(field) = frame.rejection() {
                return Err(TransportError::Rejected(field));
            }
            got.push(frame);
            if done(&got) {
                return Ok(Some(got));
            }
        }
        Ok(None)
    }

    /// Returns the next buffered notification, or waits up to `timeout` for
    /// one from the port.
    pub fn poll_notification(
        &self,
        timeout: Duration,
    ) -> Result<Option<Notification>, TransportError> {
        if let Some(notif) = self.notifications.borrow_mut().pop_front() {
            return Ok(Some(notif));
        }
        let raw = self.port.read(timeout).map_err(|err| {
            self.port_failed.set(true);
            TransportError::Read(err)
        })?;
        let Some(raw) = raw else {
            return Ok(None);
        };
        let Ok(frame) = Frame::decode(&raw) else {
            return Ok(None);
        };
        match read::notification(&frame) {
            Ok(notif) => Ok(notif),
            Err(_) => Ok(None),
        }
    }

    /// Throws away the reports that are there already, but keeps any `0x99`
    /// notification among them. A read error is left for the next request to
    /// run into.
    fn discard_waiting(&self) {
        for _ in 0..MAX_DISCARDED {
            let Ok(Some(raw)) = self.port.read(Duration::ZERO) else {
                return;
            };
            if let Ok(frame) = Frame::decode(&raw) {
                self.keep_notification(&frame);
            }
        }
    }

    /// Waits for `owed` more answers to `request` and throws them away. Stops
    /// waiting once none can be on its way any more.
    fn discard_late_answers(&self, request: &Frame, mut owed: usize) {
        for _ in 0..MAX_DISCARDED {
            if owed == 0 {
                return;
            }
            let Ok(Some(raw)) = self.port.read(LATEST_ANSWER) else {
                return;
            };
            let Ok(frame) = Frame::decode(&raw) else {
                continue;
            };
            if frame.answers(request) {
                owed -= 1;
            } else {
                self.keep_notification(&frame);
            }
        }
    }

    fn keep_notification(&self, frame: &Frame) {
        if let Ok(Some(notif)) = read::notification(frame) {
            self.notifications.borrow_mut().push_back(notif);
        }
    }

    pub fn buttons(
        &self,
        slot: ProfileSlot,
    ) -> Result<([ButtonMode; 5], [KeyAction; 5]), TransportError> {
        let p = slot.get();
        Ok((
            read::button_modes(&self.get(GetIndex::ButtonsType, p)?)?,
            read::key_actions(&self.get(GetIndex::ButtonsRedefinedKey, p)?)?,
        ))
    }

    pub fn settings(&self, slot: ProfileSlot) -> Result<ProfileSettings, TransportError> {
        let function = self.get(GetIndex::ProfileFunction, slot.get())?;
        let function = read::profile_function(&function)?;
        let (modes, targets) = self.buttons(slot)?;
        Ok(ProfileSettings {
            function,
            modes,
            targets,
        })
    }

    /// The request that turns one profile on or off. One byte holds the flags
    /// of all four, so the others are filled in with what the mouse reports now.
    pub fn profile_enable_frame(
        &self,
        slot: ProfileSlot,
        on: bool,
    ) -> Result<Frame, TransportError> {
        let info = read::device_info(&self.get(GetIndex::DeviceInformation, 0)?)?;
        if !on && info.current_profile == slot.get() {
            return Err(TransportError::DisableActive(slot.get()));
        }
        let mut enabled = read::profile_enable(&self.get(GetIndex::ProfileEnable, 0)?)?;
        enabled[usize::from(slot.get() - 1)] = on;
        if !enabled.contains(&true) {
            return Err(TransportError::DisableLast);
        }
        Ok(write::profile_enable(enabled))
    }

    /// The requests that store a profile in onboard memory the way the mouse
    /// reports it now, which is without changes that were sent and not saved.
    pub fn save_frames(&self, slot: ProfileSlot) -> Result<Vec<Frame>, TransportError> {
        self.save_frames_with(slot, &[])
    }

    /// The requests that store a profile in onboard memory, built from what
    /// the mouse reports now with `pending` single-setting frames folded in.
    pub fn save_frames_with(
        &self,
        slot: ProfileSlot,
        pending: &[Frame],
    ) -> Result<Vec<Frame>, TransportError> {
        let mut s = self.settings(slot)?;
        for frame in pending {
            s.apply_frame(slot, frame)?;
        }
        Ok(write::save_profile(
            slot,
            &s.function,
            &s.modes,
            &s.targets,
        )?)
    }

    /// Reads everything that a restore can put back.
    pub fn back_up(&self) -> Result<Backup, TransportError> {
        let info = read::device_info(&self.get(GetIndex::DeviceInformation, 0)?)?;
        let enabled = read::profile_enable(&self.get(GetIndex::ProfileEnable, 0)?)?;
        let mut profiles = Vec::new();
        for (slot, enabled) in ProfileSlot::all().zip(enabled) {
            let p = slot.get();
            profiles.push(SavedProfile {
                name: self.profile_name(p)?,
                enabled,
                function: self.get(GetIndex::ProfileFunction, p)?,
                button_types: self.get(GetIndex::ButtonsType, p)?,
                button_targets: self.get(GetIndex::ButtonsRedefinedKey, p)?,
            });
        }
        Ok(Backup {
            active: ProfileSlot::new(u32::from(info.current_profile)).map_err(DecodeError::from)?,
            profiles: profiles.try_into().expect("one for each slot"),
        })
    }

    /// Reads a profile name. The first answer (part 0) holds the length in
    /// characters; the name follows in parts 1.. of up to 15 characters each.
    pub fn profile_name(&self, profile: u8) -> Result<String, TransportError> {
        let last_part = |frames: &[Frame]| -> Option<usize> {
            let head = frames.iter().find(|f| f.packet.part() == 0)?;
            let len = usize::from(read::profile_name_len(&head.data).ok()?);
            Some(len.div_ceil(15))
        };
        // Counting frames is not enough: after a resend, parts of two answers
        // can come mixed.
        let mut frames = self.get_until(GetIndex::ProfileName, profile, |got| {
            last_part(got).is_some_and(|last| {
                (0..=last).all(|part| got.iter().any(|f| usize::from(f.packet.part()) == part))
            })
        })?;
        frames.sort_by_key(|f| f.packet.part());
        frames.dedup_by_key(|f| f.packet.part());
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
    use inzone_core::profile::ButtonChoice;
    use inzone_core::read::{self, BatteryLevel, Model};

    use proptest::prelude::*;

    use super::*;
    use crate::fake::{FakeMouse, FakeState, Fault};

    #[test]
    fn reads_device_info_over_the_fake() {
        let mouse = FakeMouse::mouse(Link::Dongle);
        let info = read::device_info(&mouse.get(GetIndex::DeviceInformation, 0).unwrap()).unwrap();
        assert_eq!(info.pid, inzone_core::ids::PID_DONGLE);
        assert_eq!(info.firmware.to_string(), "1.2.3.4");
        assert_eq!(info.model, Model::Standard);
    }

    /// The answer a real dongle gave with the mouse switched off (firmware
    /// 1.1.1.0): no data by its length byte, although some bytes follow.
    #[test]
    fn a_dongle_without_its_mouse_is_told_apart() {
        struct NoMouse(RefCell<Option<Vec<u8>>>);
        impl Port for NoMouse {
            fn write(&self, frame: &[u8; FRAME_LEN]) -> Result<(), PortError> {
                assert_eq!(frame[..4], [0xa0, 0, 0, 0]);
                let mut answer = vec![
                    0xa0, 0x00, 0x00, 0x00, 0xaf, 0x0f, 0x4c, 0x05, 0, 0, 0, 0, 0x00, 0x01, 0x01,
                    0x01, 0x00, 0x01, 0x01, 0x01,
                ];
                answer.resize(FRAME_LEN, 0);
                self.0.replace(Some(answer));
                Ok(())
            }
            fn read(&self, _: Duration) -> Result<Option<Vec<u8>>, PortError> {
                Ok(self.0.take())
            }
        }
        let on = |link| Mouse::new(NoMouse(RefCell::default()), "off", link);
        let mouse = on(Some(Link::Dongle)).with_send_gap(Duration::ZERO);
        assert!(matches!(
            mouse.get(GetIndex::DeviceInformation, 0),
            Err(TransportError::MouseNotSeen)
        ));
        assert!(matches!(
            mouse.check_seen(),
            Err(TransportError::MouseNotSeen)
        ));
        assert!(matches!(mouse.back_up(), Err(TransportError::MouseNotSeen)));
    }

    #[test]
    fn the_check_for_the_mouse_lets_everything_else_through() {
        let mouse = FakeMouse::mouse(Link::Dongle);
        mouse.check_seen().unwrap();
        // A refusal is no word about the mouse.
        let mut state = FakeState::new(Link::Dongle);
        state.faults = [Some(Fault::Refused(2))].into();
        FakeMouse::mouse_with(state).check_seen().unwrap();
        // The cable is not asked.
        let mouse = FakeMouse::mouse(Link::Wired);
        mouse.check_seen().unwrap();
        assert!(mouse.port().sent().is_empty());
    }

    #[test]
    fn a_restore_undoes_every_kind_of_write() {
        let mouse = FakeMouse::mouse(Link::Wired).allow_writes();
        let before = mouse.back_up().unwrap();
        let live = mouse.port().live();

        let slot = ProfileSlot::new(3).unwrap();
        let mut settings = mouse.settings(slot).unwrap();
        settings.function.led.red = 7;
        settings.function.motion_sync = false;
        settings.set_button(0, ButtonChoice::Off);
        settings.set_button(4, ButtonChoice::Remap(KeyAction::Media(0xcd)));
        let changes = settings.all_frames(slot).unwrap();
        mouse.set(&changes).unwrap();
        mouse
            .set(&mouse.save_frames_with(slot, &changes).unwrap())
            .unwrap();
        mouse
            .set(&write::profile_name(slot, "changed").unwrap())
            .unwrap();
        mouse.set(&[write::active_profile(slot)]).unwrap();
        let first = ProfileSlot::new(1).unwrap();
        let off = mouse.profile_enable_frame(first, false).unwrap();
        mouse.set(&[off]).unwrap();

        let changed = mouse.back_up().unwrap();
        assert_ne!(changed, before);
        mouse
            .set(&before.restore_frames(Some(&changed)).unwrap())
            .unwrap();
        assert_eq!(mouse.back_up().unwrap(), before);
        assert_eq!(mouse.port().live(), live);
        assert_eq!(mouse.port().state().saved, [3, 3]);
    }

    #[test]
    fn a_restore_needs_no_knowledge_of_what_the_mouse_holds() {
        let before = FakeMouse::mouse(Link::Wired).back_up().unwrap();
        let mut state = FakeState::new(Link::Wired);
        for p in &mut state.profiles {
            p.function[3] = 99;
            p.button_modes = [0; 5];
            p.name = "x".into();
        }
        state.active_profile = 4;
        state.profile_enable = 0b1000;
        let mouse = FakeMouse::mouse_with(state).allow_writes();
        mouse.set(&before.frames_from(None).unwrap()).unwrap();
        assert_eq!(mouse.back_up().unwrap(), before);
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
    fn only_the_documented_set_requests_reach_the_port() {
        // The set table in docs/protocol.md, without dongle pairing (0x04) and
        // firmware update (0x6e).
        let documented = [0, 1, 2, 3, 5, 6, 7, 8, 9, 0x10, 0x50];
        for command in [0x20, 0xa0, 0x99, 0x00] {
            for index in 0..=u8::MAX {
                let mouse = FakeMouse::mouse(Link::Wired).allow_writes();
                let frame = Frame {
                    command,
                    index,
                    packet: inzone_core::frame::Packet::new(1, 0),
                    data: vec![1],
                };
                let harmless = inzone_core::write::active_profile(
                    inzone_core::settings::ProfileSlot::new(1).unwrap(),
                );
                let result = mouse.set(&[frame.clone(), harmless.clone()]);
                if command == 0x20 && documented.contains(&index) {
                    assert!(!mouse.port().sent().is_empty(), "{index:#04x}");
                } else {
                    assert!(
                        matches!(result, Err(TransportError::UnknownSet { .. })),
                        "{command:#04x} {index:#04x}"
                    );
                    // Not even the good frames around it.
                    mouse.set(&[harmless, frame]).unwrap_err();
                    assert!(mouse.port().sent().is_empty(), "{index:#04x}");
                }
            }
        }
    }

    #[test]
    fn a_single_set_is_live_but_get_shows_what_is_saved() {
        use inzone_core::settings::{Dpi, ProfileSlot};
        use inzone_core::write;
        let mouse = FakeMouse::mouse(Link::Wired).allow_writes();
        let slot = ProfileSlot::new(2).unwrap();
        mouse
            .set(&[write::dpi(slot, Dpi::new(1200).unwrap())])
            .unwrap();
        let pf = read::profile_function(&mouse.get(GetIndex::ProfileFunction, 2).unwrap()).unwrap();
        assert_eq!(pf.dpi.get(), 1600);
        // 1200 DPI is 23.
        assert_eq!(mouse.port().live()[1].function[3..5], [23, 0]);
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

    fn faulty(faults: impl IntoIterator<Item = Option<Fault>>) -> Mouse<FakeMouse> {
        let mut state = FakeState::new(Link::Wired);
        state.faults = faults.into_iter().collect();
        FakeMouse::mouse_with(state).allow_writes()
    }

    /// Late enough that the request is sent again before the answer comes.
    const TOO_LATE: Fault = Fault::Late(Duration::from_millis(1400));

    #[test]
    fn a_late_answer_is_not_taken_for_the_next_one() {
        // The first answer misses its deadline, so profile 1 is asked for
        // twice and answered twice.
        let mouse = faulty([Some(TOO_LATE)]);
        assert_eq!(mouse.profile_name(1).unwrap(), "Fake 800");
        assert_eq!(mouse.profile_name(2).unwrap(), "Fake 1600");
        assert_eq!(mouse.profile_name(4).unwrap(), "");
    }

    #[test]
    fn a_mouse_that_is_always_late_still_gives_the_right_answers() {
        let mouse = faulty(vec![Some(TOO_LATE); 20]);
        assert_eq!(mouse.profile_name(1).unwrap(), "Fake 800");
        assert_eq!(mouse.profile_name(2).unwrap(), "Fake 1600");
    }

    #[test]
    fn a_refused_save_part_is_reported_after_a_late_ack() {
        let default = [read::ButtonMode::Default; 5];
        let pf = read::profile_function(&[1, 0, 0, 15, 0, 0, 80, 1, 2, 3]).unwrap();
        let frames = inzone_core::write::save_profile(
            inzone_core::settings::ProfileSlot::new(1).unwrap(),
            &pf,
            &default,
            &[read::KeyAction::None; 5],
        )
        .unwrap();
        // Part 0 twice, part 1, then part 2 refused.
        let mouse = faulty([Some(TOO_LATE), None, None, Some(Fault::Refused(4))]);
        assert!(matches!(
            mouse.set(&frames),
            Err(TransportError::Rejected(RejectedField::Data))
        ));
    }

    #[test]
    fn an_answer_after_giving_up_is_not_taken_for_the_next_one() {
        let lost = Some(Fault::Lost);
        let mouse = faulty([lost.clone(), lost, Some(TOO_LATE)]);
        assert!(mouse.get(GetIndex::ProfileFunction, 1).is_err());
        let data = mouse.get(GetIndex::ProfileFunction, 2).unwrap();
        assert_eq!(read::profile_function(&data).unwrap().dpi.get(), 1600);
    }

    /// Both answers are 1.4 s late: the second is in 2.4 s after the start,
    /// and there is nothing left to wait for.
    #[test]
    fn waiting_ends_with_the_last_answer() {
        let mouse = faulty([Some(TOO_LATE), Some(TOO_LATE)]);
        mouse.get(GetIndex::Battery, 0).unwrap();
        let took = mouse.port().clock();
        assert!(took < Duration::from_millis(2500), "{took:?}");
    }

    /// The first answer loses its last part, so the parts of two answers are
    /// read as one.
    #[test]
    fn a_name_whose_parts_came_twice_is_whole() {
        struct Parts(Cell<u8>, RefCell<VecDeque<Option<Vec<u8>>>>);
        impl Port for Parts {
            fn write(&self, _: &[u8; FRAME_LEN]) -> Result<(), PortError> {
                let part = |n: u8, c: u8| {
                    let len = [1, 15, 1][usize::from(n)];
                    let mut raw = vec![0; FRAME_LEN];
                    raw[..4].copy_from_slice(&[0xa0, 0x02, 0x10 + n, len]);
                    if n == 0 {
                        raw[4] = 16;
                    } else {
                        raw[4..]
                            .chunks_mut(4)
                            .take(len.into())
                            .for_each(|s| s[0] = c);
                    }
                    Some(raw)
                };
                let whole = [part(0, 0), part(1, b'a'), part(2, b'b')];
                let mut out = self.1.borrow_mut();
                self.0.set(self.0.get() + 1);
                if self.0.get() == 1 {
                    // Part 0, a pause, part 1, and no part 2.
                    let [head, first, _] = whole;
                    out.extend([head, None, first]);
                } else {
                    out.extend(whole);
                }
                Ok(())
            }
            fn read(&self, timeout: Duration) -> Result<Option<Vec<u8>>, PortError> {
                let mut out = self.1.borrow_mut();
                // What is on its way is not there yet.
                if timeout.is_zero() {
                    return Ok(None);
                }
                Ok(out.pop_front().flatten())
            }
        }
        let parts = Parts(Cell::new(0), RefCell::default());
        let mouse = Mouse::new(parts, "parts", None).with_send_gap(Duration::ZERO);
        assert_eq!(mouse.profile_name(1).unwrap(), "a".repeat(15) + "b");
    }

    fn fault() -> impl Strategy<Value = Option<Fault>> {
        let latest = LATEST_ANSWER.as_millis() as u64;
        prop_oneof![
            4 => Just(None),
            2 => (0..latest).prop_map(|ms| Some(Fault::Late(Duration::from_millis(ms)))),
            1 => Just(Some(Fault::Lost)),
            1 => Just(Some(Fault::Refused(4))),
            1 => prop::collection::vec(any::<u8>(), 0..=FRAME_LEN + 1)
                .prop_map(|raw| Some(Fault::Garbage(raw))),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(2000))]

        /// However late, lost, refused or garbled the answers are, one that is
        /// taken belongs to the request.
        #[test]
        fn a_read_gives_the_right_answer_or_none(
            faults in prop::collection::vec(fault(), 12),
            reads in prop::collection::vec((1..=4u8, any::<bool>()), 8),
        ) {
            let truth = FakeMouse::mouse(Link::Wired);
            let mouse = faulty(faults);
            for (p, name) in reads {
                if name {
                    if let Ok(name) = mouse.profile_name(p) {
                        prop_assert_eq!(name, truth.profile_name(p).unwrap());
                    }
                } else if let Ok(data) = mouse.get(GetIndex::ProfileFunction, p) {
                    prop_assert_eq!(data, truth.get(GetIndex::ProfileFunction, p).unwrap());
                }
            }
        }

        /// A save that reports success is on the mouse, all three parts.
        #[test]
        fn a_save_is_reported_done_only_if_it_is(
            faults in prop::collection::vec(fault(), 10),
        ) {
            let slot = ProfileSlot::new(2).unwrap();
            let function = read::profile_function(&[4, 1, 2, 99, 0, 0, 7, 1, 2, 3]).unwrap();
            let mut targets = [KeyAction::None; 5];
            targets[3] = KeyAction::Media(0xcd);
            let mut modes = [ButtonMode::Off; 5];
            modes[3] = ButtonMode::Remapped;
            let frames = write::save_profile(slot, &function, &modes, &targets).unwrap();
            let mouse = faulty(faults);
            if mouse.set(&frames).is_ok() {
                let state = mouse.port().state();
                let held = &state.profiles[1];
                prop_assert_eq!(held.function, [4, 1, 2, 99, 0, 0, 7, 1, 2, 3]);
                prop_assert_eq!(held.button_modes, [0, 0, 0, 0x40, 0]);
                prop_assert_eq!(&held.remap[9..12], &[2, 0xcd, 0]);
            }
        }
    }

    #[test]
    fn a_lost_request_is_sent_again() {
        let mouse = faulty([Some(Fault::Lost), Some(Fault::Lost)]);
        assert_eq!(mouse.get(GetIndex::Battery, 0).unwrap(), vec![2]);
        assert_eq!(mouse.port().sent().len(), 3);
    }

    #[test]
    fn it_gives_up_after_three_attempts() {
        let mouse = faulty(vec![Some(Fault::Lost); 3]);
        assert!(matches!(
            mouse.get(GetIndex::Battery, 0),
            Err(TransportError::Timeout(Ignored { count: 0, .. }))
        ));
        assert_eq!(mouse.port().sent().len(), 3);
        // The mouse is still usable afterwards.
        assert_eq!(mouse.get(GetIndex::Battery, 0).unwrap(), vec![2]);
    }

    #[test]
    fn a_report_that_is_no_frame_is_skipped() {
        let mouse = faulty([Some(Fault::Garbage(vec![0xa0, 4, 0, 1]))]);
        assert_eq!(mouse.get(GetIndex::Battery, 0).unwrap(), vec![2]);
        assert_eq!(mouse.port().sent().len(), 2);
    }

    #[test]
    fn a_timeout_shows_what_came_instead() {
        // What an answer looks like when the interface numbers its reports.
        let mut numbered = vec![0x01, 0xa0, 0x04, 0x00, 0x01, 0x02];
        numbered.resize(FRAME_LEN, 0);
        let mouse = faulty(vec![Some(Fault::Garbage(numbered)); 3]);
        let err = mouse.get(GetIndex::Battery, 0).unwrap_err().to_string();
        assert!(err.contains("ignored 3 report(s)"), "{err}");
        assert!(err.contains("64 bytes long: 01 a0 04 00 01 02"), "{err}");
    }

    #[test]
    fn unplugging_is_an_error_at_once() {
        let mouse = faulty([None, Some(Fault::Unplugged)]);
        mouse.get(GetIndex::Battery, 0).unwrap();
        assert!(!mouse.port_failed());
        assert!(matches!(
            mouse.get(GetIndex::Battery, 0),
            Err(TransportError::Write(_))
        ));
        assert!(mouse.port_failed());
        assert_eq!(mouse.port().sent().len(), 1);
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

    #[test]
    fn turning_a_profile_off_keeps_the_other_flags() {
        let slot = |n| ProfileSlot::new(n).unwrap();
        let mut state = FakeState::new(Link::Wired);
        state.profile_enable = 0b0111;
        let mouse = FakeMouse::mouse_with(state);
        let frame = mouse.profile_enable_frame(slot(2), false).unwrap();
        assert_eq!(frame.data, [0b0101]);
        assert!(matches!(
            mouse.profile_enable_frame(slot(1), false),
            Err(TransportError::DisableActive(1))
        ));

        let mut state = FakeState::new(Link::Wired);
        state.profile_enable = 0b0010;
        let mouse = FakeMouse::mouse_with(state);
        assert!(matches!(
            mouse.profile_enable_frame(slot(2), false),
            Err(TransportError::DisableLast)
        ));
    }

    /// The bytes are written by hand from `docs/protocol.md`, since the fake
    /// shares the encoder with the code that reads its answers.
    #[test]
    fn a_name_is_read_from_the_bytes_the_doc_describes() {
        struct Doc(RefCell<VecDeque<Vec<u8>>>);
        impl Port for Doc {
            fn write(&self, _: &[u8; FRAME_LEN]) -> Result<(), PortError> {
                let mut head = vec![0; FRAME_LEN];
                head[..5].copy_from_slice(&[0xa0, 0x02, 0x10, 1, 3]);
                let mut part = vec![0; FRAME_LEN];
                part[..13]
                    .copy_from_slice(&[0xa0, 0x02, 0x11, 3, b'F', 0, 0, 0, b'P', 0, 0, 0, b'S']);
                self.0.borrow_mut().extend([head, part]);
                Ok(())
            }
            fn read(&self, _: Duration) -> Result<Option<Vec<u8>>, PortError> {
                Ok(self.0.borrow_mut().pop_front())
            }
        }
        let mouse = Mouse::new(Doc(RefCell::default()), "doc", None).with_send_gap(Duration::ZERO);
        assert_eq!(mouse.profile_name(1).unwrap(), "FPS");
    }

    #[test]
    fn profile_name_and_enable_round_trip() {
        use inzone_core::settings::ProfileSlot;
        use inzone_core::write;

        let mouse = FakeMouse::mouse(Link::Wired).allow_writes();
        let slot = ProfileSlot::new(2).unwrap();
        let long = "日本語の名前はとても長いので二つに分かれます";
        mouse
            .set(&write::profile_name(slot, long).unwrap())
            .unwrap();
        assert_eq!(mouse.profile_name(2).unwrap(), long);

        mouse.set(&write::profile_name(slot, "").unwrap()).unwrap();
        assert_eq!(mouse.profile_name(2).unwrap(), "");

        let flags = [true, false, true, true];
        mouse.set(&[write::profile_enable(flags)]).unwrap();
        assert_eq!(
            read::profile_enable(&mouse.get(GetIndex::ProfileEnable, 0).unwrap()).unwrap(),
            flags
        );
    }

    #[test]
    fn notifications_are_captured_during_requests_and_when_idle() {
        use inzone_core::frame::{Command, Packet};
        use inzone_core::settings::ProfileSlot;

        let mut state = FakeState::new(Link::Dongle);
        state.noisy = true;
        state.battery = 1;
        state.queued_notifications.push_back(Frame {
            command: Command::Notification as u8,
            index: 0,
            packet: Packet(0),
            data: vec![3],
        });
        let mouse = FakeMouse::mouse_with(state);
        mouse.get(GetIndex::ProfileFunction, 1).unwrap();
        mouse.port().push_notification(Frame {
            command: Command::Notification as u8,
            index: 2,
            packet: Packet(0),
            data: vec![1],
        });
        assert_eq!(
            mouse.poll_notification(Duration::ZERO).unwrap(),
            Some(Notification::ActiveProfile(ProfileSlot::new(3).unwrap()))
        );
        assert_eq!(
            mouse.poll_notification(Duration::ZERO).unwrap(),
            Some(Notification::Battery(read::BatteryLevel::Moderate))
        );
        assert_eq!(
            mouse.poll_notification(Duration::ZERO).unwrap(),
            Some(Notification::Charging(true))
        );
        assert_eq!(mouse.poll_notification(Duration::ZERO).unwrap(), None);
    }
}
