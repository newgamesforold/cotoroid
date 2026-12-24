// SPDX-License-Identifier: GPL-3.0-or-later

//! `CotoroidMovie` against the real install: `smoke/movie_player.tscn` opens a
//! movie without any world, runs about a second of wall clock and checks the
//! textures and counters. Skips without Godot or without the install's movies
//! (the scene then prints `MOVIE_PLAYER_SKIPPED`). Prints counts only.
//! Also `smoke/audio_generator_release.tscn`, synthetic: stopping a generator
//! player through `scripts/audio_generator_release.gd`.

use crate::common;

use std::time::Duration;

use common::{project_dir, run, setup};

#[test]
fn godot_movie_player_plays_a_real_movie_without_a_world() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    setup(&godot).expect("build and register the extension");

    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--path"])
            .arg(project_dir())
            .arg("res://smoke/movie_player.tscn"),
        Duration::from_secs(180),
    );
    println!("{}", out.text);
    if out.text.contains("MOVIE_PLAYER_SKIPPED") {
        eprintln!("SKIPPED: no movies in the configured install");
        return;
    }
    assert_eq!(out.status, Some(0), "the smoke failed:\n{}", out.text);
    assert!(
        out.text.contains("MOVIE_PLAYER_OK"),
        "the smoke did not print MOVIE_PLAYER_OK:\n{}",
        out.text
    );
    assert!(!out.text.contains("MOVIE_PLAYER_FAIL"), "{}", out.text);
}

/// `smoke/audio_generator_release.tscn`, no install needed: a stopped
/// `AudioStreamGenerator` stays alive while the audio thread still mixes its
/// playback, then is let go (no leak). Quitting with a generator freed too
/// early crashed Godot at exit (`scripts/audio_generator_release.gd`).
#[test]
fn godot_audio_generator_release_keeps_the_generator_until_the_mix_lets_go() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    setup(&godot).expect("build and register the extension");

    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--path"])
            .arg(project_dir())
            .arg("res://smoke/audio_generator_release.tscn"),
        Duration::from_secs(120),
    );
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "the smoke failed:\n{}", out.text);
    assert!(
        out.text.contains("AUDIO_GENERATOR_RELEASE_OK"),
        "the smoke did not print AUDIO_GENERATOR_RELEASE_OK:\n{}",
        out.text
    );
    assert!(!out.text.contains("=FAIL"), "a check failed:\n{}", out.text);
    assert!(!out.text.contains("SCRIPT ERROR"), "{}", out.text);
}
