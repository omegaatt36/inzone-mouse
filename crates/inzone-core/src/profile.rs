//! One profile's settings as a whole: what differs between two versions of it,
//! and which requests turn one into the other.

use crate::frame::Frame;
use crate::left_click;
use crate::read::{ButtonMode, KeyAction, ProfileFunction, BUTTONS};
use crate::settings::ProfileSlot;
use crate::write::{self, EncodeError};

/// One profile's editable settings, as the mouse reports them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProfileSettings {
    pub function: ProfileFunction,
    pub modes: [ButtonMode; 5],
    /// Remap targets. Only meaningful where the mode is `Remapped`; the mouse
    /// reports an empty target for the others.
    pub targets: [KeyAction; 5],
}

/// What one button does.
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
    /// setting.
    pub fn frames_to(
        &self,
        edited: &ProfileSettings,
        slot: ProfileSlot,
    ) -> Result<Vec<Frame>, EncodeError> {
        edited.frames_since(Some(self), slot)
    }

    /// The set frames for every setting in `self`, for when it is not known
    /// what the mouse holds.
    pub fn all_frames(&self, slot: ProfileSlot) -> Result<Vec<Frame>, EncodeError> {
        self.frames_since(None, slot)
    }

    fn frames_since(
        &self,
        before: Option<&ProfileSettings>,
        slot: ProfileSlot,
    ) -> Result<Vec<Frame>, EncodeError> {
        let new = &self.function;
        let old = before.map(|b| &b.function);
        let mut frames = Vec::new();
        if old.is_none_or(|old| old.dpi != new.dpi) {
            frames.push(write::dpi(slot, new.dpi));
        }
        if old.is_none_or(|old| old.polling_rate != new.polling_rate) {
            frames.push(write::polling_rate(slot, new.polling_rate));
        }
        if old.is_none_or(|old| old.lift_off != new.lift_off) {
            frames.push(write::lift_off(slot, new.lift_off));
        }
        if old.is_none_or(|old| old.motion_sync != new.motion_sync) {
            frames.push(write::motion_sync(slot, new.motion_sync));
        }
        if old.is_none_or(|old| old.angle_snap != new.angle_snap) {
            frames.push(write::angle_snap(slot, new.angle_snap));
        }
        if old.is_none_or(|old| old.led != new.led) {
            frames.push(write::led(slot, new.led)?);
        }
        for i in 0..BUTTONS.len() {
            let choice = self.button(i);
            if before.is_some_and(|b| b.button(i) == choice) {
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
    use proptest::prelude::*;

    use crate::read::Led;
    use crate::settings::{Dpi, LiftOff, PollingRate};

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

    /// Any settings the mouse may hold. Often two of them share a value.
    fn any_settings() -> impl Strategy<Value = ProfileSettings> {
        let function = (
            prop::sample::select(PollingRate::ALL.to_vec()),
            any::<bool>(),
            prop::sample::select(vec![LiftOff::Short, LiftOff::Middle, LiftOff::Long]),
            prop::sample::select(vec![100, 800, 1600, 30000]),
            any::<bool>(),
            (0..=2u8, 0..=2u8, 0..=2u8, 0..=2u8),
        )
            .prop_map(
                |(polling_rate, angle_snap, lift_off, dpi, motion_sync, led)| {
                    let (brightness, red, green, blue) = led;
                    ProfileFunction {
                        polling_rate,
                        angle_snap,
                        lift_off,
                        dpi: Dpi::new(dpi).unwrap(),
                        motion_sync,
                        led: Led {
                            brightness,
                            red,
                            green,
                            blue,
                        },
                    }
                },
            );
        let choice = prop_oneof![
            Just(ButtonChoice::Default),
            Just(ButtonChoice::Off),
            (1..=5u8).prop_map(|b| ButtonChoice::Remap(KeyAction::Mouse(b))),
        ];
        (function, prop::collection::vec(choice, 5)).prop_map(|(function, choices)| {
            let mut settings = ProfileSettings {
                function,
                modes: [ButtonMode::Default; 5],
                targets: [KeyAction::None; 5],
            };
            for (i, choice) in choices.into_iter().enumerate() {
                settings.set_button(i, choice);
            }
            settings
        })
    }

    /// Every setting that can be changed on its own.
    fn each(s: &ProfileSettings) -> Vec<String> {
        let f = &s.function;
        let mut all = vec![
            format!("{:?}", f.dpi),
            format!("{:?}", f.polling_rate),
            format!("{:?}", f.lift_off),
            format!("motion sync {}", f.motion_sync),
            format!("angle snap {}", f.angle_snap),
            format!("{:?}", f.led),
        ];
        all.extend((0..5).map(|i| format!("{:?}", s.button(i))));
        all
    }

    proptest! {
        #[test]
        fn rebase_keeps_each_edit_and_nothing_else(
            base in any_settings(),
            edited in any_settings(),
            fresh in any_settings(),
        ) {
            let out = each(&base.rebase(&edited, &fresh));
            let (base, edited, fresh) = (each(&base), each(&edited), each(&fresh));
            for i in 0..out.len() {
                let touched = base[i] != edited[i];
                prop_assert_eq!(&out[i], if touched { &edited[i] } else { &fresh[i] });
            }
        }

        #[test]
        fn each_setting_that_differs_is_one_frame(
            before in any_settings(),
            after in any_settings(),
        ) {
            let differ = each(&before).iter().zip(each(&after)).filter(|(a, b)| *a != b).count();
            prop_assert_eq!(before.frames_to(&after, slot()).unwrap().len(), differ);
            prop_assert_eq!(after.all_frames(slot()).unwrap().len(), each(&after).len());
        }
    }
}
