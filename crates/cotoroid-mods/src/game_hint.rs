// SPDX-License-Identifier: GPL-3.0-or-later

//! Whether a mod looks made for the other game (ADR-0064 amendment 6).
//!
//! Nothing in a loose mod says which game it is for, and TSLPatcher's
//! `LookupGameNumber` says nothing either: 10 of the owner's 134 KotOR I mods
//! carry 2, left over from a template. So this is a warning and never a
//! refusal. What the mod holds decides first: module file names and the
//! voice-over folder. Its name ("[K1]", "TSL", "KotOR 2") counts only when the
//! contents say nothing.

use std::fs;
use std::path::Path;

use cotoroid_resources::GameId;

use crate::detect::{Detection, ModKind};

/// Why the mod `name` looks made for the game that is not `game`; `None` when
/// nothing says so or the signs disagree. `tree_top` is the top of its tree.
#[must_use]
pub fn other_game(
    name: &str,
    detection: &Detection,
    tree_top: Option<&Path>,
    game: GameId,
) -> Option<String> {
    let (found, why) = match from_contents(detection, tree_top) {
        Contents::One(found, why) => (found, why),
        Contents::Both => return None,
        Contents::Nothing => (from_name(name)?, "its name says so".to_owned()),
    };
    (found != game).then(|| {
        format!(
            "looks made for {}, but this list is for {}: {why}",
            found.title(),
            game.title()
        )
    })
}

enum Contents {
    Nothing,
    One(GameId, String),
    Both,
}

fn from_contents(detection: &Detection, tree_top: Option<&Path>) -> Contents {
    let mut k1 = None;
    let mut k2 = None;
    let mut note = |sign: Option<(GameId, String)>| match sign {
        Some((GameId::K1, why)) => {
            k1.get_or_insert(why);
        }
        Some((GameId::K2, why)) => {
            k2.get_or_insert(why);
        }
        None => {}
    };
    match &detection.kind {
        ModKind::Loose { groups } => {
            for file in groups.iter().flat_map(|g| &g.files) {
                note(voice_sign(&file.path));
                note(module_sign(&file.path));
            }
        }
        ModKind::Patcher { namespaces, .. } => {
            for (ns, top) in namespaces.iter().filter_map(|ns| tree_top.map(|t| (ns, t))) {
                for entry in fs::read_dir(top.join(&ns.data_path))
                    .into_iter()
                    .flatten()
                    .flatten()
                {
                    note(module_sign(&entry.file_name().to_string_lossy()));
                }
            }
        }
        ModKind::Unknown { .. } => {}
    }
    match (k1, k2) {
        (None, None) => Contents::Nothing,
        (Some(why), None) => Contents::One(GameId::K1, why),
        (None, Some(why)) => Contents::One(GameId::K2, why),
        (Some(_), Some(_)) => Contents::Both,
    }
}

/// The game whose voice-over folder is in `path`.
fn voice_sign(path: &str) -> Option<(GameId, String)> {
    let (folders, _) = path.rsplit_once('/')?;
    let game = folders.split('/').find_map(|part| {
        [GameId::K1, GameId::K2]
            .into_iter()
            .find(|g| part.eq_ignore_ascii_case(g.traits().voice_dir))
    })?;
    Some((game, format!("it has a {} folder", game.traits().voice_dir)))
}

/// The game a module file is named for: KotOR II's are three digits and three
/// letters, KotOR I's end in `m`, two digits and two letters.
fn module_sign(path: &str) -> Option<(GameId, String)> {
    let file = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    let (stem, ext) = file.rsplit_once('.')?;
    if !matches!(ext, "mod" | "rim" | "erf") {
        return None;
    }
    let module = ["_s", "_dlg"]
        .iter()
        .find_map(|end| stem.strip_suffix(end))
        .unwrap_or(stem)
        .as_bytes();
    let digits = |b: &[u8]| b.iter().all(u8::is_ascii_digit);
    let letters = |b: &[u8]| b.iter().all(u8::is_ascii_lowercase);
    let game = if module.len() == 6 && digits(&module[..3]) && letters(&module[3..]) {
        GameId::K2
    } else if let [.., b'm', d1, d2, l1, l2] = module
        && digits(&[*d1, *d2])
        && letters(&[*l1, *l2])
    {
        GameId::K1
    } else {
        return None;
    };
    Some((game, format!("it has the module {file}")))
}

/// The one game a mod's name names.
fn from_name(name: &str) -> Option<GameId> {
    let lower = name.to_ascii_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let says = |whole: &[&str], numbers: &[&str]| {
        words.iter().any(|w| whole.contains(w))
            || words
                .windows(2)
                .any(|w| w[0] == "kotor" && numbers.contains(&w[1]))
    };
    let k1 = says(&["k1", "k1cp", "kotor1"], &["1", "i"]);
    let k2 = says(
        &["k2", "k2cp", "kotor2", "kotorii", "tsl", "tslrcm"],
        &["2", "ii"],
    );
    match (k1, k2) {
        (true, false) => Some(GameId::K1),
        (false, true) => Some(GameId::K2),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::detect;

    fn hint(name: &str, files: &[(&str, &str)], game: GameId) -> Option<String> {
        let dir = tempfile::tempdir().expect("tempdir");
        for (rel, body) in files {
            let p = dir.path().join(rel);
            fs::create_dir_all(p.parent().expect("parent")).expect("mkdir");
            fs::write(p, body).expect("write");
        }
        let d = detect(dir.path()).expect("detect");
        other_game(name, &d, Some(dir.path()), game)
    }

    #[test]
    fn names_tell_the_games_apart() {
        for n in [
            "[K1]_Thing_v1.0.7z",
            "JC's Robes for K1 v1.4.7z",
            "KOTOR 1 Patch.rar",
            "002 KOTOR1-Companions.zip",
        ] {
            assert_eq!(from_name(n), Some(GameId::K1), "{n}");
        }
        for n in [
            "[TSL] Heads.7z",
            "K2CP.zip",
            "KotOR II Thing.zip",
            "x_K2.rar",
        ] {
            assert_eq!(from_name(n), Some(GameId::K2), "{n}");
        }
        for n in [
            "[K1] Swoop from K2 to K1.rar",
            "KotOR_Dialogue_Fixes_5_5.7z",
            "TSLPatcher thing.zip",
            "Duros HD.rar",
        ] {
            assert_eq!(from_name(n), None, "{n}");
        }
    }

    #[test]
    fn a_mod_for_the_other_game_is_named_and_its_own_is_not() {
        let tex: &[(&str, &str)] = &[("Override/a.tga", "")];
        let why = hint("[K1] Heads.zip", tex, GameId::K2).expect("warned");
        assert!(why.contains("its name says so"), "{why}");
        assert_eq!(hint("[K1] Heads.zip", tex, GameId::K1), None);
        assert_eq!(hint("Heads.zip", tex, GameId::K2), None);
    }

    #[test]
    fn contents_decide_before_the_name() {
        let k2: &[(&str, &str)] = &[("Modules/101abc.mod", "")];
        assert!(hint("Thing.zip", k2, GameId::K1).is_some());
        assert_eq!(hint("[K1] Port.zip", k2, GameId::K2), None);
        let k1: &[(&str, &str)] = &[("Modules/abc_m02aa.mod", "")];
        assert!(hint("Thing.zip", k1, GameId::K2).is_some());
        let voice: &[(&str, &str)] = &[("StreamVoice/x/a.wav", "")];
        assert!(hint("Thing.zip", voice, GameId::K1).is_some());
        // Both games' files: no guess, whatever the name says.
        let both: &[(&str, &str)] = &[("Modules/101abc.mod", ""), ("Modules/abc_m02aa.mod", "")];
        assert_eq!(hint("[K1] Both.zip", both, GameId::K2), None);
    }

    #[test]
    fn a_patchers_module_counts_and_its_game_number_does_not() {
        let p = "tslpatchdata/changes.ini";
        let two = "[Settings]\nLookupGameNumber=2\n";
        assert_eq!(hint("A.zip", &[(p, two)], GameId::K1), None);
        let with_module: &[(&str, &str)] = &[(p, two), ("tslpatchdata/abc_m02aa.mod", "")];
        assert!(hint("A.zip", with_module, GameId::K2).is_some());
        assert_eq!(hint("A.zip", with_module, GameId::K1), None);
    }
}
