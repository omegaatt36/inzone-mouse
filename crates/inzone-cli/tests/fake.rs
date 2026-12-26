//! Runs the real binary against the fake mouse, end to end.

use std::fs;
use std::path::Path;
use std::process::Command;

/// Runs with a backup folder of its own, never the user's.
fn inzone(args: &[&str]) -> (bool, String) {
    let backups = tempfile::tempdir().expect("make a folder");
    inzone_in(backups.path(), args)
}

fn inzone_in(backups: &Path, args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_inzone"))
        .arg("--backup-dir")
        .arg(backups)
        .args(args)
        .output()
        .expect("run inzone");
    let text =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    (out.status.success(), text)
}

#[test]
fn info_through_the_dongle() {
    let (ok, out) = inzone(&["--fake", "dongle", "info"]);
    assert!(ok, "{out}");
    assert!(out.contains("054c:0faf"), "{out}");
    assert!(out.contains("wireless       connected"), "{out}");
    assert!(out.contains("profile 2      Fake 1600"), "{out}");
}

#[test]
fn info_says_when_the_dongle_has_no_mouse() {
    let (ok, out) = inzone(&["--fake", "dongle-off", "info"]);
    assert!(ok, "{out}");
    assert!(out.contains("wireless       mouse not seen"), "{out}");
}

#[test]
fn nothing_else_is_tried_when_the_dongle_has_no_mouse() {
    // A profile given by number would otherwise skip the first question.
    for command in [
        "get",
        "get --profile 2",
        "set --allow-write --no-backup --profile 2 dpi 1600",
        "set --allow-write --no-backup active-profile 2",
        "set --allow-write dpi 1600",
        "save --allow-write --profile 2",
        "backup",
    ] {
        let line = format!("--fake dongle-off {command}");
        let (ok, out) = inzone(&line.split(' ').collect::<Vec<_>>());
        assert!(!ok, "{command}: {out}");
        assert_eq!(out.lines().count(), 1, "{command}: {out}");
        assert!(out.contains("dongle cannot see the mouse"), "{out}");
    }

    let dir = tempfile::tempdir().unwrap();
    let (ok, out) = inzone_in(dir.path(), &["--fake", "wired", "backup"]);
    assert!(ok, "{out}");
    for flags in [&["--allow-write"][..], &["--allow-write", "--no-backup"]] {
        let args = [&["--fake", "dongle-off", "restore"], flags].concat();
        let (ok, out) = inzone_in(dir.path(), &args);
        assert!(!ok && !out.contains("sent"), "{out}");
        assert!(out.contains("dongle cannot see the mouse"), "{out}");
    }
}

#[test]
fn get_reads_the_active_profile_by_default() {
    let (ok, out) = inzone(&["--fake", "wired", "get"]);
    assert!(ok, "{out}");
    assert!(out.contains("profile        1"), "{out}");
    assert!(out.contains("dpi            800"), "{out}");
}

#[test]
fn get_rejects_a_bad_profile_before_touching_the_mouse() {
    let (ok, out) = inzone(&["--fake", "wired", "get", "--profile", "5"]);
    assert!(!ok);
    assert!(out.contains("outside 1..=4"), "{out}");
}

#[test]
fn set_without_allow_write_only_prints() {
    let (ok, out) = inzone(&["--fake", "wired", "set", "dpi", "1600"]);
    assert!(ok, "{out}");
    assert!(out.contains("not sent"), "{out}");
    assert!(out.contains("20 07 10 02 1f 00"), "{out}");
}

/// Every setting, with the bytes worked out by hand from the tables in
/// docs/protocol.md. The fake mouse starts with all four profiles enabled and
/// the LED at full brightness.
#[test]
fn every_set_command_gives_the_bytes_in_the_doc() {
    for (args, bytes) in [
        // Index, profile in the high nibble, length, data.
        ("dpi 100", "20 07 20 02 01 00"),
        ("dpi 1600", "20 07 20 02 1f 00"),
        ("dpi 30000", "20 07 20 02 57 02"),
        ("polling-rate 500", "20 10 20 01 00"),
        ("polling-rate 1000", "20 10 20 01 01"),
        ("polling-rate 2000", "20 10 20 01 02"),
        ("polling-rate 4000", "20 10 20 01 03"),
        ("polling-rate 8000", "20 10 20 01 04"),
        ("lift-off short", "20 03 20 01 00"),
        ("lift-off middle", "20 03 20 01 01"),
        ("lift-off long", "20 03 20 01 02"),
        ("motion-sync on", "20 08 20 01 01"),
        ("motion-sync off", "20 08 20 01 00"),
        ("angle-snap on", "20 06 20 01 01"),
        ("angle-snap off", "20 06 20 01 00"),
        ("led ff8001", "20 05 20 04 64 ff 80 01"),
        ("led ff8001 --brightness 40", "20 05 20 04 28 ff 80 01"),
        ("button left default", "20 09 20 07 01 ff 00 00 ff ff ff"),
        ("button right off", "20 09 20 07 02 00 00 00 ff ff ff"),
        (
            "button middle mouse:side1",
            "20 09 20 07 03 40 00 00 00 04 00",
        ),
        (
            "button side1 key:ctrl+f13",
            "20 09 20 07 04 40 00 00 01 01 68",
        ),
        (
            "button side2 media:stop",
            "20 09 20 07 05 40 00 00 02 b7 00",
        ),
        // One mask for all profiles: 2 goes off and 1, 3 and 4 stay.
        ("profile-enable on", "20 01 00 01 0f"),
        ("profile-enable off", "20 01 00 01 0d"),
        ("active-profile 3", "20 00 00 01 03"),
    ] {
        let base = "--fake dongle set --profile 2";
        let line = format!("{base} {args}");
        let (ok, out) = inzone(&line.split(' ').collect::<Vec<_>>());
        assert!(ok, "{args}: {out}");
        let shown: Vec<_> = out.lines().skip(1).collect();
        assert_eq!(shown, [format!("  {bytes}")], "{args}");
    }
}

#[test]
fn set_with_allow_write_and_save() {
    let (ok, out) = inzone(&[
        "--fake",
        "dongle",
        "set",
        "--profile",
        "2",
        "--allow-write",
        "--save",
        "button",
        "side1",
        "media:play-pause",
    ]);
    assert!(ok, "{out}");
    assert!(out.contains("sent 1 frame(s)"), "{out}");
    assert!(out.contains("sent 3 frame(s)"), "{out}");
}

#[test]
fn set_rejects_bad_values() {
    let (ok, out) = inzone(&["--fake", "wired", "set", "dpi", "825"]);
    assert!(!ok);
    assert!(out.contains("steps of 50"), "{out}");
    let (ok, out) = inzone(&["--fake", "wired", "set", "button", "side3", "off"]);
    assert!(!ok);
    assert!(out.contains("side3"), "{out}");
}

#[test]
fn taking_away_the_only_left_click_needs_its_own_flag() {
    let base = ["--fake", "wired", "set", "button", "left", "off"];
    let undo = "inzone set --profile 1 --allow-write --save button left default";

    // Locked: a warning, and the frame as usual.
    let (ok, out) = inzone(&base);
    assert!(ok, "{out}");
    assert!(out.contains("warning: no button would left-click"), "{out}");
    assert!(out.contains(undo), "{out}");
    assert!(out.contains("not sent"), "{out}");

    let (ok, out) = inzone(&[&base[..], &["--allow-write"]].concat());
    assert!(!ok, "{out}");
    assert!(out.contains("Nothing was sent"), "{out}");
    assert!(out.contains(undo), "{out}");

    let (ok, out) = inzone(&[&base[..], &["--allow-write", "--allow-no-left-click"]].concat());
    assert!(ok, "{out}");
    assert!(out.contains("sent 1 frame(s)"), "{out}");
}

#[test]
fn the_undo_command_in_the_warning_works() {
    let undo = "--fake wired set --profile 1 --allow-write --save button left default";
    let (ok, out) = inzone(&undo.split(' ').collect::<Vec<_>>());
    assert!(ok, "{out}");
}

#[test]
fn a_log_can_be_read_by_capture_and_is_never_overwritten() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("wire-log");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("get.jsonl");
    let file = file.to_str().unwrap();

    let get = ["--fake", "wired", "--log", file, "get", "--profile", "2"];
    let (ok, out) = inzone(&get);
    assert!(ok, "{out}");
    let (ok, out) = inzone(&["capture", file]);
    assert!(ok, "{out}");
    assert!(out.contains("a0 05 20 00"), "{out}");
    assert!(out.contains("a0 05 20 0a 01 00 00 1f 00"), "{out}");

    let (ok, out) = inzone(&get);
    assert!(!ok, "{out}");
    assert!(out.contains(file), "{out}");
}

#[test]
fn set_profile_name_and_enable() {
    let (ok, out) = inzone(&[
        "--fake",
        "wired",
        "set",
        "--profile",
        "2",
        "profile-name",
        "FPS",
    ]);
    assert!(ok, "{out}");
    assert!(out.contains("not sent"), "{out}");
    assert!(out.contains("20 02 20 01 03"), "{out}");

    let (ok, out) = inzone(&[
        "--fake",
        "wired",
        "set",
        "--profile",
        "2",
        "--allow-write",
        "profile-name",
        "FPS",
    ]);
    assert!(ok, "{out}");
    assert!(out.contains("sent 2 frame(s)"), "{out}");

    let (ok, out) = inzone(&[
        "--fake",
        "wired",
        "set",
        "--profile",
        "2",
        "--allow-write",
        "profile-enable",
        "off",
    ]);
    assert!(ok, "{out}");
    assert!(out.contains("sent 1 frame(s)"), "{out}");

    // Active profile 1 cannot be disabled.
    let (ok, out) = inzone(&[
        "--fake",
        "wired",
        "set",
        "--profile",
        "1",
        "--allow-write",
        "profile-enable",
        "off",
    ]);
    assert!(!ok, "{out}");
    assert!(out.contains("active profile"), "{out}");
}

#[test]
fn a_write_backs_the_mouse_up_and_a_preview_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let files = || fs::read_dir(dir.path()).unwrap().count();
    let base = ["--fake", "wired", "set", "dpi", "1600"];
    inzone_in(dir.path(), &base);
    assert_eq!(files(), 0);
    let (ok, out) = inzone_in(dir.path(), &[&base[..], &["--allow-write"]].concat());
    assert!(ok && out.contains("backup made"), "{out}");
    assert_eq!(files(), 1);

    let none = [&base[..], &["--allow-write", "--no-backup"]].concat();
    let other = tempfile::tempdir().unwrap();
    let (ok, out) = inzone_in(other.path(), &none);
    assert!(ok && !out.contains("backup made"), "{out}");
    assert_eq!(fs::read_dir(other.path()).unwrap().count(), 0);
}

#[test]
fn save_and_restore_back_the_mouse_up_too() {
    let other = tempfile::tempdir().unwrap();
    let (ok, out) = inzone_in(other.path(), &["--fake", "wired", "backup"]);
    assert!(ok, "{out}");
    let file = out.trim().to_owned();
    // 800 DPI in profile 1 becomes 1600, so that there is something to restore.
    let text = fs::read_to_string(&file).unwrap();
    fs::write(&file, text.replacen("0f 00", "1f 00", 1)).unwrap();

    for command in [&["save"][..], &["restore", &file]] {
        for (flags, made) in [
            (&[][..], 0),
            (&["--allow-write"], 1),
            (&["--allow-write", "--no-backup"], 0),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let args = [&["--fake", "wired"], command, flags].concat();
            let (ok, out) = inzone_in(dir.path(), &args);
            assert!(ok, "{args:?}: {out}");
            assert_eq!(out.contains("not sent"), flags.is_empty(), "{args:?}");
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), made, "{args:?}");
        }
    }
}

#[test]
fn a_backup_is_listed_and_restored() {
    let dir = tempfile::tempdir().unwrap();
    let (ok, out) = inzone_in(dir.path(), &["--fake", "wired", "restore"]);
    assert!(!ok && out.contains("no backups"), "{out}");

    let (ok, out) = inzone_in(dir.path(), &["--fake", "wired", "backup"]);
    assert!(ok, "{out}");
    let file = out.trim().to_owned();
    let (ok, out) = inzone_in(dir.path(), &["--fake", "wired", "backups"]);
    assert!(ok && out.contains("active 1  Fake 800, Fake 1600"), "{out}");
    let (ok, out) = inzone_in(dir.path(), &["--fake", "wired", "restore"]);
    assert!(ok && out.contains("has this saved already"), "{out}");
    let write = ["--fake", "wired", "restore", "--allow-write"];
    let (ok, out) = inzone_in(dir.path(), &write);
    // Six settings and five buttons in each of four profiles, and no save.
    assert!(ok && out.contains("sent 44 frame(s)"), "{out}");

    // Every run gets a new fake mouse, so change the file instead: 800 DPI
    // in profile 1 becomes 1600.
    let text = fs::read_to_string(&file).unwrap();
    fs::write(&file, text.replacen("0f 00", "1f 00", 1)).unwrap();
    let (ok, out) = inzone_in(dir.path(), &["--fake", "wired", "restore", &file]);
    assert!(ok && out.contains("not sent"), "{out}");
    assert!(out.contains("20 07 10 02 1f 00"), "{out}");
    let write = ["--fake", "wired", "restore", &file, "--allow-write"];
    let (ok, out) = inzone_in(dir.path(), &write);
    assert!(ok && out.contains("sent 47 frame(s)"), "{out}");
    assert!(out.contains("checked"), "{out}");
}

#[test]
fn a_change_that_is_not_saved_says_so() {
    let run = |line: &str| {
        let (ok, out) = inzone(&line.split(' ').collect::<Vec<_>>());
        assert!(ok, "{out}");
        out
    };
    let base = "--fake wired set --allow-write";
    let out = run(&format!("{base} dpi 1600"));
    assert!(out.contains("not saved: `inzone get` still shows"), "{out}");
    let out = run(&format!("{base} led 00ff00"));
    assert!(out.contains("LED only changes with --save"), "{out}");
    // These are saved, or not part of a save.
    for done in [
        "--save dpi 1600",
        "active-profile 2",
        "--profile 2 profile-name A",
        "--profile 2 profile-enable off",
    ] {
        let out = run(&format!("{base} {done}"));
        assert!(!out.contains("not saved"), "{out}");
    }
}
