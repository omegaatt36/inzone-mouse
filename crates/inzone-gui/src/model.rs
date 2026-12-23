//! What the window shows and edits, kept free of GPUI so it can be tested
//! without a display.

use inzone_core::frame::Frame;
use inzone_core::ids::Link;
use inzone_core::left_click;
use inzone_core::read::{
    BatteryLevel, ButtonMode, DeviceInfo, KeyAction, Led, ProfileFunction, BUTTONS,
};
use inzone_core::settings::{LiftOff, ProfileSlot};
use inzone_core::write::{self, EncodeError, MEDIA_USAGES};

use crate::keys;

/// Everything read from the mouse in one refresh.
#[derive(Debug, Clone)]
pub struct Snapshot {
    pub path: String,
    pub link: Option<Link>,
    pub info: DeviceInfo,
    /// Only asked over the dongle; `None` on the cable.
    pub wireless_connected: Option<bool>,
    /// Missing when the dongle cannot see the mouse.
    pub power: Option<Power>,
    pub profiles: Vec<ProfileSummary>,
    /// The profile whose settings were read, which is not always the active
    /// one: the window can look at any of the four.
    pub slot: ProfileSlot,
    pub settings: Option<ProfileSettings>,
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

/// One profile's editable settings, as the mouse reports them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProfileSettings {
    pub function: ProfileFunction,
    pub modes: [ButtonMode; 5],
    /// Remap targets. Only meaningful where the mode is `Remapped`; the mouse
    /// reports an empty target for the others.
    pub targets: [KeyAction; 5],
}

/// What one button does, as the window offers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonChoice {
    Default,
    Off,
    Remap(KeyAction),
}

impl ProfileSettings {
    pub fn button(&self, index: usize) -> ButtonChoice {
        match self.modes[index] {
            ButtonMode::Default => ButtonChoice::Default,
            ButtonMode::Off => ButtonChoice::Off,
            ButtonMode::Remapped => ButtonChoice::Remap(self.targets[index]),
        }
    }

    pub fn has_left_click(&self) -> bool {
        left_click::has_left_click(&self.modes, &self.targets)
    }

    pub fn set_button(&mut self, index: usize, choice: ButtonChoice) {
        let (mode, target) = match choice {
            ButtonChoice::Default => (ButtonMode::Default, KeyAction::None),
            ButtonChoice::Off => (ButtonMode::Off, KeyAction::None),
            ButtonChoice::Remap(action) => (ButtonMode::Remapped, action),
        };
        self.modes[index] = mode;
        self.targets[index] = target;
    }

    /// The set frames that turn `self` into `edited`, one per changed
    /// setting, in the order the CLI would send them one by one.
    pub fn frames_to(
        &self,
        edited: &ProfileSettings,
        slot: ProfileSlot,
    ) -> Result<Vec<Frame>, EncodeError> {
        let (a, b) = (&self.function, &edited.function);
        let mut frames = Vec::new();
        if a.dpi != b.dpi {
            frames.push(write::dpi(slot, b.dpi));
        }
        if a.polling_rate != b.polling_rate {
            frames.push(write::polling_rate(slot, b.polling_rate));
        }
        if a.lift_off != b.lift_off {
            frames.push(write::lift_off(slot, b.lift_off));
        }
        if a.motion_sync != b.motion_sync {
            frames.push(write::motion_sync(slot, b.motion_sync));
        }
        if a.angle_snap != b.angle_snap {
            frames.push(write::angle_snap(slot, b.angle_snap));
        }
        if a.led != b.led {
            frames.push(write::led(slot, b.led)?);
        }
        for i in 0..BUTTONS.len() {
            let choice = edited.button(i);
            if self.button(i) == choice {
                continue;
            }
            let (mode, target) = match choice {
                ButtonChoice::Default => (ButtonMode::Default, None),
                ButtonChoice::Off => (ButtonMode::Off, None),
                ButtonChoice::Remap(action) => (ButtonMode::Remapped, Some(action)),
            };
            frames.push(write::button(slot, i as u8 + 1, mode, target)?);
        }
        Ok(frames)
    }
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

impl ProfileSettings {
    /// What differs in `edited`, one entry per frame `frames_to` would build
    /// and in the same order.
    pub fn changes_to(&self, edited: &ProfileSettings) -> Vec<Change> {
        let (a, b) = (&self.function, &edited.function);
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
            push(what, describe(self.button(i)), describe(edited.button(i)));
        }
        out
    }

    /// Carries the edits made on top of `self` over to `fresh`, a newer read
    /// of the same profile. Only what the user touched is kept, so a value
    /// that changed on the mouse meanwhile is not written back.
    pub fn rebase(&self, edited: &ProfileSettings, fresh: &ProfileSettings) -> ProfileSettings {
        let mut out = *fresh;
        let (a, b) = (&self.function, &edited.function);
        let f = &mut out.function;
        if a.dpi != b.dpi {
            f.dpi = b.dpi;
        }
        if a.polling_rate != b.polling_rate {
            f.polling_rate = b.polling_rate;
        }
        if a.lift_off != b.lift_off {
            f.lift_off = b.lift_off;
        }
        if a.motion_sync != b.motion_sync {
            f.motion_sync = b.motion_sync;
        }
        if a.angle_snap != b.angle_snap {
            f.angle_snap = b.angle_snap;
        }
        if a.led != b.led {
            f.led = b.led;
        }
        for i in 0..BUTTONS.len() {
            if self.button(i) != edited.button(i) {
                out.set_button(i, edited.button(i));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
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
    fn no_edit_sends_nothing() {
        let s = settings();
        assert!(s.frames_to(&s, slot()).unwrap().is_empty());
    }

    #[test]
    fn each_change_is_one_frame_matching_the_write_encoder() {
        let before = settings();
        let mut after = before;
        after.function.dpi = Dpi::new(1600).unwrap();
        after.function.polling_rate = PollingRate::Hz4000;
        after.function.led.brightness = 40;
        after.set_button(4, ButtonChoice::Remap(KeyAction::Media(0xcd)));

        let frames = before.frames_to(&after, slot()).unwrap();
        assert_eq!(
            frames,
            vec![
                write::dpi(slot(), after.function.dpi),
                write::polling_rate(slot(), PollingRate::Hz4000),
                write::led(slot(), after.function.led).unwrap(),
                write::button(
                    slot(),
                    5,
                    ButtonMode::Remapped,
                    Some(KeyAction::Media(0xcd))
                )
                .unwrap(),
            ]
        );
    }

    #[test]
    fn switching_a_button_back_to_default_clears_its_target() {
        let mut before = settings();
        before.set_button(3, ButtonChoice::Remap(KeyAction::Mouse(3)));
        let mut after = before;
        after.set_button(3, ButtonChoice::Default);
        assert_eq!(after.targets[3], KeyAction::None);
        let frames = before.frames_to(&after, slot()).unwrap();
        assert_eq!(
            frames,
            vec![write::button(slot(), 4, ButtonMode::Default, None).unwrap()]
        );
    }

    #[test]
    fn bad_brightness_is_refused_before_anything_is_sent() {
        let before = settings();
        let mut after = before;
        after.function.led.brightness = 101;
        assert_eq!(
            before.frames_to(&after, slot()),
            Err(EncodeError::Brightness(101))
        );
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
        let changes = before.changes_to(&after);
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

    #[test]
    fn rebase_keeps_edits_and_takes_the_rest_from_the_mouse() {
        let base = settings();
        let mut edited = base;
        edited.function.dpi = Dpi::new(1600).unwrap();
        edited.set_button(3, ButtonChoice::Off);
        let mut fresh = base;
        fresh.function.motion_sync = false;
        fresh.function.dpi = Dpi::new(400).unwrap();

        let out = base.rebase(&edited, &fresh);
        assert_eq!(out.function.dpi.get(), 1600);
        assert!(!out.function.motion_sync);
        assert_eq!(out.button(3), ButtonChoice::Off);
        assert_eq!(out.button(4), ButtonChoice::Default);
    }
}
