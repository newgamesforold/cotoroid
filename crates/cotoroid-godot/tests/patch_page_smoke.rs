// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke test of the community patch notice (ADR-0064 amendment 9):
//! executes `smoke/patch_page.tscn` headlessly. The title and the page run
//! against a stand-in setup, so nothing goes online and no game files are
//! needed. It checks that the page opens the mod's own page, takes the archive
//! the player downloaded or shows the folder for TSLRCM's installer, and has no
//! download button.

use crate::common;

use std::time::Duration;

#[test]
fn godot_patch_page_smoke_passes() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    common::setup(&godot).expect("build and register the extension");
    let work = tempfile::tempdir().expect("temp folder");
    let mut cmd = common::godot_command(godot);
    cmd.args(["--headless", "--path"])
        .arg(common::project_dir())
        .arg("res://smoke/patch_page.tscn")
        .arg("--")
        .arg(format!("--work={}", work.path().display()))
        .arg(format!(
            "--settings={}",
            work.path().join("settings.cfg").display()
        ));
    let out = common::run(&mut cmd, Duration::from_secs(90));
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "patch page smoke failed:\n{}",
        out.text
    );
    assert!(out.text.contains("PATCH_PAGE_OK"), "{}", out.text);
}
