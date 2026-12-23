//! Keyboard shortcuts: from what GPUI reports to what the mouse stores.
//!
//! The mouse stores a HID usage, which names a position on the keyboard. GPUI
//! reports the character on the key, so the tables below assume a US layout;
//! on another layout a recorded punctuation key can land on a different
//! position. GPUI also does not tell left from right modifiers, nor the
//! numpad digits from the top row; recording picks the left and top-row ones.

use gpui_kit::Keystroke;
use inzone_core::read::KeyAction;
use inzone_core::write::key_usage_allowed;

pub const CTRL: u8 = 0x01;
pub const SHIFT: u8 = 0x02;
pub const ALT: u8 = 0x04;
pub const GUI: u8 = 0x08;
pub const RCTRL: u8 = 0x10;
pub const RSHIFT: u8 = 0x20;
pub const RALT: u8 = 0x40;
pub const RGUI: u8 = 0x80;

pub const GUI_LABEL: &str = if cfg!(target_os = "macos") {
    "Cmd"
} else if cfg!(target_os = "windows") {
    "Win"
} else {
    "Super"
};

/// Modifier bit values paired with display labels, left side first.
pub fn modifier_choices() -> [(u8, String); 8] {
    [
        (CTRL, "Ctrl".to_owned()),
        (SHIFT, "Shift".to_owned()),
        (ALT, "Alt".to_owned()),
        (GUI, GUI_LABEL.to_owned()),
        (RCTRL, "Right Ctrl".to_owned()),
        (RSHIFT, "Right Shift".to_owned()),
        (RALT, "Right Alt".to_owned()),
        (RGUI, format!("Right {GUI_LABEL}")),
    ]
}

/// Extra allowed HID keyboard usages that GPUI key recording cannot distinguish
/// or does not report directly (locks, numpad, menu, power).
const EXTRA_USAGES: [(u8, &str); 20] = [
    (0x39, "Caps Lock"),
    (0x47, "Scroll Lock"),
    (0x53, "Num Lock"),
    (0x54, "Numpad /"),
    (0x55, "Numpad *"),
    (0x56, "Numpad -"),
    (0x57, "Numpad +"),
    (0x58, "Numpad Enter"),
    (0x59, "Numpad 1"),
    (0x5a, "Numpad 2"),
    (0x5b, "Numpad 3"),
    (0x5c, "Numpad 4"),
    (0x5d, "Numpad 5"),
    (0x5e, "Numpad 6"),
    (0x5f, "Numpad 7"),
    (0x60, "Numpad 8"),
    (0x61, "Numpad 9"),
    (0x62, "Numpad 0"),
    (0x63, "Numpad ."),
    (0x65, "Menu"),
];

const EXTRA_USAGES_TAIL: [(u8, &str); 2] = [(0x66, "Power"), (0x67, "Numpad =")];

/// GPUI key name, label, HID usage. Letters, digits and F-keys are computed.
const NAMED: [(&str, &str, u8); 28] = [
    ("enter", "Enter", 0x28),
    ("escape", "Esc", 0x29),
    ("backspace", "Backspace", 0x2a),
    ("tab", "Tab", 0x2b),
    ("space", "Space", 0x2c),
    ("-", "-", 0x2d),
    ("=", "=", 0x2e),
    ("[", "[", 0x2f),
    ("]", "]", 0x30),
    ("\\", "\\", 0x31),
    (";", ";", 0x33),
    ("'", "'", 0x34),
    ("`", "`", 0x35),
    (",", ",", 0x36),
    (".", ".", 0x37),
    ("/", "/", 0x38),
    ("print", "Print Screen", 0x46),
    ("pause", "Pause", 0x48),
    ("insert", "Insert", 0x49),
    ("home", "Home", 0x4a),
    ("pageup", "Page Up", 0x4b),
    ("delete", "Delete", 0x4c),
    ("end", "End", 0x4d),
    ("pagedown", "Page Down", 0x4e),
    ("right", "Right", 0x4f),
    ("left", "Left", 0x50),
    ("down", "Down", 0x51),
    ("up", "Up", 0x52),
];

/// Characters GPUI reports in place of Shift plus a key.
const SHIFTED: [(&str, &str); 21] = [
    ("!", "1"),
    ("@", "2"),
    ("#", "3"),
    ("$", "4"),
    ("%", "5"),
    ("^", "6"),
    ("&", "7"),
    ("*", "8"),
    ("(", "9"),
    (")", "0"),
    ("_", "-"),
    ("+", "="),
    ("{", "["),
    ("}", "]"),
    ("|", "\\"),
    (":", ";"),
    ("\"", "'"),
    ("~", "`"),
    ("<", ","),
    (">", "."),
    ("?", "/"),
];

fn usage_of(key: &str) -> Option<u8> {
    if let [c] = key.as_bytes() {
        match c {
            b'a'..=b'z' => return Some(0x04 + (c - b'a')),
            // HID puts 1..9 at 0x1E..0x26 and 0 after them at 0x27.
            b'1'..=b'9' => return Some(0x1e + (c - b'1')),
            b'0' => return Some(0x27),
            _ => {}
        }
    }
    if let Some(n) = key.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()) {
        return match n {
            1..=12 => Some(0x3a + n - 1),
            13..=24 => Some(0x68 + n - 13),
            _ => None,
        };
    }
    NAMED.iter().find(|k| k.0 == key).map(|k| k.2)
}

/// Whether this is a modifier on its own, which is not a shortcut yet.
pub fn is_bare_modifier(keystroke: &Keystroke) -> bool {
    matches!(
        keystroke.key.as_str(),
        "" | "shift"
            | "control"
            | "ctrl"
            | "alt"
            | "platform"
            | "cmd"
            | "super"
            | "win"
            | "fn"
            | "function"
    )
}

/// The shortcut a mouse button would send for `keystroke`; `None` when the
/// key is not one the mouse is known to accept.
pub fn shortcut(keystroke: &Keystroke) -> Option<KeyAction> {
    let m = &keystroke.modifiers;
    let mut shift = m.shift;
    let mut key = keystroke.key.clone();
    if let Some((_, plain)) = SHIFTED.iter().find(|s| s.0 == key) {
        shift = true;
        key = (*plain).to_owned();
    } else if key.len() == 1 && key.as_bytes()[0].is_ascii_uppercase() {
        shift = true;
        key.make_ascii_lowercase();
    }
    let usage = usage_of(&key).filter(|&u| key_usage_allowed(u))?;
    let bit = |on: bool, bit: u8| if on { bit } else { 0 };
    Some(KeyAction::Keyboard {
        modifiers: bit(m.control, CTRL)
            | bit(shift, SHIFT)
            | bit(m.alt, ALT)
            | bit(m.platform, GUI),
        usage,
    })
}

pub fn usage_label(usage: u8) -> String {
    match usage {
        0x04..=0x1d => char::from(b'A' + usage - 0x04).to_string(),
        0x1e..=0x26 => char::from(b'1' + usage - 0x1e).to_string(),
        0x27 => "0".to_owned(),
        0x3a..=0x45 => format!("F{}", usage - 0x3a + 1),
        0x68..=0x73 => format!("F{}", usage - 0x68 + 13),
        _ => {
            if let Some((_, label, _)) = NAMED.iter().find(|k| k.2 == usage) {
                (*label).to_owned()
            } else if let Some((_, label)) = EXTRA_USAGES
                .iter()
                .chain(EXTRA_USAGES_TAIL.iter())
                .find(|k| k.0 == usage)
            {
                (*label).to_owned()
            } else {
                format!("Key {usage:#04x}")
            }
        }
    }
}

/// Every HID keyboard usage allowed by `inzone-core`, paired with its label.
pub fn all_key_choices() -> Vec<(u8, String)> {
    (0x04..=0x73u8)
        .filter(|&u| key_usage_allowed(u))
        .map(|u| (u, usage_label(u)))
        .collect()
}

/// The keys of a stored shortcut, modifiers first.
pub fn parts(modifiers: u8, usage: u8) -> Vec<String> {
    let names = ["Ctrl", "Shift", "Alt", GUI_LABEL];
    let mut out = Vec::new();
    for (i, name) in names.iter().enumerate() {
        if modifiers & (1 << i) != 0 {
            out.push((*name).to_owned());
        }
        if modifiers & (0x10 << i) != 0 {
            out.push(format!("Right {name}"));
        }
    }
    out.push(usage_label(usage));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(s: &'static str) -> Option<KeyAction> {
        shortcut(&Keystroke::parse(s).unwrap())
    }

    fn keyboard(modifiers: u8, usage: u8) -> Option<KeyAction> {
        Some(KeyAction::Keyboard { modifiers, usage })
    }

    #[test]
    fn records_letters_digits_and_named_keys() {
        assert_eq!(press("ctrl-c"), keyboard(CTRL, 0x06));
        assert_eq!(press("ctrl-shift-z"), keyboard(CTRL | SHIFT, 0x1d));
        assert_eq!(press("0"), keyboard(0, 0x27));
        assert_eq!(press("alt-f4"), keyboard(ALT, 0x3d));
        assert_eq!(press("f13"), keyboard(0, 0x68));
        assert_eq!(press("escape"), keyboard(0, 0x29));
    }

    #[test]
    fn a_shifted_character_is_its_key_plus_shift() {
        let stroke = Keystroke {
            key: "!".into(),
            ..Default::default()
        };
        assert_eq!(shortcut(&stroke), keyboard(SHIFT, 0x1e));
    }

    #[test]
    fn keys_the_mouse_does_not_know_are_refused() {
        assert_eq!(press("f25"), None);
        let stroke = Keystroke {
            key: "é".into(),
            ..Default::default()
        };
        assert_eq!(shortcut(&stroke), None);
    }

    #[test]
    fn every_recordable_key_is_accepted_and_named() {
        for (key, label, usage) in NAMED {
            assert_eq!(usage_of(key), Some(usage));
            assert!(key_usage_allowed(usage), "{key}");
            assert_eq!(usage_label(usage), label);
        }
    }

    #[test]
    fn parts_put_modifiers_first_and_tell_the_sides_apart() {
        assert_eq!(parts(CTRL | SHIFT, 0x06), ["Ctrl", "Shift", "C"]);
        assert_eq!(parts(0x10, 0x3a), ["Right Ctrl", "F1"]);
        assert_eq!(parts(0, 0x47), ["Scroll Lock"]);
        assert_eq!(parts(0, 0x32), ["Key 0x32"]);
    }

    #[test]
    fn every_allowed_usage_has_a_human_label() {
        let choices = all_key_choices();
        assert!(!choices.is_empty());
        for (usage, label) in choices {
            assert!(key_usage_allowed(usage), "{usage:#04x}");
            assert!(!label.starts_with("Key 0x"), "{usage:#04x}: {label}");
        }
    }
}
