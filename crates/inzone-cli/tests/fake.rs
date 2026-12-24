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
    assert!(ok && out.contains("holds this already"), "{out}");

    // Every run gets a new fake mouse, so change the file instead: 800 DPI
    // in profile 1 becomes 1600.
    let text = fs::read_to_string(&file).unwrap();
    fs::write(&file, text.replacen("0f 00", "1f 00", 1)).unwrap();
    let (ok, out) = inzone_in(dir.path(), &["--fake", "wired", "restore", &file]);
    assert!(ok && out.contains("not sent"), "{out}");
    assert!(out.contains("20 07 10 02 1f 00"), "{out}");
    let write = ["--fake", "wired", "restore", &file, "--allow-write"];
    let (ok, out) = inzone_in(dir.path(), &write);
    assert!(ok && out.contains("sent 4 frame(s)"), "{out}");
    assert!(out.contains("checked"), "{out}");
}
