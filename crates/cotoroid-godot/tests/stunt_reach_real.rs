// SPDX-License-Identifier: GPL-3.0-or-later

//! Hands that meet in an animated cutscene (`scripts/stunt_reach.gd`): a handshake in a training montage, played on the six
//! player bodies (male and female, small, medium and large) against the other character's,
//! ends with the hands as far apart as the animation has them on its own
//! stunt models, and the body the animation was made on is not moved
//! (`smoke/stunt_reach.gd`, no world).
//!
//! It needs Godot and an asset cache holding that cutscene's stunt
//! variants (`assets build --module danm13`); without them it skips. The quick
//! nextest profile skips it (`godot_headless_k1cp_`).

use crate::common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use common::{project_dir, run, setup};

const STUNT: &str = "m13aa_c01_char02";
const OTHER: (&str, &str) = ("pmbim", "m13aa_c01_char03");
const BODIES: [&str; 6] = ["pfbcs", "pfbcm", "pfbcl", "pmbcs", "pmbcm", "pmbcl"];

/// The newest asset cache (K1CP first, then the modded profile's) that holds
/// every file the smoke loads.
fn cache_with_variants(cache_root: &Path) -> Option<PathBuf> {
    for profile in ["k1-patched", "k1-modded"] {
        let assets = cache_root.join(profile).join("assets");
        let Ok(entries) = std::fs::read_dir(&assets) else {
            continue;
        };
        let mut dirs: Vec<(std::time::SystemTime, PathBuf)> = entries
            .flatten()
            .filter(|e| e.path().join("index.json").is_file())
            .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
            .collect();
        dirs.sort();
        for (_, dir) in dirs.into_iter().rev() {
            let needed = BODIES
                .iter()
                .map(|b| format!("stunts/v1/{b}__{STUNT}.glb"))
                .chain([
                    format!("stunts/v1/{}__{}.glb", OTHER.0, OTHER.1),
                    format!("models/{STUNT}.glb"),
                    format!("models/{}.glb", OTHER.1),
                ])
                .chain(BODIES.iter().map(|b| format!("models/{b}.glb")))
                .chain([format!("models/{}.glb", OTHER.0)]);
            if needed.into_iter().all(|f| dir.join(f).is_file()) {
                return Some(dir);
            }
        }
    }
    None
}

#[test]
fn godot_headless_k1cp_stunt_reach_hands_meet_on_every_body() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    let Some(cache) = cotoroid_godot::session::resolve_config(
        None,
        Path::new(env!("CARGO_MANIFEST_DIR")),
        "k1-patched",
    )
    .ok()
    .and_then(|cfg| cache_with_variants(&cfg.cache_root)) else {
        eprintln!(
            "SKIPPED: no asset cache with the {STUNT} stunt variants (assets build --module danm13)"
        );
        return;
    };
    setup(&godot).expect("build and register the extension");
    let mut cmd = common::godot_command(&godot);
    cmd.args(["--headless", "--path"])
        .arg(project_dir())
        .arg("res://smoke/stunt_reach.tscn")
        .arg("--")
        .arg(format!("--cache={}", cache.display()))
        .arg(format!("--stunt={STUNT}"))
        .arg(format!("--other={}:{}", OTHER.0, OTHER.1))
        .arg(format!("--bodies={}", BODIES.join(",")))
        .args(["--clip=cut011w", "--times=1.5,3.0,4.5"]);
    let out = run(&mut cmd, Duration::from_secs(600));
    println!("{}", out.text);
    assert_eq!(
        out.status,
        Some(0),
        "stunt reach smoke failed:\n{}",
        out.text
    );
    assert!(out.text.contains("STUNT_REACH_OK"), "{}", out.text);
    // Every body was measured at every time, and the reach acted.
    let lines: Vec<&str> = out
        .text
        .lines()
        .filter(|l| l.starts_with("stunt_reach: "))
        .collect();
    assert_eq!(lines.len(), BODIES.len() * 3, "{}", out.text);
    assert!(
        lines.iter().all(|l| !l.ends_with("reach=0")),
        "{}",
        out.text
    );
}
