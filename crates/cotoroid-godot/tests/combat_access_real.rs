// SPDX-License-Identifier: GPL-3.0-or-later

//! A player in a fight can use what a player could use out of one, in the real
//! module scene with real content (`specs/interaction.md`
//! section 12; `smoke/combat_access.tscn`). A real left-button event is pushed
//! through the viewport at the object, so the HUD's panels, `module.gd`, the
//! picking and the action panel all take part.
//!
//! It needs Godot, the K1CP asset cache and install, and Cotoroid saves
//! made for it (names starting `ca-`, in `cotoroid/tests/k1` under the configured
//! `saves_root`, which the game does not list). A
//! save that is there and refused, as after a protocol change, fails the test:
//! remake it. The quick nextest profile skips
//! it.

use crate::common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use common::{project_dir, run, setup};

/// The saves made for tests, apart from the player's own: this folder under the configured `saves_root`.
const TEST_SAVES: &str = "cotoroid/tests/k1";

/// The resolved configuration of the K1CP profile, when its asset cache and install are there.
fn real_config() -> Option<cotoroid_resources::ResolvedConfig> {
    let cfg = common::real_content(cotoroid_resources::ProfileId::K1Patched)?;
    Some(cfg)
}

/// What one run of the smoke needs, or `None` (with a note) when it is not here.
fn prepared(save: &str) -> Option<(PathBuf, PathBuf)> {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return None;
    };
    let cfg = real_config()?;
    let lab = cfg.lab_root.clone();
    if !cfg
        .saves_root
        .join(TEST_SAVES)
        .join(format!("{save}.cotsav"))
        .is_file()
    {
        eprintln!("SKIPPED: no save {save} in {TEST_SAVES}");
        return None;
    }
    setup(&godot).expect("build and register the extension");
    Some((godot, lab))
}

fn smoke(godot: &Path, lab: &Path, save: &str, args: &[&str]) -> common::Output {
    let saves_root = real_config().map_or_else(|| lab.join("saves"), |cfg| cfg.saves_root);
    let dir = tempfile::tempdir().expect("tempdir");
    let config = dir.path().join("paths.toml");
    // TOML literal strings: no escapes in a Windows path.
    std::fs::write(
        &config,
        format!(
            "lab_root = '{}'\ncontent_profile = \"k1-patched\"\ncotoroid_saves = '{}'\n",
            lab.display(),
            saves_root.join(TEST_SAVES).display()
        ),
    )
    .expect("config");
    let mut cmd = common::godot_command(godot);
    cmd.args(["--headless", "--fixed-fps", "60", "--path"])
        .arg(project_dir())
        .arg("res://smoke/combat_access.tscn")
        .arg("--")
        .args(["--profile=k1-patched", &format!("--load={save}")])
        .arg(format!("--config={}", config.display()))
        .args(args)
        .env("KOTOR_LAB_ROOT", lab);
    let out = run(&mut cmd, Duration::from_secs(600));
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "combat_access failed:\n{}", out.text);
    out
}

fn value(text: &str, name: &str) -> Option<String> {
    text.lines()
        .find_map(|l| l.trim().strip_prefix(&format!("combat_access: {name}=")))
        .map(str::to_owned)
}

/// A save the core refuses checks nothing, so it fails rather than skips.
fn assert_loaded(text: &str, save: &str) {
    assert_eq!(
        value(text, "loaded").as_deref(),
        Some("true"),
        "the core did not load {save}: remake it
{text}"
    );
}

/// The Ruins of `danm15`: attack a guardian droid, click a terminal in the
/// middle of the window. The leader walks up under fire, the computer
/// conversation opens and the droid stands down, the HUD steps aside and
/// comes back when the conversation is aborted. Each guard and terminal pair is a
/// test of its own, so the two Godot runs go side by side.
#[test]
fn godot_headless_k1cp_a_terminal_is_clicked_and_used_in_a_fight() {
    terminal_in_a_fight("2", "14");
}

/// The same with the other guardian droid and terminal of the room.
#[test]
fn godot_headless_k1cp_a_second_terminal_is_clicked_and_used_in_a_fight() {
    terminal_in_a_fight("3", "15");
}

fn terminal_in_a_fight(guard: &str, terminal: &str) {
    let Some((godot, lab)) = prepared("ca-m15-droid") else {
        return;
    };
    {
        let out = smoke(
            &godot,
            &lab,
            "ca-m15-droid",
            &[
                &format!("--guard={guard}"),
                &format!("--terminal={terminal}"),
            ],
        );
        assert_loaded(&out.text, "ca-m15-droid");
        for (name, want) in [
            ("fight_on", "true"),
            ("terminal_picked", "true"),
            ("conversation", "true"),
            ("foe_stands_down", "true"),
            ("hud_hidden", "true"),
            ("panel_open", "true"),
            ("leader_alive", "true"),
            ("closed", "true"),
            ("hud_back", "true"),
        ] {
            assert_eq!(
                value(&out.text, name).as_deref(),
                Some(want),
                "guard {guard}, terminal {terminal}: {name}\n{}",
                out.text
            );
        }
    }
}

/// The hangar of `tar_m08aa`: in the fight, a click on the hangar's locked door
/// brings up the choice of Try to open, Security and Bash, as out of a fight.
#[test]
fn godot_headless_k1cp_a_locked_door_is_clicked_in_a_fight() {
    let Some((godot, lab)) = prepared("ca-hangar") else {
        return;
    };
    let out = smoke(
        &godot,
        &lab,
        "ca-hangar",
        &["--guard=-1", "--extra=door:47"],
    );
    assert_loaded(&out.text, "ca-hangar");
    for (name, want) in [
        ("fight_on", "true"),
        ("door_picked", "true"),
        ("door_done", "true"),
        ("door_locked_panel", "true"),
        ("door_fight_on", "true"),
    ] {
        assert_eq!(
            value(&out.text, name).as_deref(),
            Some(want),
            "{name}\n{}",
            out.text
        );
    }
}

/// The Ruins of `danm15` with the party: before the fight a click on a member
/// picks the member; in the fight no click on a member's body does (the ray goes
/// on to what is behind), from any view round the leader; with a friendly item
/// armed for a member it does again (`specs/interaction.md`).
#[test]
fn godot_headless_k1cp_party_members_are_looked_through_in_a_fight() {
    let Some((godot, lab)) = prepared("ca-m15-droid") else {
        return;
    };
    let out = smoke(&godot, &lab, "ca-m15-droid", &["--guard=2", "--members"]);
    assert_loaded(&out.text, "ca-m15-droid");
    let members: usize = value(&out.text, "members")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    assert!(members > 0, "the save has no party members\n{}", out.text);
    for (name, want) in [
        ("member_picked_calm", "true"),
        ("fight_on", "true"),
        ("member_looked_through", "true"),
        ("member_picked_armed", "true"),
    ] {
        assert_eq!(
            value(&out.text, name).as_deref(),
            Some(want),
            "{name}\n{}",
            out.text
        );
    }
}
