// SPDX-License-Identifier: GPL-3.0-or-later

//! The workaround for Godot's own start-up crash (`common::godot_start_crash`): what it repeats,
//! what it leaves alone, and a reminder to remove it. Delete this file with the workaround.

#[cfg(windows)]
use crate::common::godot_start_crash::CHECKED_VERSION;
use crate::common::godot_start_crash::{EXIT_CODE, MAX_STARTS, start_again};

#[test]
fn only_a_silent_start_crash_is_repeated_and_not_for_ever() {
    assert_eq!(EXIT_CODE, -1_066_598_273);
    assert_eq!(start_again(1, Some(EXIT_CODE), true), cfg!(windows));
    assert_eq!(
        start_again(MAX_STARTS - 1, Some(EXIT_CODE), true),
        cfg!(windows)
    );
    assert!(!start_again(MAX_STARTS, Some(EXIT_CODE), true));
    assert!(!start_again(1, Some(EXIT_CODE), false), "it had started");
    for status in [Some(0), Some(1), Some(-1_073_741_819), None] {
        assert!(!start_again(1, status, true), "{status:?}");
    }
}

/// `common::run` on a batch file that counts its starts and ends as `body` says.
#[cfg(windows)]
fn starts(body: &str) -> (crate::common::Output, usize) {
    use std::os::windows::process::CommandExt;
    let dir = tempfile::tempdir().expect("temporary folder");
    let log = dir.path().join("starts.txt");
    let script = dir.path().join("fake.cmd");
    let text = format!("@echo off\r\necho x>>\"{}\"\r\n{body}\r\n", log.display());
    std::fs::write(&script, text).expect("write the script");
    let mut cmd = std::process::Command::new("cmd");
    cmd.raw_arg(format!("/d /c \"\"{}\"\"", script.display()));
    let out = crate::common::run(&mut cmd, std::time::Duration::from_secs(60));
    let count = std::fs::read_to_string(&log)
        .expect("the script ran")
        .lines()
        .count();
    (out, count)
}

#[cfg(windows)]
#[test]
fn the_runner_starts_again_after_the_start_crash_only() {
    // Every start crashes: it gives up and reports the crash.
    let (out, count) = starts(&format!("exit {EXIT_CODE}"));
    assert_eq!((out.status, count), (Some(EXIT_CODE), MAX_STARTS as usize));
    // The first start crashes and the second is fine.
    let once = format!("if exist \"%~dp0seen\" exit 0\r\necho x>\"%~dp0seen\"\r\nexit {EXIT_CODE}");
    let (out, count) = starts(&once);
    assert_eq!((out.status, count), (Some(0), 2));
    // The same code after any output, and any other failure, are real.
    let (out, count) = starts(&format!("echo Godot Engine\r\nexit {EXIT_CODE}"));
    assert_eq!((out.status, count), (Some(EXIT_CODE), 1));
    let (out, count) = starts("exit 1");
    assert_eq!((out.status, count), (Some(1), 1));
}

#[cfg(windows)]
#[test]
fn godot_start_crash_workaround_is_checked_for_this_version() {
    let Some(godot) = crate::common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    let out = crate::common::run(
        crate::common::godot_command(godot).args(["--headless", "--version"]),
        std::time::Duration::from_secs(60),
    );
    assert_eq!(out.status, Some(0), "{}", out.text);
    assert!(
        out.text.trim().starts_with(&format!("{CHECKED_VERSION}.")),
        "Godot is now {}, and the workaround for its start-up crash was checked on \
         {CHECKED_VERSION}. Look whether this version has the fix: if so \
         remove the workaround, if not set \
         CHECKED_VERSION to it.",
        out.text.trim()
    );
}
