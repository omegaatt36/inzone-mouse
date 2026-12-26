//! The mouse, behind a worker thread.
//!
//! The device is opened on, and only ever touched from, one thread of its
//! own. Requests are serialized there the way the protocol needs them, the UI
//! thread never blocks on the 40 ms send gap, and the transport types do not
//! have to be `Send` (the fake keeps its state in a `RefCell`).

use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

use anyhow::{anyhow, Context as _, Result};
use inzone_backup::{Kept, Store};
use inzone_core::backup::Backup;
use inzone_core::frame::{Frame, GetIndex};
use inzone_core::ids::Link;
use inzone_core::read::{self, Notification};
use inzone_core::settings::ProfileSlot;
use inzone_core::write;
use inzone_hid::{Hid, OpenError};
use inzone_transaction::{self as transaction, Applied, Keep, Restored};
use inzone_transport::fake::FakeMouse;
use inzone_transport::{AnyMouse, TransportError};

use crate::model::{Power, ProfileSummary, Snapshot};

/// Where the worker gets its mouse from.
#[derive(Debug, Clone)]
pub enum Source {
    Fake(Link),
    Hid { path: Option<String> },
}

type Opener = Box<dyn FnMut() -> Result<AnyMouse, OpenError> + Send>;

/// The worker's side of the mouse. It is opened on first use and again once
/// the port has failed, so a mouse that is plugged in late, or taken out and
/// put back, is picked up.
struct Connection {
    open: Opener,
    allow_writes: bool,
    mouse: Option<AnyMouse>,
}

impl Connection {
    fn run<R>(&mut self, f: impl FnOnce(&AnyMouse) -> Result<R>) -> Result<R> {
        let mouse = match self.mouse.take() {
            Some(mouse) => mouse,
            None => {
                // Only the message: its source is already part of it.
                let mouse = (self.open)().map_err(|err| anyhow!("{err}"))?;
                if self.allow_writes {
                    mouse.allow_writes()
                } else {
                    mouse
                }
            }
        };
        let result = f(&mouse);
        if !mouse.port_failed() {
            self.mouse = Some(mouse);
        }
        result
    }

    /// Like `run`, but starts over on a newly opened mouse if the one from
    /// before turns out to be gone.
    fn run_again_if_gone<R>(&mut self, f: impl Fn(&AnyMouse) -> Result<R>) -> Result<R> {
        let was_open = self.mouse.is_some();
        let result = self.run(&f);
        if was_open && self.mouse.is_none() {
            return self.run(f);
        }
        result
    }
}

type Job = Box<dyn FnOnce(&mut Connection) + Send>;

/// Asynchronous updates emitted by the mouse while the worker thread is idle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceEvent {
    Notification(Notification),
    Disconnected,
}

/// A handle to the worker. Cheap to clone; the worker stops when the last
/// handle is dropped.
#[derive(Clone)]
pub struct DeviceHandle {
    jobs: mpsc::Sender<Job>,
    events: Arc<Mutex<Option<mpsc::Receiver<DeviceEvent>>>>,
    writes_allowed: bool,
}

impl DeviceHandle {
    /// Starts the worker. Opening the device happens on the worker, so a
    /// missing mouse shows up as an error on each call, not here.
    pub fn spawn(source: Source, allow_writes: bool) -> Self {
        Self::spawn_with(Box::new(move || source.open()), allow_writes)
    }

    pub(crate) fn spawn_with(open: Opener, allow_writes: bool) -> Self {
        let (jobs, inbox) = mpsc::channel::<Job>();
        let (events_tx, events_rx) = mpsc::channel::<DeviceEvent>();
        thread::Builder::new()
            .name("inzone-device".into())
            .spawn(move || {
                let mut connection = Connection {
                    open,
                    allow_writes,
                    mouse: None,
                };
                loop {
                    match inbox.recv_timeout(Duration::from_millis(150)) {
                        Ok(job) => job(&mut connection),
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            if let Some(mouse) = connection.mouse.take() {
                                if let Ok(Some(notif)) =
                                    mouse.poll_notification(Duration::from_millis(20))
                                {
                                    let _ = events_tx.send(DeviceEvent::Notification(notif));
                                }
                                if mouse.port_failed() {
                                    let _ = events_tx.send(DeviceEvent::Disconnected);
                                } else {
                                    connection.mouse = Some(mouse);
                                }
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
            })
            .expect("spawn device thread");
        Self {
            jobs,
            events: Arc::new(Mutex::new(Some(events_rx))),
            writes_allowed: allow_writes,
        }
    }

    /// Takes the receiver for idle notifications emitted by the device thread.
    pub fn take_events(&self) -> Option<mpsc::Receiver<DeviceEvent>> {
        self.events.lock().ok()?.take()
    }

    pub fn writes_allowed(&self) -> bool {
        self.writes_allowed
    }

    /// Runs `f` on the worker and blocks until it answers. Call it from a
    /// background task, never from the UI thread.
    ///
    /// If the mouse goes away meanwhile, this fails and the next call opens it
    /// again. A write is not repeated by itself, since part of it may have
    /// gone through.
    pub fn write<R: Send + 'static>(
        &self,
        f: impl FnOnce(&AnyMouse) -> Result<R> + Send + 'static,
    ) -> Result<R> {
        self.call(move |connection| connection.run(f))
    }

    /// Like [`write`](Self::write), but for reads only: a mouse that was taken
    /// out and put back since the last call is opened again and `f` repeated.
    pub fn read<R: Send + 'static>(
        &self,
        f: impl Fn(&AnyMouse) -> Result<R> + Send + 'static,
    ) -> Result<R> {
        self.call(move |connection| connection.run_again_if_gone(f))
    }

    fn call<R: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Connection) -> Result<R> + Send + 'static,
    ) -> Result<R> {
        let (reply, answer) = mpsc::sync_channel(1);
        self.jobs
            .send(Box::new(move |connection| {
                // The caller may have gone away; nothing to do then.
                let _ = reply.send(f(connection));
            }))
            .map_err(|_| anyhow!("device thread has stopped"))?;
        answer
            .recv()
            .map_err(|_| anyhow!("device thread stopped before answering"))?
    }
}

impl Source {
    fn open(&self) -> Result<AnyMouse, OpenError> {
        Ok(match self {
            Source::Fake(link) => FakeMouse::mouse(*link).boxed(),
            Source::Hid { path } => Hid::new()?.open_mouse(path.as_deref())?.boxed(),
        })
    }
}

/// Reads everything the window shows. `slot` picks the profile whose
/// settings are read; `None` means the active one.
pub fn read_snapshot(device: &AnyMouse, slot: Option<ProfileSlot>) -> Result<Snapshot> {
    let mut snapshot = Snapshot {
        path: device.path().to_owned(),
        link: device.link(),
        info: None,
        wireless_connected: None,
        power: None,
        profiles: Vec::new(),
        slot,
        settings: None,
    };
    let info = match device.get(GetIndex::DeviceInformation, 0) {
        Err(TransportError::MouseNotSeen) => {
            snapshot.wireless_connected = Some(false);
            return Ok(snapshot);
        }
        answer => read::device_info(&answer?).context("read device information")?,
    };
    let slot = match slot {
        Some(slot) => slot,
        None => ProfileSlot::new(u32::from(info.current_profile))?,
    };
    snapshot.info = Some(info);
    snapshot.slot = Some(slot);

    snapshot.wireless_connected = match device.link() {
        Some(Link::Dongle) => Some(read::wireless_connected(
            &device.get(GetIndex::WirelessStatus, 0)?,
        )?),
        _ => None,
    };
    // Through the dongle, everything below has to reach the mouse itself.
    if snapshot.wireless_connected == Some(false) {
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
    snapshot.settings = Some(device.settings(slot)?);
    Ok(snapshot)
}

/// What of a write is in onboard memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stored {
    /// The profile was saved.
    Saved,
    /// Settings were sent and not saved. The mouse does not report them.
    LiveOnly,
    /// Only a name or a switch was sent, which are not part of a save.
    NotPartOfIt,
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
    Sent { frames: usize, stored: Stored },
    /// A backup was sent and acknowledged. `left` is how many frames it would
    /// still take, going by what the mouse reports now.
    Restored { left: usize },
}

/// Runs `write` after keeping a backup of the mouse, which is returned too.
/// Without a backup nothing is written. With writes locked `write` sends
/// nothing, so there is nothing to back up.
pub fn backed_up(
    device: &AnyMouse,
    writes_allowed: bool,
    store: &Store,
    keep: Keep,
    write: impl FnOnce(&AnyMouse, bool) -> Result<Outcome>,
) -> Result<(Outcome, Option<Kept>)> {
    transaction::with_checkpoint(
        device,
        writes_allowed,
        Some(store),
        keep,
        |_| {},
        || write(device, writes_allowed),
    )
}

/// Puts all four profiles back to how `backup` has them, or describes the
/// frames when writes are locked.
pub fn restore(device: &AnyMouse, writes_allowed: bool, backup: &Backup) -> Result<Outcome> {
    let plan = transaction::plan_restore(device, backup, true)?;
    match transaction::restore(device, writes_allowed, backup, &plan)? {
        Restored::Preview { frames } => Ok(Outcome::Preview {
            frames,
            then_save: false,
        }),
        Restored::Sent { left, .. } => Ok(Outcome::Restored { left }),
    }
}

/// Sends `frames`, then turns the profile on or off if `enable` says so, and,
/// when `save` is set, sends the three-part save built from what the mouse
/// reports with `frames` folded in, the same way `inzone set --save` does.
/// With writes locked nothing is sent and the frames come back for display.
pub fn apply(
    device: &AnyMouse,
    writes_allowed: bool,
    slot: ProfileSlot,
    frames: &[Frame],
    enable: Option<bool>,
    save: bool,
) -> Result<Outcome> {
    let mut frames = frames.to_vec();
    if let Some(on) = enable {
        frames.push(device.profile_enable_frame(slot, on)?);
    }
    let stored = match save {
        true => Stored::Saved,
        false if frames.iter().any(Frame::is_single_setting) => Stored::LiveOnly,
        false => Stored::NotPartOfIt,
    };
    match transaction::apply(device, writes_allowed, &frames, save.then_some(slot))? {
        Applied::Preview { frames, then_save } => Ok(Outcome::Preview { frames, then_save }),
        Applied::Sent {
            frames,
            save_frames,
        } => Ok(Outcome::Sent {
            frames: frames + save_frames,
            stored,
        }),
    }
}

/// Switches the active profile, or describes the frame when writes are
/// locked.
pub fn activate(device: &AnyMouse, writes_allowed: bool, slot: ProfileSlot) -> Result<Outcome> {
    apply(
        device,
        writes_allowed,
        slot,
        &[write::active_profile(slot)],
        None,
        false,
    )
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use inzone_core::settings::Dpi;
    use inzone_transport::fake::{FakeState, Fault};

    use super::*;

    fn fake(allow: bool) -> DeviceHandle {
        DeviceHandle::spawn(Source::Fake(Link::Dongle), allow)
    }

    #[test]
    fn snapshot_reads_the_active_profile_from_the_fake() {
        let snap = fake(false).read(|d| read_snapshot(d, None)).unwrap();
        assert_eq!(snap.slot.unwrap().get(), 1);
        assert_eq!(snap.wireless_connected, Some(true));
        assert_eq!(snap.profiles.len(), 4);
        assert_eq!(snap.profiles[0].name, "Fake 800");
        assert_eq!(snap.settings.unwrap().function.dpi.get(), 800);
    }

    #[test]
    fn a_dongle_without_its_mouse_is_a_snapshot_without_settings() {
        let mut state = FakeState::new(Link::Dongle);
        state.wireless_connected = false;
        let (device, _) = replugged(vec![Ok(state)], true);
        let snap = device.read(|d| read_snapshot(d, None)).unwrap();
        assert_eq!(snap.wireless_connected, Some(false));
        assert!(snap.settings.is_none() && snap.slot.is_none());
        // The profile that was asked for is still the one to show later.
        let slot = ProfileSlot::new(3).ok();
        let snap = device.read(move |d| read_snapshot(d, slot)).unwrap();
        assert_eq!(snap.slot, slot);

        // A write stops at the backup.
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let err = device
            .write(move |d| {
                backed_up(d, true, &store, Keep::Restorable, |d, allowed| {
                    activate(d, allowed, slot.unwrap())
                })
            })
            .unwrap_err();
        let err = format!("{err:#}");
        assert!(err.contains("nothing was sent"), "{err}");
        assert!(err.contains("dongle cannot see the mouse"), "{err}");
    }

    #[test]
    fn locked_apply_previews_and_changes_nothing() {
        let device = fake(false);
        let slot = ProfileSlot::new(2).unwrap();
        let frame = write::dpi(slot, Dpi::new(2400).unwrap());
        let outcome = device
            .write(move |d| apply(d, false, slot, &[frame], None, true))
            .unwrap();
        assert_eq!(
            outcome,
            Outcome::Preview {
                frames: vec!["20 07 20 02 2f 00".to_owned()],
                then_save: true
            }
        );
        let snap = device.read(move |d| read_snapshot(d, Some(slot))).unwrap();
        assert_eq!(snap.settings.unwrap().function.dpi.get(), 1600);
    }

    #[test]
    fn unlocked_apply_sends_and_saves() {
        let device = fake(true);
        let slot = ProfileSlot::new(2).unwrap();
        let frame = write::dpi(slot, Dpi::new(2400).unwrap());
        let outcome = device
            .write(move |d| apply(d, true, slot, &[frame], None, true))
            .unwrap();
        assert_eq!(
            outcome,
            Outcome::Sent {
                frames: 4,
                stored: Stored::Saved
            }
        );
        let snap = device.read(move |d| read_snapshot(d, Some(slot))).unwrap();
        assert_eq!(snap.settings.unwrap().function.dpi.get(), 2400);
    }

    #[test]
    fn apply_tells_what_the_mouse_keeps() {
        let device = fake(true);
        let slot = ProfileSlot::new(2).unwrap();
        let dpi = write::dpi(slot, Dpi::new(2400).unwrap());
        let sent = device.write(move |d| apply(d, true, slot, &[dpi], None, false));
        let stored = |stored| Outcome::Sent { frames: 1, stored };
        assert_eq!(sent.unwrap(), stored(Stored::LiveOnly));
        let snap = device.read(move |d| read_snapshot(d, Some(slot))).unwrap();
        assert_eq!(snap.settings.unwrap().function.dpi.get(), 1600);

        let sent = device.write(move |d| apply(d, true, slot, &[], Some(false), false));
        assert_eq!(sent.unwrap(), stored(Stored::NotPartOfIt));
    }

    #[test]
    fn a_write_can_be_restored_from_the_backup_it_made() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let device = fake(true);
        let slot = ProfileSlot::new(2).unwrap();
        let before = device.read(|d| Ok(d.back_up()?)).unwrap();
        let (outcome, kept) = device
            .write(move |d| {
                backed_up(d, true, &store, Keep::Restorable, |d, allowed| {
                    activate(d, allowed, slot)
                })
            })
            .unwrap();
        assert!(matches!(outcome, Outcome::Sent { .. }));
        let kept = kept.expect("a backup");
        assert_eq!(kept.backup, before);

        let outcome = device.write(move |d| restore(d, true, &kept.backup));
        assert_eq!(outcome.unwrap(), Outcome::Restored { left: 0 });
        assert_eq!(device.read(|d| Ok(d.back_up()?)).unwrap(), before);
    }

    #[test]
    fn nothing_is_written_when_the_backup_fails() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let store = Store::new(file.path().join("sub"));
        let device = fake(true);
        let slot = ProfileSlot::new(2).unwrap();
        let err = device
            .write(move |d| {
                backed_up(d, true, &store, Keep::Restorable, |d, allowed| {
                    activate(d, allowed, slot)
                })
            })
            .unwrap_err();
        assert!(err.to_string().contains("nothing was sent"), "{err}");
        let snap = device.read(|d| read_snapshot(d, None)).unwrap();
        assert_eq!(snap.slot.unwrap().get(), 1);
    }

    #[test]
    fn a_locked_write_makes_no_backup() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let device = fake(false);
        let slot = ProfileSlot::new(2).unwrap();
        let (_, kept) = device
            .write({
                let store = store.clone();
                move |d| {
                    backed_up(d, false, &store, Keep::Restorable, |d, allowed| {
                        activate(d, allowed, slot)
                    })
                }
            })
            .unwrap();
        assert_eq!(kept, None);
        assert!(store.list().unwrap().kept.is_empty());
    }

    #[test]
    fn a_refused_disable_sends_nothing_else_either() {
        let device = fake(true);
        let slot = ProfileSlot::new(1).unwrap();
        let frame = write::dpi(slot, Dpi::new(2400).unwrap());
        let err = device
            .write(move |d| apply(d, true, slot, &[frame], Some(false), false))
            .unwrap_err();
        assert!(err.to_string().contains("active profile"), "{err}");
        let snap = device.read(move |d| read_snapshot(d, Some(slot))).unwrap();
        assert_eq!(snap.settings.unwrap().function.dpi.get(), 800);
    }

    #[test]
    fn the_transport_lock_still_holds_if_the_flag_is_wrong() {
        // The handle was started locked; a caller claiming otherwise must
        // still be stopped by Mouse::set.
        let device = fake(false);
        let slot = ProfileSlot::new(1).unwrap();
        let err = device.write(move |d| activate(d, true, slot)).unwrap_err();
        assert!(err.to_string().contains("locked"), "{err}");
    }

    /// A device whose mouse is, each time it has to be opened, the next of
    /// `opened`. Also counts how often that happened.
    fn replugged(
        opened: Vec<Result<FakeState, OpenError>>,
        allow_writes: bool,
    ) -> (DeviceHandle, Arc<AtomicUsize>) {
        let count = Arc::new(AtomicUsize::new(0));
        let counter = count.clone();
        let mut opened = opened.into_iter();
        let open = move || {
            counter.fetch_add(1, Ordering::SeqCst);
            let state = opened.next().expect("opened more often than expected")?;
            Ok(FakeMouse::mouse_with(state).boxed())
        };
        (
            DeviceHandle::spawn_with(Box::new(open), allow_writes),
            count,
        )
    }

    /// Answers `answered` requests and is then unplugged.
    fn unplugged_after(answered: usize) -> FakeState {
        let mut state = FakeState::new(Link::Wired);
        state.faults = vec![None; answered].into();
        state.faults.push_back(Some(Fault::Unplugged));
        state
    }

    fn battery(device: &DeviceHandle) -> Result<Vec<u8>> {
        device.read(|d| Ok(d.get(GetIndex::Battery, 0)?))
    }

    #[test]
    fn a_mouse_put_back_in_is_read_without_a_restart() {
        let (device, opened) = replugged(
            vec![Ok(unplugged_after(1)), Ok(FakeState::new(Link::Wired))],
            false,
        );
        battery(&device).unwrap();
        // Taken out and put back here.
        battery(&device).unwrap();
        battery(&device).unwrap();
        assert_eq!(opened.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_missing_mouse_is_an_error_until_it_is_back() {
        let (device, _) = replugged(
            vec![
                Ok(unplugged_after(1)),
                Err(OpenError::NotFound),
                Err(OpenError::NotFound),
                Ok(FakeState::new(Link::Wired)),
            ],
            false,
        );
        battery(&device).unwrap();
        for _ in 0..2 {
            let err = battery(&device).unwrap_err();
            assert!(err.to_string().contains("plugged in?"), "{err}");
        }
        battery(&device).unwrap();
    }

    #[test]
    fn a_write_cut_off_by_unplugging_is_not_repeated() {
        let slot = ProfileSlot::new(1).unwrap();
        // The DPI goes through, the first read for the save does not.
        let (device, opened) = replugged(
            vec![Ok(unplugged_after(1)), Ok(FakeState::new(Link::Wired))],
            true,
        );
        let send = |dpi: u32| {
            let frame = write::dpi(slot, Dpi::new(dpi).unwrap());
            device.write(move |d| apply(d, true, slot, &[frame], None, true))
        };
        send(2400).unwrap_err();
        assert_eq!(opened.load(Ordering::SeqCst), 1);

        let dpi = |d: &AnyMouse| Ok(d.settings(ProfileSlot::new(1)?)?.function.dpi.get());
        assert_eq!(device.read(dpi).unwrap(), 800);
        // Writing works on the mouse that was opened again.
        send(1600).unwrap();
        assert_eq!(device.read(dpi).unwrap(), 1600);
    }

    #[test]
    fn a_refusal_or_silence_keeps_the_mouse_open() {
        let mut state = FakeState::new(Link::Wired);
        state.faults = vec![
            Some(Fault::Refused(4)),
            Some(Fault::Lost),
            Some(Fault::Lost),
            Some(Fault::Lost),
        ]
        .into();
        let (device, opened) = replugged(vec![Ok(state)], false);
        battery(&device).unwrap_err();
        battery(&device).unwrap_err();
        battery(&device).unwrap();
        assert_eq!(opened.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn idle_worker_delivers_queued_notifications() {
        use inzone_core::frame::{Command, Packet};
        let mut state = FakeState::new(Link::Dongle);
        state.queued_notifications.push_back(Frame {
            command: Command::Notification as u8,
            index: 2,
            packet: Packet(0),
            data: vec![1],
        });
        let (device, _) = replugged(vec![Ok(state)], false);
        let events = device.take_events().expect("events receiver");
        battery(&device).unwrap();
        let event = events
            .recv_timeout(Duration::from_secs(1))
            .expect("notification event");
        assert_eq!(
            event,
            DeviceEvent::Notification(Notification::Charging(true))
        );
    }
}
