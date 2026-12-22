//! Setting values and their wire codes.

use std::fmt;

use thiserror::Error;

pub const MIN_DPI: u16 = 100;
pub const MAX_DPI: u16 = 30_000;
pub const DPI_STEP: u16 = 50;
pub const PROFILE_COUNT: u8 = 4;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SettingError {
    #[error("DPI {0} must be {MIN_DPI}..={MAX_DPI} in steps of {DPI_STEP}")]
    BadDpi(u32),
    #[error("unknown polling rate code {0}")]
    UnknownPollingRate(u8),
    #[error("polling rate {0} Hz is not supported")]
    UnsupportedPollingRate(u32),
    #[error("unknown lift-off distance code {0}")]
    UnknownLiftOff(u8),
    #[error("profile {0} is outside 1..={PROFILE_COUNT}")]
    ProfileOutOfRange(u32),
}

/// Sensor resolution. On the wire it is `dpi / 50 - 1` as a little-endian u16.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Dpi(u16);

impl Dpi {
    pub fn new(value: u32) -> Result<Self, SettingError> {
        let ok = (u32::from(MIN_DPI)..=u32::from(MAX_DPI)).contains(&value)
            && value.is_multiple_of(u32::from(DPI_STEP));
        if ok {
            Ok(Self(value as u16))
        } else {
            Err(SettingError::BadDpi(value))
        }
    }

    pub fn from_wire(lo: u8, hi: u8) -> Result<Self, SettingError> {
        let raw = u32::from(u16::from_le_bytes([lo, hi]));
        Self::new((raw + 1) * u32::from(DPI_STEP))
    }

    pub fn to_wire(self) -> [u8; 2] {
        (self.0 / DPI_STEP - 1).to_le_bytes()
    }

    pub fn get(self) -> u16 {
        self.0
    }
}

impl fmt::Display for Dpi {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PollingRate {
    Hz500 = 0,
    Hz1000 = 1,
    Hz2000 = 2,
    Hz4000 = 3,
    Hz8000 = 4,
}

impl PollingRate {
    pub const ALL: [PollingRate; 5] = [
        PollingRate::Hz500,
        PollingRate::Hz1000,
        PollingRate::Hz2000,
        PollingRate::Hz4000,
        PollingRate::Hz8000,
    ];

    pub fn from_wire(code: u8) -> Result<Self, SettingError> {
        Self::ALL
            .into_iter()
            .find(|r| *r as u8 == code)
            .ok_or(SettingError::UnknownPollingRate(code))
    }

    pub fn from_hz(hz: u32) -> Result<Self, SettingError> {
        Self::ALL
            .into_iter()
            .find(|r| r.hz() == hz)
            .ok_or(SettingError::UnsupportedPollingRate(hz))
    }

    pub fn hz(self) -> u32 {
        500 << (self as u32)
    }
}

/// Lift-off distance. Sony's UI calls these short, middle and long without
/// giving millimetres.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiftOff {
    Short = 0,
    Middle = 1,
    Long = 2,
}

impl LiftOff {
    pub fn from_wire(code: u8) -> Result<Self, SettingError> {
        match code {
            0 => Ok(Self::Short),
            1 => Ok(Self::Middle),
            2 => Ok(Self::Long),
            other => Err(SettingError::UnknownLiftOff(other)),
        }
    }
}

/// One of the four onboard profile slots, numbered 1 to 4 as Sony shows them.
/// The same number goes in the high nibble of the frame's packet byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProfileSlot(u8);

impl ProfileSlot {
    pub fn new(slot: u32) -> Result<Self, SettingError> {
        match u8::try_from(slot) {
            Ok(s) if (1..=PROFILE_COUNT).contains(&s) => Ok(Self(s)),
            _ => Err(SettingError::ProfileOutOfRange(slot)),
        }
    }

    pub fn all() -> impl Iterator<Item = ProfileSlot> {
        (1..=PROFILE_COUNT).map(ProfileSlot)
    }

    pub fn get(self) -> u8 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpi_validates_range_and_step() {
        assert!(Dpi::new(100).is_ok());
        assert!(Dpi::new(30_000).is_ok());
        for bad in [0, 50, 30_050, 825] {
            assert_eq!(Dpi::new(bad), Err(SettingError::BadDpi(bad)));
        }
    }

    #[test]
    fn dpi_wire_format() {
        let dpi = Dpi::new(800).unwrap();
        assert_eq!(dpi.to_wire(), [15, 0]);
        assert_eq!(Dpi::from_wire(15, 0), Ok(dpi));
        let max = Dpi::new(30_000).unwrap();
        assert_eq!(max.to_wire(), 599u16.to_le_bytes());
        assert_eq!(Dpi::from_wire(0, 0), Err(SettingError::BadDpi(50)));
    }

    #[test]
    fn polling_rate_codes() {
        assert_eq!(PollingRate::from_wire(0), Ok(PollingRate::Hz500));
        assert_eq!(PollingRate::from_wire(4).unwrap().hz(), 8_000);
        assert_eq!(
            PollingRate::from_wire(5),
            Err(SettingError::UnknownPollingRate(5))
        );
        for rate in PollingRate::ALL {
            assert_eq!(PollingRate::from_hz(rate.hz()), Ok(rate));
        }
    }

    #[test]
    fn lift_off_codes() {
        assert_eq!(LiftOff::from_wire(2), Ok(LiftOff::Long));
        assert!(LiftOff::from_wire(3).is_err());
    }

    #[test]
    fn profile_slot_is_one_based() {
        assert!(ProfileSlot::new(0).is_err());
        assert_eq!(ProfileSlot::new(4).unwrap().get(), 4);
        assert!(ProfileSlot::new(5).is_err());
        assert_eq!(ProfileSlot::all().count(), 4);
    }
}
