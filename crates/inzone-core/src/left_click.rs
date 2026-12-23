//! Guards against a profile that has no left click.
//!
//! With such a profile in use the mouse can no longer click the button that
//! would undo it, so both programs ask before writing one.

use crate::read::{ButtonMode, KeyAction};
use crate::settings::ProfileSlot;

const LEFT: usize = 0;
const LEFT_CLICK: KeyAction = KeyAction::Mouse(1);

/// Whether any of the five buttons still sends a left click. A default left
/// button counts; the other buttons do not send one by default.
pub fn has_left_click(modes: &[ButtonMode; 5], targets: &[KeyAction; 5]) -> bool {
    modes
        .iter()
        .zip(targets)
        .enumerate()
        .any(|(i, (mode, target))| match mode {
            ButtonMode::Default => i == LEFT,
            ButtonMode::Remapped => *target == LEFT_CLICK,
            ButtonMode::Off => false,
        })
}

/// The command that gives a profile its left click back, which can be typed
/// without a mouse.
pub fn undo_command(slot: ProfileSlot) -> String {
    format!(
        "inzone set --profile {} --allow-write --save button left default",
        slot.get()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use ButtonMode::{Default, Off, Remapped};

    const NONE: [KeyAction; 5] = [KeyAction::None; 5];

    #[test]
    fn the_factory_buttons_have_one() {
        assert!(has_left_click(&[Default; 5], &NONE));
    }

    #[test]
    fn it_is_gone_once_the_left_button_does_something_else() {
        let mut modes = [Default; 5];
        modes[0] = Off;
        assert!(!has_left_click(&modes, &NONE));

        modes[0] = Remapped;
        for other in [
            KeyAction::Mouse(2),
            KeyAction::Media(0xcd),
            KeyAction::Keyboard {
                modifiers: 0,
                usage: 0x04,
            },
        ] {
            let mut targets = NONE;
            targets[0] = other;
            assert!(!has_left_click(&modes, &targets), "{other:?}");
        }
    }

    #[test]
    fn another_button_can_take_it_over() {
        let mut modes = [Default; 5];
        let mut targets = NONE;
        modes[0] = Off;
        modes[4] = Remapped;
        targets[4] = LEFT_CLICK;
        assert!(has_left_click(&modes, &targets));

        // A target left behind on a button that does not use it is no click.
        modes[4] = Off;
        assert!(!has_left_click(&modes, &targets));
    }
}
