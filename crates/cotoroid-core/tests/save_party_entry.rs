// SPDX-License-Identifier: GPL-3.0-or-later

//! The hero's name and the party of an original save, also where the save has
//! no state for its module (an autosave written while the party entered it;
//! ADR-0021 amendment of 2026-12-27). Synthetic content only.

use crate::save_common;

use std::path::Path;

use cotoroid_core::saveload::{ModuleStateSource, PlayerNameSource};
use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::{SYNTHETIC_AREA, SYNTHETIC_MODULE};
use cotoroid_core::{LoadOptions, SaveLoaded, World, load_from_save, run_scheduled_keep};
use cotoroid_formats::gff::{LocString, LocSubstring, Struct, Value};
use cotoroid_protocol::{EntityId, Position};
use cotoroid_resources::GameId;
use cotoroid_save::synthetic::SyntheticSave;
use cotoroid_save::synthetic_state::{module_ifo, player_struct};
use cotoroid_save::{OriginalSave, SaveImage};
use save_common::scripts_common::d;
use save_common::{SAVED_CLASS, TestModule, call, content, module_state, save};

fn text(text: &str) -> Value {
    Value::LocString(LocString {
        strref: None,
        substrings: vec![LocSubstring {
            id: 0,
            text: text.to_owned(),
        }],
    })
}

fn set(s: &mut Struct, label: &str, value: Value) {
    match s.fields.iter_mut().find(|f| f.label == label) {
        Some(f) => f.value = value,
        None => s.push(label, value),
    }
}

fn hero(first: &str, last: &str) -> Struct {
    // Where the hero stood is a place in the module they left.
    let mut p = player_struct(&[SAVED_CLASS], [90.0, 90.0, 9.0], [1.0, 0.0]);
    p.push("FirstName", text(first));
    p.push("LastName", text(last));
    p
}

/// A companion as `AVAILNPCn` holds one: wounded, its creation script run,
/// at a position of the module the party left.
fn companion(tag: &str) -> Struct {
    let mut s = Struct::new(0);
    s.push("Tag", Value::ExoString(tag.to_owned()));
    s.push("HitPoints", Value::Short(9));
    s.push("CurrentHitPoints", Value::Short(7));
    s.push("MaxHitPoints", Value::Short(9));
    s.push("CreatnScrptFird", Value::Byte(1));
    for (label, v) in [
        ("XPosition", 70.0),
        ("YPosition", 80.0),
        ("ZPosition", 5.0),
        ("XOrientation", 0.0),
        ("YOrientation", 1.0),
    ] {
        s.push(label, Value::Float(v));
    }
    s
}

fn load(m: &TestModule, game: GameId, folder: &Path) -> SaveLoaded {
    let image = SaveImage::read(&OriginalSave::open(folder).expect("opens")).expect("image");
    let mut manager = m.manager();
    manager.set_game_for_test(game);
    let options = LoadOptions {
        scripts: ScriptConfig {
            mode: ScriptMode::Fallback,
            ..ScriptConfig::default()
        },
    };
    load_from_save(&manager, &image, 0, &options).expect("starts")
}

/// A save with a state for its module, whose player is `player`.
fn start_saved(m: &TestModule, game: GameId, sv: &SyntheticSave, player: Struct) -> SaveLoaded {
    let dir = tempfile::tempdir().expect("tmp");
    let mut state = module_state(m, true);
    state.ifo = Some(module_ifo(SYNTHETIC_AREA, vec![player]));
    let folder = state.write_save(sv, dir.path()).expect("writes");
    load(m, game, &folder)
}

/// An autosave: no state for its module, the player in `pifo.ifo`.
fn start_entering(m: &TestModule, game: GameId, mut sv: SyntheticSave, p: Struct) -> SaveLoaded {
    let dir = tempfile::tempdir().expect("tmp");
    sv.modules[0].name = "syn_elsewhere".into();
    let folder = sv.write_to(dir.path()).expect("writes");
    let pifo = module_ifo(SYNTHETIC_AREA, vec![p]);
    std::fs::write(folder.join("pifo.ifo"), pifo.to_bytes().expect("bytes")).expect("pifo");
    load(m, game, &folder)
}

fn tagged(w: &World, tag: &str) -> Vec<EntityId> {
    w.scripts()
        .and_then(|s| s.tags.get(&tag.to_ascii_lowercase()))
        .cloned()
        .unwrap_or_default()
}

fn at(w: &World, id: EntityId) -> Position {
    w.placement(id).expect("placed").0
}

fn apart_mm(a: Position, b: Position) -> i64 {
    ((a.x_mm - b.x_mm).pow(2) + (a.y_mm - b.y_mm).pow(2)).isqrt()
}

fn hero_name(w: &World) -> Option<String> {
    w.creature_display_name(w.player().expect("player"))
}

/// The synthetic save with two members and one companion who waits.
fn party_save(mut sv: SyntheticSave) -> SyntheticSave {
    sv.avail_npcs = vec![0, 1, 2];
    let joined = cotoroid_save::party::AvailableNpc {
        available: true,
        selectable: true,
    };
    let slots = &mut sv.party.available_npcs;
    slots.resize(slots.len().max(3), joined.clone());
    slots[..3].fill(joined);
    sv.party.members = [0, 1]
        .map(|id| cotoroid_save::party::PartyMember {
            id,
            is_leader: false,
        })
        .to_vec();
    for (slot, tag) in [(0, "PA_ONE"), (1, "PA_TWO"), (2, "PA_WAITS")] {
        sv.avail_creatures.insert(slot, companion(tag));
    }
    sv
}

#[test]
fn the_heros_name_comes_from_the_module_or_from_pifo() {
    // `GetName` of the player is what a script reads.
    let mut m = content();
    m.script(
        "syn_load",
        vec![d(
            "PrintString",
            vec![call("GetName", vec![call("GetFirstPC", vec![])])],
        )],
    );
    for started in [
        start_saved(&m, GameId::K1, &save(), hero("Ana", " Vel ")),
        start_entering(&m, GameId::K1, save(), hero("Ana", " Vel ")),
    ] {
        assert_eq!(started.report.player.name, PlayerNameSource::Creature);
        let w = started.loaded.world;
        let player = w.player().expect("player");
        assert_eq!(hero_name(&w).as_deref(), Some("Ana Vel"));
        let sheet = w.character_sheet_view(player).expect("sheet");
        assert_eq!(sheet.name.as_deref(), Some("Ana Vel"));
        // The parts are what the tokens of a conversation take.
        let name = w.sheet(player).and_then(|s| s.name.clone()).expect("name");
        assert_eq!((name.first.as_str(), name.last.as_str()), ("Ana", "Vel"));
        let (_, w) = run_scheduled_keep(w, &[], 3).expect("runs");
        assert!(
            w.scripts()
                .is_some_and(|s| s.log.iter().any(|(_, l)| l.contains("Ana Vel")))
        );
    }
}

#[test]
fn a_save_that_names_nobody_leaves_the_hero_without_a_name() {
    let started = start_saved(&content(), GameId::K1, &save(), hero(" ", ""));
    assert_eq!(started.report.player.name, PlayerNameSource::None);
    assert_eq!(hero_name(&started.loaded.world), None);
}

#[test]
fn kotor_two_falls_back_to_the_name_of_the_party_table() {
    let mut sv = SyntheticSave::new_k2(SYNTHETIC_MODULE);
    sv.party.player_name = Some("Table".into());
    let m = content();
    let started = start_saved(&m, GameId::K2, &sv, hero("Ana", ""));
    assert_eq!(hero_name(&started.loaded.world).as_deref(), Some("Ana"));
    let started = start_saved(&m, GameId::K2, &sv, hero("", ""));
    assert_eq!(started.report.player.name, PlayerNameSource::PartyTable);
    assert_eq!(hero_name(&started.loaded.world).as_deref(), Some("Table"));
    assert!(!started.report.not_applied.contains_key("party.pc_name"));
}

#[test]
fn a_companion_in_the_heros_place_keeps_their_own_name() {
    let mut sv = SyntheticSave::new_k2(SYNTHETIC_MODULE);
    sv.party.player_name = Some("Table".into());
    let mut p = hero("Droid", "");
    p.push("PlayerCreated", Value::Byte(0));
    let started = start_saved(&content(), GameId::K2, &sv, p);
    assert_eq!(started.report.player.name, PlayerNameSource::Companion);
    let w = &started.loaded.world;
    assert_eq!(hero_name(w).as_deref(), Some("Droid"));
    // It is no name for `<FirstName>`: that is the main character's.
    let player = w.player().expect("player");
    assert!(w.sheet(player).is_some_and(|s| s.name.is_none()));
    assert_eq!(started.report.not_applied.get("party.pc_name"), Some(&1));
}

#[test]
fn a_party_that_was_entering_a_module_stands_beside_the_hero() {
    let m = content();
    for (game, sv) in [
        (GameId::K1, save()),
        (GameId::K2, SyntheticSave::new_k2(SYNTHETIC_MODULE)),
    ] {
        let started = start_entering(&m, game, party_save(sv), hero("Ana", ""));
        assert_eq!(started.report.module_state, ModuleStateSource::Absent);
        let r = &started.report.party;
        assert_eq!((r.members, r.spawned, r.unbuilt), (2, 2, 0));
        assert_eq!((r.waiting, r.waiting_unbuilt), (1, 0));
        let na = &started.report.not_applied;
        assert!(!na.contains_key("party.members"));
        assert!(!na.contains_key("savegame.companions"));

        let w = &started.loaded.world;
        let player = w.player().expect("player");
        assert_eq!(w.module_view().map(|v| v.entry), Some(at(w, player)));
        let (one, two) = (tagged(w, "PA_ONE"), tagged(w, "PA_TWO"));
        assert_eq!((one.len(), two.len()), (1, 1), "each exists once");
        assert_eq!(w.control().party(), [player, one[0], two[0]]);
        assert_eq!(w.party().slot(0).and_then(|s| s.entity), Some(one[0]));
        for member in [one[0], two[0]] {
            let far = apart_mm(at(w, member), at(w, player));
            assert!(
                (1..=cotoroid_core::FOLLOW_START_MM).contains(&far),
                "{far} mm from the hero"
            );
            // As the save holds them.
            assert_eq!(w.sheet(member).map(|s| s.hit_points), Some(7));
        }
        assert_ne!(at(w, one[0]), at(w, two[0]));
        assert!(tagged(w, "PA_WAITS").is_empty(), "waits at the table");

        // The content's own creature is the content's: unhurt by the save, and
        // it still runs its creation script.
        let own = m.load(ScriptMode::Fallback).world;
        let creature = tagged(w, "SYN_CREATURE");
        assert_eq!(creature.len(), 1);
        assert_eq!(
            w.sheet(creature[0]).map(|s| s.hit_points),
            own.sheet(tagged(&own, "SYN_CREATURE")[0])
                .map(|s| s.hit_points)
        );
        assert_eq!(started.report.spawn_hooks_skipped, 0);
    }
}

#[test]
fn a_companion_who_led_enters_first() {
    let mut sv = party_save(save());
    sv.party.controlled_npc = Some(1);
    let started = start_entering(&content(), GameId::K1, sv, hero("Ana", ""));
    let w = &started.loaded.world;
    let leader = tagged(w, "PA_TWO")[0];
    assert_eq!(w.control().leader(), Some(leader));
    assert_eq!(w.module_view().map(|v| v.entry), Some(at(w, leader)));
    let player = at(w, w.player().expect("player"));
    assert_ne!(player, at(w, leader));
    assert_ne!(player, at(w, tagged(w, "PA_ONE")[0]));
}

#[test]
fn an_active_puppet_enters_beside_its_owner() {
    let mut sv = party_save(SyntheticSave::new_k2(SYNTHETIC_MODULE));
    let mut owner = companion("PA_ONE");
    set(&mut owner, "AssignedPup", Value::Int(1));
    sv.avail_creatures.insert(0, owner);
    sv.avail_pups = vec![1];
    sv.avail_pup_creatures.insert(1, companion("PA_PUP"));
    sv.party.declared_puppets = Some(1);
    sv.party.puppets = vec![1];
    let started = start_entering(&content(), GameId::K2, sv, hero("Ana", ""));
    assert_eq!(started.report.k2.puppets_active, 1);
    let w = &started.loaded.world;
    let (owner, puppet) = (tagged(w, "PA_ONE")[0], tagged(w, "PA_PUP"));
    assert_eq!(puppet.len(), 1);
    let far = apart_mm(at(w, puppet[0]), at(w, owner));
    assert!((1..=cotoroid_core::FOLLOW_START_MM).contains(&far), "{far}");
}
