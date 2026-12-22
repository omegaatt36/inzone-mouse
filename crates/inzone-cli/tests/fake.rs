//! Runs the real binary against the fake mouse, end to end.

use std::process::Command;

fn inzone(args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_inzone"))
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
