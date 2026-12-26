//! Common transaction operations for the CLI and desktop app.
//! No HID or GUI dependencies. Callers own user consent and presentation.

use anyhow::{Context, Result};
use inzone_backup::{Kept, Store};
use inzone_core::{backup::Backup, frame::Frame, settings::ProfileSlot};
use inzone_transport::AnyMouse;

/// What to ask of a backup before going on to the write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    /// It has to be one that can be restored, or there is no way back.
    Restorable,
    /// Whatever the mouse holds will do. For a restore: a state that makes no
    /// sense may be the reason for it.
    AsIs,
}

/// Saves the state before a real write. A preview or an explicit CLI
/// no-backup policy never writes a backup. A supplied snapshot avoids a
/// second read for a restore plan.
pub fn checkpoint(
    device: &AnyMouse,
    writes_allowed: bool,
    store: Option<&Store>,
    current: Option<&Backup>,
    keep: Keep,
) -> Result<Option<Kept>> {
    let (true, Some(store)) = (writes_allowed, store) else {
        return Ok(None);
    };
    let kept = (|| {
        let read;
        let current = match current {
            Some(current) => current,
            None => {
                read = device.back_up()?;
                &read
            }
        };
        if keep == Keep::Restorable {
            current
                .check_restorable()
                .context("it could not be restored later")?;
        }
        Ok::<_, anyhow::Error>(store.keep(current)?)
    })()
    .context("no backup could be made, so nothing was sent")?;
    Ok(Some(kept))
}

/// Keep a checkpoint before executing a caller's prepared operation. The
/// notification lets the CLI print the actual recovery path before any frame
/// is sent. Both entry points preserve the checkpoint when an error happens.
pub fn with_checkpoint<T>(
    device: &AnyMouse,
    writes_allowed: bool,
    store: Option<&Store>,
    keep: Keep,
    notify: impl FnOnce(Option<&Kept>),
    execute: impl FnOnce() -> Result<T>,
) -> Result<(T, Option<Kept>)> {
    let kept = checkpoint(device, writes_allowed, store, None, keep)?;
    notify(kept.as_ref());
    let result = execute();
    let result = if kept.is_some() {
        result.context("Not all of it was sent. Backups has the mouse as it was before")
    } else {
        result
    };
    Ok((result?, kept))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Applied {
    Preview {
        frames: Vec<String>,
        then_save: bool,
    },
    Sent {
        frames: usize,
        save_frames: usize,
    },
}

/// Executes a prepared list after the caller has checkpointed (if required).
/// Save frames are built from the read-back settings with `frames` folded in,
/// so single-setting writes that do not update `get` readback are still saved.
/// An error is returned without restarting any part of the transaction.
pub fn apply(
    device: &AnyMouse,
    writes_allowed: bool,
    frames: &[Frame],
    save: Option<ProfileSlot>,
) -> Result<Applied> {
    if !writes_allowed {
        return Ok(Applied::Preview {
            frames: frames.iter().map(Frame::to_hex).collect::<Result<_, _>>()?,
            then_save: save.is_some(),
        });
    }
    device.set(frames)?;
    let save_frames = if let Some(slot) = save {
        device
            .save_frames_with(slot, frames)
            .and_then(|frames| device.set(&frames).map(|()| frames.len()))
            .context("the change was sent, but not saved to onboard memory")?
    } else {
        0
    };
    Ok(Applied::Sent {
        frames: frames.len(),
        save_frames,
    })
}

/// The snapshot and exact restore frames, kept together so callers can
/// checkpoint the same state used for calculating the difference.
pub struct RestorePlan {
    pub current: Option<Backup>,
    /// Never empty: every setting is sent, since a change that was not saved
    /// does not show in `current`.
    pub frames: Vec<Frame>,
    /// Whether the mouse is known to have all of the backup saved already.
    pub same: bool,
}

pub fn plan_restore(device: &AnyMouse, backup: &Backup, read_first: bool) -> Result<RestorePlan> {
    let current = if read_first {
        Some(device.back_up().context("read the mouse")?)
    } else {
        None
    };
    let same = match &current {
        Some(current) => backup.frames_from(Some(current))?.is_empty(),
        None => false,
    };
    let frames = backup.restore_frames(current.as_ref())?;
    Ok(RestorePlan {
        current,
        frames,
        same,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Restored {
    Preview { frames: Vec<String> },
    Sent { frames: usize, left: usize },
}

/// Restores a prepared plan and reads all profiles again to check the diff.
pub fn restore(
    device: &AnyMouse,
    writes_allowed: bool,
    backup: &Backup,
    plan: &RestorePlan,
) -> Result<Restored> {
    match apply(device, writes_allowed, &plan.frames, None)? {
        Applied::Preview { frames, .. } => Ok(Restored::Preview { frames }),
        Applied::Sent { frames, .. } => Ok(Restored::Sent {
            frames,
            left: backup.frames_from(Some(&device.back_up()?))?.len(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::rc::Rc;
    use std::time::Duration;

    use super::*;
    use inzone_core::{ids::Link, settings::Dpi, write};
    use inzone_transport::fake::{FakeMouse, FakeProfile, FakeState};
    use inzone_transport::Mouse;
    use proptest::prelude::*;

    #[test]
    fn preview_never_changes_the_mouse_or_backup_directory() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let device = FakeMouse::mouse(Link::Wired).boxed();
        let before = device.back_up().unwrap();
        let slot = ProfileSlot::new(1).unwrap();
        let frames = [write::dpi(slot, Dpi::new(1600).unwrap())];
        assert!(
            checkpoint(&device, false, Some(&store), None, Keep::Restorable)
                .unwrap()
                .is_none()
        );
        assert!(matches!(
            apply(&device, false, &frames, Some(slot)).unwrap(),
            Applied::Preview {
                then_save: true,
                ..
            }
        ));
        assert_eq!(device.back_up().unwrap(), before);
        assert!(store.list().unwrap().kept.is_empty());
    }

    #[test]
    fn failed_checkpoint_never_calls_execute() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let store = Store::new(file.path().join("backups"));
        let device = FakeMouse::mouse(Link::Wired).allow_writes().boxed();
        let result = with_checkpoint(
            &device,
            true,
            Some(&store),
            Keep::Restorable,
            |_| panic!("checkpoint did not succeed"),
            || -> Result<()> { panic!("must not send") },
        );
        assert!(result.unwrap_err().to_string().contains("nothing was sent"));
    }

    #[test]
    fn save_persists_changes_when_single_sets_do_not_update_readback() {
        use inzone_core::profile::ButtonChoice;
        use inzone_core::read::{ButtonMode, KeyAction, Led};

        let device = FakeMouse::mouse(Link::Wired).allow_writes().boxed();
        let slot = ProfileSlot::new(1).unwrap();
        let before = device.settings(slot).unwrap();
        assert_eq!(before.function.dpi.get(), 800);

        let dpi_frame = write::dpi(slot, Dpi::new(1600).unwrap());
        assert_eq!(
            apply(&device, true, std::slice::from_ref(&dpi_frame), None).unwrap(),
            Applied::Sent {
                frames: 1,
                save_frames: 0,
            }
        );
        assert_eq!(device.settings(slot).unwrap().function.dpi.get(), 800);

        let led = Led {
            brightness: 40,
            red: 0x10,
            green: 0x20,
            blue: 0x30,
        };
        let action = KeyAction::Media(0xcd);
        let frames = [
            dpi_frame,
            write::led(slot, led).unwrap(),
            write::button(slot, 5, ButtonMode::Remapped, Some(action)).unwrap(),
        ];
        assert_eq!(
            apply(&device, true, &frames, Some(slot)).unwrap(),
            Applied::Sent {
                frames: 3,
                save_frames: 3,
            }
        );
        let after = device.settings(slot).unwrap();
        assert_eq!(after.function.dpi.get(), 1600);
        assert_eq!(after.function.led, led);
        assert_eq!(after.button(4), ButtonChoice::Remap(action));
        // Untouched fields stay as the mouse reported them.
        assert_eq!(after.function.polling_rate, before.function.polling_rate);
        assert_eq!(after.function.lift_off, before.function.lift_off);
        for i in 0..4 {
            assert_eq!(after.button(i), before.button(i));
        }
    }

    /// A change that was not saved does not show in what the mouse reports,
    /// so a plan made from the difference would leave it.
    #[test]
    fn a_restore_undoes_a_change_that_was_never_saved() {
        use inzone_core::read::ButtonMode;

        let fake = Rc::new(FakeMouse::new(FakeState::new(Link::Wired)));
        let device = Mouse::new(fake.clone(), "fake", Some(Link::Wired))
            .with_send_gap(Duration::ZERO)
            .allow_writes()
            .boxed();
        let before = device.back_up().unwrap();
        let live = fake.live();
        for slot in ProfileSlot::all().take(2) {
            let frames = [
                write::dpi(slot, Dpi::new(3000).unwrap()),
                write::button(slot, 5, ButtonMode::Off, None).unwrap(),
            ];
            apply(&device, true, &frames, None).unwrap();
        }
        assert_eq!(device.back_up().unwrap(), before);
        assert_ne!(fake.live(), live);

        let plan = plan_restore(&device, &before, true).unwrap();
        assert!(plan.same);
        assert!(matches!(
            restore(&device, true, &before, &plan).unwrap(),
            Restored::Sent { left: 0, .. }
        ));
        assert_eq!(fake.live(), live);
        // Onboard memory was right, so nothing is written to it.
        assert!(fake.state().saved.is_empty());
    }

    #[test]
    fn saved_write_and_verified_restore_use_same_checkpoint() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let device = FakeMouse::mouse(Link::Wired).allow_writes().boxed();
        let before = device.back_up().unwrap();
        let slot = ProfileSlot::new(1).unwrap();
        let kept = checkpoint(&device, true, Some(&store), None, Keep::Restorable)
            .unwrap()
            .unwrap();
        let frames = [write::dpi(slot, Dpi::new(1600).unwrap())];
        assert_eq!(
            apply(&device, true, &frames, Some(slot)).unwrap(),
            Applied::Sent {
                frames: 1,
                save_frames: 3
            }
        );
        let plan = plan_restore(&device, &kept.backup, true).unwrap();
        let changed = checkpoint(
            &device,
            true,
            Some(&store),
            plan.current.as_ref(),
            Keep::AsIs,
        )
        .unwrap()
        .unwrap();
        assert_ne!(before, changed.backup);
        assert!(matches!(
            restore(&device, true, &kept.backup, &plan).unwrap(),
            Restored::Sent { left: 0, .. }
        ));
        assert_eq!(device.back_up().unwrap(), before);
    }

    /// What a mouse may answer with: what the doc describes, and with `odd`
    /// now and then a byte it does not. Most of those states can still
    /// be restored.
    fn state(odd: bool) -> impl Strategy<Value = FakeState> {
        let odd = u32::from(odd);
        let or_odd = move |usual: BoxedStrategy<u8>| prop_oneof![200 => usual, odd => any::<u8>()];
        let function = [0..=4u8, 0..=1, 0..=2, 1..=255, 0..=1, 0..=1, 0..=100]
            .map(|usual| or_odd(usual.boxed()).boxed())
            .to_vec();
        let mode = or_odd(prop::sample::select(vec![0xff, 0x00, 0x40]).boxed());
        let target = prop_oneof![
            20 => Just([0xff; 3]),
            20 => (1..=5u8).prop_map(|b| [0, b, 0]),
            40 => (any::<u8>(), 0x04..=0x31u8).prop_map(|(m, k)| [1, m, k]),
            20 => prop::sample::select(write::MEDIA_USAGES.to_vec())
                .prop_map(|(_, u)| [2, u as u8, 0]),
            odd => any::<[u8; 3]>().prop_map(|[kind, a, b]| [kind % 4, a, b]),
        ];
        let profile = (
            function,
            any::<[u8; 3]>(),
            prop::collection::vec(mode, 5),
            prop::collection::vec(target, 5),
            "[a-z\u{e9}\u{65e5}\u{1f600}]{0,64}",
        )
            .prop_map(|(function, rgb, modes, targets, name)| FakeProfile {
                function: [function, rgb.to_vec()].concat().try_into().unwrap(),
                button_modes: modes.try_into().unwrap(),
                remap: targets.concat().try_into().unwrap(),
                name,
            });
        (prop::collection::vec(profile, 4), 1..=4u8, 0..=0x0fu8).prop_map(
            |(profiles, active, enabled)| {
                let mut state = FakeState::new(Link::Wired);
                state.profiles = profiles.try_into().unwrap();
                state.active_profile = active;
                state.profile_enable = enabled | 1 << (active - 1);
                state
            },
        )
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(400))]

        /// Whatever the mouse holds, either nothing is written to it or the
        /// file made before the write brings all of it back.
        #[test]
        fn a_write_always_has_a_way_back(held in state(true), after in state(false)) {
            let dir = tempfile::tempdir().unwrap();
            let store = Store::new(dir.path());
            let device = FakeMouse::mouse_with(held).allow_writes().boxed();
            let before = device.back_up().unwrap();
            // Any other state stands for the write.
            let after = FakeMouse::mouse_with(after).back_up().unwrap();
            let frames = after.frames_from(None).unwrap();

            let written = with_checkpoint(
                &device,
                true,
                Some(&store),
                Keep::Restorable,
                |_| {},
                || apply(&device, true, &frames, ProfileSlot::new(1).ok()),
            );
            if written.is_err() {
                prop_assert_eq!(device.back_up().unwrap(), before);
                prop_assert!(store.list().unwrap().kept.is_empty());
                return Ok(());
            }

            let kept = &store.list().unwrap().kept[0];
            prop_assert_eq!(&kept.backup, &before);
            let plan = plan_restore(&device, &kept.backup, true).unwrap();
            let left = restore(&device, true, &kept.backup, &plan).unwrap();
            let all_back = matches!(left, Restored::Sent { left: 0, .. });
            prop_assert!(all_back);
        }

        /// A mouse that holds nonsense can still be restored to a good state.
        #[test]
        fn a_restore_goes_through_whatever_the_mouse_holds(
            held in state(true),
            wanted in state(false),
        ) {
            let dir = tempfile::tempdir().unwrap();
            let store = Store::new(dir.path());
            let wanted = FakeMouse::mouse_with(wanted).back_up().unwrap();
            let device = FakeMouse::mouse_with(held).allow_writes().boxed();
            let plan = plan_restore(&device, &wanted, true).unwrap();
            checkpoint(&device, true, Some(&store), plan.current.as_ref(), Keep::AsIs).unwrap();
            let left = restore(&device, true, &wanted, &plan).unwrap();
            let all_there = matches!(left, Restored::Sent { left: 0, .. });
            prop_assert!(all_there);
        }
    }

    #[test]
    fn a_state_that_could_not_be_put_back_stops_the_write() {
        let refused = |change: fn(&mut FakeState)| {
            let dir = tempfile::tempdir().unwrap();
            let store = Store::new(dir.path());
            let mut state = FakeState::new(Link::Wired);
            change(&mut state);
            let device = FakeMouse::mouse_with(state).allow_writes().boxed();
            let made = checkpoint(&device, true, Some(&store), None, Keep::Restorable);
            assert!(fs::read_dir(dir.path()).unwrap().next().is_none());
            format!("{:#}", made.unwrap_err())
        };
        // A value that does not exist.
        let err = refused(|s| s.profiles[1].function[6] = 101);
        assert!(err.contains("nothing was sent"), "{err}");
        assert!(err.contains("profile 2: LED brightness"), "{err}");
        // Left Ctrl on its own, which Sony's web app does not offer.
        let err = refused(|s| {
            s.profiles[0].button_modes[4] = 0x40;
            s.profiles[0].remap[12..].copy_from_slice(&[1, 1, 0]);
        });
        assert!(err.contains("profile 1: keyboard usage 0x00"), "{err}");
    }
}
