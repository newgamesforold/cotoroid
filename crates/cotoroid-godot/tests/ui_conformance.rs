// SPDX-License-Identifier: GPL-3.0-or-later

//! The checkable rules of the design language (`specs/ui-design-language.md`
//! section 11), read from the Godot scripts' source. Needs no Godot and no
//! content.

use std::fs;
use std::path::PathBuf;

/// Every script that puts interface on the screen, and only those.
const SCREENS: &[&str] = &[
    "actions_panel",
    "bar_picker",
    "character_creation",
    "character_sheet",
    "combat_hud",
    "controls_screen",
    "cutscene_skip",
    "death_screen",
    "dialogue_panel",
    "ending_screen",
    "galaxy_map_panel",
    "inventory_panel",
    "journal_panel",
    "map_panel",
    "level_up_screen",
    "message_log",
    "mods_page",
    "mini_map",
    "party_panel",
    "pause_menu",
    "pazaak_panel",
    "save_load",
    "settings_screen",
    "start_veil",
    "store_panel",
    "terminal_panel",
    "title",
    "upgrade_panel",
];

/// Text sizes come from the kit's roles or a multiple of its unit.
const SIZED_BY_KIT_ONLY: &str = "add_theme_font_size_override(\"font_size\", ";

fn scripts_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../frontends/godot/scripts")
}

fn read_screen(name: &str) -> String {
    let path = scripts_dir().join(format!("{name}.gd"));
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The script's code lines with their numbers, comments dropped.
fn code_lines(source: &str) -> Vec<(usize, &str)> {
    source
        .lines()
        .enumerate()
        .map(|(i, l)| (i + 1, l.trim()))
        .filter(|(_, l)| !l.starts_with('#'))
        .collect()
}

#[test]
fn every_screen_uses_the_kit() {
    for name in SCREENS {
        let source = read_screen(name);
        assert!(
            source.contains("preload(\"res://scripts/ui_kit.gd\")"),
            "{name}.gd does not use the kit"
        );
    }
}

#[test]
fn the_old_kit_is_gone() {
    assert!(!scripts_dir().join("menu_kit.gd").exists());
    for name in SCREENS {
        assert!(
            !read_screen(name).contains("menu_kit"),
            "{name}.gd names the old kit"
        );
    }
}

#[test]
fn no_screen_makes_its_own_frames() {
    for name in SCREENS {
        for (n, line) in code_lines(&read_screen(name)) {
            assert!(
                !line.contains("StyleBoxFlat"),
                "{name}.gd:{n} makes its own frame: {line}"
            );
        }
    }
}

/// Small pieces two screens need live in the kit, under its own names.
#[test]
fn small_pieces_stay_in_the_kit() {
    const MOVED: &[&str] = &[
        "func _top_chip(",
        "func _show_chip(",
        "func _key_cap(",
        "func _list_row(",
        "func _row_frame(",
        "func _well(tex",
        "func _signed(",
        "func _space(",
        "func _focused_name(",
    ];
    for name in SCREENS {
        for (n, line) in code_lines(&read_screen(name)) {
            for moved in MOVED {
                assert!(
                    !line.contains(moved),
                    "{name}.gd:{n} has its own copy of a kit piece: {line}"
                );
            }
        }
    }
}

/// Pictures load through the kit. The title's backdrop is a whole-screen image, not an icon.
#[test]
fn pictures_load_through_the_kit() {
    for name in SCREENS.iter().filter(|name| **name != "title") {
        for (n, line) in code_lines(&read_screen(name)) {
            assert!(
                !line.contains("Image.load_from_file"),
                "{name}.gd:{n} loads its own picture: {line}"
            );
        }
    }
}

#[test]
fn no_screen_sets_a_fixed_text_size() {
    for name in SCREENS {
        for (n, line) in code_lines(&read_screen(name)) {
            if let Some(at) = line.find(SIZED_BY_KIT_ONLY) {
                let value = &line[at + SIZED_BY_KIT_ONLY.len()..];
                assert!(
                    !value.starts_with(|c: char| c.is_ascii_digit()),
                    "{name}.gd:{n} sets a fixed text size: {line}"
                );
            }
        }
    }
}

#[test]
fn no_screen_is_still_called_a_placeholder() {
    for name in SCREENS {
        let source = read_screen(name).to_lowercase();
        assert!(
            !source.contains("placeholder screen")
                && !source.contains("placeholder layout")
                && !source.contains("placeholder of plain")
                && !source.contains("the original's look is phase 5"),
            "{name}.gd still says it is a placeholder"
        );
    }
}

/// Colours are tokens. A screen's own colour must be a named constant at the
/// top of the file, or a token with its own alpha (`Color(UI.LINE, 0.5)`).
#[test]
fn screens_name_their_colours() {
    for name in SCREENS {
        for (n, line) in code_lines(&read_screen(name)) {
            if line.starts_with("const ") {
                continue;
            }
            let raw = line
                .match_indices("Color(")
                .any(|(at, _)| is_raw_colour(&line[at + "Color(".len()..]));
            assert!(!raw, "{name}.gd:{n} has a raw colour: {line}");
        }
    }
}

/// Numbers in the first argument, except fully transparent black and white,
/// which mean "nothing" and "untinted".
fn is_raw_colour(args: &str) -> bool {
    let inner = args.split(')').next().unwrap_or(args);
    let numbers: Vec<f32> = inner
        .split(',')
        .map(str::trim)
        .map_while(|a| a.parse().ok())
        .collect();
    if numbers.is_empty() {
        return false;
    }
    let plain =
        numbers.iter().take(3).all(|c| *c == 0.0) || numbers.iter().take(3).all(|c| *c == 1.0);
    !plain
}
