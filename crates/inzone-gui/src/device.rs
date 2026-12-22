//! The mouse, behind a worker thread.
//!
//! The device is opened on, and only ever touched from, one thread of its
//! own. Requests are serialized there the way the protocol needs them, the UI
//! thread never blocks on the 40 ms send gap, and the transport types do not
//! have to be `Send` (the fake keeps its state in a `RefCell`).

use std::sync::mpsc;
use std::thread;

use anyhow::{anyhow, Context as _, Result};
use inzone_core::frame::{Frame, GetIndex};
use inzone_core::ids::Link;
use inzone_core::read;
use inzone_core::settings::ProfileSlot;
use inzone_core::write;
use inzone_transport::fake::FakeMouse;
use inzone_transport::hid::HidPort;
use inzone_transport::{Hid, Mouse, Port};

use crate::model::{Power, ProfileSettings, ProfileSummary, Snapshot};

/// Where the worker gets its mouse from.
#[derive(Debug, Clone)]
pub enum Source {
    Fake(Link),
    Hid { path: Option<String> },
}

/// The calls the window needs, so it can take either kind of mouse.
pub trait Device {
    fn path(&self) -> &str;
    fn link(&self) -> Option<Link>;
    fn get(&self, index: GetIndex, profile: u8) -> Result<Vec<u8>>;
    fn profile_name(&self, profile: u8) -> Result<String>;
    fn set(&self, frames: &[Frame]) -> Result<()>;
}

impl<P: Port> Device for Mouse<P> {
    fn path(&self) -> &str {
        Mouse::path(self)
    }
    fn link(&self) -> Option<Link> {
        Mouse::link(self)
    }
    fn get(&self, index: GetIndex, profile: u8) -> Result<Vec<u8>> {
        Ok(Mouse::get(self, index, profile)?)
    }
    fn profile_name(&self, profile: u8) -> Result<String> {
        Ok(Mouse::profile_name(self, profile)?)
    }
    fn set(&self, frames: &[Frame]) -> Result<()> {
        Ok(Mouse::set(self, frames)?)
    }
}

type Job = Box<dyn FnOnce(&dyn Device) + Send>;

/// A handle to the worker. Cheap to clone; the worker stops when the last
/// handle is dropped.
#[derive(Clone)]
pub struct DeviceHandle {
    jobs: mpsc::Sender<Job>,
    writes_allowed: bool,
}

impl DeviceHandle {
    /// Starts the worker. Opening the device happens on the worker, so a
    /// missing mouse shows up as an error on each call, not here.
    pub fn spawn(source: Source, allow_writes: bool) -> Self {
        let (jobs, inbox) = mpsc::channel::<Job>();
        thread::Builder::new()
            .name("inzone-device".into())
            .spawn(move || run_worker(source, allow_writes, inbox))
            .expect("spawn device thread");
        Self {
            jobs,
            writes_allowed: allow_writes,
        }
    }

    pub fn writes_allowed(&self) -> bool {
        self.writes_allowed
    }

    /// Runs `f` on the worker and blocks until it answers. Call it from a
    /// background task, never from the UI thread.
    pub fn call<R: Send + 'static>(
        &self,
        f: impl FnOnce(&dyn Device) -> Result<R> + Send + 'static,
    ) -> Result<R> {
        let (reply, answer) = mpsc::sync_channel(1);
        self.jobs
            .send(Box::new(move |device| {
                // The caller may have gone away; nothing to do then.
                let _ = reply.send(f(device));
            }))
            .map_err(|_| anyhow!("device thread has stopped"))?;
        answer
            .recv()
            .map_err(|_| anyhow!("device thread stopped before answering"))?
    }
}

fn run_worker(source: Source, allow_writes: bool, inbox: mpsc::Receiver<Job>) {
    fn unlock<P: Port>(m: Mouse<P>, allow: bool) -> Mouse<P> {
        if allow {
            m.allow_writes()
        } else {
            m
        }
    }

    match source {
        Source::Fake(link) => {
            let mouse = unlock(FakeMouse::mouse(link), allow_writes);
            for job in inbox {
                job(&mouse);
            }
        }
        Source::Hid { path } => {
            // Opened on first use and retried after a failure, so "Try again"
            // picks up a mouse plugged in after start-up.
            let mut mouse: Option<Mouse<HidPort>> = None;
            for job in inbox {
                if mouse.is_none() {
                    match Hid::new().and_then(|hid| hid.open_mouse(path.as_deref())) {
                        Ok(m) => mouse = Some(unlock(m, allow_writes)),
                        Err(err) => {
                            job(&Unavailable(&err.to_string()));
                            continue;
                        }
                    }
                }
                if let Some(m) = &mouse {
                    job(m);
                }
            }
        }
    }
}

/// Stands in for a mouse that could not be opened, so every call reports why.
struct Unavailable<'a>(&'a str);

impl Device for Unavailable<'_> {
    fn path(&self) -> &str {
        ""
    }
    fn link(&self) -> Option<Link> {
        None
    }
    fn get(&self, _: GetIndex, _: u8) -> Result<Vec<u8>> {
        Err(anyhow!("{}", self.0))
    }
    fn profile_name(&self, _: u8) -> Result<String> {
        Err(anyhow!("{}", self.0))
    }
    fn set(&self, _: &[Frame]) -> Result<()> {
        Err(anyhow!("{}", self.0))
    }
}

/// Reads everything the window shows. `slot` picks the profile whose
/// settings are read; `None` means the active one.
pub fn read_snapshot(device: &dyn Device, slot: Option<ProfileSlot>) -> Result<Snapshot> {
    let info = read::device_info(&device.get(GetIndex::DeviceInformation, 0)?)
        .context("read device information")?;
    let slot = match slot {
        Some(slot) => slot,
        None => ProfileSlot::new(u32::from(info.current_profile))?,
    };

    let wireless_connected = match device.link() {
        Some(Link::Dongle) => Some(read::wireless_connected(
            &device.get(GetIndex::WirelessStatus, 0)?,
        )?),
        _ => None,
    };
    let mut snapshot = Snapshot {
        path: device.path().to_owned(),
        link: device.link(),
        info,
        wireless_connected,
        power: None,
        profiles: Vec::new(),
        slot,
        settings: None,
    };
    // Through the dongle, everything below has to reach the mouse itself.
    if wireless_connected == Some(false) {
        return Ok(snapshot);
    }

    snapshot.power = Some(Power {
        level: read::battery(&device.get(GetIndex::Battery, 0)?)?,
        charging: read::charging(&device.get(GetIndex::ChargeStatus, 0)?)?,
    });
    let enabled = read::profile_enable(&device.get(GetIndex::ProfileEnable, 0)?)?;
    for s in ProfileSlot::all() {
        snapshot.profiles.push(ProfileSummary {
            slot: s,
            name: device.profile_name(s.get())?,
            enabled: enabled[usize::from(s.get() - 1)],
        });
    }
    snapshot.settings = Some(read_settings(device, slot)?);
    Ok(snapshot)
}

fn read_settings(device: &dyn Device, slot: ProfileSlot) -> Result<ProfileSettings> {
    let p = slot.get();
    Ok(ProfileSettings {
        function: read::profile_function(&device.get(GetIndex::ProfileFunction, p)?)?,
        modes: read::button_modes(&device.get(GetIndex::ButtonsType, p)?)?,
        targets: read::key_actions(&device.get(GetIndex::ButtonsRedefinedKey, p)?)?,
    })
}

/// What Apply did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Writes are locked: these frames, trimmed of zero padding, as hex.
    Preview {
        frames: Vec<String>,
        then_save: bool,
    },
    /// Sent and acknowledged.
    Sent { frames: usize, saved: bool },
}

/// Sends `frames` and, when `save` is set, the three-part save built from
/// what the mouse reports afterwards, the same way `inzone set --save` does.
/// With writes locked nothing is sent and the frames come back for display.
pub fn apply(
    device: &dyn Device,
    writes_allowed: bool,
    slot: ProfileSlot,
    frames: &[Frame],
    save: bool,
) -> Result<Outcome> {
    if !writes_allowed {
        return Ok(Outcome::Preview {
            frames: frames.iter().map(hex).collect::<Result<_>>()?,
            then_save: save,
        });
    }
    device.set(frames)?;
    let mut sent = frames.len();
    if save {
        let s = read_settings(device, slot)?;
        let save_frames = write::save_profile(slot, &s.function, &s.modes, &s.targets)?;
        device.set(&save_frames)?;
        sent += save_frames.len();
    }
    Ok(Outcome::Sent {
        frames: sent,
        saved: save,
    })
}

/// Switches the active profile, or describes the frame when writes are
/// locked.
pub fn activate(device: &dyn Device, writes_allowed: bool, slot: ProfileSlot) -> Result<Outcome> {
    apply(
        device,
        writes_allowed,
        slot,
        &[write::active_profile(slot)],
        false,
    )
}

fn hex(frame: &Frame) -> Result<String> {
    let bytes = frame.encode()?;
    Ok(inzone_core::capture::encode_hex(
        &bytes[..4 + frame.data.len()],
    ))
}

#[cfg(test)]
mod tests {
    use inzone_core::settings::Dpi;

    use super::*;

    fn fake(allow: bool) -> DeviceHandle {
        DeviceHandle::spawn(Source::Fake(Link::Dongle), allow)
    }

    #[test]
    fn snapshot_reads_the_active_profile_from_the_fake() {
        let snap = fake(false).call(|d| read_snapshot(d, None)).unwrap();
        assert_eq!(snap.slot.get(), 1);
        assert_eq!(snap.wireless_connected, Some(true));
        assert_eq!(snap.profiles.len(), 4);
        assert_eq!(snap.profiles[0].name, "Fake 800");
        assert_eq!(snap.settings.unwrap().function.dpi.get(), 800);
    }

    #[test]
    fn locked_apply_previews_and_changes_nothing() {
        let device = fake(false);
        let slot = ProfileSlot::new(2).unwrap();
        let frame = write::dpi(slot, Dpi::new(2400).unwrap());
        let outcome = device
            .call(move |d| apply(d, false, slot, &[frame], true))
            .unwrap();
        assert_eq!(
            outcome,
            Outcome::Preview {
                frames: vec!["20 07 20 02 2f 00".to_owned()],
                then_save: true
            }
        );
        let snap = device.call(move |d| read_snapshot(d, Some(slot))).unwrap();
        assert_eq!(snap.settings.unwrap().function.dpi.get(), 1600);
    }

    #[test]
    fn unlocked_apply_sends_and_saves() {
        let device = fake(true);
        let slot = ProfileSlot::new(2).unwrap();
        let frame = write::dpi(slot, Dpi::new(2400).unwrap());
        let outcome = device
            .call(move |d| apply(d, true, slot, &[frame], true))
            .unwrap();
        assert_eq!(
            outcome,
            Outcome::Sent {
                frames: 4,
                saved: true
            }
        );
        let snap = device.call(move |d| read_snapshot(d, Some(slot))).unwrap();
        assert_eq!(snap.settings.unwrap().function.dpi.get(), 2400);
    }

    #[test]
    fn the_transport_lock_still_holds_if_the_flag_is_wrong() {
        // The handle was started locked; a caller claiming otherwise must
        // still be stopped by Mouse::set.
        let device = fake(false);
        let slot = ProfileSlot::new(1).unwrap();
        let err = device.call(move |d| activate(d, true, slot)).unwrap_err();
        assert!(err.to_string().contains("locked"), "{err}");
    }
}
