//! Encoders for set requests.
//!
//! Each function returns the frames to send, in order. The mouse answers each
//! frame with an ack. Layouts follow `docs/protocol.md`, which comes from
//! Sony's web app and says what a real mouse has been seen to take.

use thiserror::Error;

use crate::frame::{Frame, Packet, SetIndex, NAME_SLOT_LEN};
use crate::read::{ButtonMode, KeyAction, Led, ProfileFunction};
use crate::settings::{Dpi, LiftOff, PollingRate, ProfileSlot};

#[derive(Debug, Error, PartialEq, Eq)]
pub enum EncodeError {
    #[error("LED brightness {0} is over 100")]
    Brightness(u8),
    #[error("button {0} is outside 1..=5")]
    Button(u8),
    #[error("mouse button target {0} is outside 1..=5")]
    MouseTarget(u8),
    #[error("keyboard usage {0:#04x} is not one Sony's app offers")]
    KeyUsage(u8),
    #[error("media usage {0:#06x} is not one Sony's app offers")]
    MediaUsage(u16),
    #[error("a remapped button needs a target")]
    MissingTarget,
    #[error("profile name is {0} characters, maximum is {MAX_PROFILE_NAME_CHARS}")]
    ProfileNameTooLong(usize),
}

pub const MAX_PROFILE_NAME_CHARS: usize = 64;
const PROFILE_NAME_CHUNK_CHARS: usize = 15;

/// Consumer usages the web app lets a button send.
pub const MEDIA_USAGES: [(&str, u16); 7] = [
    ("play-pause", 0xcd),
    ("stop", 0xb7),
    ("previous", 0xb6),
    ("next", 0xb5),
    ("mute", 0xe2),
    ("volume-down", 0xea),
    ("volume-up", 0xe9),
];

/// Keyboard usages the web app offers: letters, digits, the F-keys up to
/// F24, navigation and numpad keys. 0x32 (non-US #) and 0x64 (non-US backslash) are
/// not in its list.
pub fn key_usage_allowed(usage: u8) -> bool {
    (0x04..=0x73).contains(&usage) && usage != 0x32 && usage != 0x64
}

fn profile_packet(slot: ProfileSlot) -> Packet {
    Packet::new(slot.get(), 0)
}

fn flag(b: bool) -> u8 {
    u8::from(b)
}

pub fn active_profile(slot: ProfileSlot) -> Frame {
    Frame::set(SetIndex::ActiveProfile, Packet(0), vec![slot.get()])
}

/// Encodes which of the four onboard profile slots are enabled (bit 0 = slot 1).
pub fn profile_enable(enabled: [bool; 4]) -> Frame {
    let bits = enabled
        .iter()
        .enumerate()
        .fold(0u8, |acc, (i, &on)| acc | (u8::from(on) << i));
    Frame::set(SetIndex::ProfileEnable, Packet(0), vec![bits])
}

/// Encodes a profile name as multi-part frames: part 0 holds the character
/// count, and parts 1.. carry up to 15 characters each in 4-byte UTF-8 slots.
pub fn profile_name(slot: ProfileSlot, name: &str) -> Result<Vec<Frame>, EncodeError> {
    let chars: Vec<char> = name.chars().collect();
    if chars.len() > MAX_PROFILE_NAME_CHARS {
        return Err(EncodeError::ProfileNameTooLong(chars.len()));
    }
    let p = slot.get();
    let mut frames = vec![Frame::set(
        SetIndex::ProfileName,
        Packet::new(p, 0),
        vec![chars.len() as u8],
    )];
    for (i, chunk) in chars.chunks(PROFILE_NAME_CHUNK_CHARS).enumerate() {
        let mut data = Vec::with_capacity(chunk.len() * NAME_SLOT_LEN);
        for c in chunk {
            let mut slot_bytes = [0u8; NAME_SLOT_LEN];
            c.encode_utf8(&mut slot_bytes);
            data.extend(slot_bytes);
        }
        frames.push(Frame::set(
            SetIndex::ProfileName,
            Packet::new(p, i as u8 + 1),
            data,
        ));
    }
    Ok(frames)
}

pub fn dpi(slot: ProfileSlot, dpi: Dpi) -> Frame {
    Frame::set(SetIndex::Dpi, profile_packet(slot), dpi.to_wire().to_vec())
}

pub fn polling_rate(slot: ProfileSlot, rate: PollingRate) -> Frame {
    Frame::set(
        SetIndex::PollingRate,
        profile_packet(slot),
        vec![rate as u8],
    )
}

pub fn lift_off(slot: ProfileSlot, lift_off: LiftOff) -> Frame {
    Frame::set(
        SetIndex::LiftOff,
        profile_packet(slot),
        vec![lift_off as u8],
    )
}

pub fn angle_snap(slot: ProfileSlot, on: bool) -> Frame {
    Frame::set(SetIndex::AngleSnap, profile_packet(slot), vec![flag(on)])
}

pub fn motion_sync(slot: ProfileSlot, on: bool) -> Frame {
    Frame::set(SetIndex::MotionSync, profile_packet(slot), vec![flag(on)])
}

pub fn led(slot: ProfileSlot, led: Led) -> Result<Frame, EncodeError> {
    check_led(led)?;
    Ok(Frame::set(
        SetIndex::Led,
        profile_packet(slot),
        vec![led.brightness, led.red, led.green, led.blue],
    ))
}

fn check_led(led: Led) -> Result<(), EncodeError> {
    if led.brightness > 100 {
        return Err(EncodeError::Brightness(led.brightness));
    }
    Ok(())
}

pub fn mode_byte(mode: ButtonMode) -> u8 {
    match mode {
        ButtonMode::Default => 0xff,
        ButtonMode::Off => 0x00,
        ButtonMode::Remapped => 0x40,
    }
}

/// The 3-byte remap target in set button and save profile. For a mouse button
/// the web app leaves the last byte 0 and ignores it when reading.
pub fn key_action_bytes(action: KeyAction) -> Result<[u8; 3], EncodeError> {
    Ok(match action {
        KeyAction::None => [0xff, 0xff, 0xff],
        KeyAction::Mouse(b) => {
            if !(1..=5).contains(&b) {
                return Err(EncodeError::MouseTarget(b));
            }
            [0x00, b, 0x00]
        }
        KeyAction::Keyboard { modifiers, usage } => {
            if !key_usage_allowed(usage) {
                return Err(EncodeError::KeyUsage(usage));
            }
            [0x01, modifiers, usage]
        }
        KeyAction::Media(u) => {
            if !MEDIA_USAGES.iter().any(|&(_, m)| m == u) {
                return Err(EncodeError::MediaUsage(u));
            }
            let [lo, hi] = u.to_le_bytes();
            [0x02, lo, hi]
        }
    })
}

/// Sets one button. `button` is 1..=5 in the order of `read::BUTTONS`.
/// `target` is only used, and only required, when `mode` is `Remapped`.
pub fn button(
    slot: ProfileSlot,
    button: u8,
    mode: ButtonMode,
    target: Option<KeyAction>,
) -> Result<Frame, EncodeError> {
    if !(1..=5).contains(&button) {
        return Err(EncodeError::Button(button));
    }
    let tail = match mode {
        ButtonMode::Remapped => key_action_bytes(target.ok_or(EncodeError::MissingTarget)?)?,
        _ => [0xff, 0xff, 0xff],
    };
    let mut data = vec![button, mode_byte(mode), 0, 0];
    data.extend(tail);
    Ok(Frame::set(SetIndex::Button, profile_packet(slot), data))
}

/// The 10-byte profile function block, the inverse of `read::profile_function`.
pub fn profile_function_bytes(pf: &ProfileFunction) -> Result<[u8; 10], EncodeError> {
    check_led(pf.led)?;
    let [lo, hi] = pf.dpi.to_wire();
    Ok([
        pf.polling_rate as u8,
        flag(pf.angle_snap),
        pf.lift_off as u8,
        lo,
        hi,
        flag(pf.motion_sync),
        pf.led.brightness,
        pf.led.red,
        pf.led.green,
        pf.led.blue,
    ])
}

/// Writes a whole profile to onboard memory: three frames, parts 0, 1, 2.
/// Sony's app sends this when the user presses Save.
pub fn save_profile(
    slot: ProfileSlot,
    function: &ProfileFunction,
    modes: &[ButtonMode; 5],
    targets: &[KeyAction; 5],
) -> Result<Vec<Frame>, EncodeError> {
    let p = slot.get();
    let mut keys = Vec::with_capacity(15);
    for (mode, target) in modes.iter().zip(targets) {
        // A button that is not remapped carries an empty target, which is
        // what the mouse reports for it.
        let action = if *mode == ButtonMode::Remapped {
            *target
        } else {
            KeyAction::None
        };
        keys.extend(key_action_bytes(action)?);
    }
    Ok(vec![
        Frame::set(
            SetIndex::SaveProfile,
            Packet::new(p, 0),
            profile_function_bytes(function)?.to_vec(),
        ),
        Frame::set(
            SetIndex::SaveProfile,
            Packet::new(p, 1),
            modes.iter().map(|&m| mode_byte(m)).collect(),
        ),
        Frame::set(SetIndex::SaveProfile, Packet::new(p, 2), keys),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read;

    fn slot(n: u32) -> ProfileSlot {
        ProfileSlot::new(n).unwrap()
    }

    fn header(f: &Frame) -> [u8; 4] {
        let b = f.encode().unwrap();
        [b[0], b[1], b[2], b[3]]
    }

    #[test]
    fn single_sets_match_the_doc() {
        let f = dpi(slot(2), Dpi::new(1600).unwrap());
        assert_eq!(header(&f), [0x20, 0x07, 0x20, 0x02]);
        assert_eq!(f.data, vec![31, 0]);

        let f = polling_rate(slot(1), PollingRate::Hz4000);
        assert_eq!(header(&f), [0x20, 0x10, 0x10, 0x01]);
        assert_eq!(f.data, vec![3]);

        let f = active_profile(slot(4));
        assert_eq!(header(&f), [0x20, 0x00, 0x00, 0x01]);
        assert_eq!(f.data, vec![4]);

        assert_eq!(lift_off(slot(1), LiftOff::Middle).data, vec![1]);
        assert_eq!(angle_snap(slot(1), true).data, vec![1]);
        assert_eq!(motion_sync(slot(1), false).data, vec![0]);
    }

    #[test]
    fn led_checks_brightness() {
        let ok = Led {
            brightness: 100,
            red: 1,
            green: 2,
            blue: 3,
        };
        assert_eq!(led(slot(1), ok).unwrap().data, vec![100, 1, 2, 3]);
        let bad = Led {
            brightness: 101,
            ..ok
        };
        assert_eq!(led(slot(1), bad), Err(EncodeError::Brightness(101)));
    }

    #[test]
    fn button_layouts() {
        let f = button(
            slot(1),
            4,
            ButtonMode::Remapped,
            Some(KeyAction::Keyboard {
                modifiers: 0x01,
                usage: 0x06,
            }),
        )
        .unwrap();
        assert_eq!(f.data, vec![4, 0x40, 0, 0, 0x01, 0x01, 0x06]);

        let f = button(
            slot(1),
            5,
            ButtonMode::Remapped,
            Some(KeyAction::Media(0xcd)),
        )
        .unwrap();
        assert_eq!(f.data, vec![5, 0x40, 0, 0, 0x02, 0xcd, 0x00]);

        let f = button(slot(1), 2, ButtonMode::Default, None).unwrap();
        assert_eq!(f.data, vec![2, 0xff, 0, 0, 0xff, 0xff, 0xff]);

        assert_eq!(
            button(slot(1), 6, ButtonMode::Off, None),
            Err(EncodeError::Button(6))
        );
        assert_eq!(
            button(slot(1), 1, ButtonMode::Remapped, None),
            Err(EncodeError::MissingTarget)
        );
        assert_eq!(
            button(
                slot(1),
                1,
                ButtonMode::Remapped,
                Some(KeyAction::Media(0x1234))
            ),
            Err(EncodeError::MediaUsage(0x1234))
        );
        assert_eq!(
            button(
                slot(1),
                1,
                ButtonMode::Remapped,
                Some(KeyAction::Keyboard {
                    modifiers: 0,
                    usage: 0x32
                })
            ),
            Err(EncodeError::KeyUsage(0x32))
        );
    }

    #[test]
    fn profile_function_round_trips() {
        let wire = [4, 1, 2, 15, 0, 0, 80, 0xff, 0x10, 0x00];
        let pf = read::profile_function(&wire).unwrap();
        assert_eq!(profile_function_bytes(&pf).unwrap(), wire);
    }

    #[test]
    fn key_actions_round_trip() {
        let actions = [
            KeyAction::Mouse(3),
            KeyAction::Keyboard {
                modifiers: 0x22,
                usage: 0x2c,
            },
            KeyAction::Media(0xe9),
            KeyAction::None,
            KeyAction::Mouse(1),
        ];
        let mut bytes = Vec::new();
        for a in actions {
            bytes.extend(key_action_bytes(a).unwrap());
        }
        let back = read::key_actions(&bytes).unwrap();
        assert_eq!(back, actions);
    }

    #[test]
    fn save_profile_is_three_parts() {
        let pf = read::profile_function(&[1, 0, 0, 15, 0, 1, 100, 0, 0, 0xff]).unwrap();
        let modes = [
            ButtonMode::Default,
            ButtonMode::Off,
            ButtonMode::Remapped,
            ButtonMode::Default,
            ButtonMode::Default,
        ];
        let targets = [
            KeyAction::Mouse(1),
            KeyAction::None,
            KeyAction::Media(0xcd),
            KeyAction::Mouse(4),
            KeyAction::None,
        ];
        let frames = save_profile(slot(3), &pf, &modes, &targets).unwrap();
        assert_eq!(frames.len(), 3);
        for (i, f) in frames.iter().enumerate() {
            assert_eq!(f.index, 0x50);
            assert_eq!(f.packet.profile(), 3);
            assert_eq!(usize::from(f.packet.part()), i);
        }
        assert_eq!(frames[0].data.len(), 10);
        assert_eq!(frames[1].data, vec![0xff, 0x00, 0x40, 0xff, 0xff]);
        // Only the remapped button keeps its target.
        assert_eq!(&frames[2].data[..3], &[0xff, 0xff, 0xff]);
        assert_eq!(&frames[2].data[6..9], &[0x02, 0xcd, 0x00]);
        assert_eq!(&frames[2].data[9..12], &[0xff, 0xff, 0xff]);
    }

    #[test]
    fn profile_enable_round_trips() {
        let flags = [true, false, true, false];
        let frame = profile_enable(flags);
        assert_eq!(header(&frame), [0x20, 0x01, 0x00, 0x01]);
        assert_eq!(read::profile_enable(&frame.data).unwrap(), flags);
    }

    #[test]
    fn profile_name_round_trips_empty_ascii_and_utf8() {
        let empty = profile_name(slot(1), "").unwrap();
        assert_eq!(empty.len(), 1);
        assert_eq!(empty[0].data, vec![0]);

        let long = "日本語の名前はとても長いので二つに分かれます";
        let frames = profile_name(slot(3), long).unwrap();
        assert_eq!(frames.len(), 3);
        assert_eq!(
            read::profile_name_len(&frames[0].data).unwrap() as usize,
            long.chars().count()
        );
        let mut rebuilt = String::new();
        for f in &frames[1..] {
            rebuilt.push_str(&read::profile_name_chunk(&f.data).unwrap());
        }
        assert_eq!(rebuilt, long);

        let max = "a".repeat(MAX_PROFILE_NAME_CHARS);
        assert!(profile_name(slot(1), &max).is_ok());
        let too_long = "a".repeat(MAX_PROFILE_NAME_CHARS + 1);
        assert_eq!(
            profile_name(slot(1), &too_long),
            Err(EncodeError::ProfileNameTooLong(MAX_PROFILE_NAME_CHARS + 1))
        );
    }
}
