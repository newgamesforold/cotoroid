// SPDX-License-Identifier: GPL-3.0-or-later

//! Table lookups behind the script cues a frontend draws (effects-gaps audit
//! package A, ADR-0029 amendment 6): a row of any 2DA as text cells, and which
//! row of `tutorial.2da` a `ShowTutorialWindow` argument names. Presentation
//! only: nothing here reaches the core, the protocol or a save.

use cotoroid_formats::twoda::TwoDa;
use cotoroid_resources::TutorialTraits;

/// The row of `table` whose `label` column is `label` (ignoring case).
#[must_use]
pub fn row_by_label(table: &TwoDa, label: &str) -> Option<usize> {
    let column = table.column_index("label")?;
    (0..table.row_count()).find(|row| {
        table
            .cell(*row, column)
            .is_some_and(|cell| cell.eq_ignore_ascii_case(label))
    })
}

/// The row of `tutorial.2da` the script window `window` shows: the row the
/// game's window list labels, found by label so that a reordered table still
/// works, or the row of that number in a game without a list. A window that
/// names no row has no text: the frontend says so (no silent failure).
#[must_use]
pub fn tutorial_row(table: &TwoDa, window: i32, game: &TutorialTraits) -> Option<usize> {
    match game.windows {
        Some(windows) => {
            let (_, label) = windows.iter().find(|(id, _)| *id == window)?;
            row_by_label(table, label)
        }
        None => usize::try_from(window)
            .ok()
            .filter(|row| *row < table.row_count()),
    }
}

/// The string references of a `tutorial.2da` row, in page order
/// (the game's message columns 0, 1, ...): those above 0.
#[must_use]
pub fn tutorial_strrefs(table: &TwoDa, row: usize, game: &TutorialTraits) -> Vec<u32> {
    (0..8)
        .map_while(|n| table.column_index(&format!("{}{n}", game.message_column)))
        .filter_map(|column| table.cell(row, column))
        .filter_map(|cell| cell.trim().parse::<u32>().ok())
        .filter(|strref| *strref > 0)
        .collect()
}

/// The non-empty cells of a row as (lowercase column name, text).
#[must_use]
pub fn row_cells(table: &TwoDa, row: usize) -> Vec<(String, String)> {
    table
        .columns
        .iter()
        .enumerate()
        .filter_map(|(column, name)| {
            let text = table.cell(row, column)?.trim();
            (!text.is_empty()).then(|| (name.to_ascii_lowercase(), text.to_owned()))
        })
        .collect()
}

/// The length in seconds of a WAV from its bytes, `0.0` when the header is unreadable or has no
/// usable length (a bark then holds only for its text time).
#[must_use]
pub fn wav_seconds(bytes: &[u8]) -> f64 {
    cotoroid_formats::wav::WavInfo::parse(bytes)
        .ok()
        .and_then(|w| w.duration_ms())
        .map_or(0.0, |ms| ms as f64 / 1000.0)
}

#[cfg(test)]
mod tests {
    use cotoroid_resources::{
        ContentProfile, GameId, ProfileId, ResRef, ResourceKey, ResourceManager, ResourceType,
        StackOptions,
    };

    use super::*;

    /// A PCM mono 16-bit 8000 Hz WAV of `samples` samples, hand-built.
    fn synthetic_wav(samples: u32) -> Vec<u8> {
        let data = samples * 2;
        let mut w = Vec::new();
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36 + data).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        w.extend_from_slice(&16_u32.to_le_bytes());
        w.extend_from_slice(&1_u16.to_le_bytes());
        w.extend_from_slice(&1_u16.to_le_bytes());
        w.extend_from_slice(&8000_u32.to_le_bytes());
        w.extend_from_slice(&16000_u32.to_le_bytes());
        w.extend_from_slice(&2_u16.to_le_bytes());
        w.extend_from_slice(&16_u16.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&data.to_le_bytes());
        w.resize(w.len() + data as usize, 0);
        w
    }

    #[test]
    fn a_wav_header_gives_its_length_in_seconds() {
        assert!((wav_seconds(&synthetic_wav(12000)) - 1.5).abs() < 0.01);
        assert_eq!(wav_seconds(b"not a wav"), 0.0);
        assert_eq!(wav_seconds(&[]), 0.0);
    }

    fn tutorial() -> TwoDa {
        let mut t = TwoDa::new(
            ["label", "message0", "message1", "message2", "icon"]
                .map(String::from)
                .to_vec(),
        );
        let cells = |c: [Option<&str>; 5]| c.map(|x| x.map(String::from)).to_vec();
        t.push_row(cells([Some("Other"), Some("10"), None, None, None]));
        t.push_row(cells([Some("Movement_Keys"), Some("20"), None, None, None]));
        t.push_row(cells([
            Some("Return_To_Base"),
            Some("31"),
            Some("32"),
            Some("0"),
            Some("ico"),
        ]));
        t
    }

    fn first_game() -> TutorialTraits {
        GameId::K1.traits().tutorial
    }

    fn second_game() -> TutorialTraits {
        GameId::K2.traits().tutorial
    }

    #[test]
    fn a_window_finds_its_row_by_label() {
        let t = tutorial();
        let game = first_game();
        assert_eq!(tutorial_row(&t, 2, &game), Some(1));
        assert_eq!(tutorial_row(&t, 1, &game), Some(2));
        // Named by nwscript.nss, absent from this table.
        assert_eq!(tutorial_row(&t, 0, &game), None);
        // Not a window at all.
        assert_eq!(tutorial_row(&t, 9, &game), None);
        assert_eq!(tutorial_row(&t, -1, &game), None);
    }

    #[test]
    fn in_the_second_game_a_window_is_a_row_with_its_own_pc_messages() {
        let mut t = TwoDa::new(
            ["label", "message_pc0", "message_pc1", "message_xbox0"]
                .map(String::from)
                .to_vec(),
        );
        let cells = |c: [Option<&str>; 4]| c.map(|x| x.map(String::from)).to_vec();
        t.push_row(cells([Some("One"), Some("10"), None, Some("11")]));
        t.push_row(cells([Some("Two"), Some("20"), Some("21"), Some("22")]));
        t.push_row(cells([Some("Movement_Keys"), None, None, Some("30")]));
        let game = second_game();
        assert_eq!(tutorial_row(&t, 0, &game), Some(0));
        assert_eq!(tutorial_row(&t, 2, &game), Some(2));
        assert_eq!(tutorial_row(&t, 3, &game), None);
        assert_eq!(tutorial_row(&t, -1, &game), None);
        assert_eq!(tutorial_strrefs(&t, 0, &game), [10]);
        assert_eq!(tutorial_strrefs(&t, 1, &game), [20, 21]);
        // Text for the other platform alone is no text.
        assert!(tutorial_strrefs(&t, 2, &game).is_empty());
    }

    /// Local only: skips without a `config/local.paths.toml` naming an install.
    #[test]
    fn every_window_of_the_installed_games_has_text() {
        for (id, windows) in [
            (ProfileId::K1Patched, (0..=2).collect::<Vec<_>>()),
            (
                ProfileId::K2Patched,
                [9, 40].into_iter().chain(42..=58).collect(),
            ),
        ] {
            let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
            let Some(install_root) = cotoroid_resources::developer_install(here, id) else {
                eprintln!("SKIPPED: {id}: no install in config/local.paths.toml");
                continue;
            };
            if cotoroid_resources::find_path_ci(&install_root, "chitin.key").is_none() {
                eprintln!("SKIPPED: {id}: no game there");
                continue;
            }
            let profile = ContentProfile {
                id,
                install_root,
                language: "en".into(),
                k1cp_version: None,
                k1cp_hotfix: None,
                mod_set: None,
            };
            let (manager, _) =
                ResourceManager::open_profile(&profile, StackOptions::default()).expect("opens");
            let game = manager.game().traits().tutorial;
            let bytes = manager
                .resolve(&ResourceKey::new(
                    ResRef::new("tutorial").expect("a name"),
                    ResourceType::TwoDa,
                ))
                .expect("reads")
                .expect("the table is there")
                .bytes;
            let table = TwoDa::parse(&bytes).expect("parses");
            for window in windows {
                let row = tutorial_row(&table, window, &game);
                assert!(
                    row.is_some_and(|row| !tutorial_strrefs(&table, row, &game).is_empty()),
                    "{id}: window {window}"
                );
            }
        }
    }

    #[test]
    fn pages_are_the_messages_above_zero_in_order() {
        let t = tutorial();
        let game = first_game();
        assert_eq!(tutorial_strrefs(&t, 1, &game), [20]);
        assert_eq!(tutorial_strrefs(&t, 2, &game), [31, 32]);
        assert!(tutorial_strrefs(&t, 7, &game).is_empty());
    }

    #[test]
    fn a_table_without_a_label_column_finds_nothing() {
        let t = TwoDa::new(vec!["message0".into()]);
        assert_eq!(row_by_label(&t, "x"), None);
    }

    #[test]
    fn cells_are_named_in_lowercase_and_empty_ones_are_left_out() {
        let t = tutorial();
        let cells = row_cells(&t, 0);
        assert_eq!(
            cells,
            [
                ("label".to_owned(), "Other".to_owned()),
                ("message0".to_owned(), "10".to_owned())
            ]
        );
        assert!(row_cells(&t, 99).is_empty());
    }
}
