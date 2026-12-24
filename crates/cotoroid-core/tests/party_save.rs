// SPDX-License-Identifier: GPL-3.0-or-later

//! The party table of a synthetic original save (ADR-0027 decision 5,
//! ADR-0021): members are built from their `AVAILNPCn` creatures, the
//! controlled character and solo mode are applied, and what cannot be built
//! is counted. No game content.

use crate::save_common;

use std::path::Path;

use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::{LoadOptions, SaveLoaded, load_from_save, run_scheduled_keep};
use cotoroid_formats::gff::{Struct, Value};
use cotoroid_protocol::{EntityKind, Position};
use cotoroid_save::party::PartyMember;
use cotoroid_save::{OriginalSave, SaveImage};
use save_common::scripts_common::{St, d};
use save_common::{E, TestModule, call, content, module_state, s, save};

fn options() -> LoadOptions {
    LoadOptions {
        scripts: ScriptConfig {
            mode: ScriptMode::Fallback,
            ..ScriptConfig::default()
        },
    }
}

fn start(m: &TestModule, dir: &Path, sv: &cotoroid_save::synthetic::SyntheticSave) -> SaveLoaded {
    let folder = module_state(m, true)
        .write_save(sv, dir)
        .expect("writes the save");
    let image = SaveImage::read(&OriginalSave::open(&folder).expect("opens")).expect("image");
    load_from_save(&m.manager(), &image, 0, &options()).expect("starts")
}

/// A companion creature struct with a tag and (optionally) a position.
fn companion(tag: &str, at: Option<[f32; 3]>) -> Struct {
    let mut s = Struct::new(0);
    s.push("Tag", Value::ExoString(tag.to_owned()));
    s.push("HitPoints", Value::Short(9));
    s.push("CurrentHitPoints", Value::Short(7));
    s.push("MaxHitPoints", Value::Short(9));
    if let Some(p) = at {
        s.push("XPosition", Value::Float(p[0]));
        s.push("YPosition", Value::Float(p[1]));
        s.push("ZPosition", Value::Float(p[2]));
        s.push("XOrientation", Value::Float(0.0));
        s.push("YOrientation", Value::Float(1.0));
    }
    s
}

fn tagged(world: &cotoroid_core::World, tag: &str) -> Vec<cotoroid_protocol::EntityId> {
    world
        .scripts()
        .and_then(|s| s.tags.get(&tag.to_ascii_lowercase()))
        .cloned()
        .unwrap_or_default()
}

fn mm(v: f32) -> i64 {
    i64::from(cotoroid_core::quantise_mm(v))
}

#[test]
fn a_saved_member_is_built_from_its_companion_creature() {
    let dir = tempfile::tempdir().expect("tmp");
    let m = content();
    let mut sv = save();
    sv.avail_creatures
        .insert(1, companion("PA_SAVED", Some([2.0, 1.5, 0.0])));
    let started = start(&m, dir.path(), &sv);
    let r = &started.report.party;
    assert_eq!((r.members, r.available_npcs), (1, 2));
    assert_eq!((r.spawned, r.unbuilt, r.slots_applied), (1, 0, 2));
    let w = &started.loaded.world;
    let list = tagged(w, "PA_SAVED");
    assert_eq!(list.len(), 1);
    let member = list[0];
    assert_eq!(w.control().party(), [w.player().expect("player"), member]);
    assert_eq!(w.control().leader(), w.player());
    assert_eq!(w.party().slot(1).and_then(|s| s.entity), Some(member));
    // Slot 0 is available and has no creature in this module.
    assert!(w.party().slot(0).is_some_and(|s| s.entity.is_none()));
    // Its saved position and hit points are applied.
    let (at, _) = w.placement(member).expect("placed");
    assert_eq!((at.x_mm, at.y_mm), (mm(2.0), mm(1.5)));
    assert_eq!(w.sheet(member).map(|s| s.hit_points), Some(7));
    assert_eq!(
        w.module_view()
            .and_then(|v| v.entities.iter().find(|d| d.id == member))
            .map(|d| d.kind),
        Some(EntityKind::Creature)
    );
    // What is applied is no longer "not applied": the other companion waits
    // at the table (amendment 42).
    let na = &started.report.not_applied;
    assert!(!na.contains_key("party.members"));
    assert!(!na.contains_key("party.available_npcs"));
    assert!(!na.contains_key("party.controlled_npc"));
    assert!(!na.contains_key("savegame.companions"));
}

/// A module whose load script calls `SpawnAvailableNPC(0, ...)`.
fn content_that_spawns_npc_0() -> TestModule {
    let mut m = content();
    m.script(
        "syn_load",
        vec![d(
            "SpawnAvailableNPC",
            vec![
                E::I(0),
                call("GetLocation", vec![call("GetFirstPC", vec![])]),
            ],
        )],
    );
    m
}

#[test]
fn a_saved_companion_who_waits_can_be_spawned_as_the_save_holds_them() {
    let dir = tempfile::tempdir().expect("tmp");
    let mut sv = save();
    sv.avail_creatures
        .insert(1, companion("PA_SAVED", Some([2.0, 1.5, 0.0])));
    sv.avail_creatures
        .insert(0, companion("PA_WAITS", Some([70.0, 80.0, 0.0])));
    // Nobody asks for them: they are in no module.
    let quiet = start(&content(), dir.path(), &sv);
    assert_eq!(
        (
            quiet.report.party.waiting,
            quiet.report.party.waiting_unbuilt
        ),
        (1, 0)
    );
    let w = &quiet.loaded.world;
    assert!(tagged(w, "PA_WAITS").is_empty());
    assert!(w.party().slot(0).is_some_and(|s| s.entity.is_none()));
    assert!(!quiet.report.not_applied.contains_key("savegame.companions"));
    // A script makes them: one creature, with the wounds of the save.
    let dir = tempfile::tempdir().expect("tmp");
    let started = start(&content_that_spawns_npc_0(), dir.path(), &sv);
    let (_, world) = run_scheduled_keep(started.loaded.world, &[], 5).expect("runs");
    let made = tagged(&world, "PA_WAITS");
    assert_eq!(made.len(), 1);
    assert_eq!(world.party().slot(0).and_then(|s| s.entity), Some(made[0]));
    assert_eq!(world.sheet(made[0]).map(|s| s.hit_points), Some(7));
    assert!(!world.control().in_party(made[0]), "spawned, not a member");
}

#[test]
fn a_waiting_companion_of_a_slot_that_is_not_available_stays_out() {
    let dir = tempfile::tempdir().expect("tmp");
    let mut sv = save();
    sv.avail_creatures
        .insert(1, companion("PA_SAVED", Some([2.0, 1.5, 0.0])));
    sv.avail_npcs = vec![1, 5];
    sv.avail_creatures.insert(5, companion("PA_GONE", None));
    let started = start(&content(), dir.path(), &sv);
    assert_eq!(started.report.party.waiting, 0);
    assert!(tagged(&started.loaded.world, "PA_GONE").is_empty());
    assert_eq!(
        started.report.not_applied.get("savegame.companions"),
        Some(&1)
    );
}

#[test]
fn the_controlled_character_and_solo_mode_are_applied() {
    let dir = tempfile::tempdir().expect("tmp");
    let m = content();
    let mut sv = save();
    sv.avail_creatures
        .insert(1, companion("PA_SAVED", Some([2.0, 1.5, 0.0])));
    sv.party.controlled_npc = Some(1);
    sv.party.solo_mode = true;
    sv.party.ai_state = Some(2);
    let started = start(&m, dir.path(), &sv);
    let w = &started.loaded.world;
    let member = tagged(w, "PA_SAVED")[0];
    assert_eq!(w.control().leader(), Some(member));
    assert!(w.control().solo());
    assert_eq!(w.party().ai_style(), 2);
    assert!(started.report.party.leader_applied && started.report.party.solo);
    // The leader's index is 0.
    assert_eq!(w.party_member_by_index(0), Some(member));
}

#[test]
fn a_member_with_no_companion_creature_is_counted_not_faked() {
    let dir = tempfile::tempdir().expect("tmp");
    let m = content();
    let mut sv = save();
    sv.avail_npcs = vec![0];
    let started = start(&m, dir.path(), &sv);
    let r = &started.report.party;
    assert_eq!((r.spawned, r.unbuilt), (0, 1));
    assert_eq!(started.loaded.world.control().party().len(), 1);
    assert_eq!(started.report.not_applied.get("party.members"), Some(&1));
}

#[test]
fn a_member_without_a_saved_position_stands_next_to_the_player() {
    let dir = tempfile::tempdir().expect("tmp");
    let m = content();
    let mut sv = save();
    sv.avail_creatures.insert(1, companion("PA_SAVED", None));
    let started = start(&m, dir.path(), &sv);
    let w = &started.loaded.world;
    let member = tagged(w, "PA_SAVED")[0];
    let player = w.player().expect("player");
    let (p, _) = w.placement(player).expect("player");
    let (q, _) = w.placement(member).expect("member");
    assert!(q != p);
    let d = ((q.x_mm - p.x_mm).pow(2) + (q.y_mm - p.y_mm).pow(2)).isqrt();
    assert!(d <= cotoroid_core::FOLLOW_START_MM, "{d}");
}

#[test]
fn a_creature_the_saved_git_already_holds_is_the_member_not_a_second_copy() {
    let dir = tempfile::tempdir().expect("tmp");
    let m = content();
    let mut sv = save();
    // The synthetic module's creature is tagged SYN_CREATURE in the saved GIT.
    sv.avail_creatures
        .insert(1, companion("SYN_CREATURE", Some([2.0, 1.5, 0.0])));
    let started = start(&m, dir.path(), &sv);
    let w = &started.loaded.world;
    let list = tagged(w, "SYN_CREATURE");
    assert_eq!(list.len(), 1, "no second copy");
    assert!(w.control().in_party(list[0]));
    assert_eq!(started.report.party.spawned, 1);
}

#[test]
fn a_started_party_runs_the_same_twice_and_follows() {
    let m = content();
    let mut hashes = Vec::new();
    let mut ends = Vec::new();
    for _ in 0..2 {
        let dir = tempfile::tempdir().expect("tmp");
        let mut sv = save();
        // Far from the saved player (1.5, 0.5): the member follows.
        sv.avail_creatures
            .insert(1, companion("PA_SAVED", Some([5.5, 1.0, 0.0])));
        let started = start(&m, dir.path(), &sv);
        let member = tagged(&started.loaded.world, "PA_SAVED")[0];
        let (report, world) = run_scheduled_keep(started.loaded.world, &[], 500).expect("runs");
        hashes.push(report.hash);
        let (end, _) = world.placement(member).expect("member");
        let (lead, _) = world
            .placement(world.player().expect("player"))
            .expect("player");
        ends.push((end, lead));
    }
    assert_eq!(hashes[0], hashes[1]);
    assert_eq!(ends[0], ends[1]);
    let (end, lead) = ends[0];
    assert!(end != Position::new(mm(5.5), mm(1.0), end.z_mm), "it moved");
    let d = ((end.x_mm - lead.x_mm).pow(2) + (end.y_mm - lead.y_mm).pow(2)).isqrt();
    assert!(d <= cotoroid_core::FOLLOW_START_MM, "{d}");
}

#[test]
fn a_party_member_flagged_leader_leads_when_the_table_names_nobody() {
    let dir = tempfile::tempdir().expect("tmp");
    let m = content();
    let mut sv = save();
    sv.avail_creatures
        .insert(1, companion("PA_SAVED", Some([2.0, 1.5, 0.0])));
    sv.party.controlled_npc = None;
    sv.party.members = vec![PartyMember {
        id: 1,
        is_leader: true,
    }];
    let started = start(&m, dir.path(), &sv);
    let w = &started.loaded.world;
    assert_eq!(w.control().leader(), Some(tagged(w, "PA_SAVED")[0]));
}

#[test]
fn a_saved_member_keeps_the_experience_the_save_holds_cp_2() {
    // With the rules tables loaded a member who *joins* is brought up to the
    // share of the player's experience (ADR-0027 amendment 4); a member of a
    // party read from a save is what the save says (the player's saved
    // experience is 1,234, a share of 987; the companion has none).
    let dir = tempfile::tempdir().expect("tmp");
    let mut m = content();
    let mut source = cotoroid_rules::testing::synthetic_source();
    for name in [
        "classes",
        "exptable",
        "xptable",
        "feat",
        "skills",
        "baseitems",
        "racialtypes",
        "creaturesize",
        "featgain",
        "classpowergain",
        "acbonus",
        "spells",
        "t_atk_a",
        "t_atk_b",
        "t_st_a",
        "t_st_b",
        "t_st_c",
    ] {
        let table = source.remove(name).expect("synthetic table");
        m.file(&format!("{name}.2da"), table.to_binary().expect("2da"));
    }
    let mut sv = save();
    let mut member = companion("PA_SAVED", Some([2.0, 1.5, 0.0]));
    let mut class = Struct::new(0);
    class.push("Class", Value::Int(1));
    class.push("ClassLevel", Value::Short(1));
    member.push("ClassList", Value::List(vec![class]));
    sv.avail_creatures.insert(1, member);
    let started = start(&m, dir.path(), &sv);
    let w = &started.loaded.world;
    let member = tagged(w, "PA_SAVED")[0];
    let sheet = w.sheet(member).expect("sheet");
    assert_eq!(sheet.progression.experience, 0);
    assert_eq!(sheet.hit_dice(), 1);
    assert_eq!(w.level_up_stats().xp_synced, 0);
}

/// The synthetic module whose load script holds an `AddAvailableNPCByTemplate`
/// call for each `(npc, template)` behind a test that is never true: the
/// sites are in a loaded script (the kit scan sees them) but never run, as
/// for a save taken after the original call ran.
fn content_with_add_sites(sites: &[(i32, &str)]) -> TestModule {
    let mut m = TestModule::new();
    let body: Vec<St> = sites
        .iter()
        .map(|(n, t)| d("AddAvailableNPCByTemplate", vec![E::I(*n), s(t)]))
        .collect();
    m.script(
        "syn_load",
        vec![St::If(
            E::EqI(
                Box::new(call("GetGlobalNumber", vec![s("syn_never")])),
                Box::new(E::I(99)),
            ),
            body,
            vec![],
        )],
    );
    m.on_module_load("syn_load");
    m
}

#[test]
fn a_saved_slot_is_named_after_the_template_a_loaded_script_adds_for_it() {
    let dir = tempfile::tempdir().expect("tmp");
    // Slot 0 never joined; slot 1 is the member; nothing adds a slot 2.
    let m = content_with_add_sites(&[(0, "PA_Tmpl_Zero"), (1, "pa_tmpl_one")]);
    let mut sv = save();
    sv.avail_creatures
        .insert(1, companion("PA_SAVED", Some([2.0, 1.5, 0.0])));
    let started = start(&m, dir.path(), &sv);
    let w = &started.loaded.world;
    let template = |n: i32| w.party().slot(n).and_then(|s| s.template.clone());
    // Lower-cased at the load boundary, for a slot that never joined and for
    // the member's.
    assert_eq!(template(0).as_deref(), Some("pa_tmpl_zero"));
    assert_eq!(template(1).as_deref(), Some("pa_tmpl_one"));
    // A slot no loaded script adds stays unnamed (counted by the spawn, never
    // faked).
    assert_eq!(template(2), None);
    assert!(w.party().slot(0).is_some_and(|s| s.entity.is_none()));
}

#[test]
fn a_site_whose_npc_id_is_not_a_constant_names_no_slot() {
    let dir = tempfile::tempdir().expect("tmp");
    let mut m = TestModule::new();
    // The NPC id is read from a global: the scan cannot say which slot.
    m.script(
        "syn_load",
        vec![St::If(
            E::EqI(
                Box::new(call("GetGlobalNumber", vec![s("syn_never")])),
                Box::new(E::I(99)),
            ),
            vec![d(
                "AddAvailableNPCByTemplate",
                vec![call("GetGlobalNumber", vec![s("syn_slot")]), s("pa_tmpl")],
            )],
            vec![],
        )],
    );
    m.on_module_load("syn_load");
    let sv = save();
    let started = start(&m, dir.path(), &sv);
    let w = &started.loaded.world;
    assert!(w.party().slots().all(|(_, s)| s.template.is_none()));
}

#[test]
fn an_npc_that_did_not_join_can_be_picked_at_the_party_screen_of_a_save_start() {
    use cotoroid_core::ScheduledCommand;
    use cotoroid_protocol::{CommandId, CoreCommand};
    let dir = tempfile::tempdir().expect("tmp");
    // The creature template the add site names: a copy of the synthetic one.
    let mut m = content_with_add_sites(&[(0, "pa_t")]);
    let utc = m.current("syn_c.utc").expect("template");
    m.file("pa_t.utc", utc);
    m.set("pa_t.utc", "Tag", Value::ExoString("PA_T".to_owned()));
    // The load script also opens the screen (the party menu of the game); the
    // add site stays behind its never-true test, as for a save taken after the
    // original call ran.
    m.script(
        "syn_load",
        vec![
            St::If(
                E::EqI(
                    Box::new(call("GetGlobalNumber", vec![s("syn_never")])),
                    Box::new(E::I(99)),
                ),
                vec![d("AddAvailableNPCByTemplate", vec![E::I(0), s("pa_t")])],
                vec![],
            ),
            d("ShowPartySelectionGUI", vec![s(""), E::I(-1), E::I(-1)]),
        ],
    );
    let mut sv = save();
    sv.avail_npcs = vec![1];
    sv.avail_creatures
        .insert(1, companion("PA_SAVED", Some([2.0, 1.5, 0.0])));
    let started = start(&m, dir.path(), &sv);
    let w = &started.loaded.world;
    assert!(w.has_spawn_kit("pa_t"));
    assert_eq!(
        w.party().slot(0).and_then(|s| s.template.as_deref()),
        Some("pa_t")
    );
    // Slot 0 never joined and has no creature; the player picks it.
    let script = [ScheduledCommand {
        tick: 5,
        id: CommandId(1),
        command: CoreCommand::ChooseParty {
            members: vec![0, 1],
        },
    }];
    let (_, world) = run_scheduled_keep(started.loaded.world, &script, 10).expect("runs");
    let made = tagged(&world, "PA_T");
    assert_eq!(made.len(), 1, "the creature was made from the kit");
    assert!(world.control().in_party(made[0]));
    assert_eq!(world.party().slot(0).and_then(|s| s.entity), Some(made[0]));
    assert!(world.party().slot(1).and_then(|s| s.entity).is_some());
}
