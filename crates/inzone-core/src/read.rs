//! Decoders for the data part of get responses.
//!
//! Each function takes the response frame's data bytes (already trimmed to
//! `data_len`) and checks the same ranges the web app checks, so a decode error
//! here means the bytes are not what the protocol describes.

use thiserror::Error;

use crate::frame::{Frame, NotifyIndex, NAME_SLOT_LEN};
use crate::settings::{Dpi, LiftOff, PollingRate, ProfileSlot, SettingError, PROFILE_COUNT};

#[derive(Debug, Error, PartialEq, Eq)]
pub enum DecodeError {
    #[error("{what}: got {got} bytes, want {want}")]
    Length {
        what: &'static str,
        got: usize,
        want: usize,
    },
    #[error("{what}: unexpected value {value:#04x}")]
    Value { what: &'static str, value: u8 },
    #[error(transparent)]
    Setting(#[from] SettingError),
    #[error("profile name is not valid UTF-8")]
    Utf8,
}

pub(crate) fn expect_len(what: &'static str, data: &[u8], want: usize) -> Result<(), DecodeError> {
    if data.len() == want {
        Ok(())
    } else {
        Err(DecodeError::Length {
            what,
            got: data.len(),
            want,
        })
    }
}

/// Firmware version in the form Sony's UI shows: the four bytes in reverse
/// order, each in hex, joined by dots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FirmwareVersion(pub [u8; 4]);

impl std::fmt::Display for FirmwareVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [a, b, c, d] = self.0;
        write!(f, "{d:x}.{c:x}.{b:x}.{a:x}")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Model {
    Standard,
    /// The Fnatic edition. Sony's UI hides the mute media key on it.
    Fnatic,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    pub vid: u16,
    pub pid: u16,
    pub firmware: FirmwareVersion,
    pub usb_dongle_firmware: FirmwareVersion,
    pub rf_dongle_firmware: FirmwareVersion,
    pub current_profile: u8,
    pub model: Model,
}

/// Decodes `get deviceInformation` (index 0), 18 bytes.
pub fn device_info(data: &[u8]) -> Result<DeviceInfo, DecodeError> {
    expect_len("device information", data, 18)?;
    let fw = |at: usize| FirmwareVersion([data[at], data[at + 1], data[at + 2], data[at + 3]]);
    let current_profile = data[16];
    if !(1..=PROFILE_COUNT).contains(&current_profile) {
        return Err(DecodeError::Value {
            what: "current profile",
            value: current_profile,
        });
    }
    let model = match data[17] {
        0 => Model::Standard,
        1 => Model::Fnatic,
        value => {
            return Err(DecodeError::Value {
                what: "model",
                value,
            })
        }
    };
    Ok(DeviceInfo {
        pid: u16::from_le_bytes([data[0], data[1]]),
        vid: u16::from_le_bytes([data[2], data[3]]),
        firmware: fw(4),
        usb_dongle_firmware: fw(8),
        rf_dongle_firmware: fw(12),
        current_profile,
        model,
    })
}

/// Decodes `get profileEnable` (index 1): which of the four slots are on.
pub fn profile_enable(data: &[u8]) -> Result<[bool; 4], DecodeError> {
    expect_len("profile enable", data, 1)?;
    let bits = data[0];
    if bits > 0x0f {
        return Err(DecodeError::Value {
            what: "profile enable",
            value: bits,
        });
    }
    Ok(std::array::from_fn(|i| bits & (1 << i) != 0))
}

/// Coarse battery level. Sony's UI shows these as 20, 50, 70 and 100 percent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatteryLevel {
    Low,
    Moderate,
    Good,
    High,
}

impl BatteryLevel {
    pub fn percent_label(self) -> u8 {
        match self {
            Self::Low => 20,
            Self::Moderate => 50,
            Self::Good => 70,
            Self::High => 100,
        }
    }
}

/// Decodes `get currentBatteryInfo` (index 4) and the battery notification.
pub fn battery(data: &[u8]) -> Result<BatteryLevel, DecodeError> {
    expect_len("battery", data, 1)?;
    match data[0] {
        0 => Ok(BatteryLevel::Low),
        1 => Ok(BatteryLevel::Moderate),
        2 => Ok(BatteryLevel::Good),
        3 => Ok(BatteryLevel::High),
        value => Err(DecodeError::Value {
            what: "battery",
            value,
        }),
    }
}

/// Decodes `get chargeStatus` (index 9): true while charging.
pub fn charging(data: &[u8]) -> Result<bool, DecodeError> {
    expect_len("charge status", data, 1)?;
    match data[0] {
        0 => Ok(false),
        1 => Ok(true),
        value => Err(DecodeError::Value {
            what: "charge status",
            value,
        }),
    }
}

/// Decodes `get wirelessMouseStatus` (index 3): whether the dongle sees the
/// mouse. Only meaningful through the dongle.
pub fn wireless_connected(data: &[u8]) -> Result<bool, DecodeError> {
    expect_len("wireless status", data, 1)?;
    match data[0] {
        0xcc => Ok(true),
        0xdd => Ok(false),
        value => Err(DecodeError::Value {
            what: "wireless status",
            value,
        }),
    }
}

/// Status LED colour. `brightness` is 0 to 100.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Led {
    pub brightness: u8,
    pub red: u8,
    pub green: u8,
    pub blue: u8,
}

/// The per-profile performance block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProfileFunction {
    pub polling_rate: PollingRate,
    /// Sony calls this Angle Snap in the UI and sensorSnap in code.
    pub angle_snap: bool,
    pub lift_off: LiftOff,
    pub dpi: Dpi,
    pub motion_sync: bool,
    pub led: Led,
}

pub(crate) fn flag(what: &'static str, b: u8) -> Result<bool, DecodeError> {
    match b {
        0 => Ok(false),
        1 => Ok(true),
        value => Err(DecodeError::Value { what, value }),
    }
}

/// Decodes `get profileFunction` (index 5), 10 bytes.
pub fn profile_function(data: &[u8]) -> Result<ProfileFunction, DecodeError> {
    expect_len("profile function", data, 10)?;
    let brightness = data[6];
    if brightness > 100 {
        return Err(DecodeError::Value {
            what: "LED brightness",
            value: brightness,
        });
    }
    Ok(ProfileFunction {
        polling_rate: PollingRate::from_wire(data[0])?,
        angle_snap: flag("angle snap", data[1])?,
        lift_off: LiftOff::from_wire(data[2])?,
        dpi: Dpi::from_wire(data[3], data[4])?,
        motion_sync: flag("motion sync", data[5])?,
        led: Led {
            brightness,
            red: data[7],
            green: data[8],
            blue: data[9],
        },
    })
}

/// The five remappable buttons, in the order every button list uses.
pub const BUTTONS: [&str; 5] = ["left", "right", "middle", "side1", "side2"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonMode {
    Default,
    Off,
    Remapped,
}

pub(crate) fn button_mode(b: u8) -> Result<ButtonMode, DecodeError> {
    match b {
        0xff => Ok(ButtonMode::Default),
        0x00 => Ok(ButtonMode::Off),
        0x40 => Ok(ButtonMode::Remapped),
        value => Err(DecodeError::Value {
            what: "button type",
            value,
        }),
    }
}

/// Decodes `get buttonsTypeInfo` (index 7), one mode per button.
pub fn button_modes(data: &[u8]) -> Result<[ButtonMode; 5], DecodeError> {
    expect_len("button types", data, 5)?;
    let mut out = [ButtonMode::Default; 5];
    for (slot, &b) in out.iter_mut().zip(data) {
        *slot = button_mode(b)?;
    }
    Ok(out)
}

/// What a button sends when it is remapped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    None,
    /// Mouse button 1 to 5 (left, right, middle, side1, side2).
    Mouse(u8),
    /// HID keyboard usage with a modifier bitmask (bit 0 left Ctrl ... bit 7
    /// right GUI, as in a boot keyboard report).
    Keyboard {
        modifiers: u8,
        usage: u8,
    },
    /// HID consumer usage, e.g. 0xcd play/pause.
    Media(u16),
}

pub(crate) fn key_action(chunk: [u8; 3]) -> Result<KeyAction, DecodeError> {
    match chunk[0] {
        0xff => Ok(KeyAction::None),
        0x00 => Ok(KeyAction::Mouse(chunk[1])),
        0x01 => Ok(KeyAction::Keyboard {
            modifiers: chunk[1],
            usage: chunk[2],
        }),
        0x02 => Ok(KeyAction::Media(u16::from_le_bytes([chunk[1], chunk[2]]))),
        value => Err(DecodeError::Value {
            what: "key action type",
            value,
        }),
    }
}

/// Decodes `get buttonsRedefinedKeyInfo` (index 6) and `get
/// buttonsDefaultInfo` (index 8): three bytes per button.
pub fn key_actions(data: &[u8]) -> Result<[KeyAction; 5], DecodeError> {
    expect_len("key actions", data, 15)?;
    let mut out = [KeyAction::None; 5];
    for (slot, chunk) in out.iter_mut().zip(data.as_chunks::<3>().0) {
        *slot = key_action(*chunk)?;
    }
    Ok(out)
}

/// Decodes the first `get profileName` response: the name length in
/// characters. The name then follows in `ceil(len / 15)` more responses.
pub fn profile_name_len(data: &[u8]) -> Result<u8, DecodeError> {
    expect_len("profile name length", data, 1)?;
    Ok(data[0])
}

/// Unsolicited `0x99` notification sent by the mouse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notification {
    ActiveProfile(ProfileSlot),
    WirelessConnected(bool),
    Charging(bool),
    Battery(BatteryLevel),
}

/// Decodes an unsolicited `0x99` notification frame. Returns `Ok(None)` for
/// non-notification frames or undocumented notification indices.
pub fn notification(frame: &Frame) -> Result<Option<Notification>, DecodeError> {
    if !frame.is_notification() {
        return Ok(None);
    }
    let Some(kind) = NotifyIndex::from_byte(frame.index) else {
        return Ok(None);
    };
    Ok(Some(match kind {
        NotifyIndex::CurrentProfile => {
            expect_len("active profile notification", &frame.data, 1)?;
            Notification::ActiveProfile(ProfileSlot::new(u32::from(frame.data[0]))?)
        }
        NotifyIndex::WirelessStatus => {
            expect_len("wireless status notification", &frame.data, 1)?;
            Notification::WirelessConnected(frame.data[0] != 0)
        }
        NotifyIndex::ChargeStatus => Notification::Charging(charging(&frame.data)?),
        NotifyIndex::Battery => Notification::Battery(battery(&frame.data)?),
    }))
}

/// Decodes one profile name chunk: a 4-byte slot for each character, holding
/// its UTF-8 bytes padded with zeros.
pub fn profile_name_chunk(data: &[u8]) -> Result<String, DecodeError> {
    let mut name = String::new();
    for slot in data.chunks(NAME_SLOT_LEN) {
        let end = slot.iter().position(|&b| b == 0).unwrap_or(slot.len());
        let s = std::str::from_utf8(&slot[..end]).map_err(|_| DecodeError::Utf8)?;
        name.push_str(s);
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_info_decodes_ids_and_versions() {
        let mut d = vec![0xae, 0x0f, 0x4c, 0x05];
        d.extend([0x04, 0x03, 0x02, 0x01]);
        d.extend([0; 8]);
        d.extend([2, 1]);
        let info = device_info(&d).unwrap();
        assert_eq!((info.vid, info.pid), (0x054c, 0x0fae));
        assert_eq!(info.firmware.to_string(), "1.2.3.4");
        assert_eq!(info.current_profile, 2);
        assert_eq!(info.model, Model::Fnatic);
    }

    #[test]
    fn device_info_rejects_bad_profile() {
        let mut d = vec![0; 18];
        d[16] = 5;
        assert_eq!(
            device_info(&d),
            Err(DecodeError::Value {
                what: "current profile",
                value: 5
            })
        );
    }

    #[test]
    fn profile_function_decodes_all_fields() {
        let d = [4, 1, 2, 15, 0, 0, 80, 0xff, 0x10, 0x00];
        let pf = profile_function(&d).unwrap();
        assert_eq!(pf.polling_rate.hz(), 8_000);
        assert!(pf.angle_snap);
        assert_eq!(pf.lift_off, LiftOff::Long);
        assert_eq!(pf.dpi.get(), 800);
        assert!(!pf.motion_sync);
        assert_eq!(
            pf.led,
            Led {
                brightness: 80,
                red: 0xff,
                green: 0x10,
                blue: 0
            }
        );
    }

    #[test]
    fn profile_function_rejects_out_of_range() {
        let mut d = [1, 0, 0, 15, 0, 0, 101, 0, 0, 0];
        assert!(profile_function(&d).is_err());
        d[6] = 100;
        d[1] = 2;
        assert!(profile_function(&d).is_err());
        assert!(profile_function(&d[..9]).is_err());
    }

    #[test]
    fn small_status_values() {
        assert_eq!(battery(&[3]), Ok(BatteryLevel::High));
        assert!(battery(&[4]).is_err());
        assert_eq!(charging(&[1]), Ok(true));
        assert_eq!(wireless_connected(&[0xcc]), Ok(true));
        assert_eq!(wireless_connected(&[0xdd]), Ok(false));
        assert!(wireless_connected(&[0]).is_err());
        assert_eq!(profile_enable(&[0b0101]), Ok([true, false, true, false]));
        assert!(profile_enable(&[0x10]).is_err());
    }

    #[test]
    fn buttons_decode() {
        assert_eq!(
            button_modes(&[0xff, 0xff, 0x00, 0x40, 0xff]).unwrap()[2..4],
            [ButtonMode::Off, ButtonMode::Remapped]
        );
        let keys = key_actions(&[
            0x00, 1, 0xff, //
            0x01, 0x02, 0x04, //
            0x02, 0xcd, 0x00, //
            0xff, 0xff, 0xff, //
            0x00, 5, 0xff,
        ])
        .unwrap();
        assert_eq!(keys[0], KeyAction::Mouse(1));
        assert_eq!(
            keys[1],
            KeyAction::Keyboard {
                modifiers: 0x02,
                usage: 0x04
            }
        );
        assert_eq!(keys[2], KeyAction::Media(0xcd));
        assert_eq!(keys[3], KeyAction::None);
    }

    #[test]
    fn profile_name_chunks() {
        let mut d = vec![0u8; 12];
        d[0] = b'F';
        d[4..7].copy_from_slice("日".as_bytes());
        d[8] = b'1';
        assert_eq!(profile_name_chunk(&d).unwrap(), "F日1");
    }

    #[test]
    fn notifications_decode_and_ignore_unknown_indices() {
        use crate::frame::{Command, Packet};
        let notif = |index: u8, data: Vec<u8>| Frame {
            command: Command::Notification as u8,
            index,
            packet: Packet(0),
            data,
        };
        assert_eq!(
            notification(&notif(0, vec![3])),
            Ok(Some(Notification::ActiveProfile(
                ProfileSlot::new(3).unwrap()
            )))
        );
        assert_eq!(
            notification(&notif(1, vec![1])),
            Ok(Some(Notification::WirelessConnected(true)))
        );
        assert_eq!(
            notification(&notif(1, vec![0])),
            Ok(Some(Notification::WirelessConnected(false)))
        );
        assert_eq!(
            notification(&notif(2, vec![1])),
            Ok(Some(Notification::Charging(true)))
        );
        assert_eq!(
            notification(&notif(3, vec![0])),
            Ok(Some(Notification::Battery(BatteryLevel::Low)))
        );
        assert_eq!(notification(&notif(9, vec![])), Ok(None));
        assert_eq!(
            notification(&Frame::get(crate::frame::GetIndex::Battery, 0)),
            Ok(None)
        );
        assert!(notification(&notif(0, vec![5])).is_err());
        assert!(notification(&notif(3, vec![])).is_err());
    }
}
