//! What the window shows and edits, kept free of GPUI so it can be tested
//! without a display.

use inzone_core::frame::Frame;
use inzone_core::ids::Link;
use inzone_core::read::{
    BatteryLevel, ButtonMode, DeviceInfo, KeyAction, ProfileFunction, BUTTONS,
};
use inzone_core::settings::ProfileSlot;
use inzone_core::write::{self, EncodeError, MEDIA_USAGES};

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

/// Short text for a button's action.
pub fn describe(choice: ButtonChoice) -> String {
    match choice {
        ButtonChoice::Default => "Default".to_owned(),
        ButtonChoice::Off => "Off".to_owned(),
        ButtonChoice::Remap(KeyAction::None) => "Nothing".to_owned(),
        ButtonChoice::Remap(KeyAction::Mouse(b)) => {
            match BUTTONS.get(usize::from(b).wrapping_sub(1)) {
                Some(name) => format!("Mouse {name}"),
                None => format!("Mouse button {b}"),
            }
        }
        ButtonChoice::Remap(KeyAction::Media(u)) => match MEDIA_USAGES.iter().find(|m| m.1 == u) {
            Some((name, _)) => format!("Media {name}"),
            None => format!("Media {u:#06x}"),
        },
        ButtonChoice::Remap(KeyAction::Keyboard { modifiers, usage }) => {
            format!("Key {usage:#04x} (modifiers {modifiers:#010b})")
        }
    }
}

/// The choices the button picker offers. Keyboard shortcuts are left out:
/// picking one needs key capture, which the skeleton does not have yet, so
/// they stay on the CLI's `set button ... key:...`.
pub fn button_choices() -> Vec<ButtonChoice> {
    let mut out = vec![ButtonChoice::Default, ButtonChoice::Off];
    out.extend((1..=5).map(|b| ButtonChoice::Remap(KeyAction::Mouse(b))));
    out.extend(
        MEDIA_USAGES
            .iter()
            .map(|&(_, u)| ButtonChoice::Remap(KeyAction::Media(u))),
    );
    out
}

#[cfg(test)]
mod tests {
    use inzone_core::read::Led;
    use inzone_core::settings::{Dpi, LiftOff, PollingRate};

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
    fn every_offered_choice_can_be_encoded() {
        let before = settings();
        for choice in button_choices() {
            let mut after = before;
            after.set_button(0, choice);
            before.frames_to(&after, slot()).unwrap();
            assert!(!describe(choice).is_empty());
        }
    }
}
