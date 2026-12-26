//! Answers of a real Mouse-A (model Standard, firmware 1.1.1.0, 2026-12-26) and
//! what the mouse was set to at the time. Unlike the bytes in the other tests,
//! these do not come from `docs/protocol.md`. None holds a profile name.

use inzone_core::capture::decode_hex;
use inzone_core::frame::{Frame, GetIndex, FRAME_LEN};
use inzone_core::ids;
use inzone_core::read::{self, BatteryLevel, ButtonMode, KeyAction, Led, Model, ProfileFunction};
use inzone_core::settings::{Dpi, LiftOff, PollingRate};

/// The data of a report that starts with `hex`, checked to answer the request.
fn answer(index: GetIndex, profile: u8, hex: &str) -> Vec<u8> {
    let mut report = decode_hex(hex).unwrap();
    report.resize(FRAME_LEN, 0);
    let frame = Frame::decode(&report).unwrap();
    let request = Frame::get(index, profile);
    assert!(frame.answers(&request));
    assert_eq!(frame.packet, request.packet);
    frame.data
}

#[test]
fn a_profile_on_the_cable() {
    let function = answer(
        GetIndex::ProfileFunction,
        1,
        "a0 05 10 0a 01 00 01 1f 00 01 64 00 ff ff",
    );
    assert_eq!(
        read::profile_function(&function).unwrap(),
        ProfileFunction {
            polling_rate: PollingRate::Hz1000,
            angle_snap: false,
            lift_off: LiftOff::Middle,
            dpi: Dpi::new(1600).unwrap(),
            motion_sync: true,
            led: Led {
                brightness: 100,
                red: 0,
                green: 0xff,
                blue: 0xff,
            },
        }
    );
    let modes = answer(GetIndex::ButtonsType, 1, "a0 07 10 05 ff ff ff ff ff");
    assert_eq!(
        read::button_modes(&modes).unwrap(),
        [ButtonMode::Default; 5]
    );
    let targets = answer(
        GetIndex::ButtonsRedefinedKey,
        1,
        "a0 06 10 0f ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff",
    );
    assert_eq!(read::key_actions(&targets).unwrap(), [KeyAction::None; 5]);
}

#[test]
fn the_device_through_the_dongle() {
    let info = answer(
        GetIndex::DeviceInformation,
        0,
        "a0 00 00 12 af 0f 4c 05 00 01 01 01 00 01 01 01 00 01 01 01 02 00",
    );
    let info = read::device_info(&info).unwrap();
    assert_eq!((info.vid, info.pid), (ids::SONY_VID, ids::PID_DONGLE));
    assert_eq!(info.firmware.to_string(), "1.1.1.0");
    assert_eq!(info.usb_dongle_firmware.to_string(), "1.1.1.0");
    assert_eq!(info.rf_dongle_firmware.to_string(), "1.1.1.0");
    assert_eq!(info.current_profile, 2);
    assert_eq!(info.model, Model::Standard);

    let wireless = answer(GetIndex::WirelessStatus, 0, "a0 03 00 01 cc");
    assert!(read::wireless_connected(&wireless).unwrap());
    let battery = answer(GetIndex::Battery, 0, "a0 04 00 01 03");
    assert_eq!(read::battery(&battery).unwrap(), BatteryLevel::High);
    let charging = answer(GetIndex::ChargeStatus, 0, "a0 09 00 01 00");
    assert!(!read::charging(&charging).unwrap());
}
