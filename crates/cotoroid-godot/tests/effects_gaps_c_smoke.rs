// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke tests of the effects-gaps audit, part C3 and C7 to C10 (procedural effect shells,
//! effect icons on the party frames, lens flares, emitter fields): each executes a
//! `smoke/*.tscn` headlessly and expects its OK line.

use crate::common;

use std::path::{Path, PathBuf};
use std::time::Duration;

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn project_dir() -> PathBuf {
    crate_dir()
        .parent()
        .and_then(Path::parent)
        .expect("crate lives two levels below the repo root")
        .join("frontends")
        .join("godot")
}

fn run_smoke(scene: &str, marker: &str) {
    run_smoke_args(scene, &[], marker);
}

/// As `run_smoke`, with user arguments after `--`.
pub(crate) fn run_smoke_args(scene: &str, args: &[&str], marker: &str) {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    common::setup(&godot).expect("build and register the extension");
    let mut cmd = common::godot_command(godot);
    cmd.args(["--headless", "--fixed-fps", "60", "--path"])
        .arg(project_dir())
        .arg(format!("res://smoke/{scene}.tscn"));
    if !args.is_empty() {
        cmd.arg("--").args(args);
    }
    let out = common::run(&mut cmd, Duration::from_secs(90));
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "{scene} smoke failed:\n{}", out.text);
    assert!(
        out.text.contains(marker),
        "{scene} smoke did not print {marker}:\n{}",
        out.text
    );
}

#[test]
fn godot_prog_fx_runs_and_passes() {
    run_smoke("prog_fx", "PROG_FX_OK");
}

#[test]
fn godot_status_looks_runs_and_passes() {
    run_smoke("status_looks", "STATUS_LOOKS_OK");
}

#[test]
fn godot_beam_styles_runs_and_passes() {
    run_smoke("beam_styles", "BEAM_STYLES_OK");
}

#[test]
fn godot_typed_hits_runs_and_passes() {
    run_smoke("typed_hits", "TYPED_HITS_OK");
}

#[test]
fn godot_grenade_families_runs_and_passes() {
    run_smoke("grenade_families", "GRENADE_FAMILIES_OK");
}

#[test]
fn godot_effects_board_runs_and_passes() {
    run_smoke_args("effects_board", &["--smoke"], "EFFECTS_BOARD_OK");
}

/// With no profile the emitter-model entries show a placeholder and count as
/// skipped, not failed: the OK line reports how many.
#[test]
fn godot_effects_board_emitter_models_skip_without_a_profile() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    common::setup(&godot).expect("build and register the extension");
    let mut cmd = common::godot_command(godot);
    cmd.args(["--headless", "--fixed-fps", "60", "--path"])
        .arg(project_dir())
        .arg("res://smoke/effects_board.tscn")
        .arg("--")
        .arg("--smoke");
    let out = common::run(&mut cmd, Duration::from_secs(90));
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "effects_board smoke failed:
{}",
        out.text
    );
    let skipped = out
        .text
        .lines()
        .find(|l| l.starts_with("EFFECTS_BOARD_OK"))
        .and_then(|l| {
            l.split_whitespace()
                .find_map(|w| w.strip_prefix("model_skipped="))
        })
        .and_then(|n| n.parse::<u32>().ok());
    assert!(
        skipped.is_some_and(|n| n >= 20),
        "model entries skipped: {skipped:?}
{}",
        out.text
    );
}

#[test]
fn godot_lens_flares_runs_and_passes() {
    run_smoke("lens_flares", "LENS_FLARES_OK");
}

#[test]
fn godot_emitter_flags_runs_and_passes() {
    run_smoke("emitter_flags", "EMITTER_FLAGS_OK");
}

/// Real-content check (ignored by default; needs the configured k1-patched profile and its asset
/// cache): every effect icon and every shell texture the K1CP tables name resolves to a flat
/// texture of the stack and converts into the cache; counts only.
///
/// `cargo test -p cotoroid-godot --test integration effects_gaps_c_smoke:: -- --ignored --nocapture`
#[test]
#[ignore = "needs the k1cp install and asset cache"]
fn the_effect_icons_and_shell_textures_of_the_profile_resolve() {
    use cotoroid_core::PlayerSpec;
    use cotoroid_godot::combat_fx::ProgKind;
    use cotoroid_godot::session::open_profile_module;

    let Ok(session) = open_profile_module(
        None,
        &crate_dir(),
        "k1-patched",
        "end_m01aa",
        0,
        &PlayerSpec::default(),
        &[],
    ) else {
        eprintln!("content not configured; nothing checked");
        return;
    };
    let mut icons = std::collections::BTreeSet::new();
    for n in 0..200 {
        if let Some(row) = session.combat_fx.effect_icon(n)
            && !row.icon.is_empty()
        {
            icons.insert(row.icon.clone());
        }
    }
    let (mut shells, mut unmapped, mut beams) = (std::collections::BTreeSet::new(), 0, 0);
    for effect in 0..9000 {
        for p in session.combat_fx.visual_effect_phases(effect, 3).prog {
            match p.kind {
                ProgKind::Shell { texture } => {
                    shells.insert(texture);
                }
                ProgKind::Beam => beams += 1,
                ProgKind::Unmapped => unmapped += 1,
            }
        }
    }
    let converted = |set: &std::collections::BTreeSet<String>| {
        set.iter()
            .filter(|r| {
                session
                    .audio
                    .icon_file(&session.cache_dir, r)
                    .is_some_and(|p| p.is_file())
            })
            .count()
    };
    eprintln!(
        "effect icons {} (converted {}); shell textures {} (converted {}); beam numbers {beams}; unmapped numbers {unmapped}",
        icons.len(),
        converted(&icons),
        shells.len(),
        converted(&shells)
    );
    assert!(!icons.is_empty() && !shells.is_empty());
    assert_eq!(converted(&icons), icons.len());
    assert_eq!(converted(&shells), shells.len());
}
