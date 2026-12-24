// SPDX-License-Identifier: GPL-3.0-or-later

//! The interface unit and fit (specs/ui-design-language.md section 3), in headless
//! Godot: `smoke/ui_unit.tscn` checks `unit_for` at each reference height, Interface
//! scale and desktop scaling, and that a new scale reaches an open screen at once;
//! `smoke/ui_gallery.tscn`, run headless, opens every gallery screen at 1280x720 and
//! 3840x2160 (and the other cases below) and fails when a control runs out of the
//! window. No module, no content, no game files. Skips without Godot.
use crate::common;

use std::path::PathBuf;
use std::time::Duration;

use common::{project_dir, run, setup};

fn godot() -> Option<PathBuf> {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return None;
    };
    setup(&godot).expect("build and register the extension");
    Some(godot)
}

fn value(text: &str, name: &str) -> String {
    let prefix = format!("ui_unit: {name}=");
    text.lines()
        .find_map(|l| l.trim().strip_prefix(&prefix))
        .unwrap_or_else(|| panic!("no `{prefix}` line:\n{text}"))
        .to_owned()
}

#[test]
fn godot_ui_unit_follows_height_scale_and_desktop() {
    let Some(godot) = godot() else { return };
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/ui_unit.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "ui_unit failed:\n{}", out.text);
    assert!(!out.text.contains("SCRIPT ERROR"), "{}", out.text);
    let text = &out.text;
    assert_eq!(
        value(text, "heights"),
        "480:10 540:10 720:13 1080:20 1200:22 1440:26 2160:40 4320:80"
    );
    assert_eq!(
        value(text, "scales_720"),
        "75:10 85:11 100:13 115:15 130:17 150:20"
    );
    assert_eq!(
        value(text, "scales_1080"),
        "75:15 85:17 100:20 115:23 130:26 150:30"
    );
    assert_eq!(
        value(text, "scales_1440"),
        "75:20 85:22 100:26 115:30 130:34 150:40"
    );
    assert_eq!(
        value(text, "scales_2160"),
        "75:30 85:34 100:40 115:46 130:52 150:60"
    );
    assert_eq!(
        value(text, "os_scale"),
        "720x1.5=15 2160x1.5=40 480x2=12 720x3=18"
    );
    assert_eq!(value(text, "headless_os_scale"), "1.0");
    assert_eq!(
        value(text, "live"),
        "u=13 body=13 | u=20 body=20 | u=13 body=13"
    );
}

/// Every gallery screen fits the window at the smallest and largest supported sizes, at
/// their extreme Interface scales, and at 21:9 and 32:9.
#[test]
fn godot_ui_screens_fit_every_window() {
    let Some(godot) = godot() else { return };
    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--fixed-fps", "60", "--path"])
            .arg(project_dir())
            .arg("res://smoke/ui_gallery.tscn")
            .arg("--")
            .arg(
                "--cases=1280x720@100,1280x720@150,3840x2160@75,3840x2160@100,2560x1080@100,5120x1440@100",
            ),
        Duration::from_secs(600),
    );
    println!("{}", out.text);
    assert!(!out.text.contains("SCRIPT ERROR"), "{}", out.text);
    assert!(
        out.text
            .lines()
            .filter(|l| l.contains(" overflow="))
            .count()
            > 50,
        "too few gallery shots:\n{}",
        out.text
    );
    assert_eq!(
        out.status,
        Some(0),
        "a control runs out of the window:\n{}",
        out.text
    );
    assert!(out.text.contains("GALLERY_OK"), "{}", out.text);
}
