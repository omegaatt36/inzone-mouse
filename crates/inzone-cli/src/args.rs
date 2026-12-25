//! Parsing of setting values typed on the command line.

use anyhow::{anyhow, bail, Result};
use inzone_core::read::{ButtonMode, KeyAction, Led, BUTTONS};
use inzone_core::write::MEDIA_USAGES;

/// `rrggbb` or `#rrggbb`.
pub fn parse_color(s: &str) -> Result<(u8, u8, u8)> {
    let hex = s.strip_prefix('#').unwrap_or(s);
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        bail!("colour {s:?} is not rrggbb");
    }
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).expect("checked hex");
    Ok((byte(0), byte(2), byte(4)))
}

pub fn led(color: &str, brightness: u8) -> Result<Led> {
    let (red, green, blue) = parse_color(color)?;
    Ok(Led {
        brightness,
        red,
        green,
        blue,
    })
}

/// Button name to its 1-based number.
pub fn button_number(name: &str) -> Result<u8> {
    BUTTONS
        .iter()
        .position(|b| *b == name)
        .map(|i| i as u8 + 1)
        .ok_or_else(|| anyhow!("button {name:?} is not one of {}", BUTTONS.join(", ")))
}

/// What a button should do:
///
/// - `default`, `off`
/// - `mouse:<button>`, e.g. `mouse:middle`
/// - `key:[mods+]<key>`, e.g. `key:a`, `key:ctrl+shift+0x2c`
/// - `media:<name>`, e.g. `media:play-pause`
pub fn button_action(s: &str) -> Result<(ButtonMode, Option<KeyAction>)> {
    match s {
        "default" => return Ok((ButtonMode::Default, None)),
        "off" => return Ok((ButtonMode::Off, None)),
        _ => {}
    }
    let (kind, rest) = s
        .split_once(':')
        .ok_or_else(|| anyhow!("button action {s:?}: use default, off, mouse:, key: or media:"))?;
    let action = match kind {
        "mouse" => KeyAction::Mouse(button_number(rest)?),
        "media" => {
            let usage = MEDIA_USAGES
                .iter()
                .find(|(name, _)| *name == rest)
                .map(|&(_, u)| u)
                .ok_or_else(|| {
                    let names: Vec<_> = MEDIA_USAGES.iter().map(|(n, _)| *n).collect();
                    anyhow!("media key {rest:?} is not one of {}", names.join(", "))
                })?;
            KeyAction::Media(usage)
        }
        "key" => {
            let mut parts: Vec<&str> = rest.split('+').collect();
            let key = parts.pop().unwrap_or_default();
            let mut modifiers = 0u8;
            for m in parts {
                modifiers |= modifier_bit(m)?;
            }
            KeyAction::Keyboard {
                modifiers,
                usage: key_usage(key)?,
            }
        }
        other => bail!("button action kind {other:?}: use mouse, key or media"),
    };
    Ok((ButtonMode::Remapped, Some(action)))
}

/// Modifier bits in boot keyboard order.
fn modifier_bit(name: &str) -> Result<u8> {
    Ok(match name {
        "ctrl" | "lctrl" => 0x01,
        "shift" | "lshift" => 0x02,
        "alt" | "lalt" => 0x04,
        "gui" | "lgui" | "win" | "cmd" => 0x08,
        "rctrl" => 0x10,
        "rshift" => 0x20,
        "ralt" => 0x40,
        "rgui" => 0x80,
        other => bail!("unknown modifier {other:?}"),
    })
}

/// A letter, a digit, `f1`..`f24`, a few named keys, or a raw HID usage as
/// `0x..` or decimal.
fn key_usage(key: &str) -> Result<u8> {
    let named = match key {
        "enter" => Some(0x28),
        "esc" => Some(0x29),
        "backspace" => Some(0x2a),
        "tab" => Some(0x2b),
        "space" => Some(0x2c),
        _ => None,
    };
    if let Some(u) = named {
        return Ok(u);
    }
    let mut chars = key.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        if c.is_ascii_lowercase() {
            return Ok(0x04 + (c as u8 - b'a'));
        }
        if c.is_ascii_digit() {
            // HID puts 1..9 at 0x1E..0x26 and 0 after them at 0x27.
            return Ok(if c == '0' {
                0x27
            } else {
                0x1e + (c as u8 - b'1')
            });
        }
    }
    if let Some(n) = key.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()) {
        return match n {
            1..=12 => Ok(0x3a + n - 1),
            13..=24 => Ok(0x68 + n - 13),
            _ => bail!("no F{n} key"),
        };
    }
    let raw = match key.strip_prefix("0x") {
        Some(h) => u8::from_str_radix(h, 16),
        None => key.parse::<u8>(),
    };
    raw.map_err(|_| anyhow!("key {key:?}: use a letter, digit, f1..f24, a name or a HID usage"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours() {
        assert_eq!(parse_color("#ff8000").unwrap(), (0xff, 0x80, 0x00));
        assert_eq!(parse_color("00ff00").unwrap(), (0, 0xff, 0));
        assert!(parse_color("fff").is_err());
        assert!(parse_color("gg0000").is_err());
    }

    #[test]
    fn button_names() {
        assert_eq!(button_number("left").unwrap(), 1);
        assert_eq!(button_number("side2").unwrap(), 5);
        assert!(button_number("side3").is_err());
    }

    #[test]
    fn button_actions() {
        assert_eq!(button_action("off").unwrap(), (ButtonMode::Off, None));
        assert_eq!(
            button_action("mouse:middle").unwrap(),
            (ButtonMode::Remapped, Some(KeyAction::Mouse(3)))
        );
        assert_eq!(
            button_action("key:a").unwrap().1,
            Some(KeyAction::Keyboard {
                modifiers: 0,
                usage: 0x04
            })
        );
        assert_eq!(
            button_action("key:ctrl+shift+space").unwrap().1,
            Some(KeyAction::Keyboard {
                modifiers: 0x03,
                usage: 0x2c
            })
        );
        assert_eq!(
            button_action("key:f13").unwrap().1,
            Some(KeyAction::Keyboard {
                modifiers: 0,
                usage: 0x68
            })
        );
        assert_eq!(
            button_action("key:0").unwrap().1,
            Some(KeyAction::Keyboard {
                modifiers: 0,
                usage: 0x27
            })
        );
        assert_eq!(
            button_action("media:volume-up").unwrap().1,
            Some(KeyAction::Media(0xe9))
        );
        assert!(button_action("media:eject").is_err());
        assert!(button_action("key:hyper+a").is_err());
        assert!(button_action("macro:1").is_err());
    }

    /// Against the keyboard page of the HID usage tables, not our own code.
    #[test]
    fn key_names() {
        let usage = |key: &str| match button_action(&format!("key:{key}")).unwrap().1 {
            Some(KeyAction::Keyboard {
                modifiers: 0,
                usage,
            }) => usage,
            other => panic!("{key} gave {other:?}"),
        };
        for (key, expected) in [
            ("enter", 0x28),
            ("esc", 0x29),
            ("backspace", 0x2a),
            ("tab", 0x2b),
            ("space", 0x2c),
            ("a", 0x04),
            ("m", 0x10),
            ("z", 0x1d),
            ("1", 0x1e),
            ("2", 0x1f),
            ("9", 0x26),
            ("0", 0x27),
            ("f", 0x09),
            ("f1", 0x3a),
            ("f2", 0x3b),
            ("f12", 0x45),
            ("f13", 0x68),
            ("f24", 0x73),
            // A raw usage, as hex or decimal.
            ("0x2c", 0x2c),
            ("44", 0x2c),
        ] {
            assert_eq!(usage(key), expected, "{key}");
        }
        for key in ["", "A", "f0", "f25", "0x100", "256", "home"] {
            assert!(button_action(&format!("key:{key}")).is_err(), "{key}");
        }
    }

    #[test]
    fn modifier_names() {
        for (names, bit) in [
            (&["ctrl", "lctrl"][..], 0x01),
            (&["shift", "lshift"], 0x02),
            (&["alt", "lalt"], 0x04),
            (&["gui", "lgui", "win", "cmd"], 0x08),
            (&["rctrl"], 0x10),
            (&["rshift"], 0x20),
            (&["ralt"], 0x40),
            (&["rgui"], 0x80),
        ] {
            for name in names {
                assert_eq!(
                    button_action(&format!("key:{name}+a")).unwrap().1,
                    Some(KeyAction::Keyboard {
                        modifiers: bit,
                        usage: 0x04
                    }),
                    "{name}"
                );
            }
        }
        // Naming one twice does not switch it off again.
        assert_eq!(
            button_action("key:ctrl+lctrl+a").unwrap(),
            button_action("key:ctrl+a").unwrap()
        );
    }
}
