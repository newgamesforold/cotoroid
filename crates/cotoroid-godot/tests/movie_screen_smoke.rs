// SPDX-License-Identifier: GPL-3.0-or-later

//! The movie layer (`scripts/movie_screen.gd`) against the install's shortest movie:
//! `smoke/movie_screen.tscn` plays it, skips it, plays a missing one and drives a
//! stand-in world's pending list (see the scene script's header). Skips without Godot or without the install's movies
//! (the scene then prints `MOVIE_SCREEN_SKIPPED`). Prints counts only.

use crate::common;

use std::time::Duration;

use common::{project_dir, run, setup};

#[test]
fn godot_movie_screen_plays_skips_and_never_hangs() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    setup(&godot).expect("build and register the extension");

    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--path"])
            .arg(project_dir())
            .arg("res://smoke/movie_screen.tscn"),
        Duration::from_secs(300),
    );
    println!("{}", out.text);
    if out.text.contains("MOVIE_SCREEN_SKIPPED") {
        eprintln!("SKIPPED: no movies in the configured install");
        return;
    }
    assert_eq!(out.status, Some(0), "the smoke failed:\n{}", out.text);
    assert!(
        out.text.contains("MOVIE_SCREEN_OK"),
        "the smoke did not print MOVIE_SCREEN_OK:\n{}",
        out.text
    );
    assert!(!out.text.contains("MOVIE_SCREEN_FAIL"), "{}", out.text);
}

/// The start-up movies and the Movies menu item (`smoke/movies_menu.tscn`): the start-up policy
/// table, the seen list (record, dedupe, sort, persistence, a corrupt file), the Settings row
/// and, with the install's movies, the title scene's start-up run (over black, before the
/// menu, flag set, skip and key-up consumed) and the Movies page (lists, replays, returns).
/// Part (b) is skipped without the install's movies.
#[test]
fn godot_movies_menu_startup_policy_seen_list_and_page() {
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    setup(&godot).expect("build and register the extension");
    let dir = tempfile::tempdir().expect("tempdir");

    let out = run(
        common::godot_command(&godot)
            .args(["--headless", "--path"])
            .arg(project_dir())
            .arg("res://smoke/movies_menu.tscn")
            .arg("--")
            .arg(format!("--tmp={}", dir.path().display())),
        Duration::from_secs(300),
    );
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "the smoke failed:\n{}", out.text);
    assert!(!out.text.contains("MOVIES_MENU_FAIL"), "{}", out.text);
    assert!(!out.text.contains("SCRIPT ERROR"), "{}", out.text);
    assert!(out.text.contains("MOVIES_MENU_OK"), "{}", out.text);
    let value = |name: &str| -> String {
        out.text
            .lines()
            .find_map(|l| l.trim().strip_prefix(&format!("movies_menu: {name}=")))
            .unwrap_or_else(|| panic!("no `movies_menu: {name}=` line"))
            .to_owned()
    };
    assert_eq!(value("policy"), "rows=14 wrong=0");
    assert_eq!(
        value("seen_add"),
        "first=true again=false blank=false list=biologo,leclogo,legal"
    );
    assert_eq!(
        value("seen_file"),
        "loaded=true list=alpha,zeta startup_seen=true"
    );
    assert_eq!(
        value("seen_corrupt"),
        "list=0 startup_seen=false problem=true"
    );
    assert_eq!(value("seen_odd"), "list=b startup_seen=false");
    assert_eq!(
        value("setting"),
        "key=display/startup_movies default=first options=first,every,never"
    );
    assert_eq!(
        value("setting_set"),
        "refused=true accepted=true value=every"
    );
    if out.text.contains("MOVIES_MENU_PART_B_SKIPPED") {
        eprintln!("part (b) skipped: no movies in the configured install");
        return;
    }
    assert_eq!(
        value("headless_default"),
        "movies_item=true layer_none=true seen=0"
    );
    assert_eq!(value("empty_page"), "page=movies says_none=true buttons=0");
    assert_eq!(value("startup_playing"), "playing=true");
    assert!(value("startup_skipped").starts_with("flag=true seen="));
    assert!(value("startup_skipped").ends_with("armed_while_key_down=false leaked=0"));
    assert_eq!(value("startup_released"), "armed=true leaked=0");
    assert_eq!(value("page_lists"), "buttons=1 match=true");
    assert!(value("page_replayed").starts_with("playing=false page=movies leaked=0"));
    assert_eq!(value("page_back"), "page=''");
    assert_eq!(value("startup_missing"), "armed=true flag=false seen=0");
}
