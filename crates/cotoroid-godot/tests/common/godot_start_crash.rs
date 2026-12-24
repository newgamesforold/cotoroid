// SPDX-License-Identifier: GPL-3.0-or-later

//! WORKAROUND, to be removed when Godot is fixed: starts Godot again when it died of
//! Godot's own start-up race on Windows.
//!
//! The constructor of `OS_Windows` (`platform/windows/os_windows.cpp`) puts its own
//! `GetProcAddress` into `dinput8.dll` and stores the original one only afterwards. When
//! DirectInput's worker thread looks a function up in between, it gets "not found", and the
//! process ends with exit code 0xC06D007F, nearly always before it has printed its version
//! line. Only such a silent end is repeated: Godot prints that line before it loads a project
//! or our library, so no failure of ours can be hidden. Any other exit code, or the same one
//! after any output, is left alone and fails the test.
//!
//! Every repeat is reported: on stderr, and in the file `COTOROID_GODOT_START_CRASH_LOG`
//! names, which `tooling/merge-gate.sh` sets and counts.
//!
//! To remove it: delete this file, its uses (`grep -rn godot_start_crash`), the tests in
//! `start_crash.rs` and the lines in `tooling/merge-gate.sh`. `start_crash.rs` fails when the
//! tests run on another Godot version than [`CHECKED_VERSION`], as a reminder to look.

use std::io::Write;

/// The newest Godot version in use here that is known to have the race.
pub const CHECKED_VERSION: &str = "4.8";
/// 0xC06D007F: the delay loader's "procedure not found".
pub const EXIT_CODE: i32 = 0xC06D_007F_u32 as i32;
/// Starts of one Godot run at most, so a crash that does not go away still fails.
pub const MAX_STARTS: u32 = 3;

/// Whether start number `start` (from 1) ended in the race and Godot is to be started again.
pub fn start_again(start: u32, status: Option<i32>, printed_nothing: bool) -> bool {
    let crashed = cfg!(windows) && status == Some(EXIT_CODE) && printed_nothing;
    if !crashed {
        return false;
    }
    let again = start < MAX_STARTS;
    let what = if again {
        "starting it again"
    } else {
        "giving up"
    };
    let test = std::thread::current().name().unwrap_or("?").to_owned();
    let line = format!("{test}: Godot start {start} died of its start-up race; {what}");
    eprintln!("WORKAROUND godot_start_crash: {line}");
    if let Some(path) = std::env::var_os("COTOROID_GODOT_START_CRASH_LOG") {
        let written = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .and_then(|mut f| f.write_all(format!("{line}\n").as_bytes()));
        if let Err(e) = written {
            eprintln!("COTOROID_GODOT_START_CRASH_LOG: {e}");
        }
    }
    again
}
