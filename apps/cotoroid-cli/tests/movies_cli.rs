// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Integration tests: `cotoroid-cli movies list|check` against an empty synthetic
//! lab (no install, so no profile can open). Missing content must not break
//! `cargo test`: the commands must fail with a message, never panic.

use crate::common;

use common::{new_lab_dir, run_cli, stderr, stdout};

fn assert_clean_failure(args: &[&str]) {
    let lab = new_lab_dir();
    let cwd = new_lab_dir();
    let out = run_cli(cwd.path(), lab.path(), args);
    assert!(
        !stderr(&out).contains("panicked"),
        "{args:?} panicked: {}",
        stderr(&out)
    );
    assert!(
        !out.status.success(),
        "{args:?} should fail without an install"
    );
    assert!(
        stderr(&out).contains("cannot open the k1-patched profile"),
        "{args:?} stderr: {}\nstdout: {}",
        stderr(&out),
        stdout(&out)
    );
}

#[test]
fn movies_list_without_an_install_fails_cleanly() {
    assert_clean_failure(&["movies", "list"]);
}

#[test]
fn movies_check_without_an_install_fails_cleanly() {
    assert_clean_failure(&["movies", "check"]);
}
