// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Real-content probe of the character creation adapter (ignored by default;
//! needs the configured k1-patched profile and its asset cache). Prints counts and
//! flags only, never a name or a text: the creation classes, the portraits per
//! gender, the skills, granted feats and feat candidates of each class, whether
//! the first portrait's body and head of each class and gender are in the
//! cache, and whether random names come out non-empty.
//!
//! `cargo test -p cotoroid-godot --test integration creation_real:: -- --ignored --nocapture`

use cotoroid_core::TalkTable;
use cotoroid_godot::creation::{CreationData, Draft, Val};
use cotoroid_godot::session::read_cache_index;
use cotoroid_godot::voice_sets;
use cotoroid_resources::{ResRef, ResourceKey, ResourceManager, ResourceType, StackOptions};

fn len(v: &Val, key: &str) -> usize {
    v.get(key).and_then(Val::as_arr).map_or(0, <[Val]>::len)
}

/// Counts only. Both created-player sound sets resolve, and every
/// line they name is a sound in the stack.
#[test]
#[ignore = "needs the k1cp install"]
fn the_created_player_has_a_playable_voice_on_the_real_profile() {
    let Some(config) = crate::common::developer_config("k1-patched") else {
        return;
    };
    let content = config.active_profile();
    let Ok((manager, _)) = ResourceManager::open_profile(&content, StackOptions::default()) else {
        eprintln!("profile cannot be opened; nothing checked");
        return;
    };
    let talk = content
        .talk_table_bytes()
        .ok()
        .flatten()
        .and_then(|b| TalkTable::parse(b).ok())
        .expect("talk table");
    for gender in [0, 1] {
        let set = voice_sets::resolve_player(&manager, Some(&talk), gender);
        let playable = set
            .lines
            .values()
            .filter(|resref| {
                let key = ResourceKey::new(ResRef::new(resref).unwrap(), ResourceType::Wav);
                manager.resolve(&key).ok().flatten().is_some()
            })
            .count();
        eprintln!(
            "gender {gender}: {} lines, {playable} playable, {} unresolved",
            set.lines.len(),
            set.unresolved
        );
        assert!(!set.lines.is_empty(), "gender {gender} has no lines");
        assert_eq!(playable, set.lines.len(), "gender {gender}");
    }
}

#[test]
#[ignore = "needs the k1cp install and asset cache"]
fn the_creator_has_what_it_needs_on_the_real_profile() {
    let Some(config) = crate::common::developer_config("k1-patched") else {
        return;
    };
    let content = config.active_profile();
    let Ok((manager, _)) = ResourceManager::open_profile(&content, StackOptions::default()) else {
        eprintln!("profile cannot be opened; nothing checked");
        return;
    };
    let talk = content
        .talk_table_bytes()
        .ok()
        .flatten()
        .and_then(|b| TalkTable::parse(b).ok());
    let has_talk = talk.is_some();
    let data = CreationData::load(&manager, talk).unwrap();
    let cache = config
        .cache_root
        .join(content.id.to_string())
        .join("assets");
    let (_, models) = read_cache_index(&cache).unwrap();
    let cached = |resref: &str| {
        models
            .get(&resref.to_ascii_lowercase())
            .is_some_and(|p| p.is_file())
    };

    eprintln!("talk table loaded: {has_talk}");
    let base = data.view(&Draft::default());
    let classes = base.get("classes").unwrap().as_arr().unwrap();
    eprintln!("creation classes: {}", classes.len());
    assert_eq!(classes.len(), 3);
    for (i, class) in classes.iter().enumerate() {
        let row = class.get("row").unwrap().as_int().unwrap();
        let mut missing = 0_usize;
        for gender in [0_i32, 1] {
            let d = Draft {
                class: Some(i32::try_from(row).unwrap()),
                gender: Some(gender),
                ..Draft::default()
            };
            let v = data.view(&d);
            let portraits = v.get("portraits").unwrap().as_arr().unwrap();
            let skills = len(&v, "skills");
            let granted = len(&v, "granted_feats");
            let feats = v.get("feats").unwrap().as_arr().unwrap();
            let pickable = feats
                .iter()
                .filter(|f| f.get("refusal").and_then(Val::as_str) == Some(""))
                .count();
            let appearance = portraits
                .first()
                .and_then(|p| p.get("appearance")?.as_int())
                .unwrap();
            let body = data.body(i32::try_from(appearance).unwrap());
            let (model_cached, head_cached) = (cached(&body.model), cached(&body.head));
            // Every portrait's body of the gender, not only the first.
            for p in portraits {
                let b = data
                    .body(i32::try_from(p.get("appearance").unwrap().as_int().unwrap()).unwrap());
                if !(b.ok && cached(&b.model) && (b.head.is_empty() || cached(&b.head))) {
                    missing += 1;
                }
            }
            let names = (0..8)
                .filter(|s| {
                    let (f, l) = data.random_name(gender, *s);
                    !f.is_empty() && !l.is_empty()
                })
                .count();
            eprintln!(
                "class #{i} gender {gender}: portraits {}, skills {skills}, granted feats {granted}, \
                 feat candidates {} ({pickable} pickable), legal issues {}, first body ok {}, \
                 model_cached {model_cached}, head_cached {head_cached}, random names non-empty {names}/8",
                portraits.len(),
                feats.len(),
                len(&v, "issues"),
                body.ok,
            );
            assert!(body.ok && model_cached && head_cached);
            assert_eq!(names, 8);
        }
        eprintln!("class #{i}: portrait bodies missing from the cache {missing}");
        assert_eq!(missing, 0);
    }
    eprintln!(
        "appearance rows over all forpc portraits: {}",
        data.player_appearance_rows().len()
    );
}

/// Counts only. The set a created player takes, by gender, is the row the
/// research gives (85 for a male, 83 for a female character): the row of
/// `soundset.2da` whose set file is the one `voice_sets::player_ssf` names.
#[test]
#[ignore = "needs the k1cp install"]
fn the_created_player_sound_set_rows_are_85_for_male_and_83_for_female_on_the_real_profile() {
    let Some(config) = crate::common::developer_config("k1-patched") else {
        return;
    };
    let content = config.active_profile();
    let Ok((manager, _)) = ResourceManager::open_profile(&content, StackOptions::default()) else {
        eprintln!("profile cannot be opened; nothing checked");
        return;
    };
    let key = ResourceKey::new(ResRef::new("soundset").unwrap(), ResourceType::TwoDa);
    let Some(resource) = manager.resolve(&key).ok().flatten() else {
        eprintln!("no soundset.2da in the stack; nothing checked");
        return;
    };
    let table = cotoroid_formats::twoda::TwoDa::parse(&resource.bytes).expect("soundset.2da");
    for (gender, want) in [(0, 85_usize), (1, 83)] {
        let name = voice_sets::player_ssf(gender).expect("a set for the gender");
        let row = voice_sets::row_of_ssf(&table, name);
        eprintln!(
            "gender {gender}: {} rows in the table, the set is in row {row:?}",
            table.row_count()
        );
        assert_eq!(row, Some(want), "gender {gender}");
    }
}
