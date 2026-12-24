// SPDX-License-Identifier: GPL-3.0-or-later

//! The effects gallery (`smoke/effects_gallery.tscn`), headless and with no content: `--list`
//! names every station as synthetic, and a scripted walk steps every station at every tier
//! without a script error. Pictures need a window, so none are written here; the windowed
//! run is made against the asset cache.
//!
//! Godot is found via `GODOT_BIN`, else under a configured lab's `tools/godot/`, else on
//! `PATH`; when it cannot be found the tests print `SKIPPED: Godot not found` and pass.

use crate::common;

use std::path::Path;
use std::time::Duration;

use common::{project_dir, run, setup};

const STATIONS: usize = 33;

/// Runs the gallery headless with `args` after `--`; no profile is passed, so no content is read.
fn gallery(godot: &Path, args: &[&str], timeout: Duration) -> common::Output {
    let mut cmd = common::godot_command(godot);
    cmd.args(["--headless", "--fixed-fps", "60", "--path"])
        .arg(project_dir())
        .arg("res://smoke/effects_gallery.tscn")
        .arg("--")
        .args(args);
    run(&mut cmd, timeout)
}

fn assert_clean(out: &common::Output) {
    assert_eq!(out.status, Some(0), "gallery failed:\n{}", out.text);
    assert!(
        !out.text.contains("SCRIPT ERROR"),
        "script error:\n{}",
        out.text
    );
}

#[test]
fn gallery_lists_every_station_as_synthetic_without_content() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    setup(&godot).expect("build and register the extension");
    let out = gallery(&godot, &["--list"], Duration::from_secs(90));
    println!("{}", out.text);
    assert_clean(&out);
    let ok = format!("EFFECTS_GALLERY_OK stations={STATIONS} real=0 synthetic={STATIONS}");
    assert!(out.text.contains(&ok), "missing `{ok}`:\n{}", out.text);
    let listed = out
        .text
        .lines()
        .filter(|l| l.contains("synthetic  "))
        .count();
    assert_eq!(listed, STATIONS, "one line per station:\n{}", out.text);
}

#[test]
fn gallery_steps_every_station_at_every_tier_without_a_renderer() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    setup(&godot).expect("build and register the extension");
    let dir = std::env::temp_dir().join("cotoroid-effects-gallery-test");
    let capture = format!("--capture={}", dir.display());
    let out = gallery(
        &godot,
        &[&capture, "--tiers=0,1,2,3,4", "--frames=4,8"],
        Duration::from_secs(240),
    );
    println!("{}", out.text);
    assert_clean(&out);
    let ok = format!("EFFECTS_GALLERY_OK stations={STATIONS} real=0 synthetic={STATIONS}");
    assert!(out.text.contains(&ok), "missing `{ok}`:\n{}", out.text);
    assert!(
        out.text.contains("no pictures are written"),
        "a headless walk writes no pictures:\n{}",
        out.text
    );
}

#[test]
fn gallery_keys_change_the_station_and_the_tier() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    setup(&godot).expect("build and register the extension");
    let mut cmd = common::godot_command(&godot);
    cmd.args(["--headless", "--fixed-fps", "60", "--path"])
        .arg(project_dir())
        .args(["-s", "res://smoke/effects_gallery_keys.gd"]);
    let out = run(&mut cmd, Duration::from_secs(90));
    println!("{}", out.text);
    assert_clean(&out);
    assert!(
        out.text.contains("EFFECTS_GALLERY_KEYS_OK"),
        "missing the OK line:\n{}",
        out.text
    );
}

#[test]
fn closed_screens_free_their_model_panes() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    setup(&godot).expect("build and register the extension");
    let mut cmd = common::godot_command(&godot);
    cmd.args(["--headless", "--fixed-fps", "60", "--path"])
        .arg(project_dir())
        .args(["-s", "res://smoke/screen_pane_free.gd"]);
    let out = run(&mut cmd, Duration::from_secs(60));
    println!("{}", out.text);
    assert_clean(&out);
    assert!(
        out.text.contains("SCREEN_PANE_FREE_OK"),
        "missing the OK line:\n{}",
        out.text
    );
}
