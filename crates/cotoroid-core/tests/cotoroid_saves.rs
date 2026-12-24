// SPDX-License-Identifier: GPL-3.0-or-later

//! Cotoroid saves (ADR-0031): the invariant on synthetic worlds with every
//! kind of state, header refusals, malformed input and the determinism of
//! the encoding. The invariant: a world saved at tick N and restored gives,
//! for the same commands, the same events and snapshot at every tick after
//! N as the world that was never saved. Nothing here comes from game
//! content.

use crate::combat_common;
use crate::control_common;
use crate::dialogue_common;
use crate::interact_common;
use crate::items_common;
use crate::party_common;
use crate::perception_common;
use crate::scripts_common;
use crate::use_common;

use std::collections::{BTreeMap, BTreeSet};

use cotoroid_core::interact::Act;
use cotoroid_core::script::{Action, Job, ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_core::world_save::run::{RunPlan, run_resumable};
use cotoroid_core::world_save::without_debug;
use cotoroid_core::world_save::{
    DriverState, RestoreContext, RestoreError, SaveInfo, restore_world, save_world, snapshot_hash,
};
use cotoroid_core::{
    DialoguePlan, LoadOptions, Locomotion, MoveCause, PlayerSpec, ScheduledCommand, World,
    determinism_hash, load_module_with_player, number_commands, synthetic_script,
};
use cotoroid_formats::gff::{Gff, Value};
use cotoroid_protocol::{Command, CommandId, CoreCommand, PROTOCOL_VERSION, Position, QueueMode};
use cotoroid_resources::ResourceManager;
use cotoroid_save::native::NativeSave;
use proptest::prelude::*;

use scripts_common::{E, St, TestModule, act, call, d, s, tag};

const PROFILE: &str = "synthetic";

fn info() -> SaveInfo {
    SaveInfo {
        profile: PROFILE.into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    }
}

fn empty_manager() -> ResourceManager {
    ResourceManager::from_layers(BTreeMap::new()).expect("an empty stack")
}

/// The save's bytes; a second save of the same world gives the same bytes.
fn save_bytes(world: &World, info: &SaveInfo) -> Vec<u8> {
    let bytes = save_world(world, info)
        .expect("saves")
        .to_bytes()
        .expect("writes");
    let again = save_world(world, info)
        .expect("saves")
        .to_bytes()
        .expect("writes");
    assert_eq!(bytes, again, "the encoding is deterministic");
    bytes
}

fn restore_bytes(
    bytes: &[u8],
    manager: &mut ResourceManager,
) -> Result<(World, Option<DriverState>), RestoreError> {
    let save = NativeSave::parse(bytes).expect("parses");
    let restored = restore_world(
        &save,
        RestoreContext {
            manager,
            profile: PROFILE,
            talk: None,
            module_source: None,
        },
    )?;
    Ok((restored.world, restored.driver))
}

/// What kinds of state a world holds now (the invariant must be shown with
/// each of them live at a save).
fn kinds(world: &World) -> BTreeSet<&'static str> {
    let mut out = BTreeSet::new();
    let snapshot = world.snapshot();
    if snapshot.presentation.music.battle_music_active {
        out.insert("battle_music");
    }
    if snapshot.dialogue.is_some() {
        out.insert("conversation");
    }
    if let Some(s) = world.scripts() {
        for job in s.queue.values() {
            match job {
                Job::Continuation { .. } => {
                    out.insert("continuation");
                }
                Job::Heartbeat { .. } => {
                    out.insert("heartbeat");
                }
                _ => {}
            }
        }
        for o in s.objects.values() {
            for q in &o.actions {
                match &q.action {
                    Action::DoCommand(_) => {
                        out.insert("continuation");
                    }
                    Action::Attack(a) if a.round.is_some() => {
                        out.insert("combat_round");
                    }
                    Action::Cast(c) if c.round.is_some() => {
                        out.insert("cast");
                    }
                    _ => {}
                }
                match &q.action {
                    Action::Cast(c) if c.item.is_some() => {
                        out.insert("item_cast");
                    }
                    Action::Interact(i) if i.act == Act::Security => {
                        out.insert("security");
                    }
                    Action::MoveTo {
                        force_ticks_left: Some(_),
                        ..
                    } => {
                        out.insert("forced_move");
                    }
                    Action::MoveAway { .. } => {
                        out.insert("move_away");
                    }
                    Action::RandomWalk(rw) if rw.target.is_some() => {
                        out.insert("random_walk_leg");
                    }
                    Action::RandomWalk(rw) if rw.pause_left > 0 => {
                        out.insert("random_walk_pause");
                    }
                    _ => {}
                }
            }
        }
    }
    if world.party_screen_open() {
        out.insert("party_screen");
    }
    if world.galaxy_map_open() {
        out.insert("galaxy_map");
    }
    if !world.created_objects().is_empty() {
        out.insert("created_object");
    }
    let ids: Vec<_> = world.snapshot().entities.iter().map(|e| e.id).collect();
    for id in ids {
        if world.effects_of(id).iter().any(|e| e.expires.is_some()) {
            out.insert("timed_effect");
        }
        if matches!(
            world.locomotion(id),
            Some(Locomotion::Path {
                cause: MoveCause::Follow,
                ..
            })
        ) {
            out.insert("follower");
        }
    }
    out
}

/// A world, the commands of each tick, and where it saves.
struct Case<'a> {
    name: &'a str,
    manager: &'a dyn Fn() -> ResourceManager,
    world: World,
    script: &'a dyn Fn(u64) -> Vec<Command>,
    end: u64,
    saves: Vec<u64>,
}

/// Runs the case without saving, then saves at every save tick, restores
/// and compares every following tick's events and snapshot. They are compared
/// as they are, not by `determinism_hash`: that is stricter, and encoding them
/// took longer than the steps.
/// Returns the kinds of state live at the saves.
fn check(case: Case<'_>) -> BTreeSet<&'static str> {
    let mut world = case.world.clone();
    let mut ticks = BTreeMap::new();
    let mut at: BTreeMap<u64, World> = BTreeMap::new();
    let mut seen = BTreeSet::new();
    for t in world.tick().0 + 1..=case.end {
        if case.saves.contains(&(t - 1)) {
            seen.extend(kinds(&world));
            at.insert(t - 1, world.clone());
        }
        ticks.insert(t, world.step(&(case.script)(t)));
    }
    for (n, saved) in at {
        let bytes = save_bytes(&saved, &info());
        let (mut restored, _) = restore_bytes(&bytes, &mut (case.manager)()).unwrap_or_else(|e| {
            panic!("{}: the save at {n} restores: {e}", case.name);
        });
        assert_eq!(restored.tick().0, n);
        assert_eq!(restored.snapshot(), saved.snapshot());
        for t in n + 1..=case.end {
            let (events, snapshot) = restored.step(&(case.script)(t));
            let (first_events, first_snapshot) = &ticks[&t];
            assert_eq!(
                &events, first_events,
                "{}: saved at {n}, the events of tick {t} differ",
                case.name
            );
            assert_eq!(
                &snapshot, first_snapshot,
                "{}: saved at {n}, the snapshot of tick {t} differs",
                case.name
            );
        }
    }
    seen
}

// ---- the synthetic world (no module) -------------------------------------------------

#[test]
fn the_synthetic_world_resumes_exactly() {
    let seen = check(Case {
        name: "synthetic",
        manager: &empty_manager,
        world: World::synthetic(7),
        script: &synthetic_script,
        end: 1_300,
        saves: (0..1_300).step_by(97).collect(),
    });
    assert!(seen.is_empty());
}

#[test]
fn a_save_in_the_middle_of_the_start_up_ramp_resumes_exactly() {
    // The wandering entity of the synthetic world starts to move at tick 1
    // and its speed rises over `START_UP_RAMP_TICKS` ticks (ADR-0015
    // amendment 6): the ramp counter is saved world state, and a save taken
    // on every tick of the ramp resumes with the same steps.
    let ramp = cotoroid_core::START_UP_RAMP_TICKS;
    let seen = check(Case {
        name: "start-up ramp",
        manager: &empty_manager,
        world: World::synthetic(3),
        script: &synthetic_script,
        end: 40,
        saves: (0..u64::from(ramp) + 3).collect(),
    });
    assert!(seen.is_empty());
}

// ---- scripts, continuations, a cast, a timed effect and combat rounds -------------

/// Spell 0 of the powers fixture: hostile, 5 points, 90 ticks.
fn spells_2da() -> Vec<u8> {
    cotoroid_rules::testing::table(
        &[
            "label",
            "name",
            "forcepoints",
            "masterspell",
            "usertype",
            "iconresref",
            "category",
            "maxcr",
            "range",
            "impactscript",
            "conjtime",
            "casttime",
            "catchtime",
            "conjanim",
            "hostilesetting",
        ],
        &[&[
            // A 1,000 ms conjuration (60 ticks): the cast is paid and takes
            // effect after the tick-50 saves.
            "Zap", "50", "5", "****", "1", "ip0", "0x1101", "3", "M", "syn_imp", "1000", "500", "0",
            "hand", "1",
        ]],
    )
    .to_binary()
    .expect("2da")
}

/// The impact script: 3 damage, an attack penalty for 6 s, and a
/// `DelayCommand` continuation that writes a global.
fn impact_script() -> Vec<St> {
    let target = || call("GetSpellTargetObject", vec![]);
    vec![
        d(
            "ApplyEffectToObject",
            vec![
                E::I(0),
                call("EffectDamage", vec![E::I(3)]),
                target(),
                E::F(0.0),
            ],
        ),
        d(
            "ApplyEffectToObject",
            vec![
                E::I(1),
                call("EffectAttackDecrease", vec![E::I(1), E::I(0)]),
                target(),
                E::F(6.0),
            ],
        ),
        d(
            "DelayCommand",
            vec![
                E::F(2.5),
                act(vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(9)])]),
            ],
        ),
    ]
}

/// The combat module with spell 0, a module-load script that makes the
/// player cast it at the creature and queues a 4 s continuation, and a
/// creature heartbeat.
fn powers_module() -> TestModule {
    let mut m = combat_common::module();
    m.file("spells.2da", spells_2da());
    m.script("syn_imp", impact_script());
    m.script(
        "syn_sv_load",
        vec![
            d(
                "AssignCommand",
                vec![
                    call("GetFirstPC", vec![]),
                    act(vec![d(
                        "ActionCastSpellAtObject",
                        vec![
                            E::I(0),
                            tag("SYN_CREATURE"),
                            E::I(0),
                            E::I(0),
                            E::I(0),
                            E::I(0),
                            E::I(0),
                        ],
                    )]),
                ],
            ),
            d(
                "DelayCommand",
                vec![
                    E::F(4.0),
                    act(vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(4)])]),
                ],
            ),
        ],
    );
    m.on_module_load("syn_sv_load");
    m.script(
        "syn_sv_beat",
        vec![d(
            "SetGlobalBoolean",
            vec![s("syn_flag"), call("Random", vec![E::I(2)])],
        )],
    );
    m.hook("syn_c.utc", "ScriptHeartbeat", "syn_sv_beat");
    m
}

fn powers_world(m: &TestModule, seed: u64) -> World {
    let spec = PlayerSpec {
        classes: vec!["beta:2".parse().expect("class")],
        appearance: Some(0),
        ..PlayerSpec::default()
    }
    .with_force(vec![0], 20);
    load_module_with_player(
        &m.manager(),
        SYNTHETIC_MODULE,
        seed,
        &LoadOptions {
            scripts: ScriptConfig {
                mode: ScriptMode::Strict,
                ..ScriptConfig::default()
            },
        },
        &spec,
    )
    .expect("loads")
    .world
}

/// The player attacks the creature at tick 200 and walks away at 700.
fn fight_script(t: u64) -> Vec<Command> {
    match t {
        200 => vec![combat_common::cmd(
            1,
            combat_common::attack(combat_common::creature(), QueueMode::Replace),
        )],
        700 => vec![Command::new(
            CommandId(2),
            CoreCommand::MoveIntent {
                entity: combat_common::player(),
                target: Position::new(1_000, 2_500, 0),
            },
        )],
        _ => Vec::new(),
    }
}

#[test]
fn a_cast_a_timed_effect_continuations_and_combat_rounds_resume_exactly() {
    let m = powers_module();
    let manager = || m.manager();
    let world = powers_world(&m, 3);
    let seen = check(Case {
        name: "powers and combat",
        manager: &manager,
        world,
        script: &fight_script,
        end: 900,
        saves: (0..900).step_by(23).collect(),
    });
    for kind in [
        "cast",
        "timed_effect",
        "continuation",
        "combat_round",
        "battle_music",
        "heartbeat",
    ] {
        assert!(seen.contains(kind), "no save with a live {kind}: {seen:?}");
    }
}

#[test]
fn another_seed_gives_another_run_and_it_resumes_too() {
    let m = powers_module();
    let manager = || m.manager();
    let a = powers_world(&m, 3);
    let b = powers_world(&m, 11);
    assert_ne!(save_bytes(&a, &info()), save_bytes(&b, &info()));
    check(Case {
        name: "seed 11",
        manager: &manager,
        world: b,
        script: &fight_script,
        end: 500,
        saves: vec![1, 150, 260, 333],
    });
}

#[test]
fn a_random_walk_in_a_leg_and_in_a_pause_resumes_exactly() {
    // `ActionRandomWalk` (ADR-0012 amendment 11): the queued stroll (its leg
    // or its pause) and the walk stream's position are saved world state; a
    // save on every 29th tick, mid-leg or mid-pause, continues with the
    // very steps of the uninterrupted run (restore also re-encodes the
    // payload and compares the bytes).
    let mut m = perception_common::module();
    m.script(
        "syn_walk",
        vec![d(
            "AssignCommand",
            vec![
                call("GetObjectByTag", vec![s("SYN_CREATURE")]),
                act(vec![d("ActionRandomWalk", vec![])]),
            ],
        )],
    );
    m.on_module_load("syn_walk");
    let world = m.load(ScriptMode::Strict).world;
    let manager = || m.manager();
    let seen = check(Case {
        name: "random walk",
        manager: &manager,
        world,
        script: &|_| Vec::new(),
        end: 1_200,
        saves: (0..1_200).step_by(29).collect(),
    });
    for kind in ["random_walk_leg", "random_walk_pause"] {
        assert!(seen.contains(kind), "no save with a live {kind}: {seen:?}");
    }
}

#[test]
fn a_floor_item_taken_by_the_player_resumes_exactly() {
    // `CreateItemOnFloor` (ADR-0025 amendment 5): the container, its item
    // and the floor record are saved world state; the container is opened at
    // tick 4 and emptied at tick 200, and a save on either side of both
    // continues with the very steps of the uninterrupted run.
    let mut m = items_common::items_module();
    m.script(
        "syn_floor",
        vec![d(
            "CreateItemOnFloor",
            vec![
                s("syn_great"),
                call("GetLocation", vec![call("GetFirstPC", vec![])]),
                E::I(1),
            ],
        )],
    );
    m.on_module_load("syn_floor");
    let mut world = m.load(ScriptMode::Strict).world;
    for _ in 0..3 {
        world.step(&[]);
    }
    let floor = world.created_objects()[0].id;
    assert!(world.is_floor_item(floor));
    let item = world.inventory_view(floor)[0].item;
    let player = interact_common::player();
    let script = move |t: u64| -> Vec<Command> {
        match t {
            4 => vec![interact_common::cmd(
                1,
                interact_common::interact(floor, QueueMode::Replace),
            )],
            200 => vec![interact_common::cmd(
                2,
                CoreCommand::TakeItem {
                    actor: player,
                    container: floor,
                    item,
                },
            )],
            _ => Vec::new(),
        }
    };
    // The uninterrupted run empties and removes the container.
    let mut probe = world.clone();
    for t in 4..=260 {
        probe.step(&script(t));
    }
    assert!(!probe.contains(floor), "the taken floor item is gone");
    let manager = || m.manager();
    check(Case {
        name: "floor item",
        manager: &manager,
        world,
        script: &script,
        end: 260,
        saves: vec![3, 4, 40, 100, 199, 200, 201, 230],
    });
}

#[test]
fn a_save_lists_its_items_with_their_holders() {
    // `saves cotoroid inspect --items`: every item, its template, units,
    // holder and tag, read from the file alone.
    let mut m = items_common::items_module();
    m.script(
        "syn_floor",
        vec![d(
            "CreateItemOnFloor",
            vec![
                s("syn_great"),
                call("GetLocation", vec![call("GetFirstPC", vec![])]),
                E::I(1),
            ],
        )],
    );
    m.on_module_load("syn_floor");
    let mut world = m.load(ScriptMode::Strict).world;
    for _ in 0..3 {
        world.step(&[]);
    }
    let floor = world.created_objects()[0].id;
    let bytes = save_bytes(&world, &info());
    let save = NativeSave::parse(&bytes).expect("parses");
    let lines = cotoroid_core::world_save::save_items(&save).expect("decodes");
    assert_eq!(lines.len(), world.items().iter().count());
    let on_floor: Vec<_> = lines.iter().filter(|l| l.holder == floor.index).collect();
    assert_eq!(on_floor.len(), 1);
    let line = on_floor[0];
    assert_eq!(
        (line.module.as_str(), line.template.as_str(), line.stack),
        ("", "syn_great", 1)
    );
    assert_eq!((line.slot, line.player), (None, false));
    assert!(line.upgrades.is_empty());
}

// ---- a conversation, with the reply driver in the save ------------------------------

#[test]
fn a_conversation_and_the_reply_driver_resume_exactly() {
    let m = dialogue_common::module_with(&dialogue_common::two_step());
    let world = dialogue_common::load(&m).world;
    let plan = DialoguePlan { choices: vec![0] };
    let script: Vec<ScheduledCommand> = Vec::new();
    let end = 400;
    let run = RunPlan {
        script: &script,
        end_tick: end,
        plan: Some(&plan),
        forced: &[],
        tick_hashes: true,
    };
    let mut saved: Vec<(u64, Vec<u8>, BTreeSet<&'static str>)> = Vec::new();
    let full = run_resumable::<cotoroid_core::CoreError>(
        world,
        run,
        DriverState::starting_at(1),
        &mut |tick, w, driver| {
            if tick % 3 == 0 {
                let bytes = save_bytes(
                    w,
                    &SaveInfo {
                        driver: Some(driver.clone()),
                        ..info()
                    },
                );
                saved.push((tick, bytes, kinds(w)));
            }
            Ok(())
        },
    )
    .expect("runs");
    assert!(!full.replies.is_empty(), "the plan answered a prompt");
    let live: BTreeSet<&str> = saved.iter().flat_map(|(_, _, k)| k.clone()).collect();
    assert!(live.contains("conversation"), "{live:?}");
    let answered_before: Vec<u64> = full.replies.iter().map(|r| r.tick).collect();
    let mut resumed_after_a_reply = false;
    for (n, bytes, _) in &saved {
        let (world, driver) = restore_bytes(bytes, &mut m.manager()).expect("restores");
        let driver = driver.expect("the driver was saved");
        resumed_after_a_reply |= answered_before.iter().any(|t| t <= n);
        let part =
            run_resumable::<cotoroid_core::CoreError>(world, run, driver, &mut |_, _, _| Ok(()))
                .expect("runs");
        let tail: Vec<&String> = full
            .ticks
            .iter()
            .filter(|t| t.tick > *n)
            .map(|t| &t.snapshot_hash)
            .collect();
        let again: Vec<&String> = part.ticks.iter().map(|t| &t.snapshot_hash).collect();
        assert_eq!(tail, again, "saved at {n}: the snapshots differ");
        assert_eq!(
            part.report.hash,
            full.tail_hash(*n).expect("hash"),
            "saved at {n}: the events differ"
        );
        assert_eq!(part.snapshot_chain(*n), full.snapshot_chain(*n));
    }
    assert!(resumed_after_a_reply);
}

// ---- a party member following the leader --------------------------------------------

#[test]
fn a_following_party_member_resumes_exactly() {
    let mut m = party_common::module();
    m.script(
        "pa_sv",
        vec![d(
            "AddPartyMember",
            vec![E::I(2), party_common::obj(party_common::D.0)],
        )],
    )
    .on_module_load("pa_sv");
    let manager = || m.manager();
    let world = party_common::load(&m);
    let walk = |t: u64| match t {
        5 => vec![Command::new(
            CommandId(1),
            CoreCommand::MoveIntent {
                entity: party_common::player(),
                target: Position::new(5_500, 3_500, 0),
            },
        )],
        _ => Vec::new(),
    };
    let seen = check(Case {
        name: "party",
        manager: &manager,
        world,
        script: &walk,
        end: 500,
        saves: (0..500).step_by(17).collect(),
    });
    assert!(seen.contains("follower"), "{seen:?}");
}

// ---- the invariant notices lost state ----------------------------------------------

#[test]
fn a_restored_world_that_lost_state_is_noticed() {
    // The comparison sees every tick: a restored world whose combat dice
    // were not where the save left them parts from the uninterrupted run.
    let m = powers_module();
    let mut a = powers_world(&m, 3);
    for t in 1..=300 {
        a.step(&fight_script(t));
    }
    assert!(kinds(&a).contains("combat_round"));
    let bytes = save_bytes(&a, &info());
    let (restored, _) = restore_bytes(&bytes, &mut m.manager()).expect("restores");
    let tick_hash = |w: &mut World, t: u64| {
        let (e, s) = w.step(&fight_script(t));
        determinism_hash(&e, &s).expect("hash")
    };
    let (mut x, mut y) = (a.clone(), restored.clone());
    for t in 301..=600 {
        assert_eq!(
            tick_hash(&mut x, t),
            tick_hash(&mut y, t),
            "faithful at {t}"
        );
    }
    let (mut x, mut z) = (a, restored);
    z.force_combat_rolls(&[1, 1, 1, 1]);
    let differs = (301..=600).any(|t| tick_hash(&mut x, t) != tick_hash(&mut z, t));
    assert!(differs, "a lost dice position is noticed");
}

// ---- header refusals -----------------------------------------------------------------

fn powers_save_at(tick: u64) -> (TestModule, Vec<u8>) {
    let m = powers_module();
    let mut w = powers_world(&m, 3);
    for t in 1..=tick {
        w.step(&fight_script(t));
    }
    let bytes = save_bytes(&w, &info());
    (m, bytes)
}

/// The phase marks of a restore (`restore_world_observed`) change nothing it
/// returns, and they mark every world and the restore's own phases in order.
#[test]
fn an_observed_restore_marks_its_phases_and_restores_the_same_world() {
    use cotoroid_core::world_save::{RestoreMode, RestorePhases, restore_world_observed};

    #[derive(Default)]
    struct Seen {
        phases: Vec<&'static str>,
        worlds: usize,
        parts: Vec<(usize, usize)>,
    }
    impl RestorePhases for Seen {
        fn mark(&mut self, phase: &'static str) {
            self.phases.push(phase);
        }
        fn world(&mut self, _module: Option<&str>) {
            self.worlds += 1;
        }
        fn part(&mut self, done: usize, total: usize) {
            self.parts.push((done, total));
        }
    }

    let (m, bytes) = powers_save_at(60);
    let save = NativeSave::parse(&bytes).expect("parses");
    let mut manager = m.manager();
    let plain = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: PROFILE,
            talk: None,
            module_source: None,
        },
    )
    .expect("restores");
    let mut manager = m.manager();
    let mut seen = Seen::default();
    let observed = restore_world_observed(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: PROFILE,
            talk: None,
            module_source: None,
        },
        RestoreMode::Exact,
        &mut seen,
    )
    .expect("restores");
    assert_eq!(
        snapshot_hash(&plain.world).expect("hashes"),
        snapshot_hash(&observed.world).expect("hashes")
    );
    assert_eq!(plain.header, observed.header);
    assert_eq!(seen.worlds, 1, "one world in this save");
    let scripts = seen.parts.len();
    assert!(scripts > 0, "the world's scripts are counted");
    assert!(
        seen.parts
            .iter()
            .enumerate()
            .all(|(i, p)| *p == (i, scripts)),
        "each script once, in order: {:?}",
        seen.parts
    );
    let at = |p: &str| {
        seen.phases
            .iter()
            .position(|q| *q == p)
            .unwrap_or_else(|| panic!("no `{p}` mark in {:?}", seen.phases))
    };
    assert!(at("decode") < at("programs"));
    assert!(at("programs") < at("geometry"));
    assert!(at("geometry") < at("manifest"));
    assert!(at("snapshot hash") < at("re-encode check"));
    assert_eq!(seen.phases.last(), Some(&"finish"));
}

#[test]
fn a_save_from_another_profile_or_schema_is_refused() {
    let (m, bytes) = powers_save_at(50);
    let save = NativeSave::parse(&bytes).expect("parses");
    assert_eq!(save.header.profile, PROFILE);
    assert_eq!(save.header.tick, 50);
    assert_eq!(save.header.module, SYNTHETIC_MODULE);
    assert_eq!(save.header.protocol_version, PROTOCOL_VERSION);
    assert_eq!(save.header.content_fingerprint.len(), 64);
    let mut manager = m.manager();
    let err = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "k1-vanilla",
            talk: None,
            module_source: None,
        },
    )
    .expect_err("another profile");
    assert_eq!(err.code(), "profile");
    assert!(err.to_string().contains("`synthetic`"), "{err}");

    let mut other = save.clone();
    other.header.schema_version = cotoroid_core::world_save::SAVE_SCHEMA_VERSION + 1;
    let rewritten = NativeSave::new(other.header.clone(), other.payload.clone())
        .to_bytes()
        .expect("writes");
    let err = restore_bytes(&rewritten, &mut m.manager()).expect_err("another schema");
    assert_eq!(
        err.code(),
        format!(
            "schema:{}",
            cotoroid_core::world_save::SAVE_SCHEMA_VERSION + 1
        )
    );
}

#[test]
fn a_save_from_other_content_is_refused_with_the_resource_named() {
    let (_, bytes) = powers_save_at(50);
    // A changed impact script.
    let mut changed = powers_module();
    changed.script(
        "syn_imp",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(1)])],
    );
    let err = restore_bytes(&bytes, &mut changed.manager()).expect_err("changed script");
    assert_eq!(err.code(), "content:program");
    assert!(err.to_string().contains("syn_imp"), "{err}");
    // Another nwscript.nss.
    let mut other_nss = powers_module();
    let mut nss = other_nss.current("nwscript.nss").expect("nss");
    nss.extend_from_slice(b"\nint SYN_EXTRA_CONSTANT = 1;\n");
    other_nss.file("nwscript.nss", nss);
    let err = restore_bytes(&bytes, &mut other_nss.manager()).expect_err("changed nss");
    assert_eq!(err.code(), "content:nwscript");
    // A missing item-less module still refuses on its scripts.
    let err = restore_bytes(&bytes, &mut empty_manager()).expect_err("no content");
    assert!(err.code().starts_with("content:"), "{}", err.code());
}

#[test]
fn a_world_without_scripts_saves_and_restores() {
    let m = TestModule::new();
    let world = m.load(ScriptMode::Off).world;
    let bytes = save_bytes(&world, &info());
    let (restored, _) = restore_bytes(&bytes, &mut m.manager()).expect("restores");
    assert_eq!(restored.snapshot(), world.snapshot());
}

#[test]
fn sound_object_metadata_with_a_nonzero_seed_survives_a_native_restore() {
    let mut module = combat_common::module();
    let bytes = module.current("syn_area.git").expect("synthetic GIT");
    let mut git = Gff::parse(&bytes).expect("GIT");
    let sounds = git
        .root
        .fields
        .iter_mut()
        .find(|field| field.label == "SoundList")
        .and_then(|field| match &mut field.value {
            Value::List(list) => list.first_mut(),
            _ => None,
        })
        .expect("sound object");
    let mut clip = cotoroid_formats::gff::Struct::new(0);
    clip.push("Sound", Value::ExoString("synthetic_clip".into()));
    sounds.push("Sounds", Value::List(vec![clip]));
    sounds.push("Volume", Value::Byte(83));
    module.file("syn_area.git", git.to_bytes().expect("GIT bytes"));

    let mut manager = module.manager();
    let world = combat_common::load(&module, 0x1234);
    let before = world
        .module_view()
        .unwrap()
        .entities
        .iter()
        .find_map(|entity| entity.sound_audio.as_ref())
        .expect("sound audio metadata");
    assert_eq!(before.resources, ["synthetic_clip"]);
    assert_eq!(before.volume, 83);
    assert_ne!(before.seed, 0, "the nonzero world seed reaches the view");
    let other_seed = combat_common::load(&module, 0);
    assert_eq!(
        save_world(&world, &info())
            .expect("save")
            .header
            .content_fingerprint,
        save_world(&other_seed, &info())
            .expect("save with another seed")
            .header
            .content_fingerprint,
        "session-derived audio seeds are not content identity"
    );

    let (restored, _) = restore_bytes(&save_bytes(&world, &info()), &mut manager)
        .expect("restores despite session-derived playback seed");
    let after = restored
        .module_view()
        .unwrap()
        .entities
        .iter()
        .find_map(|entity| entity.sound_audio.as_ref())
        .expect("restored sound audio metadata");
    assert_eq!(after, before);
    assert_eq!(restored.snapshot(), world.snapshot());
}

#[test]
fn changed_rules_are_refused_before_the_resumed_run() {
    let (mut m, bytes) = powers_save_at(50);
    let mut g = cotoroid_formats::twoda::TwoDa::parse(&spells_2da()).expect("table");
    // Change one cell of an existing row, preserving table presence and size.
    g.rows[0].cells[2] = Some("6".into());
    m.file("spells.2da", g.to_binary().expect("table bytes"));
    let err = restore_bytes(&bytes, &mut m.manager()).expect_err("changed rules");
    assert_eq!(err.code(), "content:rules");
}

#[test]
fn item_templates_resume_and_changed_templates_are_refused() {
    let mut m = items_common::items_module();
    let world = m.load(ScriptMode::Strict).world;
    let bytes = save_bytes(&world, &info());
    let (restored, _) = restore_bytes(&bytes, &mut m.manager()).expect("same items");
    assert_eq!(world.snapshot(), restored.snapshot());
    let mut g =
        cotoroid_formats::gff::Gff::parse(&m.current("syn_sword.uti").expect("item")).expect("gff");
    g.root
        .push("StackSize", cotoroid_formats::gff::Value::Word(9));
    m.file("syn_sword.uti", g.to_bytes().expect("item bytes"));
    let err = restore_bytes(&bytes, &mut m.manager()).expect_err("changed item");
    assert_eq!(err.code(), "content:item template");
    assert!(err.to_string().contains("syn_sword"));
}

#[test]
fn header_world_metadata_must_match_the_payload() {
    let (m, save) = small_save();
    for changed in ["tick", "module", "area", "kept"] {
        let mut altered = save.clone();
        match changed {
            "tick" => altered.header.tick += 1,
            "module" => altered.header.module.push('x'),
            "area" => altered.header.area.push('x'),
            _ => altered.header.kept_modules.push("syn_absent".into()),
        }
        let bytes = altered.to_bytes().expect("re-encoded header");
        let err = restore_bytes(&bytes, &mut m.manager()).expect_err("contradictory header");
        assert_eq!(err.code(), "mismatch", "{changed}");
    }
}

// ---- malformed input ---------------------------------------------------------------

fn small_save() -> (TestModule, NativeSave) {
    let m = dialogue_common::module_with(&dialogue_common::two_step());
    let mut w = dialogue_common::load(&m).world;
    for _ in 0..30 {
        w.step(&[]);
    }
    let bytes = save_bytes(&w, &info());
    (m, NativeSave::parse(&bytes).expect("parses"))
}

#[test]
fn a_truncated_payload_is_refused_without_panicking() {
    let (m, save) = small_save();
    for cut in (0..save.payload.len()).step_by(97) {
        let damaged = NativeSave::new(save.header.clone(), save.payload[..cut].to_vec());
        let mut manager = m.manager();
        let err = restore_world(
            &damaged,
            RestoreContext {
                manager: &mut manager,
                profile: PROFILE,
                talk: None,
                module_source: None,
            },
        )
        .expect_err("truncated");
        assert_eq!(err.code(), "decode");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn mutated_payloads_never_panic(flips in proptest::collection::vec((any::<usize>(), any::<u8>()), 1..6)) {
        let (m, save) = small_save();
        let mut payload = save.payload.clone();
        for (at, v) in flips {
            let i = at % payload.len();
            payload[i] = v;
        }
        let changed = payload != save.payload;
        let damaged = NativeSave::new(save.header.clone(), payload);
        let mut manager = m.manager();
        let result = restore_world(&damaged, RestoreContext {
            manager: &mut manager,
            profile: PROFILE,
            talk: None,
            module_source: None,
        });
        // A changed payload never restores silently into another world:
        // it is refused, or it decodes into the very same world.
        if let (true, Ok(r)) = (changed, &result) {
            prop_assert_eq!(snapshot_hash(&r.world).ok(), Some(save.header.snapshot_hash.clone()));
        }
    }

    #[test]
    fn mutated_files_never_panic(flips in proptest::collection::vec((any::<usize>(), any::<u8>()), 1..4)) {
        let (_, mut save) = small_save();
        let mut bytes = save.to_bytes().expect("writes");
        for (at, v) in flips {
            let i = at % bytes.len();
            bytes[i] = v;
        }
        let _ = NativeSave::parse(&bytes);
    }
}

// ---- the resumable runner from tick 0 ---------------------------------------------

#[test]
fn the_resumable_run_from_zero_equals_the_existing_runners() {
    let m = dialogue_common::module_with(&dialogue_common::two_step());
    let world = dialogue_common::load(&m).world;
    let mut script = vec![ScheduledCommand {
        tick: 40,
        id: CommandId(0),
        command: control_common::move_intent(dialogue_common::player(), 1_500, 1_500),
    }];
    number_commands(&mut script, 1);
    let plan = DialoguePlan { choices: vec![1] };
    let (expected, _, replies, _) =
        cotoroid_core::run_with_dialogue(world.clone(), &script, 300, &plan, 2).expect("runs");
    let got = run_resumable::<cotoroid_core::CoreError>(
        world.clone(),
        RunPlan {
            script: &script,
            end_tick: 300,
            plan: Some(&plan),
            forced: &[],
            tick_hashes: false,
        },
        DriverState::starting_at(2),
        &mut |_, _, _| Ok(()),
    )
    .expect("runs");
    assert_eq!(got.report.hash, expected.hash);
    assert_eq!(got.replies, replies);
    let (plain, _) = cotoroid_core::run_scheduled_keep(world.clone(), &script, 300).expect("runs");
    let got = run_resumable::<cotoroid_core::CoreError>(
        world,
        RunPlan {
            script: &script,
            end_tick: 300,
            plan: None,
            forced: &[],
            tick_hashes: false,
        },
        DriverState::starting_at(2),
        &mut |_, _, _| Ok(()),
    )
    .expect("runs");
    assert_eq!(got.report.hash, plain.hash);
}

/// The resumable runner answers two conversations in a row, and
/// its replies equal the plain runner's for the same plan.
#[test]
fn the_resumable_run_answers_two_conversations_in_a_row() {
    let mut m = TestModule::new();
    m.file(
        &format!("{}.dlg", dialogue_common::DLG),
        dialogue_common::bytes(&dialogue_common::two_step()),
    );
    let mut start = dialogue_common::start_from_creature(dialogue_common::DLG);
    start.push(d(
        "DelayCommand",
        vec![
            E::F(30.0),
            act(dialogue_common::start_from_creature(dialogue_common::DLG)),
        ],
    ));
    m.script("syn_start", start);
    m.on_module_load("syn_start");
    let world = dialogue_common::load(&m).world;
    let plan = DialoguePlan {
        choices: vec![1, 1],
    };
    let (expected, _, replies, prompts) =
        cotoroid_core::run_with_dialogue(world.clone(), &[], 3000, &plan, 1).expect("runs");
    assert_eq!(prompts.len(), 2, "the plain runner answers both");
    let got = run_resumable::<cotoroid_core::CoreError>(
        world,
        RunPlan {
            script: &[],
            end_tick: 3000,
            plan: Some(&plan),
            forced: &[],
            tick_hashes: false,
        },
        DriverState::starting_at(1),
        &mut |_, _, _| Ok(()),
    )
    .expect("runs");
    assert_eq!(got.replies.len(), 2, "the resumable runner answers both");
    assert_eq!(got.replies, replies);
    assert_eq!(got.report.hash, expected.hash);
}

// ---- state added by the later parts of the save -----------------------
//
// Each test saves while the new state is live, restores, and checks that every
// later tick's events and snapshot equal the uninterrupted run's (`check`), then
// asks the question that state raises after a restore.

use cotoroid_formats::gff::ResRef as GffResRef;
use cotoroid_protocol::{CommandOutcome, EntityKind, PlayContext};

/// The template the party selection screen spawns from (the one the
/// party-screen tests use): a copy of the synthetic creature with its own tag
/// and an `OnSpawn` hook.
const SCREEN_TEMPLATE: &str = "pa_t";

/// The party module with the spawn template, the exit script and a load
/// script that makes NPC 0 available and asks for the screen with NPC 0
/// forced.
fn screen_module() -> TestModule {
    let mut m = party_common::module();
    let utc = m.current("syn_c.utc").expect("template");
    m.file(&format!("{SCREEN_TEMPLATE}.utc"), utc);
    m.set(
        &format!("{SCREEN_TEMPLATE}.utc"),
        "Tag",
        Value::ExoString("PA_T".to_owned()),
    );
    m.hook(&format!("{SCREEN_TEMPLATE}.utc"), "ScriptSpawn", "pa_spawn");
    m.script(
        "pa_exit",
        vec![
            party_common::record(1, party_common::nullary("GetPartyMemberCount")),
            party_common::record(
                2,
                call("IsObjectPartyMember", vec![party_common::obj("PA_T")]),
            ),
            party_common::record(3, E::I(1)),
        ],
    );
    m.script("pa_spawn", vec![party_common::record(5, E::I(1))]);
    m.script(
        "pa_load",
        vec![
            d(
                "AddAvailableNPCByTemplate",
                vec![E::I(0), s(SCREEN_TEMPLATE)],
            ),
            d(
                "ShowPartySelectionGUI",
                vec![s("pa_exit"), E::I(0), E::I(-1)],
            ),
        ],
    );
    m.on_module_load("pa_load");
    m
}

fn accepted(events: &[cotoroid_protocol::CoreEvent], id: u64) -> bool {
    matches!(
        party_common::outcome(events, id),
        Some(CommandOutcome::Accepted { .. })
    )
}

#[test]
fn an_open_party_selection_screen_resumes_and_choosing_after_the_restore_works() {
    let m = screen_module();
    let manager = || m.manager();
    let world = party_common::load(&m);
    let choose_at_40 = |t: u64| match t {
        40 => vec![party_common::cmd(
            1,
            CoreCommand::ChooseParty { members: vec![0] },
        )],
        _ => Vec::new(),
    };
    let seen = check(Case {
        name: "party screen",
        manager: &manager,
        world: world.clone(),
        script: &choose_at_40,
        end: 140,
        // Before the request opens, while it waits open, around the choice
        // and after the exit script and the new member's first ticks.
        saves: vec![0, 1, 2, 3, 10, 25, 39, 40, 41, 60, 100],
    });
    assert!(seen.contains("party_screen"), "{seen:?}");

    // The screen restored open: the party table, the control state's flag
    // and the context agree, the spawn kit exists again, and `ChooseParty`
    // after the restore spawns the creature and runs the exit script.
    let mut w = world;
    for _ in 0..10 {
        w.step(&[]);
    }
    assert!(w.party_screen_open());
    let (mut restored, _) =
        restore_bytes(&save_bytes(&w, &info()), &mut m.manager()).expect("restores");
    assert!(restored.party_screen_open());
    assert!(restored.control().screen_open());
    assert_eq!(restored.control().context(), PlayContext::PartySelection);
    assert!(restored.has_spawn_kit(SCREEN_TEMPLATE));
    assert_eq!(
        restored.party_screen().map(|s| s.forced().to_vec()),
        Some(vec![0])
    );
    let (events, _) = restored.step(&[party_common::cmd(
        7,
        CoreCommand::ChooseParty { members: vec![0] },
    )]);
    assert!(accepted(&events, 7), "{events:?}");
    for _ in 0..5 {
        restored.step(&[]);
    }
    assert!(!restored.party_screen_open());
    assert_eq!(restored.control().context(), PlayContext::World);
    assert_eq!(restored.control().party().len(), 2, "the creature joined");
    assert_eq!(
        party_common::pa(&restored, 3),
        Some(1),
        "the exit script ran"
    );
    assert_eq!(party_common::pa(&restored, 5), Some(1), "its OnSpawn ran");
}

// ---- the galaxy map (ADR-0040, ADR-0031 amendment 12) ---------------------------------

/// The synthetic module with a four-row planet table, the selection script
/// (it records the selected planet in slot 10) and a load script that sets
/// the flags and opens the map on row 0.
fn galaxy_module() -> TestModule {
    use cotoroid_formats::twoda::TwoDa;
    let mut m = party_common::module();
    let mut t = TwoDa::new(
        ["label", "name", "description", "icon", "model", "guitag"]
            .map(String::from)
            .to_vec(),
    );
    for (label, tagname) in [
        ("Home", "lbl_home"),
        ("Alpha", "lbl_alpha"),
        ("Beta", "lbl_beta"),
    ] {
        t.push_row(vec![
            Some(label.into()),
            None,
            None,
            None,
            None,
            Some(tagname.into()),
        ]);
    }
    m.file("planetary.2da", t.to_binary().expect("2da"));
    m.script(
        cotoroid_core::galaxy::SELECTION_SCRIPT,
        vec![party_common::record(
            10,
            party_common::nullary("GetSelectedPlanet"),
        )],
    );
    let mut body = Vec::new();
    for (row, selectable) in [(0, 1), (1, 1), (2, 0)] {
        body.push(d("SetPlanetAvailable", vec![E::I(row), E::I(1)]));
        body.push(d("SetPlanetSelectable", vec![E::I(row), E::I(selectable)]));
    }
    body.push(d("ShowGalaxyMap", vec![E::I(0)]));
    m.script("pa_load", body);
    m.on_module_load("pa_load");
    m
}

#[test]
fn an_open_galaxy_map_resumes_and_choosing_after_the_restore_runs_the_script() {
    let m = galaxy_module();
    let manager = || m.manager();
    let world = party_common::load(&m);
    let choose_at_40 = |t: u64| match t {
        40 => vec![party_common::cmd(
            1,
            CoreCommand::ChoosePlanet { planet: 1 },
        )],
        _ => Vec::new(),
    };
    let seen = check(Case {
        name: "galaxy map",
        manager: &manager,
        world: world.clone(),
        script: &choose_at_40,
        end: 100,
        // Before the request opens, while it waits open, around the pick and
        // after the selection script ran.
        saves: vec![0, 1, 2, 3, 10, 39, 40, 41, 60],
    });
    assert!(seen.contains("galaxy_map"), "{seen:?}");

    // The map restored open: the world state, the control state's flag and
    // the context agree, the table is read again, and a pick after the
    // restore runs the selection script.
    let mut w = world;
    for _ in 0..10 {
        w.step(&[]);
    }
    assert!(w.galaxy_map_open());
    let bytes = save_bytes(&w, &info());
    let (mut restored, _) = restore_bytes(&bytes, &mut m.manager()).expect("restores");
    assert!(restored.galaxy_map_open());
    assert!(restored.control().screen_open());
    assert_eq!(restored.control().context(), PlayContext::GalaxyMap);
    assert_eq!(restored.galaxy(), w.galaxy());
    assert_eq!(restored.galaxy().available_mask(), 0b111);
    assert_eq!(restored.galaxy().selectable_mask(), 0b011);
    assert_eq!(restored.planet_table().map(|t| t.len()), Some(3));
    assert_eq!(restored.galaxy_map_view(), w.galaxy_map_view());
    // The restore re-encodes to the very payload it read (the restore checks
    // it too): saving the restored world gives the same bytes.
    assert_eq!(
        without_debug(&save_bytes(&restored, &info())),
        without_debug(&bytes)
    );
    let (events, _) = restored.step(&[party_common::cmd(
        7,
        CoreCommand::ChoosePlanet { planet: 1 },
    )]);
    assert!(accepted(&events, 7), "{events:?}");
    assert!(!restored.galaxy_map_open());
    assert_eq!(restored.control().context(), PlayContext::World);
    assert_eq!(party_common::pa(&restored, 10), Some(1));
    // A planet that was locked is still locked after the restore.
    let mut again = w.clone();
    let (events, _) = again.step(&[party_common::cmd(
        8,
        CoreCommand::ChoosePlanet { planet: 2 },
    )]);
    assert!(!accepted(&events, 8));
}

#[test]
fn a_world_that_never_met_the_map_saves_no_galaxy_state() {
    let m = party_common::module();
    let w = party_common::load(&m);
    assert!(w.galaxy().is_default());
    let plain = save_bytes(&w, &info());
    let g = galaxy_module();
    let mut with_map = party_common::load(&g);
    with_map.step(&[]);
    let mapped = save_bytes(&with_map, &info());
    let has = |bytes: &[u8]| {
        // ADR-0060: the file stores a zstd frame; search the payload.
        let p = NativeSave::parse(bytes).expect("parses").payload;
        p.windows(6).any(|w| w == b"galaxy")
    };
    assert!(!has(&plain), "a default map leaves no trace in the payload");
    assert!(has(&mapped));
}

#[test]
fn the_automatic_party_choice_drives_a_resumable_run_and_its_ids_are_saved() {
    use cotoroid_core::world_save::run::run_resumable_driven;
    let m = screen_module();
    let world = party_common::load(&m);
    let plan = DialoguePlan { choices: vec![] };
    let script: Vec<ScheduledCommand> = Vec::new();
    let auto = |_: u64, w: &World, _: &cotoroid_protocol::WorldSnapshot| match w.auto_party_choice()
    {
        Some(members) => vec![CoreCommand::ChooseParty { members }],
        None => Vec::new(),
    };
    // The driven resumable run is the existing driven runner, ids and all.
    let expected = cotoroid_core::run_with_dialogue_forced(
        world.clone(),
        &script,
        120,
        &plan,
        5,
        &mut { auto },
        &[],
    )
    .expect("runs");
    assert_eq!(expected.driven.len(), 1, "one automatic choice");
    let run = RunPlan {
        script: &script,
        end_tick: 120,
        plan: Some(&plan),
        forced: &[],
        tick_hashes: true,
    };
    let mut saved: Vec<(u64, Vec<u8>)> = Vec::new();
    let full = run_resumable_driven::<cotoroid_core::CoreError>(
        world,
        run,
        DriverState::starting_at(5),
        &mut { auto },
        &mut |tick, w, driver| {
            if [1, 2, 3, 4, 30].contains(&tick) {
                saved.push((
                    tick,
                    save_bytes(
                        w,
                        &SaveInfo {
                            driver: Some(driver.clone()),
                            ..info()
                        },
                    ),
                ));
            }
            Ok(())
        },
    )
    .expect("runs");
    assert_eq!(full.report.hash, expected.report.hash);
    assert_eq!(full.driven, expected.driven);
    // A save while the screen is open resumes with the driver's next id and
    // the automatic choice still to make; one after it does not choose again.
    let choose_tick = full.driven[0].tick;
    for (n, bytes) in &saved {
        let (world, driver) = restore_bytes(bytes, &mut m.manager()).expect("restores");
        let driver = driver.expect("the driver state was saved");
        let part = run_resumable_driven::<cotoroid_core::CoreError>(
            world,
            run,
            driver,
            &mut { auto },
            &mut |_, _, _| Ok(()),
        )
        .expect("runs");
        assert_eq!(
            part.snapshot_chain(*n),
            full.snapshot_chain(*n),
            "saved at {n}"
        );
        assert_eq!(
            part.report.hash,
            full.tail_hash(*n).expect("hash"),
            "saved at {n}"
        );
        let after: Vec<_> = full
            .driven
            .iter()
            .filter(|c| c.tick > *n)
            .cloned()
            .collect();
        assert_eq!(part.driven, after, "saved at {n}: the choice and its id");
        assert_eq!(*n < choose_tick, !after.is_empty());
    }
    assert!(
        saved.iter().any(|(n, _)| *n < choose_tick) && saved.iter().any(|(n, _)| *n >= choose_tick),
        "saves on both sides of the automatic choice"
    );
}

#[test]
fn a_changed_creature_template_is_refused_by_the_spawn_kit_it_made() {
    let m = screen_module();
    let mut w = party_common::load(&m);
    for _ in 0..5 {
        w.step(&[]);
    }
    let bytes = save_bytes(&w, &info());
    let mut changed = screen_module();
    changed.set(
        &format!("{SCREEN_TEMPLATE}.utc"),
        "Tag",
        Value::ExoString("PA_OTHER".to_owned()),
    );
    let err = restore_bytes(&bytes, &mut changed.manager()).expect_err("another template");
    assert_eq!(err.code(), "content:spawn kit");
    assert!(err.to_string().contains(SCREEN_TEMPLATE), "{err}");
    let err = restore_bytes(&bytes, &mut empty_manager()).expect_err("no content");
    assert!(err.code().starts_with("content:"), "{}", err.code());
}

// ---- objects made at run time --------------------------------------------------------

/// The perception module with a creature template `t_new` whose heartbeat
/// writes a random number, and a load script that makes one at once,
/// destroys it at 5 s and makes another at 8 s: the second takes the handle
/// after the first, whose index is not reused.
fn created_module() -> TestModule {
    let mut m = perception_common::module();
    let base = m.current("syn_c.utc").expect("template");
    m.file("t_new.utc", base);
    m.set(
        "t_new.utc",
        "TemplateResRef",
        Value::ResRef(GffResRef::new("t_new")),
    );
    m.set("t_new.utc", "Tag", Value::ExoString("T_NEW".to_owned()));
    m.script(
        "t_beat",
        vec![d(
            "SetGlobalNumber",
            vec![s("syn_num"), call("Random", vec![E::I(100)])],
        )],
    );
    m.hook("t_new.utc", "ScriptHeartbeat", "t_beat");
    let make = |k: i32, x: f32| {
        d(
            "SetLocalNumber",
            vec![
                call(
                    "CreateObject",
                    vec![
                        E::I(1),
                        s("t_new"),
                        call("Location", vec![E::V(x, 1.0, 0.0), E::F(0.0)]),
                        E::I(0),
                    ],
                ),
                E::I(0),
                E::I(k),
            ],
        )
    };
    m.script(
        "t_make",
        vec![
            make(1, 2.0),
            d(
                "DelayCommand",
                vec![E::F(5.0), act(vec![d("DestroyObject", vec![tag("T_NEW")])])],
            ),
            d("DelayCommand", vec![E::F(8.0), act(vec![make(2, 2.5)])]),
        ],
    );
    m.on_module_load("t_make");
    m
}

fn created_world(m: &TestModule) -> World {
    perception_common::load(m).world
}

#[test]
fn objects_made_at_run_time_resume_and_the_next_one_takes_the_next_handle() {
    let m = created_module();
    let manager = || m.manager();
    let world = created_world(&m);
    let none = |_: u64| Vec::new();
    // Before the first object, with it, after its destruction (its handle
    // stays unused), with the second made later, and across the
    // heartbeats of the second (random numbers from the script stream).
    let seen = check(Case {
        name: "created objects",
        manager: &manager,
        world: world.clone(),
        script: &none,
        end: 900,
        saves: vec![0, 1, 2, 100, 299, 301, 400, 479, 481, 600, 839, 845],
    });
    assert!(seen.contains("created_object"), "{seen:?}");

    // The index of the next object: the uninterrupted run and the run
    // restored after the first object's destruction give the second the
    // same handle, which is not the first's.
    let mut straight = world;
    for _ in 0..301 {
        straight.step(&[]);
    }
    assert_eq!(straight.created_objects().len(), 1);
    let first = straight.created_objects()[0].id;
    assert!(straight.snapshot().entities.iter().all(|e| e.id != first));
    let (mut restored, _) =
        restore_bytes(&save_bytes(&straight, &info()), &mut m.manager()).expect("restores");
    assert_eq!(restored.next_entity_index(), straight.next_entity_index());
    assert_eq!(restored.created_objects(), straight.created_objects());
    assert_eq!(
        restored.created_descriptors(),
        straight.created_descriptors()
    );
    assert_eq!(
        restored.spawn_catalog().len(),
        1,
        "the catalog is built again"
    );
    for _ in 0..200 {
        straight.step(&[]);
        restored.step(&[]);
    }
    let ids = |w: &World| -> Vec<_> { w.created_objects().iter().map(|r| r.id).collect() };
    assert_eq!(ids(&restored), ids(&straight));
    assert_eq!(ids(&restored).len(), 2);
    assert_eq!(ids(&restored)[1].index, first.index + 1);
    assert_eq!(restored.created_objects()[1].kind, EntityKind::Creature);
    assert_eq!(restored.snapshot(), straight.snapshot());
    // A world that lost the next handle would reuse the destroyed one.
    assert_ne!(ids(&restored)[1], first);
}

#[test]
fn a_changed_creation_template_is_refused_with_the_template_named() {
    let m = created_module();
    let mut w = created_world(&m);
    for _ in 0..50 {
        w.step(&[]);
    }
    let bytes = save_bytes(&w, &info());
    let mut changed = created_module();
    changed.set("t_new.utc", "Tag", Value::ExoString("T_OTHER".to_owned()));
    let err = restore_bytes(&bytes, &mut changed.manager()).expect_err("another template");
    assert_eq!(err.code(), "content:spawn template");
    assert!(err.to_string().contains("t_new"), "{err}");
}

// ---- a power cast from an item, a Security attempt and a bash -----------------------

#[test]
fn an_item_cast_in_progress_resumes_exactly() {
    let m = use_common::module();
    let manager = || m.manager();
    for stack in [3, 1] {
        let mut world = use_common::load(&m);
        let item = use_common::give(&mut world, use_common::MEDPAC, stack, 0);
        let script = move |t: u64| match t {
            4 => vec![combat_common::cmd(
                1,
                use_common::use_item(item, combat_common::player()),
            )],
            _ => Vec::new(),
        };
        let seen = check(Case {
            name: "item cast",
            manager: &manager,
            world,
            script: &script,
            end: 260,
            // Before, in the 90 ticks of the cast, at its effect and after.
            saves: (0..260).step_by(9).collect(),
        });
        assert!(seen.contains("item_cast"), "stack {stack}: {seen:?}");
    }
}

#[test]
fn a_cast_of_the_players_power_resumes_with_its_force_points() {
    let m = use_common::module();
    let manager = || m.manager();
    let world = use_common::load_with(&m, &use_common::spec(12, 0), 3);
    let script = |t: u64| match t {
        3 => vec![combat_common::cmd(
            1,
            use_common::cast_power(use_common::ZAP, combat_common::creature()),
        )],
        _ => Vec::new(),
    };
    let seen = check(Case {
        name: "player power",
        manager: &manager,
        world,
        script: &script,
        end: 220,
        saves: (0..220).step_by(11).collect(),
    });
    assert!(seen.contains("cast"), "{seen:?}");
}

#[test]
fn a_security_interact_on_a_lock_resumes_exactly_walk_attempt_and_act() {
    // The container sits 1.6 m away, outside its 1.5 m reach: the player
    // walks, tries the lock (a roll from the combat dice), and a door the
    // attempt opens swings.
    let mut m = use_common::module();
    interact_common::move_object(&mut m, "Door List", 0, 2.1, 0.5);
    interact_common::move_object(&mut m, "Placeable List", 0, 2.1, 0.5);
    use_common::locked_door(&mut m);
    use_common::locked_container(&mut m);
    let manager = || m.manager();
    for seed in [0, 5] {
        let world = use_common::load_with(&m, &use_common::spec(10, 10), seed);
        let script = |t: u64| match t {
            3 => vec![combat_common::cmd(
                1,
                use_common::security(interact_common::plc()),
            )],
            140 => vec![combat_common::cmd(
                2,
                use_common::security(combat_common::door()),
            )],
            _ => Vec::new(),
        };
        let seen = check(Case {
            name: "security",
            manager: &manager,
            world,
            script: &script,
            end: 420,
            // The walk is a few ticks: save on every one of the first 60, then
            // now and then.
            saves: (0..60).chain((60..420).step_by(11)).collect(),
        });
        assert!(seen.contains("security"), "seed {seed}: {seen:?}");
    }
}

#[test]
fn bashing_a_container_resumes_with_its_hit_points_and_lock() {
    let mut m = use_common::module();
    use_common::locked_container(&mut m);
    let manager = || m.manager();
    let world = use_common::load_with(&m, &use_common::spec(10, 0), 2);
    let script = |t: u64| match t {
        3 | 130 | 260 | 390 => vec![combat_common::cmd(
            t,
            use_common::bash(interact_common::plc()),
        )],
        _ => Vec::new(),
    };
    check(Case {
        name: "bash",
        manager: &manager,
        world: world.clone(),
        script: &script,
        end: 520,
        saves: (0..520).step_by(13).collect(),
    });
    // The container's durability and lock are part of what was restored.
    let mut w = world;
    w.force_combat_rolls(&[20, 1, 4]);
    for t in 1..=200 {
        w.step(&script(t));
    }
    let before = w
        .interactable(interact_common::plc())
        .expect("container")
        .clone();
    assert!(
        before
            .durability
            .is_some_and(|dur| dur.hp < dur.max_hp || dur.destroyed),
        "the bash took hit points: {before:?}"
    );
    let (restored, _) =
        restore_bytes(&save_bytes(&w, &info()), &mut m.manager()).expect("restores");
    assert_eq!(restored.interactable(interact_common::plc()), Some(&before));
}

// ---- a conversation inside a camera-animation node ----------------------------------

const CAMERA_MODEL: &str = "syn_cam";

/// A camera model with `cut001w`, `length` seconds long.
fn camera_model(length: f32) -> Vec<u8> {
    use cotoroid_formats::mdl::synthetic::{SynAnimation, SyntheticModel};
    let mut model = SyntheticModel::new(CAMERA_MODEL);
    model.animations.push(SynAnimation {
        name: "cut001w".to_owned(),
        length,
        transition: 0.0,
        root: CAMERA_MODEL.to_owned(),
        events: Vec::new(),
        nodes: vec![(CAMERA_MODEL.to_owned(), None, Vec::new())],
    });
    model.build().0
}

/// `two_step` with a camera model, and entry 0 waiting for its camera
/// animation (id 1200, the first clip).
fn camera_module(length: f32) -> TestModule {
    let mut dlg = dialogue_common::two_step();
    dlg.header.camera_model = Some(GffResRef::new(CAMERA_MODEL));
    dlg.entries[0].wait_flags = Some(1);
    dlg.entries[0].camera_animation = Some(1200);
    dlg.entries[0].camera_angle = Some(4);
    let mut m = dialogue_common::module_with(&dlg);
    m.file(&format!("{CAMERA_MODEL}.mdl"), camera_model(length));
    m
}

#[test]
fn a_conversation_inside_a_camera_animation_node_keeps_its_timing() {
    // The silent-node rule: the entry lasts the camera animation (2 s, 120
    // ticks), not the text rule (180 ticks). A restored library that lost
    // the camera model's animations would time the line otherwise.
    let m = camera_module(2.0);
    let world = dialogue_common::load(&m).world;
    let original = world
        .dialogue_library()
        .and_then(|l| l.get(dialogue_common::DLG))
        .and_then(|d| d.camera_animations.clone())
        .expect("the camera animations were read");
    let plan = DialoguePlan { choices: vec![0] };
    let script: Vec<ScheduledCommand> = Vec::new();
    let run = RunPlan {
        script: &script,
        end_tick: 400,
        plan: Some(&plan),
        forced: &[],
        tick_hashes: true,
    };
    // Saves at 5 (the node just entered), 60 (inside the animation), 119
    // (its last tick), 121 (the reply awaited), 250 and 300 (after it).
    let mut saved: Vec<(u64, Vec<u8>)> = Vec::new();
    let full = run_resumable::<cotoroid_core::CoreError>(
        world,
        run,
        DriverState::starting_at(1),
        &mut |tick, w, driver| {
            if [5, 60, 119, 121, 250, 300].contains(&tick) {
                saved.push((
                    tick,
                    save_bytes(
                        w,
                        &SaveInfo {
                            driver: Some(driver.clone()),
                            ..info()
                        },
                    ),
                ));
            }
            Ok(())
        },
    )
    .expect("runs");
    assert_eq!(saved.len(), 6);
    let tick_of = |f: &dyn Fn(&cotoroid_protocol::CoreEvent) -> Option<u64>| {
        full.report.events.iter().find_map(f).expect("the event")
    };
    let awaiting = tick_of(&|e| match e {
        cotoroid_protocol::CoreEvent::DialogueAwaitingReply { tick, .. } => Some(tick.0),
        _ => None,
    });
    let entered = tick_of(&|e| match e {
        cotoroid_protocol::CoreEvent::DialogueNodeEntered { tick, .. } => Some(tick.0),
        _ => None,
    });
    assert_eq!(
        awaiting - entered,
        120,
        "the camera animation times the line"
    );
    for (n, bytes) in &saved {
        let (world, driver) = restore_bytes(bytes, &mut m.manager()).expect("restores");
        let rebuilt = world
            .dialogue_library()
            .and_then(|l| l.get(dialogue_common::DLG))
            .and_then(|d| d.camera_animations.clone());
        assert_eq!(rebuilt.as_deref(), Some(&*original), "saved at {n}");
        let part = run_resumable::<cotoroid_core::CoreError>(
            world,
            run,
            driver.expect("the driver was saved"),
            &mut |_, _, _| Ok(()),
        )
        .expect("runs");
        assert_eq!(
            part.snapshot_chain(*n),
            full.snapshot_chain(*n),
            "saved at {n}"
        );
        assert_eq!(
            part.report.hash,
            full.tail_hash(*n).expect("hash"),
            "saved at {n}"
        );
    }
}

#[test]
fn another_camera_model_is_refused_with_the_conversation_named() {
    let m = camera_module(2.0);
    let mut world = dialogue_common::load(&m).world;
    for _ in 0..30 {
        world.step(&[]);
    }
    let bytes = save_bytes(&world, &info());
    // The same conversation, a camera clip of another length.
    let err = restore_bytes(&bytes, &mut camera_module(3.0).manager()).expect_err("another clip");
    assert_eq!(err.code(), "content:dialogue");
    assert!(err.to_string().contains(dialogue_common::DLG), "{err}");
    // No camera model in the stack: the animations are gone.
    let mut plain = camera_module(2.0);
    plain.remove(&format!("{CAMERA_MODEL}.mdl"));
    let err = restore_bytes(&bytes, &mut plain.manager()).expect_err("no model");
    assert_eq!(err.code(), "content:dialogue");
}

// ---- attack variants across a save (ADR-0031 amendment 7) -----------------

/// The combat module with a creature that lasts and a model with four attack variants.
fn variant_fight_module() -> TestModule {
    use cotoroid_formats::mdl::synthetic::{SynAnimation, SyntheticModel};
    let mut m = combat_common::module();
    for field in ["MaxHitPoints", "CurrentHitPoints", "HitPoints"] {
        m.set("syn_c.utc", field, Value::Short(3000));
    }
    let mut model = SyntheticModel::new("syn_mc");
    for name in ["g8a1", "g8a2", "g8a3", "g8a4", "g8d1", "g8g1", "die"] {
        model.animations.push(SynAnimation {
            name: name.to_owned(),
            length: 1.5,
            transition: 0.0,
            root: "syn_mc".to_owned(),
            events: if name.starts_with("g8a") {
                vec![(0.5, "Hit".to_owned())]
            } else {
                Vec::new()
            },
            nodes: vec![("syn_mc".to_owned(), None, Vec::new())],
        });
    }
    m.file("syn_mc.mdl", model.build().0);
    m
}

fn attack_script(t: u64) -> Vec<Command> {
    if t == 5 {
        vec![combat_common::cmd(
            1,
            combat_common::attack(combat_common::creature(), QueueMode::Replace),
        )]
    } else {
        Vec::new()
    }
}

/// The player's attack clips started in `events`.
fn player_attack_clips(events: &[cotoroid_protocol::CoreEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            cotoroid_protocol::CoreEvent::CombatRoundVisual {
                attacker,
                attack_clip,
                ..
            } if *attacker == combat_common::player() => Some(attack_clip.clone()),
            _ => None,
        })
        .collect()
}

/// ADR-0051: a save in the middle of a fight, and between two fights: the
/// run resumed from the file rolls what the uninterrupted one rolled, and
/// keeps every scope's place.
#[test]
fn a_save_in_the_middle_of_a_fight_resumes_with_the_same_rolls() {
    let mut m = variant_fight_module();
    party_common::add_creature(&mut m, "SYN_FOE_B", [2.0, 1.5, 0.0]);
    let manager = || m.manager();
    let probe = combat_common::load(&m, 5);
    let foe_b = probe
        .module_view()
        .expect("a module")
        .entities
        .iter()
        .find(|e| e.tag.as_deref() == Some("SYN_FOE_B"))
        .expect("the second foe")
        .id;
    let script = move |t: u64| match t {
        5 => vec![combat_common::cmd(
            1,
            combat_common::attack(combat_common::creature(), QueueMode::Replace),
        )],
        1200 => vec![combat_common::cmd(
            2,
            combat_common::attack(foe_b, QueueMode::Replace),
        )],
        _ => Vec::new(),
    };
    let rolls = |events: &[cotoroid_protocol::CoreEvent]| -> Vec<(u64, u32)> {
        events
            .iter()
            .filter_map(|e| match e {
                cotoroid_protocol::CoreEvent::AttackResolved { tick, roll, .. } => {
                    Some((tick.0, *roll))
                }
                _ => None,
            })
            .collect()
    };
    let mut whole = combat_common::load(&m, 5);
    let mut all = Vec::new();
    let mut at = BTreeMap::new();
    for t in 1..=2400 {
        if [700, 1100, 1300, 1800].contains(&t) {
            at.insert(t, whole.clone());
        }
        all.extend(rolls(&whole.step(&script(t)).0));
    }
    assert!(all.len() >= 10, "a fight happened: {}", all.len());
    for (from, saved) in at {
        let bytes = save_bytes(&saved, &info());
        let (mut resumed, _) = restore_bytes(&bytes, &mut manager()).expect("restores");
        let mut tail = Vec::new();
        for t in from..=2400 {
            tail.extend(rolls(&resumed.step(&script(t)).0));
        }
        let want: Vec<(u64, u32)> = all.iter().copied().filter(|(t, _)| *t >= from).collect();
        assert_eq!(tail, want, "resumed from {from}");
        assert!(!tail.is_empty());
        // The file holds the scopes: saving the resumed world gives no other.
        assert_eq!(
            resumed.combat_stream_positions(),
            whole.combat_stream_positions(),
            "resumed from {from}"
        );
    }
}

#[test]
fn a_save_in_the_middle_of_a_fight_replays_the_same_attack_variants() {
    let m = variant_fight_module();
    let mut world = combat_common::load(&m, 5);
    let mut saved = None;
    let mut whole = Vec::new();
    let mut tail = Vec::new();
    // 180-tick rounds from tick 5: tick 1,000 is inside round 6, with five
    // variant choices behind it and more to come.
    for t in 1..=2_400 {
        if t == 1_000 {
            saved = Some(world.clone());
        }
        let (events, _) = world.step(&attack_script(t));
        let clips = player_attack_clips(&events);
        if t > 1_000 {
            tail.extend(clips.clone());
        }
        whole.extend(clips);
    }
    assert!(whole.len() >= 12, "{} rounds", whole.len());
    assert!(tail.len() >= 6, "{} rounds after the save", tail.len());
    let distinct: BTreeSet<&String> = whole.iter().collect();
    assert!(distinct.len() >= 3, "{whole:?}");
    for pair in whole.windows(2) {
        assert_ne!(pair[0], pair[1], "a variant repeated: {whole:?}");
    }

    let saved = saved.expect("a world at tick 1,000");
    assert!(saved.attack_variant_draws() > 0);
    let bytes = save_bytes(&saved, &info());
    let (mut restored, _) = restore_bytes(&bytes, &mut m.manager()).expect("restores");
    assert_eq!(
        restored.attack_variant_draws(),
        saved.attack_variant_draws()
    );
    let mut again = Vec::new();
    for t in 1_001..=2_400 {
        again.extend(player_attack_clips(&restored.step(&attack_script(t)).0));
    }
    assert_eq!(again, tail, "the restored fight swings the same clips");
    // The restored world encodes to the bytes it was read from (decision 2).
    assert_eq!(
        without_debug(&save_bytes(&restored_at(&m, &bytes), &info())),
        without_debug(&bytes)
    );
}

fn restored_at(m: &TestModule, bytes: &[u8]) -> World {
    restore_bytes(bytes, &mut m.manager()).expect("restores").0
}

// ---- command ids after a restore -------------------------------------

/// A script numbered by position, as the command line numbers it: a command
/// before the save (tick 3), an accepted choice, a command after the screen
/// closed and a rejected choice (no party selection is open any more).
fn numbered_script() -> Vec<ScheduledCommand> {
    let at = |tick, command| ScheduledCommand {
        tick,
        id: CommandId(0),
        command,
    };
    let mut script = vec![
        at(3, CoreCommand::Wait),
        at(40, CoreCommand::ChooseParty { members: vec![0] }),
        at(60, CoreCommand::Wait),
        at(80, CoreCommand::ChooseParty { members: vec![0] }),
    ];
    cotoroid_core::number_commands(&mut script, 1);
    script
}

fn results(events: &[cotoroid_protocol::CoreEvent]) -> (usize, usize) {
    let mut accepted = 0;
    let mut rejected = 0;
    for e in events {
        if let cotoroid_protocol::CoreEvent::CommandResult { outcome, .. } = e {
            match outcome {
                CommandOutcome::Accepted { .. } => accepted += 1,
                CommandOutcome::Rejected(_) => rejected += 1,
                _ => {}
            }
        }
    }
    (accepted, rejected)
}

#[test]
fn a_resumed_run_sends_the_future_words_with_the_ids_of_the_uninterrupted_run() {
    use cotoroid_core::world_save::run::{ScriptIds, continue_script_ids};
    let m = screen_module();
    let world = party_common::load(&m);
    let script = numbered_script();
    let end = 140;
    let save_at = 25;
    fn run(script: &[ScheduledCommand], end: u64) -> RunPlan<'_> {
        RunPlan {
            script,
            end_tick: end,
            plan: None,
            forced: &[],
            tick_hashes: true,
        }
    }
    let mut saved: Option<Vec<u8>> = None;
    let full = run_resumable::<cotoroid_core::CoreError>(
        world,
        run(&script, end),
        DriverState::starting_at(10),
        &mut |tick, w, driver| {
            if tick == save_at {
                let driver = driver.clone().with_future_script(&script, tick);
                assert_eq!(driver.script.len(), 3, "three words are still to come");
                saved = Some(save_bytes(
                    w,
                    &SaveInfo {
                        driver: Some(driver),
                        ..info()
                    },
                ));
            }
            Ok(())
        },
    )
    .expect("runs");
    let saved = saved.expect("saved");
    let tail = full.tail_hash(save_at).expect("hash");
    let (accepted, rejected) =
        results(&full.report.events[full.ticks[save_at as usize - 1].events..]);
    assert!(
        accepted >= 1 && rejected >= 1,
        "the tail holds an accepted and a rejected command ({accepted}, {rejected})"
    );

    // The command line gives the resumed run the words after the save only,
    // numbered from 1 again.
    let mut given: Vec<ScheduledCommand> = script
        .iter()
        .filter(|c| c.tick > save_at)
        .cloned()
        .collect();
    cotoroid_core::number_commands(&mut given, 1);
    let (world, driver) = restore_bytes(&saved, &mut m.manager()).expect("restores");
    let driver = driver.expect("the driver was saved");

    // Without the saved ids the snapshots agree and the events do not.
    let wrong = run_resumable::<cotoroid_core::CoreError>(
        world.clone(),
        run(&given, end),
        driver.clone(),
        &mut |_, _, _| Ok(()),
    )
    .expect("runs");
    assert_eq!(wrong.snapshot_chain(save_at), full.snapshot_chain(save_at));
    assert_ne!(wrong.report.hash, tail, "positional ids give other events");

    // With them the run is the uninterrupted one, accepted and rejected
    // commands alike.
    let (ids, how) = continue_script_ids(&given, save_at, &driver.script);
    assert_eq!(how, ScriptIds::Followed);
    let right = run_resumable::<cotoroid_core::CoreError>(
        world.clone(),
        run(&ids, end),
        driver.clone(),
        &mut |_, _, _| Ok(()),
    )
    .expect("runs");
    assert_eq!(right.snapshot_chain(save_at), full.snapshot_chain(save_at));
    assert_eq!(right.report.hash, tail);
    assert_eq!(
        ids.iter().map(|c| c.id.0).collect::<Vec<_>>(),
        vec![2, 3, 4]
    );

    // Words that are not the save's (one fewer, or another tick) keep their
    // ids and are reported.
    let (kept, how) = continue_script_ids(&given[1..], save_at, &driver.script);
    assert_eq!(how, ScriptIds::Differs { saved: 3, given: 2 });
    assert_eq!(kept, given[1..].to_vec());
    let mut moved = given.clone();
    moved[0].tick += 1;
    let (kept, how) = continue_script_ids(&moved, save_at, &driver.script);
    assert_eq!(how, ScriptIds::Differs { saved: 3, given: 3 });
    assert_eq!(kept, moved);
    // A save with no marks (made before they existed) is reported too.
    let (_, how) = continue_script_ids(&given, save_at, &[]);
    assert_eq!(how, ScriptIds::Differs { saved: 0, given: 3 });
}

#[test]
fn a_driver_without_script_marks_encodes_as_it_did_before() {
    #[derive(serde::Serialize)]
    struct Before {
        next_id: u64,
        prompts: Vec<cotoroid_core::world_save::PromptRecord>,
    }
    let now = DriverState::starting_at(7);
    let before = Before {
        next_id: 7,
        prompts: Vec::new(),
    };
    let a = cotoroid_save::native::csb::to_vec(&now).expect("encodes");
    let b = cotoroid_save::native::csb::to_vec(&before).expect("encodes");
    assert_eq!(a, b, "an empty mark list is not encoded");
    // ... and the old encoding decodes with no marks.
    let back: DriverState = cotoroid_save::native::csb::from_slice(&b).expect("decodes");
    assert_eq!(back, now);
}

/// A host tool can end a run early, and that run is the same run up to there; a
/// state hash follows the world and the driver and nothing else.
#[test]
fn a_run_ended_early_is_the_same_run_up_to_there_and_a_state_hash_follows_the_state() {
    use cotoroid_core::world_save::run::run_resumable_until;
    use cotoroid_core::world_save::state_hash;

    let go = |end: u64, stop_at: Option<u64>| {
        run_resumable_until::<cotoroid_core::CoreError>(
            World::synthetic(7),
            RunPlan {
                script: &[],
                end_tick: end,
                plan: None,
                forced: &[],
                tick_hashes: false,
            },
            DriverState::starting_at(1),
            &mut |_, _, _| Vec::new(),
            &mut |_, _| {},
            &mut |_, _, _| Ok(()),
            &mut |t| Some(t) == stop_at,
        )
        .expect("the run")
    };
    let planned = go(400, None);
    let stopped = go(1_000, Some(400));
    assert_eq!(stopped.world.tick().0, 400);
    assert_eq!(stopped.report.hash, planned.report.hash);
    let a = state_hash(&planned.world, Some(&planned.driver)).expect("hash");
    let b = state_hash(&stopped.world, Some(&stopped.driver)).expect("hash");
    assert_eq!(a, b);
    let later = go(401, None);
    assert_ne!(
        a,
        state_hash(&later.world, Some(&later.driver)).expect("hash")
    );
    assert_ne!(a, state_hash(&planned.world, None).expect("hash"));
}

// ---- bringing a save forward onto other content (ADR-0031 amendment 26) -----------------

mod bring_forward {
    use std::sync::Arc;

    use cotoroid_core::TalkTable;
    use cotoroid_core::world_save::{Change, RestoreMode, Restored, restore_world_with};
    use cotoroid_formats::tlk::{Tlk, TlkRecord};

    use super::*;

    fn talk(text: &str) -> Arc<TalkTable> {
        let mut t = Tlk::new(0);
        t.push(TlkRecord::with_text(text).expect("record"));
        Arc::new(TalkTable::parse(t.to_bytes().expect("tlk bytes")).expect("talk table"))
    }

    fn restore_in(
        bytes: &[u8],
        manager: &mut ResourceManager,
        talk: Option<Arc<TalkTable>>,
        mode: RestoreMode,
    ) -> Result<Restored, RestoreError> {
        let save = NativeSave::parse(bytes).expect("parses");
        restore_world_with(
            &save,
            RestoreContext {
                manager,
                profile: PROFILE,
                talk,
                module_source: None,
            },
            mode,
        )
    }

    fn forward(
        bytes: &[u8],
        manager: &mut ResourceManager,
        talk: Option<Arc<TalkTable>>,
    ) -> Result<Restored, RestoreError> {
        restore_in(bytes, manager, talk, RestoreMode::BringForward)
    }

    /// The `(kind, name, change)` of every item brought forward.
    fn changed(r: &Restored) -> Vec<(String, String, Change)> {
        r.brought_forward
            .as_ref()
            .expect("brought forward")
            .changed
            .iter()
            .map(|c| (c.kind.clone(), c.name.clone(), c.change))
            .collect()
    }

    fn has(r: &Restored, kind: &str, name: &str) -> bool {
        changed(r).iter().any(|(k, n, _)| k == kind && n == name)
    }

    fn unsafe_items(err: &RestoreError) -> Vec<(String, String, String)> {
        match err {
            RestoreError::Unsafe(items) => items
                .iter()
                .map(|i| (i.kind.clone(), i.name.clone(), i.why.clone()))
                .collect(),
            other => panic!("not an unsafe refusal: {other}"),
        }
    }

    fn global(w: &World, name: &str) -> i8 {
        w.scripts()
            .expect("scripts")
            .globals
            .numbers
            .get(name)
            .copied()
            .unwrap_or(0)
    }

    /// Content that reads the same restores exactly: no report, the same
    /// world, and a save of it is the very file it came from.
    #[test]
    fn matching_content_brought_forward_is_the_exact_restore() {
        let (m, bytes) = powers_save_at(50);
        let exact =
            restore_in(&bytes, &mut m.manager(), None, RestoreMode::Exact).expect("exact restore");
        let r = forward(&bytes, &mut m.manager(), None).expect("restores");
        assert!(r.brought_forward.is_none());
        assert_eq!(r.header, exact.header);
        assert_eq!(
            without_debug(&save_bytes(&r.world, &info())),
            without_debug(&bytes),
            "the very save"
        );
        let (mut a, mut b) = (exact.world, r.world);
        for t in 51..=400 {
            assert_eq!(
                a.step(&fight_script(t)),
                b.step(&fight_script(t)),
                "tick {t}"
            );
        }
    }

    /// Another talk table refuses an exact restore;
    /// brought forward, the world reads the new table and the report names
    /// it.
    #[test]
    fn another_talk_table_is_brought_forward_and_its_text_is_read() {
        let m = powers_module();
        let mut w = powers_world(&m, 3);
        w.attach_talk_table(talk("old words"));
        for t in 1..=50 {
            w.step(&fight_script(t));
        }
        let bytes = save_bytes(&w, &info());
        let err = restore_in(
            &bytes,
            &mut m.manager(),
            Some(talk("new words")),
            RestoreMode::Exact,
        )
        .expect_err("strict refuses");
        assert_eq!(err.code(), "content:talk table");
        assert!(err.content_differs());
        let r = forward(&bytes, &mut m.manager(), Some(talk("new words"))).expect("forward");
        assert_eq!(
            changed(&r),
            [(
                "talk table".to_owned(),
                "dialog.tlk".to_owned(),
                Change::Changed
            )]
        );
        assert_eq!(
            r.brought_forward.as_ref().expect("report").summary(),
            "talk table"
        );
        assert_eq!(
            r.world.talk_table().and_then(|t| t.text(0)).as_deref(),
            Some("new words")
        );
    }

    /// A party member's creature template that the content changed (a mod
    /// that reworks a companion) is brought forward: the kit is the one the
    /// current content builds, so the next save restores exactly on it. The
    /// owner's late-game save took most of an hour here, the changed kit
    /// being built again in every module of the save for every world.
    #[test]
    fn a_changed_spawn_kit_is_brought_forward_and_the_next_save_pins_it() {
        let m = screen_module();
        let mut w = party_common::load(&m);
        for _ in 0..5 {
            w.step(&[]);
        }
        let bytes = save_bytes(&w, &info());
        let mut changed_m = screen_module();
        changed_m.set(
            &format!("{SCREEN_TEMPLATE}.utc"),
            "Tag",
            Value::ExoString("PA_OTHER".to_owned()),
        );
        let r = forward(&bytes, &mut changed_m.manager(), None).expect("forward");
        assert!(has(&r, "spawn kit", SCREEN_TEMPLATE), "{:?}", changed(&r));
        assert!(r.world.has_spawn_kit(SCREEN_TEMPLATE));
        let again = save_bytes(&r.world, &info());
        restore_bytes(&again, &mut changed_m.manager()).expect("the next save pins the new kit");
        restore_bytes(&again, &mut m.manager()).expect_err("and is refused on the old content");
    }

    #[test]
    fn changed_rules_are_brought_forward() {
        let (mut m, bytes) = powers_save_at(50);
        let mut g = cotoroid_formats::twoda::TwoDa::parse(&spells_2da()).expect("table");
        g.rows[0].cells[2] = Some("6".into());
        m.file("spells.2da", g.to_binary().expect("table bytes"));
        let r = forward(&bytes, &mut m.manager(), None).expect("forward");
        assert!(has(&r, "rules", "tables"), "{:?}", changed(&r));
    }

    /// A changed item template is taken; the next save pins it and restores
    /// exactly on the new content, as a new run.
    #[test]
    fn a_changed_item_template_is_brought_forward_and_the_next_save_pins_it() {
        let mut m = items_common::items_module();
        let world = m.load(ScriptMode::Strict).world;
        let bytes = save_bytes(&world, &info());
        let mut g = Gff::parse(&m.current("syn_sword.uti").expect("item")).expect("gff");
        g.root.push("StackSize", Value::Word(9));
        m.file("syn_sword.uti", g.to_bytes().expect("item bytes"));
        let r = forward(&bytes, &mut m.manager(), None).expect("forward");
        assert!(
            changed(&r).contains(&(
                "item template".to_owned(),
                "syn_sword".to_owned(),
                Change::Changed
            )),
            "{:?}",
            changed(&r)
        );
        let report = r.brought_forward.clone().expect("report");
        assert_ne!(report.from_fingerprint, report.to_fingerprint);
        assert_eq!(r.header.content_fingerprint, report.to_fingerprint);
        // The run is a new one: its origin says so, and a save of it records it.
        assert_eq!(r.header.origin, info().origin.continued());
        let next_info = SaveInfo {
            origin: r.header.origin.clone(),
            ..info()
        };
        let next = save_bytes(&r.world, &next_info);
        let again = restore_in(&next, &mut m.manager(), None, RestoreMode::Exact)
            .expect("the next save restores exactly on the new content");
        assert!(again.brought_forward.is_none());
        assert_eq!(again.header.content_fingerprint, report.to_fingerprint);
        assert_eq!(again.header.origin, r.header.origin);
        assert_eq!(again.world.snapshot(), r.world.snapshot());
    }

    /// A conversation that ends by itself after its one line.
    fn one_line_module(text: u32) -> TestModule {
        use dialogue_common::{conversation, entry, link, module_with, strref};
        module_with(&conversation(
            vec![entry(strref(text), vec![])],
            vec![],
            vec![link(0)],
        ))
    }

    #[test]
    fn a_changed_conversation_is_brought_forward_unless_it_is_in_progress() {
        let m = one_line_module(1);
        let changed_content = one_line_module(2);
        let mut world = dialogue_common::load(&m).world;
        let (_, snap) = dialogue_common::run(&mut world, 5);
        assert!(snap.dialogue.is_some(), "the conversation is in progress");
        let during = save_bytes(&world, &info());
        let (_, snap) = dialogue_common::run(&mut world, 400);
        assert!(snap.dialogue.is_none(), "the conversation ended");
        let after = save_bytes(&world, &info());

        let r = forward(&after, &mut changed_content.manager(), None).expect("forward");
        assert!(
            has(&r, "dialogue", dialogue_common::DLG),
            "{:?}",
            changed(&r)
        );
        let err =
            forward(&during, &mut changed_content.manager(), None).expect_err("mid-conversation");
        assert_eq!(err.code(), "unsafe");
        let items = unsafe_items(&err);
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0].0, "dialogue");
        assert_eq!(items[0].1, dialogue_common::DLG);
        assert!(
            items[0].2.contains("during this conversation"),
            "{}",
            items[0].2
        );
    }

    /// A new version of a conversation that names a script the save never
    /// loaded brings the script in too, as the module load would.
    #[test]
    fn a_script_a_changed_conversation_names_is_brought_in() {
        use dialogue_common::{conversation, entry, link, module_with, strref};
        let m = one_line_module(1);
        let mut world = dialogue_common::load(&m).world;
        dialogue_common::run(&mut world, 400);
        let bytes = save_bytes(&world, &info());
        let mut node = entry(strref(1), vec![]);
        node.script = Some(cotoroid_formats::gff::ResRef::new("syn_fw_new"));
        let mut changed_content = module_with(&conversation(vec![node], vec![], vec![link(0)]));
        changed_content.script("syn_fw_new", dialogue_common::set_flag(1));
        let r = forward(&bytes, &mut changed_content.manager(), None).expect("forward");
        assert!(
            changed(&r).contains(&("program".to_owned(), "syn_fw_new".to_owned(), Change::Added)),
            "{:?}",
            changed(&r)
        );
        assert!(
            r.world
                .scripts()
                .expect("scripts")
                .engine
                .program("syn_fw_new")
                .is_some()
        );
    }

    /// The impact script has not run at tick 50, so nothing suspended is in
    /// it: its new version is taken and runs when the cast lands.
    #[test]
    fn a_changed_program_nothing_suspended_refers_to_is_brought_forward() {
        let (m, bytes) = powers_save_at(50);
        let mut changed_content = powers_module();
        changed_content.script(
            "syn_imp",
            vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(1)])],
        );
        let exact = restore_in(&bytes, &mut m.manager(), None, RestoreMode::Exact).expect("exact");
        let r = forward(&bytes, &mut changed_content.manager(), None).expect("forward");
        assert_eq!(
            changed(&r)
                .iter()
                .filter(|(k, _, _)| k == "program")
                .map(|(_, n, c)| (n.clone(), *c))
                .collect::<Vec<_>>(),
            [("syn_imp".to_owned(), Change::Changed)],
            "{:?}",
            changed(&r)
        );
        let (mut old, mut new) = (exact.world, r.world);
        for t in 51..=200 {
            old.step(&fight_script(t));
            new.step(&fight_script(t));
        }
        assert_eq!(global(&new, "syn_num"), 1, "the new impact script ran");
        assert_eq!(global(&old, "syn_num"), 0, "the old one sets nothing yet");
    }

    /// The module-load script left a 4 s `DelayCommand` in the scheduler: a
    /// new version of it would resume the saved instruction offset in other
    /// code, so bringing forward is refused with the program named.
    #[test]
    fn a_changed_program_a_delay_command_waits_in_is_unsafe() {
        let (_, bytes) = powers_save_at(50);
        let mut changed_content = powers_module();
        changed_content.script(
            "syn_sv_load",
            vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(2)])],
        );
        let err = forward(&bytes, &mut changed_content.manager(), None).expect_err("unsafe");
        let items = unsafe_items(&err);
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(
            (items[0].0.as_str(), items[0].1.as_str()),
            ("program", "syn_sv_load")
        );
        assert!(items[0].2.starts_with("1 suspended"), "{}", items[0].2);
        assert!(err.to_string().contains("syn_sv_load"), "{err}");
    }

    /// An `ActionDoCommand` waiting in an action queue holds code of the
    /// script that queued it, as a `DelayCommand` does.
    #[test]
    fn a_changed_program_an_action_do_command_waits_in_is_unsafe() {
        let mut m = TestModule::new();
        m.script(
            "syn_fw_load",
            vec![d(
                "AssignCommand",
                vec![
                    tag("SYN_CREATURE"),
                    act(vec![
                        d("ActionWait", vec![E::F(30.0)]),
                        d(
                            "ActionDoCommand",
                            vec![act(vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(5)])])],
                        ),
                    ]),
                ],
            )],
        );
        m.on_module_load("syn_fw_load");
        let mut world = m.load(ScriptMode::Strict).world;
        for _ in 0..30 {
            world.step(&[]);
        }
        let queued = world
            .scripts()
            .expect("scripts")
            .objects
            .values()
            .flat_map(|o| o.actions.iter())
            .filter(|a| matches!(a.action, Action::DoCommand(_)))
            .count();
        assert_eq!(queued, 1, "the ActionDoCommand waits behind the ActionWait");
        let bytes = save_bytes(&world, &info());
        let mut changed_content = m.clone();
        changed_content.script(
            "syn_fw_load",
            vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(6)])],
        );
        let err = forward(&bytes, &mut changed_content.manager(), None).expect_err("unsafe");
        let items = unsafe_items(&err);
        assert_eq!(
            (items[0].0.as_str(), items[0].1.as_str()),
            ("program", "syn_fw_load")
        );
    }

    /// A Cotoroid Fix wraps a script (ADR-0063): the script's name now holds
    /// the pre-hook and the original is served, byte for byte, under an
    /// alias. An `ActionDoCommand` captured in the original resumes in the
    /// alias, so the save is brought forward and the command still runs
    /// (ADR-0031 amendment 38; Galon Lor's script).
    #[test]
    fn a_continuation_resumes_in_the_same_bytes_under_another_name() {
        let mut m = TestModule::new();
        let original = vec![d(
            "AssignCommand",
            vec![
                tag("SYN_CREATURE"),
                act(vec![
                    d("ActionWait", vec![E::F(30.0)]),
                    d(
                        "ActionDoCommand",
                        vec![act(vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(5)])])],
                    ),
                ]),
            ],
        )];
        m.script("syn_fw_load", original.clone());
        m.on_module_load("syn_fw_load");
        let mut world = m.load(ScriptMode::Strict).world;
        for _ in 0..30 {
            world.step(&[]);
        }
        let bytes = save_bytes(&world, &info());
        let mut wrapped = m.clone();
        wrapped.script(
            "syn_fw_load",
            vec![d("ExecuteScript", vec![s("syn_fw_orig"), E::SelfObj])],
        );
        wrapped.script("syn_fw_orig", original);
        let r = forward(&bytes, &mut wrapped.manager(), None).expect("brought forward");
        assert!(
            changed(&r).contains(&(
                "program".to_owned(),
                "syn_fw_load".to_owned(),
                Change::Changed
            )),
            "{:?}",
            changed(&r)
        );
        let mut world = r.world;
        for _ in 0..2400 {
            world.step(&[]);
        }
        assert_eq!(global(&world, "syn_num"), 5, "the command ran in the alias");

        // Without the alias the same change is still refused.
        let mut changed_content = m.clone();
        changed_content.script(
            "syn_fw_load",
            vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(6)])],
        );
        forward(&bytes, &mut changed_content.manager(), None).expect_err("unsafe");
    }

    #[test]
    fn another_engine_action_table_is_unsafe() {
        let (_, bytes) = powers_save_at(50);
        let mut other_nss = powers_module();
        let mut nss = other_nss.current("nwscript.nss").expect("nss");
        nss.extend_from_slice(b"\nint SYN_EXTRA_CONSTANT = 1;\n");
        other_nss.file("nwscript.nss", nss);
        let err = forward(&bytes, &mut other_nss.manager(), None).expect_err("unsafe");
        assert!(
            unsafe_items(&err).iter().any(|(k, _, _)| k == "nwscript"),
            "{err}"
        );
    }

    /// Two restores brought forward from the same save run the same.
    #[test]
    fn a_world_brought_forward_runs_deterministically() {
        let (_, bytes) = powers_save_at(50);
        let mut changed_content = powers_module();
        changed_content.script(
            "syn_imp",
            vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(1)])],
        );
        let mut a = forward(&bytes, &mut changed_content.manager(), None)
            .expect("forward")
            .world;
        let mut b = forward(&bytes, &mut changed_content.manager(), None)
            .expect("forward")
            .world;
        for t in 51..=600 {
            assert_eq!(
                a.step(&fight_script(t)),
                b.step(&fight_script(t)),
                "tick {t}"
            );
        }
    }
}

/// Save migrations (ADR-0055): a save of an earlier protocol is migrated
/// by its steps, restores and resumes; the frozen fixture of every protocol
/// from the floor still restores.
mod migration {
    use super::*;
    use cotoroid_core::world_save::migrate::{Step, WorldFix, tree};
    use cotoroid_core::world_save::{
        Migrations, RestoreMode, Restored, SAVE_SCHEMA_VERSION, restore_world_migrating,
    };
    use cotoroid_save::native::{CsbValue, csb};

    const OLD: u32 = SAVE_SCHEMA_VERSION - 1;
    const OLD_NAME: &str = "steer_units_before";

    /// What an "older build" wrote: the steering rate under another name.
    fn make_old(payload: &mut CsbValue) -> Result<(), String> {
        tree::each_world(payload, &mut |w| {
            w.rename_field("steer_turn_units", OLD_NAME)
                .then_some(())
                .ok_or_else(|| "no steer_turn_units".to_owned())
        })
    }

    /// The step from it: the field's name back.
    fn rename_back(payload: &mut CsbValue) -> Result<(), String> {
        tree::each_world(payload, &mut |w| {
            w.rename_field(OLD_NAME, "steer_turn_units")
                .then_some(())
                .ok_or_else(|| format!("no field `{OLD_NAME}`"))
        })
    }

    fn at_tick_300(w: &mut World) -> Result<(), String> {
        (w.tick().0 == 300)
            .then_some(())
            .ok_or_else(|| "not the saved tick".to_owned())
    }

    fn refuse(_: &mut World) -> Result<(), String> {
        Err("this step's world fix refuses".into())
    }

    const fn step(content_digests: bool, world: Option<WorldFix>) -> Step {
        Step {
            from: OLD,
            what: "steering rate renamed (test)",
            payload: rename_back,
            world,
            content_digests,
        }
    }

    const PLAIN: &[Step] = &[step(false, Some(at_tick_300))];
    const DIGESTS: &[Step] = &[step(true, None)];
    const REFUSING: &[Step] = &[step(false, Some(refuse))];

    fn set(steps: &[Step]) -> Migrations<'_> {
        Migrations {
            floor: OLD,
            current: SAVE_SCHEMA_VERSION,
            steps,
        }
    }

    /// The powers world at 300 (a cast, a timed effect, continuations and
    /// combat in flight), saved as the older protocol would have.
    fn old_save() -> (TestModule, World, NativeSave) {
        let (m, bytes) = powers_save_at(300);
        let (world, _) = restore_bytes(&bytes, &mut m.manager()).expect("restores");
        let save = NativeSave::parse(&bytes).expect("parses");
        let mut tree = csb::to_value(&save.payload).expect("tree");
        make_old(&mut tree).expect("rewrites");
        let mut header = save.header.clone();
        header.schema_version = OLD;
        header.payload_bytes = 0;
        header.payload_sha256 = String::new();
        let mut old = NativeSave::new(header, csb::from_value(&tree).expect("encodes"));
        let old = NativeSave::parse(&old.to_bytes().expect("writes")).expect("parses");
        (m, world, old)
    }

    fn restore(
        save: &NativeSave,
        m: &TestModule,
        mode: RestoreMode,
        migrations: &Migrations<'_>,
    ) -> Result<Restored, RestoreError> {
        restore_world_migrating(
            save,
            RestoreContext {
                manager: &mut m.manager(),
                profile: PROFILE,
                talk: None,
                module_source: None,
            },
            mode,
            migrations,
        )
    }

    #[test]
    fn a_save_one_protocol_old_is_migrated_and_resumes_exactly() {
        let (m, mut straight, old) = old_save();
        let restored = restore(&old, &m, RestoreMode::Exact, &set(PLAIN)).expect("migrates");
        let migrated = restored.migrated.clone().expect("a migration");
        assert_eq!((migrated.from, migrated.to), (OLD, SAVE_SCHEMA_VERSION));
        assert_eq!(migrated.steps, ["steering rate renamed (test)"]);
        assert!(!migrated.content_digests);
        assert!(restored.brought_forward.is_none());
        assert_eq!(restored.header.schema_version, SAVE_SCHEMA_VERSION);
        assert_eq!(restored.header.origin, info().origin.continued());
        let mut world = restored.world;
        assert_eq!(world.snapshot(), straight.snapshot());
        assert_eq!(
            restored.header.snapshot_hash,
            snapshot_hash(&straight).expect("hash")
        );
        for t in 301..=700 {
            assert_eq!(
                world.step(&fight_script(t)),
                straight.step(&fight_script(t)),
                "tick {t}"
            );
        }
        // The next save is an ordinary save of this build, and restores exactly.
        let bytes = save_bytes(&world, &info());
        let (again, _) = restore_bytes(&bytes, &mut m.manager()).expect("restores");
        assert_eq!(again.snapshot(), world.snapshot());
    }

    #[test]
    fn a_step_that_changes_content_digests_takes_the_content_as_bringing_forward() {
        let (m, straight, old) = old_save();
        let restored = restore(&old, &m, RestoreMode::Exact, &set(DIGESTS)).expect("migrates");
        assert!(restored.migrated.expect("migrated").content_digests);
        // Nothing in the content differs, so nothing was brought forward.
        assert!(restored.brought_forward.is_none());
        assert_eq!(restored.world.snapshot(), straight.snapshot());
    }

    #[test]
    fn a_migrated_save_on_other_content_is_refused_or_brought_forward() {
        let (_, _, old) = old_save();
        let mut changed = powers_module();
        changed.script(
            "syn_sv_beat",
            vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(1)])],
        );
        let err = restore(&old, &changed, RestoreMode::Exact, &set(PLAIN)).expect_err("differs");
        assert!(err.content_differs(), "{err}");
        let r = restore(&old, &changed, RestoreMode::BringForward, &set(PLAIN)).expect("forward");
        assert!(r.migrated.is_some());
        let forward = r.brought_forward.expect("brought forward");
        assert_eq!(forward.origin, info().origin.continued());
        assert_eq!(r.header.schema_version, SAVE_SCHEMA_VERSION);
    }

    #[test]
    fn a_protocol_without_its_steps_or_a_refusing_step_is_refused() {
        let (m, _, old) = old_save();
        let none = Migrations {
            floor: SAVE_SCHEMA_VERSION,
            current: SAVE_SCHEMA_VERSION,
            steps: &[],
        };
        let err = restore(&old, &m, RestoreMode::Exact, &none).expect_err("no step");
        assert_eq!(err.code(), format!("schema:{OLD}"));
        let err = restore(&old, &m, RestoreMode::Exact, &set(REFUSING)).expect_err("refuses");
        assert_eq!(err.code(), format!("migration:{OLD}"));
        assert!(err.to_string().contains("refuses"), "{err}");
        // A payload the step does not recognise (a save of this build
        // labelled as the older one) names the step's complaint.
        let (_, bytes) = powers_save_at(300);
        let mut wrong = NativeSave::parse(&bytes).expect("parses");
        wrong.header.schema_version = OLD;
        let err = restore(&wrong, &m, RestoreMode::Exact, &set(PLAIN)).expect_err("refuses");
        assert_eq!(err.code(), format!("migration:{OLD}"));
        assert!(err.to_string().contains(OLD_NAME), "{err}");
    }
}

// ---- the globals a save holds (`saves cotoroid inspect --globals`) ---------------------

#[test]
fn a_save_lists_its_set_globals_and_leaves_unset_ones_out() {
    let mut m = TestModule::new();
    m.script(
        "t_set",
        vec![
            d("SetGlobalNumber", vec![s("syn_num"), E::I(7)]),
            d("SetGlobalBoolean", vec![s("syn_flag"), E::I(1)]),
        ],
    );
    m.on_module_load("t_set");
    let mut loaded = m.load(ScriptMode::Strict);
    loaded.world.step(&[]);
    let save = NativeSave::parse(&save_bytes(&loaded.world, &info())).expect("parses");
    let globals = cotoroid_core::world_save::save_globals(&save).expect("decodes");
    assert_eq!(
        globals,
        vec![
            ("syn_flag".to_owned(), "true".to_owned()),
            ("syn_num".to_owned(), "7".to_owned()),
        ]
    );

    let empty = TestModule::new().load(ScriptMode::Strict);
    let save = NativeSave::parse(&save_bytes(&empty.world, &info())).expect("parses");
    assert!(
        cotoroid_core::world_save::save_globals(&save)
            .expect("decodes")
            .is_empty()
    );
}

// ---- an endless zero-delay loop ---------------------------------------------------

/// A hook that signals itself again through `DelayCommand(0.0)`, started at
/// module load: every tick runs the hop limit's chain and puts the next link
/// off (ADR-0012 amendment 44).
fn zero_delay_loop_module() -> TestModule {
    let signal = |to: E| {
        d(
            "SignalEvent",
            vec![to, call("EventUserDefined", vec![E::I(1)])],
        )
    };
    let mut m = TestModule::new();
    m.script(
        "syn_loop_ud",
        vec![d(
            "DelayCommand",
            vec![E::F(0.0), act(vec![signal(E::SelfObj)])],
        )],
    )
    .script("syn_loop_load", vec![signal(tag("SYN_CREATURE"))])
    .hook("syn_c.utc", "ScriptUserDefine", "syn_loop_ud")
    .on_module_load("syn_loop_load");
    m
}

#[test]
fn a_save_in_the_middle_of_an_endless_zero_delay_loop_resumes_exactly() {
    // The hop count lives only inside a script phase: a save between ticks
    // holds a put-off job like any other, and the chain that resumes is the
    // chain that was never saved.
    let m = zero_delay_loop_module();
    let manager = || m.manager();
    let world = m.load(ScriptMode::Strict).world;
    let seen = check(Case {
        name: "endless zero-delay loop",
        manager: &manager,
        world,
        script: &|_| Vec::new(),
        end: 40,
        saves: (0..40).collect(),
    });
    assert!(seen.contains("continuation"), "{seen:?}");
}
