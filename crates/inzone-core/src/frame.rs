//! The 64-byte frame every request and response uses.
//!
//! Layout: `[command, index, packet, data_len, data[0..60]]`. The frame goes
//! out as an output report without a report ID and comes back as an input
//! report of the same shape.

use thiserror::Error;

use crate::capture::encode_hex;

pub const FRAME_LEN: usize = 64;
pub const MAX_DATA_LEN: usize = 60;
/// Bytes that one character of a profile name takes on the wire.
pub const NAME_SLOT_LEN: usize = 4;

/// Response data that means the command was accepted.
const ACK: [u8; 2] = [0xec, 0xac];
/// First two response bytes that mean the command was refused; the third byte
/// says which field was wrong.
const NAK_PREFIX: [u8; 2] = [0xec, 0xfa];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Get = 0xa0,
    Set = 0x20,
    /// Sent by the mouse on its own, never by the host.
    Notification = 0x99,
}

impl Command {
    pub fn from_byte(b: u8) -> Option<Self> {
        match b {
            0xa0 => Some(Self::Get),
            0x20 => Some(Self::Set),
            0x99 => Some(Self::Notification),
            _ => None,
        }
    }
}

/// Who sent a frame. A refusal and a piece of a profile name can have the same
/// header, and only the sender tells which one it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sender {
    Host,
    Mouse,
}

/// `index` values for `Command::Get`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GetIndex {
    DeviceInformation = 0,
    ProfileEnable = 1,
    ProfileName = 2,
    WirelessStatus = 3,
    Battery = 4,
    ProfileFunction = 5,
    ButtonsRedefinedKey = 6,
    ButtonsType = 7,
    ButtonsDefault = 8,
    ChargeStatus = 9,
}

/// `index` values for `Command::Set` that this crate is willing to send.
///
/// Dongle pairing (4) and firmware update (0x6E) are left out on purpose: the
/// web app never sends them, so their payloads are unknown, and a wrong one
/// could unpair the dongle or brick the mouse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetIndex {
    ActiveProfile = 0,
    ProfileEnable = 1,
    ProfileName = 2,
    LiftOff = 3,
    Led = 5,
    AngleSnap = 6,
    Dpi = 7,
    MotionSync = 8,
    Button = 9,
    PollingRate = 0x10,
    SaveProfile = 0x50,
}

impl SetIndex {
    pub const ALL: [SetIndex; 11] = [
        SetIndex::ActiveProfile,
        SetIndex::ProfileEnable,
        SetIndex::ProfileName,
        SetIndex::LiftOff,
        SetIndex::Led,
        SetIndex::AngleSnap,
        SetIndex::Dpi,
        SetIndex::MotionSync,
        SetIndex::Button,
        SetIndex::PollingRate,
        SetIndex::SaveProfile,
    ];
}

/// `index` values for `Command::Notification`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotifyIndex {
    CurrentProfile = 0,
    WirelessStatus = 1,
    ChargeStatus = 2,
    Battery = 3,
}

impl NotifyIndex {
    pub fn from_byte(b: u8) -> Option<Self> {
        match b {
            0 => Some(Self::CurrentProfile),
            1 => Some(Self::WirelessStatus),
            2 => Some(Self::ChargeStatus),
            3 => Some(Self::Battery),
            _ => None,
        }
    }
}

/// Which field of a request the mouse refused, from the third byte of a NAK.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RejectedField {
    Command,
    Key,
    Index,
    Length,
    Data,
    Other(u8),
}

impl From<u8> for RejectedField {
    fn from(b: u8) -> Self {
        match b {
            0 => Self::Command,
            1 => Self::Key,
            2 => Self::Index,
            3 => Self::Length,
            4 => Self::Data,
            other => Self::Other(other),
        }
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum FrameError {
    #[error("frame is {0} bytes, want {FRAME_LEN}")]
    BadLength(usize),
    #[error("unknown command byte {0:#04x}")]
    UnknownCommand(u8),
    #[error("data length {0} is over {MAX_DATA_LEN}")]
    DataTooLong(usize),
}

/// The `packet` byte: high nibble is a profile slot (0 when the command is not
/// about one profile), low nibble numbers the parts of a multi-packet message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Packet(pub u8);

impl Packet {
    pub fn new(profile: u8, part: u8) -> Self {
        Self(((profile & 0x0f) << 4) | (part & 0x0f))
    }

    pub fn profile(self) -> u8 {
        self.0 >> 4
    }

    pub fn part(self) -> u8 {
        self.0 & 0x0f
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub command: u8,
    pub index: u8,
    pub packet: Packet,
    /// The meaningful bytes, without the zero padding.
    pub data: Vec<u8>,
}

impl Frame {
    /// A get request. Get requests carry no data; `profile` is 0 for
    /// device-wide reads and 1 to 4 for per-profile reads.
    pub fn get(index: GetIndex, profile: u8) -> Self {
        Self {
            command: Command::Get as u8,
            index: index as u8,
            packet: Packet::new(profile, 0),
            data: Vec::new(),
        }
    }

    /// A set request carrying `data`.
    pub fn set(index: SetIndex, packet: Packet, data: Vec<u8>) -> Self {
        Self {
            command: Command::Set as u8,
            index: index as u8,
            packet,
            data,
        }
    }

    /// The bytes of a request.
    pub fn encode(&self) -> Result<[u8; FRAME_LEN], FrameError> {
        self.encode_from(Sender::Host)
    }

    /// The bytes of something the mouse says. For devices played in software.
    pub fn encode_answer(&self) -> Result<[u8; FRAME_LEN], FrameError> {
        self.encode_from(Sender::Mouse)
    }

    fn encode_from(&self, sender: Sender) -> Result<[u8; FRAME_LEN], FrameError> {
        if self.data.len() > MAX_DATA_LEN {
            return Err(FrameError::DataTooLong(self.data.len()));
        }
        let mut out = [0u8; FRAME_LEN];
        out[0] = self.command;
        out[1] = self.index;
        out[2] = self.packet.0;
        let unit = data_len_unit(sender, self.command, self.index, self.packet);
        out[3] = self.data.len().div_ceil(unit) as u8;
        out[4..4 + self.data.len()].copy_from_slice(&self.data);
        Ok(out)
    }

    /// The frame as hex, without the zero padding.
    pub fn to_hex(&self) -> Result<String, FrameError> {
        let bytes = self.encode()?;
        Ok(encode_hex(&bytes[..4 + self.data.len()]))
    }

    /// Parses an input report. Trailing padding past `data_len` is dropped.
    pub fn decode(bytes: &[u8]) -> Result<Self, FrameError> {
        Self::decode_from(Sender::Mouse, bytes)
    }

    /// Parses a request. For devices played in software.
    pub fn decode_request(bytes: &[u8]) -> Result<Self, FrameError> {
        Self::decode_from(Sender::Host, bytes)
    }

    fn decode_from(sender: Sender, bytes: &[u8]) -> Result<Self, FrameError> {
        if bytes.len() != FRAME_LEN {
            return Err(FrameError::BadLength(bytes.len()));
        }
        if Command::from_byte(bytes[0]).is_none() {
            return Err(FrameError::UnknownCommand(bytes[0]));
        }
        let packet = Packet(bytes[2]);
        let unit = data_len_unit(sender, bytes[0], bytes[1], packet);
        let len = usize::from(bytes[3]) * unit;
        if len > MAX_DATA_LEN {
            return Err(FrameError::DataTooLong(len));
        }
        Ok(Self {
            command: bytes[0],
            index: bytes[1],
            packet,
            data: bytes[4..4 + len].to_vec(),
        })
    }

    /// Whether this is a set request with an index from [`SetIndex`]. A frame
    /// can be built by hand with any bytes, so the place that sends it asks.
    pub fn is_known_set(&self) -> bool {
        self.command == Command::Set as u8 && SetIndex::ALL.iter().any(|&i| i as u8 == self.index)
    }

    /// Whether this sets one setting of a profile. The mouse forgets such a
    /// change when it is switched off, unless the profile is saved too, and
    /// `get` does not show it until then.
    pub fn is_single_setting(&self) -> bool {
        const SINGLE: [SetIndex; 7] = [
            SetIndex::LiftOff,
            SetIndex::Led,
            SetIndex::AngleSnap,
            SetIndex::Dpi,
            SetIndex::MotionSync,
            SetIndex::Button,
            SetIndex::PollingRate,
        ];
        self.command == Command::Set as u8 && SINGLE.iter().any(|&i| i as u8 == self.index)
    }

    pub fn is_notification(&self) -> bool {
        self.command == Command::Notification as u8
    }

    pub fn is_ack(&self) -> bool {
        self.data == ACK
    }

    /// Returns the refused field when this frame is a NAK.
    pub fn rejection(&self) -> Option<RejectedField> {
        match self.data.as_slice() {
            [a, b, code] if [*a, *b] == NAK_PREFIX => Some(RejectedField::from(*code)),
            _ => None,
        }
    }

    /// Whether this frame answers `request`. The mouse echoes command and index.
    pub fn answers(&self, request: &Frame) -> bool {
        !self.is_notification() && self.command == request.command && self.index == request.index
    }
}

/// How many bytes one count of `data_len` stands for. It counts bytes, except
/// in the parts of a profile name that hold characters, where it counts those.
fn data_len_unit(sender: Sender, command: u8, index: u8, packet: Packet) -> usize {
    let carries_name = match sender {
        Sender::Host => command == Command::Set as u8 && index == SetIndex::ProfileName as u8,
        Sender::Mouse => command == Command::Get as u8 && index == GetIndex::ProfileName as u8,
    };
    if carries_name && packet.part() > 0 {
        NAME_SLOT_LEN
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_len_counts_characters_in_name_parts_only() {
        // "Hi" as the mouse sends it: two characters, four bytes each.
        let mut raw = [0u8; FRAME_LEN];
        raw[..9].copy_from_slice(&[0xa0, 0x02, 0x11, 0x02, b'H', 0, 0, 0, b'i']);
        let part = Frame::decode(&raw).unwrap();
        assert_eq!(part.data, [b'H', 0, 0, 0, b'i', 0, 0, 0]);
        assert_eq!(part.encode_answer().unwrap(), raw);

        raw[3] = 16;
        assert_eq!(Frame::decode(&raw), Err(FrameError::DataTooLong(64)));

        // The ack for the same part of a set counts bytes.
        let mut raw = [0u8; FRAME_LEN];
        raw[..6].copy_from_slice(&[0x20, 0x02, 0x11, 0x02, 0xec, 0xac]);
        assert!(Frame::decode(&raw).unwrap().is_ack());
    }

    #[test]
    fn get_request_encodes_header_and_zero_padding() {
        let bytes = Frame::get(GetIndex::ProfileFunction, 2).encode().unwrap();
        assert_eq!(&bytes[..4], &[0xa0, 0x05, 0x20, 0x00]);
        assert!(bytes[4..].iter().all(|&b| b == 0));
    }

    #[test]
    fn decode_round_trips_and_trims_padding() {
        let mut raw = [0u8; FRAME_LEN];
        raw[..7].copy_from_slice(&[0xa0, 0x04, 0x00, 0x01, 0x03, 0xff, 0xff]);
        let f = Frame::decode(&raw).unwrap();
        assert_eq!(f.index, 4);
        assert_eq!(f.data, vec![0x03]);
    }

    #[test]
    fn decode_rejects_bad_input() {
        assert_eq!(Frame::decode(&[0; 10]), Err(FrameError::BadLength(10)));
        let mut raw = [0u8; FRAME_LEN];
        raw[0] = 0x11;
        assert_eq!(Frame::decode(&raw), Err(FrameError::UnknownCommand(0x11)));
        raw[0] = 0xa0;
        raw[3] = 61;
        assert_eq!(Frame::decode(&raw), Err(FrameError::DataTooLong(61)));
    }

    #[test]
    fn ack_and_nak() {
        let ack = Frame {
            command: 0x20,
            index: 7,
            packet: Packet(0x10),
            data: vec![0xec, 0xac],
        };
        assert!(ack.is_ack());
        assert_eq!(ack.rejection(), None);

        let nak = Frame {
            command: 0x20,
            index: 7,
            packet: Packet(0x10),
            data: vec![0xec, 0xfa, 4],
        };
        assert!(!nak.is_ack());
        assert_eq!(nak.rejection(), Some(RejectedField::Data));
    }

    #[test]
    fn packet_nibbles() {
        let p = Packet::new(3, 2);
        assert_eq!(p.0, 0x32);
        assert_eq!((p.profile(), p.part()), (3, 2));
    }

    #[test]
    fn answers_matches_command_and_index_only() {
        let req = Frame::get(GetIndex::Battery, 0);
        let resp = Frame {
            command: 0xa0,
            index: 4,
            packet: Packet(0),
            data: vec![2],
        };
        let other = Frame {
            command: 0xa0,
            index: 5,
            packet: Packet(0),
            data: vec![],
        };
        let notify = Frame {
            command: 0x99,
            index: 4,
            packet: Packet(0),
            data: vec![2],
        };
        assert!(resp.answers(&req));
        assert!(!other.answers(&req));
        assert!(!notify.answers(&req));
    }
}
