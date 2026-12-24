//! Common transaction operations for the CLI and desktop app.
//! No HID or GUI dependencies. Callers own user consent and presentation.

use anyhow::{Context, Result};
use inzone_backup::{Kept, Store};
use inzone_core::{backup::Backup, frame::Frame, settings::ProfileSlot};
use inzone_transport::AnyMouse;

/// Saves the state before a real write. A preview or an explicit CLI
/// no-backup policy never writes a backup. A supplied snapshot avoids a
/// second read for a restore plan.
pub fn checkpoint(
    device: &AnyMouse,
    writes_allowed: bool,
    store: Option<&Store>,
    current: Option<&Backup>,
) -> Result<Option<Kept>> {
    let (true, Some(store)) = (writes_allowed, store) else {
        return Ok(None);
    };
    let kept = match current {
        Some(current) => store.keep(current).map_err(anyhow::Error::from),
        None => device
            .back_up()
            .map_err(anyhow::Error::from)
            .and_then(|backup| Ok(store.keep(&backup)?)),
    }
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
    notify: impl FnOnce(Option<&Kept>),
    execute: impl FnOnce() -> Result<T>,
) -> Result<(T, Option<Kept>)> {
    let kept = checkpoint(device, writes_allowed, store, None)?;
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
/// Save frames are built from the read-back settings, never the stale draft.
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
        let frames = device.save_frames(slot)?;
        device.set(&frames)?;
        frames.len()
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
    pub frames: Vec<Frame>,
}

pub fn plan_restore(device: &AnyMouse, backup: &Backup, read_first: bool) -> Result<RestorePlan> {
    let current = if read_first {
        Some(device.back_up().context("read the mouse")?)
    } else {
        None
    };
    let frames = backup.frames_from(current.as_ref())?;
    Ok(RestorePlan { current, frames })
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
    use super::*;
    use inzone_core::{ids::Link, settings::Dpi, write};
    use inzone_transport::fake::FakeMouse;

    #[test]
    fn preview_never_changes_the_mouse_or_backup_directory() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let device = FakeMouse::mouse(Link::Wired).boxed();
        let before = device.back_up().unwrap();
        let slot = ProfileSlot::new(1).unwrap();
        let frames = [write::dpi(slot, Dpi::new(1600).unwrap())];
        assert!(checkpoint(&device, false, Some(&store), None)
            .unwrap()
            .is_none());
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
            |_| panic!("checkpoint did not succeed"),
            || -> Result<()> { panic!("must not send") },
        );
        assert!(result.unwrap_err().to_string().contains("nothing was sent"));
    }

    #[test]
    fn saved_write_and_verified_restore_use_same_checkpoint() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let device = FakeMouse::mouse(Link::Wired).allow_writes().boxed();
        let before = device.back_up().unwrap();
        let slot = ProfileSlot::new(1).unwrap();
        let kept = checkpoint(&device, true, Some(&store), None)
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
        let changed = checkpoint(&device, true, Some(&store), plan.current.as_ref())
            .unwrap()
            .unwrap();
        assert_ne!(before, changed.backup);
        assert!(matches!(
            restore(&device, true, &kept.backup, &plan).unwrap(),
            Restored::Sent { left: 0, .. }
        ));
        assert_eq!(device.back_up().unwrap(), before);
    }
}
