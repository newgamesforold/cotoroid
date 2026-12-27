// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! An original KotOR II save start (`specs/saves.md` section
//! 12.5, `saveload/k2.rs`): influence per slot, the pools, the swoop rows,
//! `PT_DISABLEREGEN`, the puppets with their owners and snapshots, the
//! creature fields (`CurrentForm`, `BonusForcePoints`, the base alignment)
//! and the Force-point bonus counted once; the imported world saves and
//! restores through the native `.cotsav`; a KotOR I save starts as before and
//! a KotOR II save is refused by a KotOR I profile. Synthetic content only
//! (invented tags, rows and numbers; the labels are the cut ones of
//! `cotoroid_save::labels`).

use crate::save_common;

use std::path::Path;

use cotoroid_core::saveload::PlayerNameSource;
use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_core::{LoadOptions, SaveLoadError, SaveLoaded, World, load_from_save};
use cotoroid_formats::gff::{Struct, Value};
use cotoroid_protocol::{CoreEvent, EntityId, EntityKind};
use cotoroid_resources::{GameId, ResourceManager};
use cotoroid_save::native::NativeSave;
use cotoroid_save::synthetic::SyntheticSave;
use cotoroid_save::{OriginalSave, SaveImage};
use save_common::{TestModule, module_state};

/// The shared content with a swoop table of four rows.
fn content() -> TestModule {
    let mut m = save_common::content();
    let mut t = cotoroid_formats::twoda::TwoDa::new(vec!["group".into(), "level".into()]);
    for level in 0..4 {
        t.push_row(vec![Some("0".into()), Some(level.to_string())]);
    }
    m.file("swoopupgrade.2da", t.to_binary().expect("2da"));
    m
}

fn options() -> LoadOptions {
    LoadOptions {
        scripts: ScriptConfig {
            mode: ScriptMode::Fallback,
            ..ScriptConfig::default()
        },
    }
}

fn manager(m: &TestModule, game: GameId) -> ResourceManager {
    let mut manager = m.manager();
    manager.set_game_for_test(game);
    manager
}

fn image(
    m: &TestModule,
    dir: &Path,
    sv: &SyntheticSave,
    edit_player: impl FnOnce(&mut Struct),
) -> SaveImage {
    let mut state = module_state(m, true);
    if let Some(ifo) = state.ifo.as_mut()
        && let Some(Value::List(players)) = ifo
            .root
            .fields
            .iter_mut()
            .find(|f| f.label == "Mod_PlayerList")
            .map(|f| &mut f.value)
        && let Some(p) = players.first_mut()
    {
        edit_player(p);
    }
    let folder = state.write_save(sv, dir).expect("writes the save");
    SaveImage::read(&OriginalSave::open(&folder).expect("opens")).expect("image")
}

fn start_with(m: &TestModule, game: GameId, image: &SaveImage) -> SaveLoaded {
    load_from_save(&manager(m, game), image, 0, &options()).expect("starts")
}

fn creature(tag: &str) -> Struct {
    let mut s = Struct::new(0);
    s.push("Tag", Value::ExoString(tag.to_owned()));
    s.push("HitPoints", Value::Short(9));
    s.push("CurrentHitPoints", Value::Short(7));
    s.push("MaxHitPoints", Value::Short(9));
    s.push("XPosition", Value::Float(2.0));
    s.push("YPosition", Value::Float(1.5));
    s.push("ZPosition", Value::Float(0.0));
    s.push("XOrientation", Value::Float(0.0));
    s.push("YOrientation", Value::Float(1.0));
    s
}

fn set(s: &mut Struct, label: &str, value: Value) {
    match s.fields.iter_mut().find(|f| f.label == label) {
        Some(f) => f.value = value,
        None => s.push(label, value),
    }
}

/// The creatures alive now (the module view lists a destroyed one too, so the
/// snapshot is what counts).
fn creatures(w: &mut World) -> usize {
    w.apply(&[])
        .1
        .entities
        .iter()
        .filter(|e| e.kind == EntityKind::Creature)
        .count()
}

fn tagged(w: &World, tag: &str) -> Vec<EntityId> {
    w.scripts()
        .and_then(|s| s.tags.get(&tag.to_ascii_lowercase()))
        .cloned()
        .unwrap_or_default()
}

/// A KotOR II save with everything set: see the assertions of
/// [`a_kotor_ii_save_applies_every_addition`].
fn full() -> SyntheticSave {
    let mut sv = SyntheticSave::new_k2(SYNTHETIC_MODULE);
    // Companion 1 is the member; its creature owns puppet 1 and carries the
    // creature fields.
    let mut member = creature("PA_K2_MEMBER");
    set(&mut member, "AssignedPup", Value::Int(1));
    set(&mut member, "CurrentForm", Value::Dword(260));
    set(&mut member, "BonusForcePoints", Value::Int(15));
    set(&mut member, "BaseCNPCAlignmen", Value::Char(20));
    set(&mut member, "ItemComponent", Value::Dword(3));
    set(&mut member, "FuryDamageBonus", Value::Char(1));
    sv.avail_creatures.insert(1, member);
    // Influence: unset, 50, 0, 100, over range, below range, unset...
    sv.party.influence = vec![-1, 50, 0, 100, 150, -5, -1, -1, -1, -1, -1, 75];
    sv.party.components = Some(120);
    sv.party.chemicals = Some(2_000_000_000);
    // The last is the kind of junk real saves hold: it fits a row number and
    // is no row.
    sv.party.swoop = [Some(0), Some(3), Some(1_900_000_000)];
    sv.party.disable_regen = Some(1);
    sv.party.disable_map = Some(1);
    sv.party.forfeit_violations = Some(2);
    sv.party.forfeit_conditions = Some(0);
    // Puppets: all three have creatures; 0 and 2 are snapshots, 1 is active.
    sv.avail_pups = vec![0, 1, 2];
    for (n, tag) in [(0u8, "PA_K2_PUP0"), (1, "PA_K2_PUP1"), (2, "PA_K2_PUP2")] {
        sv.avail_pup_creatures.insert(n, creature(tag));
    }
    sv.party.declared_puppets = Some(1);
    sv.party.puppets = vec![1];
    for p in &mut sv.party.available_puppets {
        p.available = true;
        p.selectable = true;
    }
    sv
}

fn full_player(p: &mut Struct) {
    set(p, "AssignedPup", Value::Int(0));
    // An invalid form number is left out and counted.
    set(p, "CurrentForm", Value::Dword(999));
    set(p, "BonusForcePoints", Value::Int(15));
    // `ForcePoints` is the base; the saved maximum holds the bonus.
    set(p, "ForcePoints", Value::Short(40));
    set(p, "MaxForcePoints", Value::Short(55));
    set(p, "CurrentForce", Value::Short(30));
}

#[test]
fn a_kotor_ii_save_applies_every_addition() {
    let dir = tempfile::tempdir().unwrap();
    let m = content();
    let img = image(&m, dir.path(), &full(), full_player);
    let baseline_creatures = {
        let mut plain = full();
        plain.avail_pups.clear();
        plain.party.puppets.clear();
        plain.party.declared_puppets = Some(0);
        let d2 = tempfile::tempdir().unwrap();
        let i2 = image(&m, d2.path(), &plain, |_| {});
        creatures(&mut start_with(&m, GameId::K2, &i2).loaded.world)
    };
    let started = start_with(&m, GameId::K2, &img);
    let mut w = started.loaded.world;
    let r = &started.report;
    let k = &r.k2;
    assert!(k.applied);

    // Influence: -1 and below stay unset, 150 clamps to 100, no notice.
    let inf: Vec<_> = (0..12).map(|i| w.influence(i).unwrap()).collect();
    assert_eq!(inf, vec![-1, 50, 0, 100, 100, -1, -1, -1, -1, -1, -1, 75]);
    assert_eq!((k.influence_set, k.influence_clamped), (5, 1));
    // The pools clamp as the routines do; the swoop number that is no
    // row of the table stays stock.
    assert_eq!(
        w.craft_piece_count(cotoroid_protocol::CraftPiece::Components),
        120
    );
    assert_eq!(
        w.craft_piece_count(cotoroid_protocol::CraftPiece::Chemicals),
        cotoroid_core::items::crafting::POOL_MAX
    );
    assert_eq!((k.pools_set, k.pools_clamped), (2, 1));
    assert_eq!(w.swoop_equipped(), [0, 3, 0]);
    assert_eq!((k.swoop_set, k.swoop_refused), (2, 1));
    assert!(w.health_regen_disabled() && k.regen_disabled);

    // Puppets: slot 1 is active with its creature and bound to the member's
    // slot; slot 0 belongs to the main character; 0 and 2 are snapshots with
    // no body.
    let p1 = w.puppet(1).expect("slot 1");
    assert!(p1.is_available() && p1.is_active());
    assert_eq!(p1.owner(), Some(1));
    let body = p1.entity().expect("a creature");
    assert!(w.is_puppet(body));
    let member = tagged(&w, "PA_K2_MEMBER")[0];
    assert_eq!(w.puppet_owner(body), Some(member));
    let p0 = w.puppet(0).expect("slot 0");
    assert!(p0.is_available() && !p0.is_active() && p0.has_snapshot());
    assert_eq!((p0.owner(), p0.entity()), (Some(-1), None));
    let p2 = w.puppet(2).expect("slot 2");
    assert!(p2.is_available() && !p2.is_active() && p2.has_snapshot());
    assert_eq!((p2.owner(), p2.entity()), (None, None));
    assert_eq!(w.active_puppet_count(), 1);
    // Only the active puppet stands in the module: the snapshots' bodies went.
    let (events, snap) = w.apply(&[]);
    let alive = snap
        .entities
        .iter()
        .filter(|e| e.kind == EntityKind::Creature)
        .count();
    assert_eq!(alive, baseline_creatures + 1);
    assert!(tagged(&w, "PA_K2_PUP0").is_empty());
    assert!(tagged(&w, "PA_K2_PUP2").is_empty());
    assert_eq!(
        (k.puppets_available, k.puppets_active, k.puppets_owned),
        (3, 1, 2)
    );
    assert_eq!((k.puppets_unbuilt, k.puppet_owner_conflicts), (0, 0));

    // Creatures: the member's form, bonus and base alignment; the player's
    // bonus, and the bonus counted once in the maximum.
    let s = w.sheet(member).expect("member sheet");
    assert_eq!(s.current_form, Some(260));
    assert_eq!(s.bonus_force_points, 15);
    assert_eq!(s.base_good_evil, Some(20));
    let player = w.player().expect("player");
    let ps = w.sheet(player).expect("player sheet");
    assert_eq!(ps.current_form, None);
    assert_eq!((k.forms_set, k.forms_invalid), (1, 1));
    assert_eq!(ps.bonus_force_points, 15);
    assert_eq!(ps.max_force_points, 40, "the stored base holds no bonus");
    assert_eq!(
        w.derived(player).expect("derived").max_force_points,
        55,
        "the derived maximum is the saved one: the bonus is counted once"
    );
    assert_eq!(k.bonus_force_set, 2);
    assert_eq!(ps.force_points, 30);
    assert_eq!(k.base_alignment_set, 1);

    // What is counted, not carried over.
    let na = &r.not_applied;
    assert!(w.map_disabled());
    assert_eq!((w.forfeit_conditions(), w.last_forfeit_violation()), (0, 2));
    // The table's name is the hero's, whose creature here has none.
    assert_eq!(r.player.name, PlayerNameSource::PartyTable);
    assert!(!na.contains_key("party.pc_name"));
    assert_eq!(na.get("creature.k2_other"), Some(&2));
    assert_eq!(na.get("creature.form_invalid"), Some(&1));
    assert_eq!(na.get("nfo.k2_fields"), Some(&15));
    assert!(!na.contains_key("party.k2_warnings"));

    // The import raises no influence notice and moves no alignment: the
    // load's events hold none of them.
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, CoreEvent::InfluenceChanged { .. }))
    );
}

#[test]
fn the_imported_world_saves_and_restores_through_the_native_save() {
    let dir = tempfile::tempdir().unwrap();
    let m = content();
    let img = image(&m, dir.path(), &full(), full_player);
    let mut started = start_with(&m, GameId::K2, &img);
    let _ = started.loaded.world.apply(&[]);
    let w = &started.loaded.world;
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: started.start.origin(),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(w, &info).unwrap().to_bytes().unwrap();
    let native = NativeSave::parse(&bytes).unwrap();
    let mut mgr = manager(&m, GameId::K2);
    let back = restore_world(
        &native,
        RestoreContext {
            manager: &mut mgr,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .expect("restores")
    .world;
    for i in 0..12 {
        assert_eq!(back.influence(i), w.influence(i), "influence {i}");
    }
    assert_eq!(back.swoop_equipped(), w.swoop_equipped());
    assert_eq!(back.health_regen_disabled(), w.health_regen_disabled());
    for piece in [
        cotoroid_protocol::CraftPiece::Components,
        cotoroid_protocol::CraftPiece::Chemicals,
    ] {
        assert_eq!(back.craft_piece_count(piece), w.craft_piece_count(piece));
    }
    assert_eq!(back.active_puppet_count(), 1);
    for pup in 0..3 {
        let (a, b) = (w.puppet(pup).unwrap(), back.puppet(pup).unwrap());
        assert_eq!(
            (a.is_available(), a.is_active(), a.owner(), a.has_snapshot()),
            (b.is_available(), b.is_active(), b.owner(), b.has_snapshot()),
            "puppet {pup}"
        );
    }
    let member = tagged(&back, "PA_K2_MEMBER")[0];
    let s = back.sheet(member).unwrap();
    assert_eq!(
        (s.current_form, s.bonus_force_points, s.base_good_evil),
        (Some(260), 15, Some(20))
    );
    let player = back.player().unwrap();
    assert_eq!(back.derived(player).unwrap().max_force_points, 55);
}

#[test]
fn a_snapshot_puppet_can_be_spawned_after_the_import() {
    let dir = tempfile::tempdir().unwrap();
    let m = content();
    let img = image(&m, dir.path(), &full(), full_player);
    let mut w = start_with(&m, GameId::K2, &img).loaded.world;
    let before = creatures(&mut w);
    let at = w.placement(w.player().unwrap()).expect("placed").0;
    let spawned = w
        .puppet_spawn(2, at, cotoroid_protocol::Facing::default())
        .expect("the snapshot makes its creature");
    assert_eq!(creatures(&mut w), before + 1);
    assert!(!w.is_puppet(spawned), "spawned, not made active");
    assert_eq!(w.puppet(2).and_then(|p| p.entity()), Some(spawned));
}

#[test]
fn a_third_active_puppet_and_conflicting_owners_are_counted() {
    let dir = tempfile::tempdir().unwrap();
    let m = content();
    let mut sv = full();
    sv.party.declared_puppets = Some(3);
    sv.party.puppets = vec![0, 1, 2];
    // The player and the member both claim slot 1.
    let img = image(&m, dir.path(), &sv, |p| {
        set(p, "AssignedPup", Value::Int(1))
    });
    let started = start_with(&m, GameId::K2, &img);
    let k = &started.report.k2;
    assert_eq!(k.puppets_active, 2, "the roster holds two");
    assert_eq!(k.puppets_unbuilt, 1);
    assert_eq!(k.puppet_owner_conflicts, 1);
    // The main character claimed it first.
    assert_eq!(started.loaded.world.puppet(1).unwrap().owner(), Some(-1));
    assert_eq!(started.loaded.world.active_puppet_count(), 2);
}

#[test]
fn a_puppet_without_a_creature_is_available_but_cannot_be_active() {
    let dir = tempfile::tempdir().unwrap();
    let m = content();
    let mut sv = full();
    sv.avail_pups = vec![0];
    let img = image(&m, dir.path(), &sv, |_| {});
    let started = start_with(&m, GameId::K2, &img);
    let w = &started.loaded.world;
    assert_eq!(w.active_puppet_count(), 0);
    assert!(w.puppet(1).unwrap().is_available() && !w.puppet(1).unwrap().is_active());
    assert!(!w.puppet(1).unwrap().has_snapshot());
    assert_eq!(started.report.k2.puppets_unbuilt, 1);
}

#[test]
fn a_kotor_ii_save_is_refused_by_a_kotor_i_profile() {
    let dir = tempfile::tempdir().unwrap();
    let m = content();
    let img = image(&m, dir.path(), &full(), |_| {});
    let err = load_from_save(&manager(&m, GameId::K1), &img, 0, &options()).unwrap_err();
    assert!(matches!(err, SaveLoadError::GameMismatch { .. }), "{err}");
    assert_eq!(err.code(), "game-mismatch");
    let text = err.to_string();
    assert!(
        text.contains("KotOR II") && text.contains("KotOR I"),
        "{text}"
    );
    // The early check answers the same.
    assert_eq!(
        cotoroid_core::check_save_game(&img, GameId::K1)
            .unwrap_err()
            .code(),
        "game-mismatch"
    );
    assert!(cotoroid_core::check_save_game(&img, GameId::K2).is_ok());
}

/// A KotOR I save with KotOR II labels planted in creature structs: nothing
/// reads them under a KotOR I profile.
#[test]
fn a_kotor_i_save_starts_exactly_as_before() {
    let dir = tempfile::tempdir().unwrap();
    let m = content();
    let mut sv = save_common::save();
    let mut member = creature("PA_K1_MEMBER");
    set(&mut member, "CurrentForm", Value::Dword(260));
    set(&mut member, "BonusForcePoints", Value::Int(15));
    set(&mut member, "BaseCNPCAlignmen", Value::Char(20));
    set(&mut member, "AssignedPup", Value::Int(1));
    sv.avail_creatures.insert(1, member);
    let img = image(&m, dir.path(), &sv, |p| {
        set(p, "CurrentForm", Value::Dword(260));
        set(p, "BonusForcePoints", Value::Int(9));
    });
    let started = start_with(&m, GameId::K1, &img);
    let r = &started.report;
    assert_eq!(r.k2, cotoroid_core::K2Report::default());
    assert!(r.not_applied.keys().all(|k| {
        !k.starts_with("creature.") && !k.starts_with("nfo.k2") && !k.contains("puppet")
    }));
    let w = &started.loaded.world;
    let member = tagged(w, "PA_K1_MEMBER")[0];
    for e in [member, w.player().unwrap()] {
        let s = w.sheet(e).unwrap();
        assert_eq!(
            (s.current_form, s.bonus_force_points, s.base_good_evil),
            (None, 0, None)
        );
    }
    assert_eq!(w.active_puppet_count(), 0);
    assert!(w.puppet(0).is_none());
    // No influence was stored either.
    assert!((0..12).all(|i| w.influence(i) == Some(-1)));
}

#[test]
fn a_kotor_i_table_under_a_kotor_ii_profile_applies_nothing_and_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let m = content();
    let img = image(&m, dir.path(), &save_common::save(), |_| {});
    let started = start_with(&m, GameId::K2, &img);
    assert!(!started.report.k2.applied);
    assert!(
        started
            .report
            .notes
            .iter()
            .any(|n| n.contains("reads as a KotOR I save"))
    );
    assert!((0..12).all(|i| started.loaded.world.influence(i) == Some(-1)));
}

#[test]
fn the_other_force_point_shapes_are_read_without_counting_the_bonus_twice() {
    let dir = tempfile::tempdir().unwrap();
    let m = content();
    let mut sv = SyntheticSave::new_k2(SYNTHETIC_MODULE);
    // `ForcePoints` is the base (40), `MaxForcePoints` the total (55).
    let mut a = creature("PA_K2_A");
    set(&mut a, "BonusForcePoints", Value::Int(15));
    set(&mut a, "ForcePoints", Value::Short(40));
    set(&mut a, "MaxForcePoints", Value::Short(55));
    // No `ForcePoints`: the base is the maximum less the bonus.
    let mut b = creature("PA_K2_B");
    set(&mut b, "BonusForcePoints", Value::Int(15));
    set(&mut b, "MaxForcePoints", Value::Short(55));
    set(&mut b, "CurrentForce", Value::Short(20));
    sv.avail_creatures.insert(0, a);
    sv.avail_creatures.insert(1, b);
    sv.avail_npcs = vec![0, 1];
    sv.party.members = vec![
        cotoroid_save::party::PartyMember {
            id: 0,
            is_leader: false,
        },
        cotoroid_save::party::PartyMember {
            id: 1,
            is_leader: false,
        },
    ];
    sv.party.declared_members = 2;
    let img = image(&m, dir.path(), &sv, |_| {});
    let started = start_with(&m, GameId::K2, &img);
    let w = &started.loaded.world;
    let max = |tag: &str| {
        let e = tagged(w, tag)[0];
        let s = w.sheet(e).unwrap();
        (s.max_force_points, w.derived(e).unwrap().max_force_points)
    };
    assert_eq!(max("PA_K2_A"), (40, 55));
    assert_eq!(max("PA_K2_B"), (40, 55));
    let b = tagged(w, "PA_K2_B")[0];
    assert_eq!(w.sheet(b).unwrap().force_points, 20);
}
