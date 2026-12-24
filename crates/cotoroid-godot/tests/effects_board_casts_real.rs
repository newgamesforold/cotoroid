// SPDX-License-Identifier: GPL-3.0-or-later

//! The effects board's casts (`smoke/effects_board_casts.gd`): Force powers cast for real in a core world kept out of sight,
//! drawn on the board's two bodies. The probe casts a few powers (Push,
//! Choke, Stasis, Force Armour, Lightning, Fear): each draws an effect and
//! plays clips on the bodies, and the status look each leaves on its target
//! is drawn. The world is put back before each cast, so the seeded rolls
//! repeat and the results are fixed.
//!
//! It needs Godot and the K1CP asset cache and install; without them
//! it skips. The quick nextest profile skips it (`godot_headless_k1cp_`).

use crate::common;

use std::path::PathBuf;
use std::time::Duration;

use common::{project_dir, run, setup};

/// The resolved configuration of the K1CP profile, when its asset cache and install are there.
fn real_config() -> Option<cotoroid_resources::ResolvedConfig> {
    let cfg = common::real_content(cotoroid_resources::ProfileId::K1Patched)?;
    Some(cfg)
}

/// What one run of the smoke needs, or `None` (with a note) when it is not here.
fn prepared() -> Option<(PathBuf, PathBuf)> {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return None;
    };
    let lab = real_config()?.lab_root;
    setup(&godot).expect("build and register the extension");
    Some((godot, lab))
}

/// The probe line of power row `row`.
fn line(text: &str, row: i32) -> Option<&str> {
    text.lines().find(|l| {
        l.trim()
            .starts_with(&format!("EFFECTS_BOARD_CAST row={row} "))
    })
}

fn field<'a>(line: &'a str, name: &str) -> &'a str {
    line.split_whitespace()
        .find_map(|w| w.strip_prefix(&format!("{name}=")))
        .unwrap_or_default()
}

/// The board's probe once: the casts and the emitter models are parts of the same run.
#[test]
fn godot_headless_k1cp_effects_board_casts_powers_and_draws_its_emitter_models() {
    let Some((godot, lab)) = prepared() else {
        return;
    };
    let mut cmd = common::godot_command(&godot);
    cmd.args(["--headless", "--fixed-fps", "60", "--path"])
        .arg(project_dir())
        .arg("res://smoke/effects_board.tscn")
        .arg("--")
        .args(["--profile=k1-patched", "--probe"])
        .env("KOTOR_LAB_ROOT", &lab);
    let out = run(&mut cmd, Duration::from_secs(600));
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "effects_board probe failed:
{}",
        out.text
    );
    casts_hit_the_bodies(&out.text);
    emitter_models_all_draw(&out.text);
    assert!(!out.text.contains("SCRIPT ERROR"), "{}", out.text);
}

/// Powers cast on the board's bodies.
fn casts_hit_the_bodies(text: &str) {
    assert!(
        text.contains("EFFECTS_BOARD_CASTS ready=true"),
        "the cast stage was set up:
{}",
        text
    );
    // The board's target is body 1.
    for (row, look) in [
        (23, ""),
        (9, "force_held@1"),
        (29, "stasis@1"),
        (16, "fear@1"),
        (35, ""),
    ] {
        let l = line(text, row).unwrap_or_else(|| {
            panic!(
                "no line for {row}
{}",
                text
            )
        });
        // Each power is drawn by its designed look (the redesign), which stands in
        // for the content's script visuals.
        assert!(field(l, "designed") != "-", "{l}");
        assert!(field(l, "replaced").parse::<i32>().unwrap_or(0) > 0, "{l}");
        assert!(field(l, "clips").parse::<i32>().unwrap_or(0) > 0, "{l}");
        if !look.is_empty() {
            assert!(
                field(l, "looks").split(',').any(|x| x == look),
                "{look}: {l}"
            );
        }
    }
    // Force Push throws the target; Choke holds it where it stands.
    let moved = |row| {
        line(text, row)
            .map(|l| field(l, "target_moved_m").parse::<f32>().unwrap_or(0.0))
            .unwrap_or(0.0)
    };
    assert!(moved(23) > 1.0, "{}", text);
    assert!(moved(9) < 0.5, "{}", text);
}

/// The emitter-model group (emitter models): every entry builds its model from the cache and draws at
/// least one emitter, with the v0.4.0 switch on and (when the switch is built) off. Counts only.
fn emitter_models_all_draw(text: &str) {
    let l = text
        .lines()
        .find(|l| l.starts_with("EFFECTS_BOARD_EMITTERS entries="))
        .unwrap_or_else(|| {
            panic!(
                "no EFFECTS_BOARD_EMITTERS line
{}",
                text
            )
        });
    let entries: i32 = field(l, "entries").parse().unwrap_or(0);
    assert!(entries >= 20, "{l}");
    assert_eq!(
        field(l, "drawn").parse::<i32>().unwrap_or(-1),
        entries,
        "{l}"
    );
    assert_eq!(field(l, "missing"), "0", "{l}");
    assert_eq!(field(l, "blank"), "0", "{l}");
    // With the switch built, the same entries draw with it the other way too (the line goes on with "| v04=..").
    if l.contains("| v04=") {
        let tail = l.split("| ").nth(1).unwrap_or_default();
        assert_eq!(
            field(tail, "drawn").parse::<i32>().unwrap_or(-1),
            entries,
            "{l}"
        );
        assert_eq!(field(tail, "missing"), "0", "{l}");
    }
}
