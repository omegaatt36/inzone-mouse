//! What the window shows and edits, kept free of GPUI so it can be tested
//! without a display.

use inzone_core::backup::Backup;
use inzone_core::ids::Link;
use inzone_core::profile::{ButtonChoice, ProfileSettings};
use inzone_core::read::{BatteryLevel, DeviceInfo, KeyAction, Led, Model, BUTTONS};
use inzone_core::settings::{LiftOff, ProfileSlot};
use inzone_core::write::MEDIA_USAGES;

use crate::keys;

/// Everything read from the mouse in one refresh.
#[derive(Debug, Clone)]
pub struct Snapshot {
    pub path: String,
    pub link: Option<Link>,
    /// Missing when the dongle had no mouse from the start.
    pub info: Option<DeviceInfo>,
    /// Only asked over the dongle; `None` on the cable.
    pub wireless_connected: Option<bool>,
    /// Missing when the dongle cannot see the mouse.
    pub power: Option<Power>,
    pub profiles: Vec<ProfileSummary>,
    /// The profile whose settings were read, which is not always the active
    /// one: the window can look at any of the four. `None` is the active one
    /// of a mouse that has not been seen yet.
    pub slot: Option<ProfileSlot>,
    pub settings: Option<ProfileSettings>,
}

impl Snapshot {
    pub fn active_profile(&self) -> Option<u8> {
        self.info.as_ref().map(|info| info.current_profile)
    }

    pub fn model(&self) -> Model {
        self.info
            .as_ref()
            .map_or(Model::Standard, |info| info.model)
    }

    /// Forgets what only the mouse itself can tell, once the dongle has lost
    /// it. The rest still holds once it is back.
    pub fn lose_mouse(&mut self) {
        self.wireless_connected = Some(false);
        self.power = None;
        self.profiles.clear();
        self.settings = None;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Power {
    pub level: BatteryLevel,
    pub charging: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileSummary {
    pub slot: ProfileSlot,
    pub name: String,
    pub enabled: bool,
}

/// The buttons as the window names them, in `BUTTONS` order.
pub const BUTTON_LABELS: [&str; 5] = ["Left", "Right", "Middle", "Side 1", "Side 2"];

/// The groups the button panel sorts its choices into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionKind {
    Default,
    Off,
    Mouse,
    Media,
    Keyboard,
}

impl ActionKind {
    pub const ALL: [ActionKind; 5] = [
        ActionKind::Default,
        ActionKind::Off,
        ActionKind::Mouse,
        ActionKind::Media,
        ActionKind::Keyboard,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ActionKind::Default => "Default",
            ActionKind::Off => "Off",
            ActionKind::Mouse => "Mouse button",
            ActionKind::Media => "Media key",
            ActionKind::Keyboard => "Keyboard shortcut",
        }
    }

    pub fn of(choice: ButtonChoice) -> Self {
        match choice {
            ButtonChoice::Default => ActionKind::Default,
            ButtonChoice::Off | ButtonChoice::Remap(KeyAction::None) => ActionKind::Off,
            ButtonChoice::Remap(KeyAction::Mouse(_)) => ActionKind::Mouse,
            ButtonChoice::Remap(KeyAction::Media(_)) => ActionKind::Media,
            ButtonChoice::Remap(KeyAction::Keyboard { .. }) => ActionKind::Keyboard,
        }
    }

    /// What can be picked from a list. Empty for the kinds that are a single
    /// choice, and for shortcuts, which are recorded.
    pub fn choices(self) -> Vec<ButtonChoice> {
        match self {
            ActionKind::Mouse => (1..=BUTTONS.len() as u8)
                .map(|b| ButtonChoice::Remap(KeyAction::Mouse(b)))
                .collect(),
            ActionKind::Media => MEDIA_USAGES
                .iter()
                .map(|&(_, u)| ButtonChoice::Remap(KeyAction::Media(u)))
                .collect(),
            ActionKind::Default | ActionKind::Off | ActionKind::Keyboard => Vec::new(),
        }
    }
}

/// Short text for a button's action.
pub fn describe(choice: ButtonChoice) -> String {
    match choice {
        ButtonChoice::Default => "Default".to_owned(),
        ButtonChoice::Off => "Off".to_owned(),
        ButtonChoice::Remap(KeyAction::None) => "Nothing".to_owned(),
        ButtonChoice::Remap(KeyAction::Mouse(b)) => {
            match BUTTON_LABELS.get(usize::from(b).wrapping_sub(1)) {
                Some(name) => format!("{name} button"),
                None => format!("Mouse button {b}"),
            }
        }
        ButtonChoice::Remap(KeyAction::Media(u)) => match u {
            0xcd => "Play/pause".to_owned(),
            0xb7 => "Stop".to_owned(),
            0xb6 => "Previous".to_owned(),
            0xb5 => "Next".to_owned(),
            0xe2 => "Mute".to_owned(),
            0xea => "Volume down".to_owned(),
            0xe9 => "Volume up".to_owned(),
            _ => format!("Media {u:#06x}"),
        },
        ButtonChoice::Remap(KeyAction::Keyboard { modifiers, usage }) => {
            keys::parts(modifiers, usage).join("+")
        }
    }
}

/// One difference between two sets of settings, worded for the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub what: &'static str,
    pub from: String,
    pub to: String,
}

fn lift_off_label(l: LiftOff) -> &'static str {
    match l {
        LiftOff::Short => "Short",
        LiftOff::Middle => "Middle",
        LiftOff::Long => "Long",
    }
}

/// What differs in `edited`, one entry per frame that
/// [`ProfileSettings::frames_to`] would build and in the same order.
pub fn changes(base: &ProfileSettings, edited: &ProfileSettings) -> Vec<Change> {
    let (a, b) = (&base.function, &edited.function);
    let on = |v: bool| if v { "On" } else { "Off" }.to_owned();
    let led = |l: &Led| {
        format!(
            "#{:02x}{:02x}{:02x} at {}%",
            l.red, l.green, l.blue, l.brightness
        )
    };
    let mut out = Vec::new();
    let mut push = |what, from: String, to: String| {
        if from != to {
            out.push(Change { what, from, to });
        }
    };
    push("DPI", a.dpi.get().to_string(), b.dpi.get().to_string());
    push(
        "Polling rate",
        format!("{} Hz", a.polling_rate.hz()),
        format!("{} Hz", b.polling_rate.hz()),
    );
    push(
        "Lift-off",
        lift_off_label(a.lift_off).to_owned(),
        lift_off_label(b.lift_off).to_owned(),
    );
    push("Motion sync", on(a.motion_sync), on(b.motion_sync));
    push("Angle snap", on(a.angle_snap), on(b.angle_snap));
    push("Status LED", led(&a.led), led(&b.led));
    for (i, what) in BUTTON_LABELS.into_iter().enumerate() {
        push(what, describe(base.button(i)), describe(edited.button(i)));
    }
    out
}

/// What restoring `backup` would change on a mouse that holds `now`, by
/// profile. The last entry, under no profile, is which one is in use.
pub fn backup_changes(now: &Backup, backup: &Backup) -> Vec<(Option<ProfileSlot>, Vec<Change>)> {
    let mut out = Vec::new();
    for ((slot, held), wanted) in ProfileSlot::all().zip(&now.profiles).zip(&backup.profiles) {
        let mut found = match (held.settings(), wanted.settings()) {
            (Ok(held), Ok(wanted)) => changes(&held, &wanted),
            // What the mouse holds makes no sense, so all of it is sent.
            _ => vec![Change {
                what: "All settings",
                from: "unreadable".to_owned(),
                to: "as in the backup".to_owned(),
            }],
        };
        found.extend(meta_changes(
            &held.name,
            held.enabled,
            &wanted.name,
            wanted.enabled,
        ));
        if !found.is_empty() {
            out.push((Some(slot), found));
        }
    }
    if now.active != backup.active {
        out.push((
            None,
            vec![Change {
                what: "Profile in use",
                from: now.active.get().to_string(),
                to: backup.active.get().to_string(),
            }],
        ));
    }
    out
}

/// Differences in a profile's name or enabled flag.
pub fn meta_changes(
    base_name: &str,
    base_enabled: bool,
    draft_name: &str,
    draft_enabled: bool,
) -> Vec<Change> {
    let mut out = Vec::new();
    if base_name != draft_name {
        let show = |s: &str| {
            if s.is_empty() {
                "(no name)".to_owned()
            } else {
                s.to_owned()
            }
        };
        out.push(Change {
            what: "Profile name",
            from: show(base_name),
            to: show(draft_name),
        });
    }
    if base_enabled != draft_enabled {
        let on = |v: bool| if v { "Enabled" } else { "Disabled" }.to_owned();
        out.push(Change {
            what: "Profile enabled",
            from: on(base_enabled),
            to: on(draft_enabled),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use inzone_core::read::{ButtonMode, ProfileFunction};
    use inzone_core::settings::{Dpi, PollingRate};

    use super::*;

    fn settings() -> ProfileSettings {
        ProfileSettings {
            function: ProfileFunction {
                polling_rate: PollingRate::Hz1000,
                angle_snap: false,
                lift_off: LiftOff::Short,
                dpi: Dpi::new(800).unwrap(),
                motion_sync: true,
                led: Led {
                    brightness: 100,
                    red: 0xff,
                    green: 0xff,
                    blue: 0xff,
                },
            },
            modes: [ButtonMode::Default; 5],
            targets: [KeyAction::None; 5],
        }
    }

    fn slot() -> ProfileSlot {
        ProfileSlot::new(2).unwrap()
    }

    #[test]
    fn every_offered_choice_can_be_encoded_and_has_its_own_name() {
        let before = settings();
        let mut names = std::collections::HashSet::new();
        for kind in ActionKind::ALL {
            for choice in kind.choices() {
                let mut after = before;
                after.set_button(0, choice);
                before.frames_to(&after, slot()).unwrap();
                assert_eq!(ActionKind::of(choice), kind);
                let name = describe(choice);
                assert!(!name.contains("0x"), "{name}");
                assert!(names.insert(name));
            }
        }
        assert_eq!(names.len(), BUTTONS.len() + MEDIA_USAGES.len());
    }

    #[test]
    fn changes_line_up_with_the_frames() {
        let before = settings();
        let mut after = before;
        after.function.dpi = Dpi::new(1600).unwrap();
        after.function.angle_snap = true;
        after.function.led.brightness = 40;
        after.set_button(4, ButtonChoice::Remap(KeyAction::Media(0xcd)));
        let changes = super::changes(&before, &after);
        assert_eq!(
            changes.len(),
            before.frames_to(&after, slot()).unwrap().len()
        );
        assert_eq!(
            changes.last(),
            Some(&Change {
                what: "Side 2",
                from: "Default".into(),
                to: "Play/pause".into(),
            })
        );
    }
}
