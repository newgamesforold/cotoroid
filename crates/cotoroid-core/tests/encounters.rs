// SPDX-License-Identifier: GPL-3.0-or-later

//! Encounters spawn creatures (ADR-0053 amendment 1): admission, budget and choice, per-tick spawning at the farthest
//! spawn point, exhaustion, respawn on the world clock, scripts, a replay and
//! a save mid-wave, all on hand-built fixtures. Nothing here comes from game
//! content.

use crate::perception_common;
use crate::scripts_common;

use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::world_save::without_debug;
use cotoroid_core::world_save::{
    RestoreContext, SaveInfo, restore_world, save_world, snapshot_hash,
};
use cotoroid_core::{World, encounter::EncounterStats};
use cotoroid_formats::gff::{ResRef, Struct, Value};
use cotoroid_protocol::{CoreCommand, CoreEvent, EntityId, Facing, Position};
use cotoroid_save::native::NativeSave;

use perception_common::{add_creature, by_tag, load, module, obj, pc, run, twoda};
use scripts_common::{E, St, TestModule, act, call, d};

/// The encounter's faction in the fixture: row A of `perception_common::repute`,
/// hostile to the player (0) and to faction 2, neutral to faction 3.
const OUR_FACTION: i64 = 1;
const FRIEND: &str = "SYN_FRIEND"; // faction 3, neutral to it
const ENEMY: &str = "SYN_ENEMY"; // faction 2, hostile to it

/// One `CreatureList` row.
fn row(name: &str, cr: f32, single: bool) -> Struct {
    let mut s = Struct::new(0);
    s.push("ResRef", Value::ResRef(ResRef::new(name)));
    s.push("CR", Value::Float(cr));
    s.push("SingleSpawn", Value::Byte(u8::from(single)));
    s
}

/// A creature template with no GIT entry.
fn template(m: &mut TestModule, name: &str, tag: &str) {
    let file = format!("{name}.utc");
    let bytes = m.current("syn_c.utc").expect("template");
    m.file(&file, bytes);
    m.set(&file, "TemplateResRef", Value::ResRef(ResRef::new(name)));
    m.set(&file, "Tag", Value::ExoString(tag.to_owned()));
}

/// The fields of the synthetic encounter.
struct Ute {
    rows: Vec<Struct>,
    player_only: bool,
    max: i32,
    rec: i32,
    reset: bool,
    reset_time: i32,
    respawns: i32,
    difficulty: i32,
}

impl Default for Ute {
    fn default() -> Self {
        Self {
            rows: vec![row("syn_gob", 1.0, false)],
            player_only: true,
            max: 2,
            rec: 2,
            reset: false,
            reset_time: 1,
            respawns: 0,
            difficulty: 1,
        }
    }
}

fn fixture(ute: &Ute) -> TestModule {
    let mut m = module();
    m.file(
        "encdifficulty.2da",
        twoda(
            &["label", "strref", "value"],
            &[&["e", "0", "0"], &["n", "0", "2"], &["i", "0", "50"]],
        ),
    );
    template(&mut m, "syn_gob", "SYN_GOB");
    template(&mut m, "syn_big", "SYN_BIG");
    add_creature(&mut m, "syn_fr", FRIEND, (1.5, 3.5, 0.0), 3, None);
    add_creature(&mut m, "syn_en", ENEMY, (0.5, 2.5, 0.0), 2, None);
    let e = "syn_e.ute";
    m.set(e, "CreatureList", Value::List(ute.rows.clone()));
    m.set(e, "Faction", Value::Dword(OUR_FACTION as u32));
    m.set(e, "PlayerOnly", Value::Byte(u8::from(ute.player_only)));
    m.set(e, "MaxCreatures", Value::Int(ute.max));
    m.set(e, "RecCreatures", Value::Int(ute.rec));
    m.set(e, "Reset", Value::Byte(u8::from(ute.reset)));
    m.set(e, "ResetTime", Value::Int(ute.reset_time));
    m.set(e, "Respawns", Value::Int(ute.respawns));
    m.set(e, "SpawnOption", Value::Int(1));
    m.set(e, "DifficultyIndex", Value::Int(ute.difficulty));
    m
}

/// Sends `who` to the encounter's place.
fn step_in(who: E) -> St {
    d(
        "AssignCommand",
        vec![
            who,
            act(vec![d("JumpToObject", vec![obj("SYN_ENC"), E::I(1)])]),
        ],
    )
}

/// Sends `who` away from the encounter.
fn step_out(who: E) -> St {
    d(
        "AssignCommand",
        vec![
            who,
            act(vec![d("JumpToObject", vec![obj("SYN_WP"), E::I(1)])]),
        ],
    )
}

fn after(seconds: f32, body: Vec<St>) -> St {
    d("DelayCommand", vec![E::F(seconds), act(body)])
}

fn set_local(k: i32, e: E) -> St {
    d(
        "SetLocalNumber",
        vec![call("GetModule", vec![]), E::I(k), e],
    )
}

fn local(w: &World, k: u8) -> i8 {
    w.scripts()
        .expect("on")
        .module
        .locals
        .numbers
        .get(&k)
        .copied()
        .unwrap_or(0)
}

fn loaded(m: &mut TestModule, body: Vec<St>) -> World {
    m.script("t_enc", body);
    m.on_module_load("t_enc");
    load(m).world
}

fn enc(w: &World) -> EntityId {
    by_tag(w, "SYN_ENC")
}

/// The templates of the creatures the encounter made, with their ticks.
fn made_at(w: &World, events: &[CoreEvent]) -> Vec<(u64, String)> {
    let e = enc(w);
    events
        .iter()
        .filter_map(|ev| match ev {
            CoreEvent::ObjectCreated {
                tick,
                descriptor,
                creator,
            } if *creator == Some(e) => descriptor.template.clone().map(|t| (tick.0, t)),
            _ => None,
        })
        .collect()
}

fn made(w: &World, events: &[CoreEvent]) -> Vec<String> {
    made_at(w, events).into_iter().map(|(_, t)| t).collect()
}

fn stats(w: &World) -> EncounterStats {
    w.encounter_stats().clone()
}

fn active(w: &World) -> bool {
    !w.scripts()
        .expect("on")
        .objects
        .get(&enc(w))
        .expect("state")
        .encounter_inactive
}

// ---- admission --------------------------------------------------

#[test]
fn the_player_crossing_starts_a_wave_that_spawns_one_a_tick() {
    let mut m = fixture(&Ute::default());
    let mut w = loaded(&mut m, vec![step_in(pc())]);
    let ev = run(&mut w, 10);
    let at = made_at(&w, &ev);
    assert_eq!(
        at.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>(),
        ["syn_gob", "syn_gob"],
        "one by the budget, one by the minimum count"
    );
    assert_eq!(at[1].0, at[0].0 + 1, "one creature per update tick");
    let entered = ev
        .iter()
        .find_map(|x| match x {
            CoreEvent::TriggerEntered { tick, trigger, .. } if *trigger == enc(&w) => Some(tick.0),
            _ => None,
        })
        .expect("crossed");
    assert!(at[0].0 > entered, "spawning starts after the crossing tick");
    let st = stats(&w);
    assert_eq!((st.groups, st.creatures, st.minimum_fallbacks), (1, 2, 1));
    let rt = w.encounter_runtime(enc(&w)).expect("runtime");
    assert!(rt.started);
    assert_eq!(rt.groups_made, 1);
    assert_eq!(rt.live.len(), 2);
    assert!(rt.queue.is_empty());
    assert!(rt.area_points > 0);
    assert_eq!(rt.spawn_pool_active, 3_000_000, "two CR 1 at 1.5 points");
    assert_eq!(rt.last_entered, w.player());
    // A creature it made says so.
    let g = rt.live[0];
    assert!(
        w.scripts()
            .expect("on")
            .objects
            .get(&g)
            .expect("state")
            .encounter_creature
    );
}

#[test]
fn player_only_ignores_creatures_outside_the_party() {
    let mut m = fixture(&Ute::default());
    let mut w = loaded(&mut m, vec![step_in(obj(ENEMY))]);
    let ev = run(&mut w, 8);
    assert!(made(&w, &ev).is_empty());
    assert!(stats(&w).not_a_trigger >= 1);
    // The crossing is still recorded.
    let rt = w.encounter_runtime(enc(&w)).expect("rt");
    assert_eq!(rt.last_entered, Some(by_tag(&w, ENEMY)));
    assert!(!rt.started);
}

#[test]
fn any_hostile_creature_sets_off_an_open_encounter() {
    let ute = Ute {
        player_only: false,
        ..Ute::default()
    };
    let mut m = fixture(&ute);
    let mut w = loaded(&mut m, vec![step_in(obj(ENEMY))]);
    let ev = run(&mut w, 8);
    assert_eq!(made(&w, &ev).len(), 2);

    // A creature the encounter does not hold hostile does not, but its
    // `OnEntered` runs (the earlier hostility filter is gone).
    let mut m = fixture(&ute);
    m.script("t_entered", vec![set_local(3, E::I(1))]);
    m.hook("syn_e.ute", "OnEntered", "t_entered");
    let mut w = loaded(&mut m, vec![step_in(obj(FRIEND))]);
    let ev = run(&mut w, 8);
    assert!(made(&w, &ev).is_empty());
    let st = stats(&w);
    assert!(st.not_a_trigger >= 1);
    assert_eq!(local(&w, 3), 1, "OnEntered ran for it");
}

#[test]
fn an_empty_creature_list_starts_nothing_and_is_counted() {
    let ute = Ute {
        rows: Vec::new(),
        ..Ute::default()
    };
    let mut m = fixture(&ute);
    let mut w = loaded(&mut m, vec![step_in(pc())]);
    let ev = run(&mut w, 8);
    assert!(made(&w, &ev).is_empty());
    let st = stats(&w);
    assert_eq!((st.groups, st.empty_groups), (0, 1));
    assert!(!w.encounter_runtime(enc(&w)).expect("rt").started);
}

#[test]
fn an_inactive_encounter_is_silent() {
    let mut m = fixture(&Ute::default());
    let mut w = loaded(
        &mut m,
        vec![
            d("SetEncounterActive", vec![E::I(0), obj("SYN_ENC")]),
            step_in(pc()),
        ],
    );
    let ev = run(&mut w, 8);
    let e = enc(&w);
    assert!(made(&w, &ev).is_empty());
    assert!(
        !ev.iter()
            .any(|x| matches!(x, CoreEvent::TriggerEntered { trigger, .. } if *trigger == e)),
        "no event from an inactive encounter"
    );
    assert_eq!(stats(&w), EncounterStats::default());
}

#[test]
fn activation_scans_those_already_inside() {
    let ute = Ute {
        player_only: false,
        ..Ute::default()
    };
    let mut m = fixture(&ute);
    let mut w = loaded(
        &mut m,
        vec![
            d("SetEncounterActive", vec![E::I(0), obj("SYN_ENC")]),
            step_in(obj(ENEMY)),
            after(
                0.5,
                vec![d("SetEncounterActive", vec![E::I(1), obj("SYN_ENC")])],
            ),
        ],
    );
    let ev = run(&mut w, 20);
    assert!(made(&w, &ev).is_empty(), "nothing while inactive");
    let ev = run(&mut w, 30);
    assert_eq!(made(&w, &ev).len(), 2, "the activation scan admits it");
    let st = stats(&w);
    assert_eq!(st.rescans, 1);
    assert_eq!(
        w.encounter_runtime(enc(&w)).expect("rt").last_entered,
        Some(by_tag(&w, ENEMY))
    );
}

#[test]
fn a_crossing_during_a_screen_waits_for_free_play() {
    let mut m = fixture(&Ute::default());
    let mut w = loaded(
        &mut m,
        vec![
            d(
                "ShowPartySelectionGUI",
                vec![scripts_common::s(""), E::I(-1), E::I(-1)],
            ),
            step_in(pc()),
        ],
    );
    let ev = run(&mut w, 8);
    assert!(made(&w, &ev).is_empty(), "nothing during the screen");
    assert!(w.encounter_runtime(enc(&w)).expect("rt").waiting.is_some());
    assert_eq!(stats(&w).waited, 1);
    let cancel = [cmd(1, CoreCommand::CancelPartySelection)];
    let mut ev = w.step(&cancel).0;
    ev.extend(run(&mut w, 6));
    assert_eq!(made(&w, &ev).len(), 2, "after the screen closes");
    assert!(w.encounter_runtime(enc(&w)).expect("rt").waiting.is_none());
}

// ---- choice ---------------------------------------------------

#[test]
fn the_choice_follows_the_difficulty_row() {
    let rows = vec![row("syn_big", 30.0, false), row("syn_gob", 1.0, false)];
    let pick = |difficulty: i32| {
        let ute = Ute {
            rows: rows.clone(),
            max: 1,
            rec: 1,
            difficulty,
            ..Ute::default()
        };
        let mut m = fixture(&ute);
        let mut w = loaded(&mut m, vec![step_in(pc())]);
        let ev = run(&mut w, 8);
        (made(&w, &ev), stats(&w))
    };
    // Row 0 (mod 0): a pool under one point; nothing fits, the minimum
    // count takes the cheapest, and the pool is cleared.
    let (low, st) = pick(0);
    assert_eq!(low, ["syn_gob"]);
    assert_eq!((st.minimum_fallbacks, st.pool_cleared), (1, 1));
    // Row 2 (mod 50): the dearest fits and is taken first.
    assert_eq!(pick(2).0, ["syn_big"]);
}

#[test]
fn a_row_the_stack_lacks_is_not_chosen_and_is_counted() {
    let ute = Ute {
        rows: vec![row("syn_missing", 1.0, false), row("syn_gob", 1.0, false)],
        max: 1,
        rec: 1,
        ..Ute::default()
    };
    let mut m = fixture(&ute);
    let mut w = loaded(&mut m, vec![step_in(pc())]);
    let ev = run(&mut w, 8);
    assert_eq!(made(&w, &ev), ["syn_gob"]);
    assert_eq!(w.encounter_data().rows_missing.get("syn_missing"), Some(&1));
}

// ---- placement --------------------------------------------------------

fn set_spawn_points(m: &mut TestModule, points: &[[f32; 4]]) {
    let git = format!("{}.git", cotoroid_core::synthetic::SYNTHETIC_AREA);
    let mut g = cotoroid_formats::gff::Gff::parse(&m.current(&git).expect("git")).expect("gff");
    if let Some(list) = g
        .root
        .fields
        .iter_mut()
        .find(|f| f.label == "Encounter List")
        && let Value::List(items) = &mut list.value
        && let Some(sp) = items[0]
            .fields
            .iter_mut()
            .find(|f| f.label == "SpawnPointList")
    {
        sp.value = Value::List(
            points
                .iter()
                .map(|p| {
                    let mut s = Struct::new(0);
                    s.push("X", Value::Float(p[0]));
                    s.push("Y", Value::Float(p[1]));
                    s.push("Z", Value::Float(p[2]));
                    s.push("Orientation", Value::Float(p[3]));
                    s
                })
                .collect(),
        );
    }
    m.file(&git, g.to_bytes().expect("bytes"));
}

#[test]
fn the_creature_stands_at_the_farthest_spawn_point_facing_its_bearing() {
    for order in [false, true] {
        let mut m = fixture(&Ute {
            max: 1,
            rec: 1,
            ..Ute::default()
        });
        let near = [9.0, 1.0, 0.75, 0.0];
        let far = [9.2, 1.2, 0.75, 1.0];
        set_spawn_points(&mut m, &if order { [far, near] } else { [near, far] });
        let mut w = loaded(&mut m, vec![step_in(pc())]);
        run(&mut w, 8);
        let rt = w.encounter_runtime(enc(&w)).expect("rt");
        let c = view_of(&w, rt.live[0]);
        assert_eq!((c.0.x_mm, c.0.y_mm), (9200, 1200), "order {order}");
        // Orientation 1.0 is a compass bearing: direction (sin, cos).
        let ccw = cotoroid_core::angle::bearing_to_facing(1.0).expect("facing");
        assert_eq!(c.1, cotoroid_core::encounter::spawn_facing(ccw));
        assert_ne!(c.1, ccw);
    }
}

#[test]
fn with_no_spawn_point_they_stand_at_the_encounter_position_counted() {
    let mut m = fixture(&Ute::default());
    set_spawn_points(&mut m, &[]);
    let mut w = loaded(&mut m, vec![step_in(pc())]);
    let ev = run(&mut w, 8);
    assert_eq!(made(&w, &ev).len(), 2);
    assert_eq!(stats(&w).no_spawn_point, 2, "one per creature placed");
    let rt = w.encounter_runtime(enc(&w)).expect("rt");
    let c = view_of(&w, rt.live[0]);
    assert_eq!((c.0.x_mm, c.0.y_mm), (9000, 1000));
    assert_eq!(c.1, Facing::default());
}

// ---- exhaustion and respawn -------------------------------------

#[test]
fn reset_respawns_on_the_clock_after_the_wave_is_gone() {
    let ute = Ute {
        max: 1,
        rec: 1,
        reset: true,
        reset_time: 1,
        respawns: 1,
        ..Ute::default()
    };
    let mut m = fixture(&ute);
    let kill = d("DestroyObject", vec![obj("SYN_GOB")]);
    let mut w = loaded(
        &mut m,
        vec![
            step_in(pc()),
            // Out and in while the wave lives: it is started.
            after(0.5, vec![step_out(pc())]),
            after(0.7, vec![step_in(pc())]),
            // The wave dies; the player leaves and comes back after the clock.
            after(1.0, vec![kill.clone(), step_out(pc())]),
            after(3.0, vec![step_in(pc())]),
            // Dead again, out, and back: out of respawns, still inactive.
            after(4.0, vec![kill, step_out(pc())]),
            after(6.0, vec![step_in(pc())]),
        ],
    );
    let ev = run(&mut w, 450);
    assert_eq!(made(&w, &ev).len(), 2, "the first wave and one respawn");
    let st = stats(&w);
    assert_eq!(st.groups, 2);
    assert_eq!(st.waves_exhausted, 2);
    assert_eq!(st.respawns, 1);
    assert!(st.not_ready >= 1, "a crossing while the wave lived: {st:?}");
    let rt = w.encounter_runtime(enc(&w)).expect("rt");
    assert_eq!((rt.groups_made, rt.current_spawns), (2, 1));
    assert!(rt.exhausted);
    assert!(
        rt.reset_at.is_some(),
        "the timer is armed but has no respawn left"
    );
    assert!(!active(&w), "an exhausted encounter is inactive");
}

#[test]
fn a_respawn_scans_a_player_standing_inside() {
    let ute = Ute {
        max: 1,
        rec: 1,
        reset: true,
        reset_time: 1,
        respawns: -1,
        ..Ute::default()
    };
    let mut m = fixture(&ute);
    let mut w = loaded(
        &mut m,
        vec![
            step_in(pc()),
            after(0.5, vec![d("DestroyObject", vec![obj("SYN_GOB")])]),
        ],
    );
    let ev = run(&mut w, 40);
    assert_eq!(made(&w, &ev).len(), 1);
    let rt = w.encounter_runtime(enc(&w)).expect("rt");
    assert!(rt.exhausted && rt.reset_at.is_some());
    assert!(!active(&w));
    // One second of world time later the wave comes back without a crossing.
    let ev = run(&mut w, 70);
    assert_eq!(
        made(&w, &ev).len(),
        1,
        "the respawn admits the player inside"
    );
    let rt = w.encounter_runtime(enc(&w)).expect("rt");
    assert_eq!(rt.current_spawns, 1);
    assert!(rt.started && active(&w));
    assert_eq!(rt.spawn_pool, 0, "the pools are cleared after a respawn");
    assert_eq!(stats(&w).rescans, 1);
}

#[test]
fn on_exhausted_runs_and_heartbeats_stop_while_inactive() {
    let mut m = fixture(&Ute {
        max: 1,
        rec: 1,
        ..Ute::default()
    });
    m.script("t_exh", vec![set_local(4, E::I(1))]);
    m.script("t_hb", vec![set_local(5, E::I(1))]);
    // `OnUserDefined` names it too, so it is among the loaded programs.
    m.hook("syn_e.ute", "OnExhausted", "t_exh");
    m.hook("syn_e.ute", "OnUserDefined", "t_exh");
    m.hook("syn_e.ute", "OnHeartbeat", "t_hb");
    let mut w = loaded(
        &mut m,
        vec![
            step_in(pc()),
            after(0.5, vec![d("DestroyObject", vec![obj("SYN_GOB")])]),
        ],
    );
    run(&mut w, 60);
    assert_eq!(local(&w, 4), 1, "OnExhausted ran");
    assert_eq!(stats(&w).on_exhausted_ran, 1);
    assert!(!active(&w));
    // Reset 0: inactive for good; no heartbeat ran (the first is at 6 s).
    run(&mut w, 800);
    assert_eq!(local(&w, 5), 0, "no heartbeat while inactive");
}

#[test]
fn the_six_routines_read_and_write_the_counters() {
    let mut m = fixture(&Ute {
        respawns: 3,
        ..Ute::default()
    });
    let mut w = loaded(
        &mut m,
        vec![
            set_local(0, call("GetEncounterSpawnsMax", vec![obj("SYN_ENC")])),
            set_local(1, call("GetEncounterSpawnsCurrent", vec![obj("SYN_ENC")])),
            set_local(2, call("GetEncounterDifficulty", vec![obj("SYN_ENC")])),
            d("SetEncounterSpawnsMax", vec![E::I(7), obj("SYN_ENC")]),
            d("SetEncounterSpawnsCurrent", vec![E::I(5), obj("SYN_ENC")]),
            d("SetEncounterDifficulty", vec![E::I(0), obj("SYN_ENC")]),
            set_local(3, call("GetEncounterSpawnsMax", vec![obj("SYN_ENC")])),
            set_local(4, call("GetEncounterSpawnsCurrent", vec![obj("SYN_ENC")])),
            set_local(5, call("GetEncounterDifficulty", vec![obj("SYN_ENC")])),
            // Not an encounter: 0.
            set_local(6, call("GetEncounterSpawnsMax", vec![obj("SYN_WP")])),
        ],
    );
    run(&mut w, 3);
    let n: Vec<i8> = (0..7u8).map(|i| local(&w, i)).collect();
    assert_eq!(n, vec![3, 0, 1, 7, 5, 0, 0]);
    let rt = w.encounter_runtime(enc(&w)).expect("rt");
    assert_eq!(rt.spawns_max, Some(7));
    assert_eq!(rt.current_spawns, 5);
}

#[test]
fn an_encounter_runs_its_user_defined_script_with_the_event_number() {
    let mut m = fixture(&Ute::default());
    m.script(
        "t_ud",
        vec![set_local(6, call("GetUserDefinedEventNumber", vec![]))],
    );
    m.hook("syn_e.ute", "OnUserDefined", "t_ud");
    let mut w = loaded(
        &mut m,
        vec![d(
            "SignalEvent",
            vec![obj("SYN_ENC"), call("EventUserDefined", vec![E::I(42)])],
        )],
    );
    run(&mut w, 3);
    assert_eq!(local(&w, 6), 42, "the script reads the event's number");
}

// ---- determinism and saves ---------------------------------------------------

fn many_rows() -> Vec<Struct> {
    vec![
        row("syn_gob", 0.5, false),
        row("syn_big", 0.5, false),
        row("syn_gob", 0.5, true),
        row("syn_big", 0.5, true),
    ]
}

#[test]
fn the_same_seed_gives_the_same_creatures_and_another_can_differ() {
    let ute = Ute {
        rows: many_rows(),
        max: 6,
        rec: 4,
        ..Ute::default()
    };
    let list = |seed: u64| {
        let mut m = fixture(&ute);
        m.script("t_enc", vec![step_in(pc())]);
        m.on_module_load("t_enc");
        let cfg = ScriptConfig {
            mode: ScriptMode::Strict,
            ..ScriptConfig::default()
        };
        let mut w = m.load_seeded(cfg, seed).world;
        let ev = run(&mut w, 12);
        made(&w, &ev)
    };
    let a = list(11);
    assert_eq!(a.len(), 4);
    assert_eq!(a, list(11), "a replay gives the same creatures");
    assert!(
        (12..40).any(|s| list(s) != a),
        "the choice follows the seed"
    );
}

fn info() -> SaveInfo {
    SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    }
}

fn bytes_of(w: &World) -> Vec<u8> {
    save_world(w, &info())
        .expect("saves")
        .to_bytes()
        .expect("writes")
}

fn restore(m: &TestModule, bytes: &[u8]) -> World {
    let save = NativeSave::parse(bytes).expect("parses");
    let mut manager = m.manager();
    restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .expect("restores")
    .world
}

fn contains(hay: &[u8], needle: &str) -> bool {
    // ADR-0060: the file stores a zstd frame; search the payload.
    let payload = NativeSave::parse(hay).map_or_else(|_| hay.to_vec(), |s| s.payload);
    let hay = &payload[..];
    let n = needle.as_bytes();
    hay.windows(n.len()).any(|w| w == n)
}

fn cmd(id: u64, command: CoreCommand) -> cotoroid_core::Command {
    cotoroid_core::Command::new(cotoroid_core::CommandId(id), command)
}

#[test]
fn a_save_mid_wave_restores_and_runs_on_identically() {
    let ute = Ute {
        rows: many_rows(),
        max: 3,
        rec: 3,
        reset: true,
        reset_time: 1,
        respawns: -1,
        ..Ute::default()
    };
    let mut m = fixture(&ute);
    let mut w = loaded(&mut m, vec![step_in(pc())]);
    // Step until the first creature stands and the rest still wait.
    let mut first = Vec::new();
    for _ in 0..20 {
        first.extend(run(&mut w, 1));
        if w.encounter_runtime(enc(&w))
            .is_some_and(|rt| !rt.live.is_empty() && !rt.queue.is_empty())
        {
            break;
        }
    }
    let rt = w.encounter_runtime(enc(&w)).expect("rt").clone();
    assert_eq!((rt.live.len(), rt.queue.len()), (1, 2), "mid-wave");
    let bytes = bytes_of(&w);
    for n in [
        "groups_made",
        "queue",
        "spawn_pool_active",
        "last_entered",
        "started",
    ] {
        assert!(contains(&bytes, n), "{n} is saved");
    }

    let mut r = restore(&m, &bytes);
    assert_eq!(
        without_debug(&bytes_of(&r)),
        without_debug(&bytes),
        "the restored world re-encodes the same"
    );
    let e = enc(&r);
    assert_eq!(r.encounter_runtime(e), w.encounter_runtime(e));
    // The stats are diagnostics, kept in the debug section (ADR-0059), not
    // carried into the restored world.
    for id in &rt.live {
        assert_eq!(
            r.descriptor_of(*id).and_then(|d| d.template.clone()),
            w.descriptor_of(*id).and_then(|d| d.template.clone()),
            "the descriptor of a spawned creature is rebuilt"
        );
    }
    // Both run on with the same events and hash.
    let (e1, e2) = (run(&mut w, 120), run(&mut r, 120));
    assert_eq!(e1, e2, "the same events after the restore");
    assert_eq!(made(&w, &e1).len(), 2, "the queue drains after the restore");
    assert_eq!(
        snapshot_hash(&w).expect("hash"),
        snapshot_hash(&r).expect("hash")
    );
}

#[test]
fn a_world_whose_encounters_never_acted_saves_none_of_it() {
    let mut m = fixture(&Ute::default());
    let mut w = loaded(&mut m, vec![d("PrintString", vec![scripts_common::s("x")])]);
    run(&mut w, 30);
    let bytes = bytes_of(&w);
    for n in ["groups_made", "encounter_stats", "encounters", "rescan"] {
        assert!(!contains(&bytes, n), "{n} is saved by an idle world");
    }
    assert_eq!(
        without_debug(&bytes_of(&restore(&m, &bytes))),
        without_debug(&bytes)
    );
}

/// The position and facing of an entity.
fn view_of(w: &World, id: EntityId) -> (Position, Facing) {
    let snap = w.snapshot();
    let e = snap
        .entities
        .iter()
        .find(|e| e.id == id)
        .expect("in the snapshot");
    (e.position, e.facing)
}

#[test]
fn set_encounter_difficulty_changes_the_row_used() {
    let ute = Ute {
        rows: vec![row("syn_big", 30.0, false), row("syn_gob", 1.0, false)],
        max: 1,
        rec: 1,
        difficulty: 0,
        ..Ute::default()
    };
    let picks = |raise: bool| {
        let mut m = fixture(&ute);
        let mut body = Vec::new();
        if raise {
            body.push(d("SetEncounterDifficulty", vec![E::I(2), obj("SYN_ENC")]));
        }
        body.push(step_in(pc()));
        let mut w = loaded(&mut m, body);
        let ev = run(&mut w, 8);
        made(&w, &ev)
    };
    assert_eq!(picks(false), ["syn_gob"]);
    assert_eq!(picks(true), ["syn_big"]);
}

#[test]
fn a_spawned_creature_runs_its_spawn_script_and_brings_its_items() {
    let mut m = fixture(&Ute {
        max: 1,
        rec: 1,
        ..Ute::default()
    });
    // The hook is named only by the encounter's creature.
    m.script(
        "t_spawn",
        vec![set_local(
            7,
            call("GetIsEncounterCreature", vec![E::SelfObj]),
        )],
    );
    m.hook("syn_gob.utc", "ScriptSpawn", "t_spawn");
    m.file(
        "baseitems.2da",
        twoda(
            &["label", "equipableslots", "stacking", "rangedweapon"],
            &[&["syn_row", "0", "1", "0"]],
        ),
    );
    let mut loot = cotoroid_formats::gff::Gff::new(cotoroid_formats::gff::FileType(*b"UTI "));
    loot.root
        .push("TemplateResRef", Value::ResRef(ResRef::new("syn_loot")));
    loot.root.push("BaseItem", Value::Int(0));
    loot.root
        .push("Tag", Value::ExoString("SYN_LOOT".to_owned()));
    m.file("syn_loot.uti", loot.to_bytes().expect("uti"));
    let mut entry = Struct::new(0);
    entry.push("InventoryRes", Value::ResRef(ResRef::new("syn_loot")));
    entry.push("Dropable", Value::Byte(1));
    m.set("syn_gob.utc", "ItemList", Value::List(vec![entry]));

    let mut w = loaded(&mut m, vec![step_in(pc())]);
    assert!(
        !bytes_of(&w).windows(8).any(|x| x == b"syn_loot"),
        "not named before the creature exists"
    );
    run(&mut w, 10);
    assert_eq!(local(&w, 7), 1, "OnSpawn saw an encounter creature");
    assert!(
        w.items()
            .iter()
            .any(|(_, i)| i.template.as_deref() == Some("syn_loot")),
        "the creature carries its item"
    );
    // The template joined the world: a save names it, a restore reads it.
    let bytes = bytes_of(&w);
    assert!(contains(&bytes, "syn_loot"));
    assert_eq!(
        without_debug(&bytes_of(&restore(&m, &bytes))),
        without_debug(&bytes)
    );
}
