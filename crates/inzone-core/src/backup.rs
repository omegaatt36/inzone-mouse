//! Everything the mouse lets a program change, as one value that can be kept
//! in a file and put back later.
//!
//! The settings are kept as the bytes the mouse answered with, not as what we
//! take them to mean. Our reading of them has been checked on one firmware
//! only, and a backup should still be right if part of it turns out wrong.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::capture::{decode_hex, encode_hex};
use crate::frame::Frame;
use crate::profile::ProfileSettings;
use crate::read::{self, DecodeError};
use crate::settings::{ProfileSlot, PROFILE_COUNT};
use crate::write::{self, EncodeError};

const FORMAT: &str = "inzone-backup";
const VERSION: u32 = 1;

#[derive(Debug, Error)]
pub enum BackupError {
    #[error("not a backup file: {0}")]
    Json(#[from] serde_json::Error),
    #[error("not a backup file: its format is {0:?}")]
    Format(String),
    #[error("backup format version {0} is newer than this program knows")]
    Version(u32),
    #[error("backup has {0} profiles, not {PROFILE_COUNT}")]
    Profiles(usize),
    #[error("backup of profile {profile}: {what} is not valid hex")]
    Hex { profile: u8, what: &'static str },
    #[error("backup of profile {profile}: {source}")]
    Decode {
        profile: u8,
        #[source]
        source: DecodeError,
    },
    #[error("backup of profile {profile}: {source}")]
    Encode {
        profile: u8,
        #[source]
        source: EncodeError,
    },
    #[error("backup names profile {0} as the one in use")]
    Active(u32),
}

/// The state of all four profiles at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backup {
    pub active: ProfileSlot,
    pub profiles: [SavedProfile; PROFILE_COUNT as usize],
}

/// One profile, its settings as the mouse sent them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedProfile {
    pub name: String,
    pub enabled: bool,
    /// Answer to `GetIndex::ProfileFunction`.
    pub function: Vec<u8>,
    /// Answer to `GetIndex::ButtonsType`.
    pub button_types: Vec<u8>,
    /// Answer to `GetIndex::ButtonsRedefinedKey`.
    pub button_targets: Vec<u8>,
}

impl SavedProfile {
    pub fn settings(&self) -> Result<ProfileSettings, DecodeError> {
        Ok(ProfileSettings {
            function: read::profile_function(&self.function)?,
            modes: read::button_modes(&self.button_types)?,
            targets: read::key_actions(&self.button_targets)?,
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawBackup {
    format: String,
    version: u32,
    active_profile: u32,
    profiles: Vec<RawProfile>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawProfile {
    name: String,
    enabled: bool,
    function: String,
    button_types: String,
    button_targets: String,
}

/// Only what tells the format, so that a newer file is named as such even if
/// the rest of it has changed.
#[derive(Deserialize)]
struct Header {
    format: String,
    version: u32,
}

impl Backup {
    pub fn to_json(&self) -> String {
        let raw = RawBackup {
            format: FORMAT.to_owned(),
            version: VERSION,
            active_profile: u32::from(self.active.get()),
            profiles: self
                .profiles
                .iter()
                .map(|p| RawProfile {
                    name: p.name.clone(),
                    enabled: p.enabled,
                    function: encode_hex(&p.function),
                    button_types: encode_hex(&p.button_types),
                    button_targets: encode_hex(&p.button_targets),
                })
                .collect(),
        };
        let mut text = serde_json::to_string_pretty(&raw).expect("strings and numbers only");
        text.push('\n');
        text
    }

    /// Reads a file made by [`Backup::to_json`]. The settings in it are
    /// checked too, since a file can be edited or cut short.
    pub fn from_json(text: &str) -> Result<Self, BackupError> {
        let header: Header = serde_json::from_str(text)?;
        if header.format != FORMAT {
            return Err(BackupError::Format(header.format));
        }
        if header.version > VERSION {
            return Err(BackupError::Version(header.version));
        }
        let raw: RawBackup = serde_json::from_str(text)?;
        let active = ProfileSlot::new(raw.active_profile)
            .map_err(|_| BackupError::Active(raw.active_profile))?;
        let mut profiles = Vec::new();
        for (p, profile) in raw.profiles.into_iter().zip(1u8..) {
            let hex = |what, text: &str| decode_hex(text).ok_or(BackupError::Hex { profile, what });
            profiles.push(SavedProfile {
                function: hex("function", &p.function)?,
                button_types: hex("buttonTypes", &p.button_types)?,
                button_targets: hex("buttonTargets", &p.button_targets)?,
                name: p.name,
                enabled: p.enabled,
            });
        }
        let profiles = profiles
            .try_into()
            .map_err(|p: Vec<_>| BackupError::Profiles(p.len()))?;
        let backup = Self { active, profiles };
        backup.settings()?;
        Ok(backup)
    }

    /// The settings of all four profiles, decoded.
    pub fn settings(&self) -> Result<Vec<(ProfileSlot, ProfileSettings)>, BackupError> {
        ProfileSlot::all()
            .zip(&self.profiles)
            .map(|(slot, p)| {
                let settings = p.settings().map_err(|source| BackupError::Decode {
                    profile: slot.get(),
                    source,
                })?;
                Ok((slot, settings))
            })
            .collect()
    }

    /// Whether this can be put back: all of it makes sense to us, and all of
    /// it is something we know how to send. The mouse may hold values that
    /// Sony's web app never sets.
    pub fn check_restorable(&self) -> Result<(), BackupError> {
        self.frames_from(None).map(|_| ())
    }

    /// The first profile without a button that left-clicks.
    pub fn without_left_click(&self) -> Option<ProfileSlot> {
        let settings = self.settings().ok()?;
        settings
            .into_iter()
            .find(|(_, s)| !s.has_left_click())
            .map(|(slot, _)| slot)
    }

    /// The frames that make a mouse holding `now` hold this backup, each
    /// changed profile saved to onboard memory as well. Empty if `now` is the
    /// same already.
    ///
    /// Without `now` everything is sent. So is every setting of a profile that
    /// `now` cannot make sense of: that may well be why it is being restored.
    pub fn frames_from(&self, now: Option<&Backup>) -> Result<Vec<Frame>, BackupError> {
        self.frames(now, false)
    }

    /// Like [`frames_from`](Self::frames_from), but with every setting of all
    /// four profiles, also where `now` holds the same. `now` is what the mouse
    /// has saved: it does not report a change that was sent and not saved, so
    /// the only way to undo one is to send the setting again.
    ///
    /// The profile in use comes last. A DPI for another profile leaves the
    /// one in use alone, but if the mouse should apply some other setting
    /// whatever profile it names, the right one still wins.
    pub fn restore_frames(&self, now: Option<&Backup>) -> Result<Vec<Frame>, BackupError> {
        self.frames(now, true)
    }

    fn frames(&self, now: Option<&Backup>, resend: bool) -> Result<Vec<Frame>, BackupError> {
        let mut frames = Vec::new();
        let mut profiles = self.settings()?;
        profiles.sort_by_key(|&(slot, _)| slot == self.active);
        for (slot, wanted) in profiles {
            let i = usize::from(slot.get() - 1);
            let encode = |source| BackupError::Encode {
                profile: slot.get(),
                source,
            };
            let held = now.map(|now| &now.profiles[i]);
            let changed = match held.and_then(|p| p.settings().ok()) {
                Some(held) => held.frames_to(&wanted, slot),
                None => wanted.all_frames(slot),
            }
            .map_err(encode)?;
            let save = !changed.is_empty();
            frames.extend(if resend {
                wanted.all_frames(slot).map_err(encode)?
            } else {
                changed
            });
            if save {
                frames.extend(
                    write::save_profile(slot, &wanted.function, &wanted.modes, &wanted.targets)
                        .map_err(encode)?,
                );
            }
            let name = &self.profiles[i].name;
            if held.is_none_or(|p| p.name != *name) {
                frames.extend(write::profile_name(slot, name).map_err(encode)?);
            }
        }
        frames.extend(self.switches_from(now));
        Ok(frames)
    }

    /// Which profiles are on and which is in use. The one in use is never off
    /// on the way there, which the mouse may refuse.
    fn switches_from(&self, now: Option<&Backup>) -> Vec<Frame> {
        let on = |b: &Backup| -> [bool; PROFILE_COUNT as usize] {
            std::array::from_fn(|i| b.profiles[i].enabled)
        };
        let active = usize::from(self.active.get() - 1);
        let mut wanted = on(self);
        wanted[active] = true;

        let mut frames = Vec::new();
        let mut held = now.map(on);
        if held.is_none_or(|held| !held[active]) {
            let mut both = held.unwrap_or([true; PROFILE_COUNT as usize]);
            both[active] = true;
            frames.push(write::profile_enable(both));
            held = Some(both);
        }
        if now.is_none_or(|now| now.active != self.active) {
            frames.push(write::active_profile(self.active));
        }
        if held != Some(wanted) {
            frames.push(write::profile_enable(wanted));
        }
        frames
    }
}

#[cfg(test)]
mod tests {
    use crate::frame::SetIndex;

    use super::*;

    fn backup() -> Backup {
        Backup {
            active: ProfileSlot::new(1).unwrap(),
            profiles: std::array::from_fn(|i| SavedProfile {
                name: format!("名前 {i}"),
                enabled: true,
                function: vec![1, 0, 0, 15, 0, 1, 100, 0xff, 0xff, 0xff],
                button_types: vec![0xff, 0xff, 0xff, 0x40, 0xff],
                button_targets: [[0xff; 9].as_slice(), &[0, 3, 0xaa], &[0xff; 3]].concat(),
            }),
        }
    }

    fn indices(frames: &[Frame]) -> Vec<u8> {
        frames.iter().map(|f| f.index).collect()
    }

    #[test]
    fn a_file_gives_back_every_byte() {
        // 0xaa is a byte the decoder ignores; it is kept all the same.
        assert_eq!(Backup::from_json(&backup().to_json()).unwrap(), backup());
    }

    #[test]
    fn the_file_layout_stays_readable_by_later_versions() {
        // Written by version 1. Files like this are on people's disks: if this
        // fails, raise VERSION and keep reading the old layout.
        let profile = r#"{"name":"A","enabled":true,
            "function":"01 00 00 0f 00 01 64 ff ff ff",
            "buttonTypes":"ff ff ff ff ff",
            "buttonTargets":"ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff"}"#;
        let text = format!(
            r#"{{"format":"inzone-backup","version":1,"activeProfile":2,
                "profiles":[{profile},{profile},{profile},{profile}]}}"#
        );
        let read = Backup::from_json(&text).unwrap();
        assert_eq!(read.active.get(), 2);
        assert_eq!(read.settings().unwrap()[3].1.function.dpi.get(), 800);
    }

    #[test]
    fn files_that_are_not_a_whole_backup_are_refused() {
        let text = backup().to_json();
        let error = |text: &str| Backup::from_json(text).unwrap_err().to_string();
        assert!(error("{}").contains("not a backup"));
        assert!(error(&text[..text.len() / 2]).contains("not a backup"));
        assert!(error(&text.replace("inzone-backup", "x")).contains("not a backup"));
        assert!(error(&text.replace("\"version\": 1", "\"version\": 2")).contains("newer"));
        assert!(error(&text.replace("\"activeProfile\": 1", "\"activeProfile\": 5")).contains('5'));
        // A DPI of 50 and a cut-off block.
        assert!(error(&text.replacen("0f 00", "00 00", 1)).contains("profile 1"));
        assert!(error(&text.replacen("0f 00", "0f", 1)).contains("profile 1"));
        let mut three: serde_json::Value = serde_json::from_str(&text).unwrap();
        three["profiles"].as_array_mut().unwrap().pop();
        assert!(error(&three.to_string()).contains("3 profiles"));
    }

    #[test]
    fn restoring_what_is_there_already_sends_nothing() {
        assert!(backup().frames_from(Some(&backup())).unwrap().is_empty());
    }

    #[test]
    fn only_what_differs_is_sent_and_changed_profiles_are_saved() {
        let mut now = backup();
        now.profiles[1].function[3] = 31;
        now.profiles[2].name = "other".into();
        let frames = backup().frames_from(Some(&now)).unwrap();
        let (dpi, name) = (SetIndex::Dpi as u8, SetIndex::ProfileName as u8);
        let save = SetIndex::SaveProfile as u8;
        assert_eq!(indices(&frames), [dpi, save, save, save, name, name]);
        assert!(frames[..4].iter().all(|f| f.packet.profile() == 2));
        assert!(frames[4..].iter().all(|f| f.packet.profile() == 3));
    }

    #[test]
    fn a_restore_sends_every_setting_and_the_profile_in_use_last() {
        // Six settings and five buttons a profile. Nothing differs, so nothing
        // is saved.
        let frames = backup().restore_frames(Some(&backup())).unwrap();
        assert_eq!(frames.len(), 4 * 11);
        assert!(frames.iter().all(Frame::is_single_setting));
        let order: Vec<_> = frames.iter().map(|f| f.packet.profile()).collect();
        let expected = [[2; 11], [3; 11], [4; 11], [1; 11]].concat();
        assert_eq!(order, expected);

        // Only the profile that differs is saved, after its settings.
        let mut now = backup();
        now.profiles[1].function[3] = 31;
        let frames = backup().restore_frames(Some(&now)).unwrap();
        assert_eq!(frames.len(), 4 * 11 + 3);
        let save = SetIndex::SaveProfile as u8;
        assert_eq!(indices(&frames[11..14]), [save; 3]);
        assert!(frames[11..14].iter().all(|f| f.packet.profile() == 2));
    }

    #[test]
    fn a_profile_the_mouse_garbles_is_sent_whole() {
        let mut now = backup();
        now.profiles[0].function = vec![9; 10];
        let frames = backup().frames_from(Some(&now)).unwrap();
        // Six settings, five buttons and the save.
        assert_eq!(frames.len(), 14);
        // Not knowing anything sends all four, their names and the switches.
        let all = backup().frames_from(None).unwrap();
        assert_eq!(all.len(), 4 * (14 + 2) + 2);
    }

    #[test]
    fn the_profile_in_use_is_never_off_on_the_way() {
        let mut wanted = backup();
        wanted.active = ProfileSlot::new(2).unwrap();
        wanted.profiles[0].enabled = false;
        let mut now = backup();
        now.profiles[1].enabled = false;
        let frames = wanted.frames_from(Some(&now)).unwrap();
        let (enable, active) = (SetIndex::ProfileEnable as u8, SetIndex::ActiveProfile as u8);
        assert_eq!(indices(&frames), [enable, active, enable]);
        assert_eq!(frames[0].data, [0b1111]);
        assert_eq!(frames[2].data, [0b1110]);
    }

    #[test]
    fn a_profile_without_left_click_is_found() {
        assert_eq!(backup().without_left_click(), None);
        let mut b = backup();
        b.profiles[2].button_types[0] = 0;
        assert_eq!(b.without_left_click(), ProfileSlot::new(3).ok());
    }
}
