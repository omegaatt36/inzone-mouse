//! Every set request, byte for byte.
//!
//! The expected bytes are written by hand from `docs/protocol.md`, not taken
//! from the encoders, and the decoders are not used to check them: a mistake
//! made on both sides would cancel out. Once a real mouse has been seen, its
//! recording replaces the doc as the judge.

use inzone_core::capture::encode_hex;
use inzone_core::frame::{Frame, FRAME_LEN};
use inzone_core::read::{ButtonMode, KeyAction, Led, ProfileFunction};
use inzone_core::settings::{Dpi, LiftOff, PollingRate, ProfileSlot};
use inzone_core::write;

fn slot(n: u32) -> ProfileSlot {
    ProfileSlot::new(n).unwrap()
}

/// Compares the start of the encoded frame and wants zeros after it.
fn assert_bytes(frame: &Frame, expected: &str) {
    let bytes = frame.encode().unwrap();
    assert_eq!(bytes.len(), FRAME_LEN);
    let len = expected.split(' ').count();
    assert_eq!(encode_hex(&bytes[..len]), expected);
    assert!(bytes[len..].iter().all(|&b| b == 0), "{expected}: padding");
}

const LED: Led = Led {
    brightness: 60,
    red: 0xff,
    green: 0x80,
    blue: 0x00,
};

#[test]
fn single_settings() {
    assert_bytes(&write::active_profile(slot(3)), "20 00 00 01 03");
    assert_bytes(&write::lift_off(slot(1), LiftOff::Long), "20 03 10 01 02");
    assert_bytes(
        &write::led(slot(2), LED).unwrap(),
        "20 05 20 04 3c ff 80 00",
    );
    assert_bytes(&write::angle_snap(slot(4), true), "20 06 40 01 01");
    assert_bytes(
        &write::dpi(slot(2), Dpi::new(1600).unwrap()),
        "20 07 20 02 1f 00",
    );
    assert_bytes(
        &write::dpi(slot(1), Dpi::new(30_000).unwrap()),
        "20 07 10 02 57 02",
    );
    assert_bytes(&write::motion_sync(slot(1), false), "20 08 10 01 00");
    assert_bytes(
        &write::polling_rate(slot(1), PollingRate::Hz8000),
        "20 10 10 01 04",
    );
}

#[test]
fn profile_enable() {
    assert_bytes(
        &write::profile_enable([true, false, true, false]),
        "20 01 00 01 05",
    );
}

/// The length byte of a part that holds characters counts characters.
#[test]
fn profile_name() {
    let frames = write::profile_name(slot(2), "A日").unwrap();
    assert_eq!(frames.len(), 2);
    assert_bytes(&frames[0], "20 02 20 01 02");
    assert_bytes(&frames[1], "20 02 21 02 41 00 00 00 e6 97 a5");

    let frames = write::profile_name(slot(1), "abcdefghijklmnop").unwrap();
    assert_eq!(frames.len(), 3);
    assert_bytes(&frames[0], "20 02 10 01 10");
    assert_eq!(
        frames[1].encode().unwrap()[..5],
        [0x20, 0x02, 0x11, 15, 0x61]
    );
    assert_bytes(&frames[2], "20 02 12 01 70");
}

#[test]
fn buttons() {
    let set = |button, mode, target| write::button(slot(1), button, mode, target).unwrap();
    assert_bytes(
        &set(1, ButtonMode::Default, None),
        "20 09 10 07 01 ff 00 00 ff ff ff",
    );
    assert_bytes(
        &set(2, ButtonMode::Off, None),
        "20 09 10 07 02 00 00 00 ff ff ff",
    );
    let remap = |target| set(5, ButtonMode::Remapped, Some(target));
    assert_bytes(
        &remap(KeyAction::Mouse(3)),
        "20 09 10 07 05 40 00 00 00 03 00",
    );
    // Left Ctrl and C.
    assert_bytes(
        &remap(KeyAction::Keyboard {
            modifiers: 0x01,
            usage: 0x06,
        }),
        "20 09 10 07 05 40 00 00 01 01 06",
    );
    assert_bytes(
        &remap(KeyAction::Media(0xcd)),
        "20 09 10 07 05 40 00 00 02 cd 00",
    );
}

#[test]
fn save_profile() {
    let function = ProfileFunction {
        polling_rate: PollingRate::Hz4000,
        angle_snap: false,
        lift_off: LiftOff::Middle,
        dpi: Dpi::new(800).unwrap(),
        motion_sync: true,
        led: LED,
    };
    let modes = [
        ButtonMode::Default,
        ButtonMode::Off,
        ButtonMode::Remapped,
        ButtonMode::Default,
        ButtonMode::Remapped,
    ];
    let targets = [
        KeyAction::None,
        KeyAction::None,
        KeyAction::Mouse(1),
        KeyAction::None,
        KeyAction::Media(0xe9),
    ];
    let frames = write::save_profile(slot(2), &function, &modes, &targets).unwrap();
    let expected = [
        "20 50 20 0a 03 00 01 0f 00 01 3c ff 80 00",
        "20 50 21 05 ff 00 40 ff 40",
        "20 50 22 0f ff ff ff ff ff ff 00 01 00 ff ff ff 02 e9 00",
    ];
    assert_eq!(frames.len(), expected.len());
    for (frame, expected) in frames.iter().zip(expected) {
        assert_bytes(frame, expected);
    }
}
