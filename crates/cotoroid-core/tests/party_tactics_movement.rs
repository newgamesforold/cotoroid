// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! ADR-0056, phase 4: with Smart party tactics, companions walk round the
//! mines the party has found, and a badly hurt companion with no heal coming falls
//! back and fights again once healed. With Classic nothing changes, and the
//! leader's own paths, solo mode, conversations and the player's orders are
//! left alone.
//!
//! Room 0 of the synthetic area is replaced by an open 6 x 10 m floor. The
//! companions `SYN_M` and `SYN_B` join the party at load; the hostiles
//! `SYN_H` and `SYN_G` are added where a test wants them (faction 1). The
//! synthetic trigger `SYN_TRIG` is made a trap of the content (a 1 m square;
//! `TrapDetectable` 0, so only `SetTrapDetectedBy` finds it). Synthetic
//! content only.

use crate::combat_common;
use crate::dialogue_common;
use crate::interact_common;
use crate::perception_common;
use crate::scripts_common;

use cotoroid_core::ai::safety::retreating;
use cotoroid_core::world_save::without_debug;

use cotoroid_core::World;
use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::WALKABLE_MATERIAL;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_formats::gff::Value;
use cotoroid_formats::walkmesh::{Walkmesh, WalkmeshKind};
use cotoroid_protocol::{
    CommandOutcome, CoreCommand, CoreEvent, EntityId, PartyTactics, Position, QueueMode,
};
use cotoroid_save::native::NativeSave;

use combat_common::{add_rules_tables, cmd, combat_model, outcome};
use interact_common::move_object;
use perception_common::{add_creature, by_tag, obj, set_creature};
use scripts_common::{E, St, TestModule, act, call, d, s};

/// Every creature's hit points.
const HP: i16 = 200;
/// The power row of the synthetic heal.
const HEAL: i32 = 0;

/// Room 0 as an open floor of 1 m squares, `w` by `h`, at the origin.
pub(crate) fn open_room(w: u32, h: u32) -> Vec<u8> {
    let mut m = Walkmesh::new(WalkmeshKind::Area);
    for y in 0..=h {
        for x in 0..=w {
            #[allow(clippy::cast_precision_loss)]
            m.vertices.push([x as f32, y as f32, 0.0]);
        }
    }
    let at = |x: u32, y: u32| y * (w + 1) + x;
    for y in 0..h {
        for x in 0..w {
            m.push_face(
                [at(x, y), at(x + 1, y), at(x + 1, y + 1)],
                WALKABLE_MATERIAL,
            );
            m.push_face(
                [at(x, y), at(x + 1, y + 1), at(x, y + 1)],
                WALKABLE_MATERIAL,
            );
        }
    }
    m.perimeters.push(0);
    m.to_bytes().expect("wok")
}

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
            "exclusion",
        ],
        &[&[
            "Heal", "50", "5", "****", "1", "ip0", "0x1408", "3", "M", "syn_heal", "170", "1330",
            "0", "hand", "0", "0x00",
        ]],
    )
    .to_binary()
    .expect("2da")
}

/// What a test puts in the room (metres).
#[derive(Clone)]
struct Scene {
    m: (f32, f32),
    /// `SYN_B`, when it is in the party.
    b: Option<(f32, f32)>,
    /// `SYN_H`, then `SYN_G`.
    foes: Vec<(f32, f32)>,
    /// The trap's corner (a 1 m square from there), when there is one.
    trap: Option<(f32, f32)>,
    /// The party has found it.
    detected: bool,
    /// Appended to the module-load script.
    extra: Vec<St>,
}

impl Default for Scene {
    fn default() -> Self {
        Self {
            m: (1.5, 1.5),
            b: Some((4.5, 1.5)),
            foes: Vec::new(),
            trap: None,
            detected: false,
            extra: Vec::new(),
        }
    }
}

fn module(scene: &Scene) -> TestModule {
    let mut m = perception_common::module();
    add_rules_tables(&mut m);
    m.file("syn_r0.wok", open_room(6, 10));
    m.file("syn_mc.mdl", combat_model());
    m.file("spells.2da", spells_2da());
    m.script(
        "syn_heal",
        vec![d(
            "ApplyEffectToObject",
            vec![
                E::I(0),
                call("EffectHeal", vec![E::I(60)]),
                call("GetSpellTargetObject", vec![]),
                E::F(0.0),
            ],
        )],
    );
    // Out of the way: the module's own creature and both placeables.
    move_object(&mut m, "Creature List", 0, 40.0, 40.0);
    move_object(&mut m, "Placeable List", 0, 40.0, 40.0);
    move_object(&mut m, "Placeable List", 1, 41.0, 40.0);
    match scene.trap {
        Some((x, y)) => {
            for (label, v) in [
                ("TrapFlag", 1),
                ("TrapType", 1),
                ("TrapDetectable", 0),
                ("TrapDetectDC", 99),
                ("TrapDisarmable", 1),
                ("DisarmDC", 12),
                ("TrapOneShot", 0),
            ] {
                m.set("syn_t.utt", label, Value::Byte(v));
            }
            m.set("syn_t.utt", "Faction", Value::Word(1));
            move_object(&mut m, "TriggerList", 0, x, y);
        }
        None => move_object(&mut m, "TriggerList", 0, 40.0, 40.0),
    }
    add_creature(
        &mut m,
        "syn_m",
        "SYN_M",
        (scene.m.0, scene.m.1, 0.0),
        2,
        Some(3),
    );
    let mut members = vec!["syn_m"];
    if let Some((x, y)) = scene.b {
        add_creature(&mut m, "syn_b", "SYN_B", (x, y, 0.0), 2, Some(3));
        members.push("syn_b");
    }
    let mut all = members.clone();
    for (k, (x, y)) in scene.foes.iter().enumerate() {
        let (name, tag) = [("syn_h", "SYN_H"), ("syn_g", "SYN_G")][k];
        add_creature(&mut m, name, tag, (*x, *y, 0.0), 1, Some(3));
        all.push(name);
    }
    for t in all {
        for label in ["MaxHitPoints", "CurrentHitPoints", "HitPoints"] {
            set_creature(&mut m, t, label, Value::Short(HP));
        }
    }
    // The companions attack the enemy they see and, at the end of each
    // round, `SYN_H` again (as the content's AI scripts would).
    let perceived = || call("GetLastPerceived", vec![]);
    m.script(
        "syn_pm_notice",
        vec![St::If(
            call("GetLastPerceptionSeen", vec![]),
            vec![St::If(
                call("GetIsEnemy", vec![perceived(), E::SelfObj]),
                vec![d("ActionAttack", vec![perceived(), E::I(0)])],
                vec![],
            )],
            vec![],
        )],
    );
    m.script(
        "syn_pm_endr",
        vec![
            d("ClearAllActions", vec![]),
            d("ActionAttack", vec![obj("SYN_H"), E::I(0)]),
        ],
    );
    for t in &members {
        let utc = format!("{t}.utc");
        m.hook(&utc, "ScriptOnNotice", "syn_pm_notice");
        m.hook(&utc, "ScriptEndRound", "syn_pm_endr");
    }
    let mut body = vec![d("AddPartyMember", vec![E::I(2), obj("SYN_M")])];
    if scene.b.is_some() {
        body.push(d("AddPartyMember", vec![E::I(3), obj("SYN_B")]));
    }
    if scene.trap.is_some() && scene.detected {
        body.push(d(
            "SetTrapDetectedBy",
            vec![obj("SYN_TRIG"), call("GetFirstPC", vec![])],
        ));
    }
    body.extend(scene.extra.iter().cloned());
    m.script("syn_pm_join", body);
    m.on_module_load("syn_pm_join");
    m
}

fn load(m: &TestModule, seed: u64) -> World {
    m.load_seeded(
        ScriptConfig {
            mode: ScriptMode::Strict,
            ..ScriptConfig::default()
        },
        seed,
    )
    .world
}

fn set(world: &mut World, tactics: PartyTactics) {
    let (events, _) = world.step(&[cmd(900, CoreCommand::SetPartyTactics { tactics })]);
    assert!(matches!(
        outcome(&events, 900),
        Some(CommandOutcome::Accepted { .. })
    ));
}

fn setup(scene: &Scene, tactics: PartyTactics, seed: u64) -> (TestModule, World) {
    let m = module(scene);
    let mut world = load(&m, seed);
    set(&mut world, tactics);
    (m, world)
}

/// Steps `n` ticks; no script may abort or call an unimplemented routine.
fn run(world: &mut World, n: u64) -> Vec<CoreEvent> {
    let events = perception_common::run(world, n);
    let stats = world.script_stats().expect("scripts are on");
    assert!(stats.aborted.is_empty(), "aborted: {:?}", stats.aborted);
    assert_eq!(stats.fallback_calls, 0, "{:?}", stats.fallback_by_routine);
    events
}

/// Steps `n` ticks and returns where `who` stood after each.
fn track(world: &mut World, who: EntityId, n: u64) -> Vec<Position> {
    (0..n)
        .map(|_| {
            run(world, 1);
            world.placement(who).expect("placed").0
        })
        .collect()
}

fn at(x: f32, y: f32) -> E {
    call("Location", vec![E::V(x, y, 0.0), E::F(0.0)])
}

/// `DelayCommand(sec, AssignCommand(who, ActionMoveToLocation(x, y)))`.
fn moves_at(sec: f32, who: &str, x: f32, y: f32) -> St {
    d(
        "DelayCommand",
        vec![
            E::F(sec),
            act(vec![d(
                "AssignCommand",
                vec![
                    obj(who),
                    act(vec![d("ActionMoveToLocation", vec![at(x, y), E::I(1)])]),
                ],
            )]),
        ],
    )
}

/// `DelayCommand(sec, AssignCommand(who, ActionAttack(target)))`.
fn attacks_at(sec: f32, who: &str, target: E) -> St {
    d(
        "DelayCommand",
        vec![
            E::F(sec),
            act(vec![d(
                "AssignCommand",
                vec![
                    obj(who),
                    act(vec![d("ActionAttack", vec![target, E::I(0)])]),
                ],
            )]),
        ],
    )
}

fn trap_of(world: &World) -> EntityId {
    *world
        .traps()
        .traps
        .keys()
        .next()
        .expect("the trap of the content")
}

/// The trap's area as `(lo, hi)` ground corners (mm).
fn trap_box(world: &World) -> ([i64; 2], [i64; 2]) {
    let area = world.trap_area(trap_of(world));
    assert!(area.len() >= 3, "the trap has an area: {area:?}");
    let lo = [
        area.iter().map(|p| p.x_mm).min().unwrap(),
        area.iter().map(|p| p.y_mm).min().unwrap(),
    ];
    let hi = [
        area.iter().map(|p| p.x_mm).max().unwrap(),
        area.iter().map(|p| p.y_mm).max().unwrap(),
    ];
    (lo, hi)
}

fn inside(p: Position, (lo, hi): ([i64; 2], [i64; 2])) -> bool {
    p.x_mm >= lo[0] && p.x_mm <= hi[0] && p.y_mm >= lo[1] && p.y_mm <= hi[1]
}

fn ground(a: Position, b: Position) -> i64 {
    let dx = i128::from(a.x_mm - b.x_mm);
    let dy = i128::from(a.y_mm - b.y_mm);
    i64::try_from((dx * dx + dy * dy).isqrt()).unwrap()
}

/// Sets `id` to `percent` of its maximum hit points.
fn hurt(world: &mut World, id: EntityId, percent: i32) {
    let max = world.max_vitality(id).unwrap().0;
    let s = world.sheet(id).unwrap();
    let (fp, max_fp) = (s.force_points, s.max_force_points);
    world.test_set_points(id, max * percent / 100, fp, max_fp);
}

fn force(world: &mut World, id: EntityId, force: i32) {
    let hp = world.sheet(id).unwrap().hit_points;
    world.test_set_points(id, hp, force, force.max(1));
}

// ---- found mines ------------------------------------------------------------------

/// A companion sent by a script from (1.5, 1.5) to (1.5, 8.5) across a trap
/// at (1, 4.5)..(2, 5.5).
fn crossing(tactics: PartyTactics, detected: bool) -> (World, Vec<Position>) {
    let scene = Scene {
        trap: Some((1.0, 4.5)),
        detected,
        extra: vec![moves_at(0.5, "SYN_M", 1.5, 8.5)],
        ..Scene::default()
    };
    let (_, mut world) = setup(&scene, tactics, 0);
    let m = by_tag(&world, "SYN_M");
    let path = track(&mut world, m, 600);
    (world, path)
}

#[test]
fn a_smart_companion_walks_round_a_found_mine_adr0056() {
    let (world, path) = crossing(PartyTactics::Smart, true);
    let area = trap_box(&world);
    assert!(world.trap_seen(trap_of(&world)), "found");
    assert!(
        path.iter().all(|p| !inside(*p, area)),
        "never inside {area:?}: {path:?}"
    );
    let goal = Position::new(1_500, 8_500, 0);
    assert!(
        path.iter().any(|p| ground(*p, goal) < 600),
        "it got there: {path:?}"
    );
    let stats = world.ai_stats();
    assert!(stats.tactics_mine_detours >= 1, "{stats:?}");
    assert_eq!(stats.tactics_mine_kept, 0);
}

#[test]
fn going_round_somebody_never_leads_over_a_found_mine_adr15() {
    let scene = Scene {
        trap: Some((1.0, 4.5)),
        detected: true,
        extra: vec![moves_at(0.5, "SYN_M", 1.5, 8.5)],
        ..Scene::default()
    };
    // Bodies of 0.4 m, which the plain scene does not have.
    let mut content = module(&scene);
    let row: &[&str] = &["syn", "F", "syn_mc", "****", "0.4"];
    content.file(
        "appearance.2da",
        perception_common::twoda(
            &["label", "modeltype", "race", "modela", "creperspace"],
            &[row; 4],
        ),
    );
    let mut world = load(&content, 0);
    set(&mut world, PartyTactics::Smart);
    let m = by_tag(&world, "SYN_M");
    let mut path = track(&mut world, m, 40);
    // Somebody steps onto the way round the mine, right beside it.
    let area = trap_box(&world);
    let Some(cotoroid_core::Locomotion::Path { corners, .. }) = world.locomotion(m) else {
        panic!("it walks");
    };
    let beside = if corners[0].x_mm > area.1[0] {
        area.1[0] + 700
    } else {
        area.0[0] - 700
    };
    let leader = world.control().leader().expect("a leader");
    assert!(world.body_radius_mm(leader).is_some(), "it has a body");
    assert!(world.test_set_position(leader, Position::new(beside, 5_000, 0)));
    path.extend(track(&mut world, m, 600));
    assert!(
        path.iter().all(|p| !inside(*p, area)),
        "never inside {area:?}, past {beside}: {:?}",
        path.iter().step_by(10).collect::<Vec<_>>()
    );
}

#[test]
fn an_undetected_trap_is_walked_into_no_knowledge_leak_adr0056() {
    let (world, path) = crossing(PartyTactics::Smart, false);
    assert!(!world.trap_seen(trap_of(&world)));
    let area = trap_box(&world);
    assert!(
        path.iter().any(|p| inside(*p, area)),
        "straight through: {path:?}"
    );
    assert_eq!(world.ai_stats().tactics_mine_detours, 0);
}

#[test]
fn classic_companions_walk_the_straight_path_adr0056() {
    let (found, a) = crossing(PartyTactics::Classic, true);
    let (_, b) = crossing(PartyTactics::Classic, false);
    assert_eq!(a, b, "finding the trap changes nothing under Classic");
    assert!(a.iter().any(|p| inside(*p, trap_box(&found))));
    assert_eq!(found.ai_stats().tactics_mine_detours, 0);
}

#[test]
fn the_leaders_own_path_is_untouched_adr0056() {
    let walk = |tactics: PartyTactics| {
        let scene = Scene {
            trap: Some((0.5, 4.5)),
            detected: true,
            ..Scene::default()
        };
        let (_, mut world) = setup(&scene, tactics, 0);
        leader_walk(&mut world)
    };
    let (smart, path, area) = walk(PartyTactics::Smart);
    let (classic, _, _) = walk(PartyTactics::Classic);
    assert_eq!(smart, classic, "the leader's path is the walkmesh's");
    assert!(path.iter().any(|p| inside(*p, area)), "through the trap");
}

/// The leader walks to (1, 9): the corners planned, where it stood, the trap.
#[allow(clippy::type_complexity)]
fn leader_walk(world: &mut World) -> (Vec<Position>, Vec<Position>, ([i64; 2], [i64; 2])) {
    let player = world.control().leader().unwrap();
    let goal = Position::new(1_000, 9_000, 0);
    let (events, _) = world.step(&[cmd(
        1,
        CoreCommand::MoveIntent {
            entity: player,
            target: goal,
        },
    )]);
    assert!(matches!(
        outcome(&events, 1),
        Some(CommandOutcome::Accepted { .. })
    ));
    let corners = events
        .iter()
        .find_map(|e| match e {
            CoreEvent::PathPlanned {
                entity, corners, ..
            } if *entity == player => Some(corners.clone()),
            _ => None,
        })
        .expect("a path");
    let path = track(world, player, 400);
    (corners, path, trap_box(world))
}

#[test]
fn a_following_companion_keeps_out_of_a_found_mine_adr0056() {
    // The leader walks north past the trap; the companions follow it.
    let follow = |tactics: PartyTactics, detected: bool| {
        let scene = Scene {
            m: (2.5, 1.5),
            trap: Some((1.5, 4.5)),
            detected,
            ..Scene::default()
        };
        let (_, mut world) = setup(&scene, tactics, 0);
        let player = world.control().leader().unwrap();
        let (events, _) = world.step(&[cmd(
            1,
            CoreCommand::MoveIntent {
                entity: player,
                target: Position::new(1_000, 9_500, 0),
            },
        )]);
        assert!(matches!(
            outcome(&events, 1),
            Some(CommandOutcome::Accepted { .. })
        ));
        let m = by_tag(&world, "SYN_M");
        let path = track(&mut world, m, 900);
        (world, path)
    };
    let (world, path) = follow(PartyTactics::Smart, true);
    let area = trap_box(&world);
    assert!(path.iter().all(|p| !inside(*p, area)), "{path:?}");
    assert!(world.ai_stats().tactics_mine_detours >= 1);
    assert!(
        path.last().unwrap().y_mm > 5_500,
        "it followed past: {:?}",
        path.last()
    );
    // Classic follows the same way whether the trap was found or not.
    let (_, a) = follow(PartyTactics::Classic, true);
    let (_, b) = follow(PartyTactics::Classic, false);
    assert_eq!(a, b);
}

// ---- a pressed companion -----------------------------------------------------------

/// `SYN_M` at (3, 6) with `SYN_H` 1.5 m north of it, attacking it.
fn adjacent(tactics: PartyTactics, extra: Vec<St>) -> (TestModule, World) {
    let mut all = vec![attacks_at(0.5, "SYN_H", obj("SYN_M"))];
    all.extend(extra);
    let scene = Scene {
        m: (3.0, 6.0),
        b: Some((5.0, 3.0)),
        foes: vec![(3.0, 7.5)],
        extra: all,
        ..Scene::default()
    };
    setup(&scene, tactics, 0)
}

// ---- retreat ----------------------------------------------------------------------

/// `SYN_M` (badly hurt) at (3, 6) with `SYN_H` 1.5 m north of it, attacking it.
fn hurt_and_pressed(tactics: PartyTactics, with_b: bool, extra: Vec<St>) -> World {
    let mut all = vec![attacks_at(0.5, "SYN_H", obj("SYN_M"))];
    all.extend(extra);
    let scene = Scene {
        m: (3.0, 6.0),
        b: with_b.then_some((5.0, 3.0)),
        foes: vec![(3.0, 7.5)],
        extra: all,
        ..Scene::default()
    };
    let (_, mut world) = setup(&scene, tactics, 0);
    let m = by_tag(&world, "SYN_M");
    hurt(&mut world, m, 10);
    world
}

#[test]
fn a_badly_hurt_companion_with_no_heal_falls_back_adr0056() {
    let mut world = hurt_and_pressed(PartyTactics::Smart, true, vec![]);
    let (m, h) = (by_tag(&world, "SYN_M"), by_tag(&world, "SYN_H"));
    let mut farthest = 0;
    for _ in 0..600 {
        run(&mut world, 1);
        if world.ai_stats().tactics_retreats > 0 {
            let here = world.placement(m).unwrap().0;
            farthest = farthest.max(ground(here, world.placement(h).unwrap().0));
        }
    }
    let stats = world.ai_stats();
    assert!(stats.tactics_retreats >= 1, "{stats:?}");
    assert!(stats.tactics_retreats <= 3, "bounded: {stats:?}");
    assert!(farthest >= 3_000, "it fell back: {farthest} mm");

    // Classic: it fights where it stands.
    let mut world = hurt_and_pressed(PartyTactics::Classic, true, vec![]);
    run(&mut world, 600);
    assert_eq!(world.ai_stats().tactics_retreats, 0);
}

#[test]
fn a_companion_resumes_once_healed_adr0056() {
    let mut world = hurt_and_pressed(PartyTactics::Smart, true, vec![]);
    let m = by_tag(&world, "SYN_M");
    for _ in 0..600 {
        run(&mut world, 1);
        if retreating(&world, m) {
            break;
        }
    }
    assert!(retreating(&world, m), "in a retreat");
    hurt(&mut world, m, 70);
    run(&mut world, 400);
    assert!(!retreating(&world, m), "over");
    assert!(world.ai_stats().tactics_resumes >= 1);
}

#[test]
fn no_retreat_when_a_heal_is_coming_or_its_own_heal_serves_adr0056() {
    // `SYN_B` can heal it.
    let mut world = hurt_and_pressed(PartyTactics::Smart, true, vec![]);
    let (m, b) = (by_tag(&world, "SYN_M"), by_tag(&world, "SYN_B"));
    world.learn_power(b, HEAL);
    force(&mut world, b, 50);
    run(&mut world, 600);
    let stats = world.ai_stats();
    assert_eq!(stats.tactics_retreats, 0, "{stats:?}");
    assert!(stats.tactics_heals + stats.tactics_rest_heals >= 1);

    // It can heal itself: it does (triage), and does not retreat.
    let mut world = hurt_and_pressed(PartyTactics::Smart, true, vec![]);
    world.learn_power(m, HEAL);
    force(&mut world, m, 50);
    run(&mut world, 600);
    let stats = world.ai_stats();
    assert_eq!(stats.tactics_retreats, 0, "{stats:?}");
    assert!(stats.tactics_heals + stats.tactics_self_heals >= 1);
}

#[test]
fn no_retreat_that_leaves_the_leader_fighting_alone_adr0056() {
    let mut world = hurt_and_pressed(PartyTactics::Smart, false, vec![]);
    let (player, h) = (world.control().leader().unwrap(), by_tag(&world, "SYN_H"));
    let (events, _) = world.step(&[cmd(
        1,
        CoreCommand::Attack {
            actor: player,
            target: h,
            queue: QueueMode::Replace,
        },
    )]);
    assert!(matches!(
        outcome(&events, 1),
        Some(CommandOutcome::Accepted { .. })
    ));
    run(&mut world, 600);
    assert_eq!(world.ai_stats().tactics_retreats, 0);
}

// ---- left alone -------------------------------------------------------------------

#[test]
fn solo_mode_a_conversation_and_the_players_orders_are_left_alone_adr0056() {
    let quiet = |world: &World| {
        let s = world.ai_stats();
        (
            s.tactics_retreats,
            s.tactics_self_heals,
            s.tactics_mine_detours,
        )
    };
    // Solo mode.
    let (_, mut world) = adjacent(PartyTactics::Smart, vec![d("SetSoloMode", vec![E::I(1)])]);
    let m = by_tag(&world, "SYN_M");
    hurt(&mut world, m, 10);
    run(&mut world, 900);
    assert_eq!(quiet(&world), (0, 0, 0), "solo");
    let solo = Scene {
        trap: Some((1.0, 4.5)),
        detected: true,
        extra: vec![
            d("SetSoloMode", vec![E::I(1)]),
            moves_at(0.5, "SYN_M", 1.5, 8.5),
        ],
        ..Scene::default()
    };
    let (_, mut world) = setup(&solo, PartyTactics::Smart, 0);
    run(&mut world, 600);
    assert_eq!(quiet(&world), (0, 0, 0), "solo: no mine detour");

    // A conversation holds the party.
    let start = d(
        "AssignCommand",
        vec![
            obj("SYN_G"),
            act(vec![d(
                "ActionStartConversation",
                vec![call("GetFirstPC", vec![]), s(dialogue_common::DLG)],
            )]),
        ],
    );
    let scene = Scene {
        m: (3.0, 6.0),
        b: Some((5.0, 3.0)),
        foes: vec![(3.0, 7.5), (5.5, 9.5)],
        extra: vec![start, attacks_at(0.5, "SYN_H", obj("SYN_M"))],
        ..Scene::default()
    };
    let mut module = module(&scene);
    module.file(
        &format!("{}.dlg", dialogue_common::DLG),
        dialogue_common::bytes(&dialogue_common::two_step()),
    );
    let mut world = load(&module, 0);
    set(&mut world, PartyTactics::Smart);
    let m = by_tag(&world, "SYN_M");
    hurt(&mut world, m, 10);
    run(&mut world, 900);
    assert!(world.dialogue().is_some_and(|d| d.active.is_some()));
    assert_eq!(quiet(&world), (0, 0, 0), "conversation");

    // The player's order: an attack on H given to the badly hurt companion.
    let (_, mut world) = adjacent(PartyTactics::Smart, vec![]);
    let (m, h) = (by_tag(&world, "SYN_M"), by_tag(&world, "SYN_H"));
    hurt(&mut world, m, 10);
    let player = world.control().leader().unwrap();
    let mut events = world.step(&[cmd(1, CoreCommand::SetLeader { actor: m })]).0;
    events.extend(
        world
            .step(&[cmd(
                2,
                CoreCommand::Attack {
                    actor: m,
                    target: h,
                    queue: QueueMode::Replace,
                },
            )])
            .0,
    );
    events.extend(
        world
            .step(&[cmd(3, CoreCommand::SetLeader { actor: player })])
            .0,
    );
    for id in 1..=3 {
        assert!(
            matches!(outcome(&events, id), Some(CommandOutcome::Accepted { .. })),
            "{id}"
        );
    }
    // While the order is on its queue, the tactician leaves it be (once the
    // order is done, its own scripts and the tactician take over again).
    let ordered = |w: &World| {
        w.scripts()
            .and_then(|s| s.objects.get(&m))
            .is_some_and(|o| o.actions.iter().any(|q| q.user))
    };
    let mut held = 0;
    while ordered(&world) && held < 600 {
        assert_eq!(quiet(&world), (0, 0, 0), "the player's order");
        run(&mut world, 1);
        held += 1;
    }
    assert!(held > 30, "the order stood for a while: {held}");
}

// ---- determinism and saves ----------------------------------------------------------

/// A retreat and a found trap in one fight.
fn busy(seed: u64) -> (TestModule, World) {
    let scene = Scene {
        m: (3.0, 6.0),
        b: Some((5.0, 3.0)),
        foes: vec![(3.0, 7.5)],
        trap: Some((4.5, 8.5)),
        detected: true,
        extra: vec![attacks_at(0.5, "SYN_H", obj("SYN_M"))],
    };
    let (m, mut world) = setup(&scene, PartyTactics::Smart, seed);
    let cm = by_tag(&world, "SYN_M");
    hurt(&mut world, cm, 10);
    (m, world)
}

#[test]
fn the_same_seed_gives_the_same_fight_with_safety_moves_adr0056() {
    let fight = |seed: u64| {
        let (_, mut world) = busy(seed);
        let events = run(&mut world, 1_500);
        (events, world.ai_stats().clone(), world.snapshot())
    };
    let (e1, s1, n1) = fight(4);
    let (e2, s2, n2) = fight(4);
    assert!(s1.tactics_retreats > 0, "the tactician moved: {s1:?}");
    assert_eq!(e1, e2);
    assert_eq!(s1, s2);
    assert_eq!(n1, n2);
}

fn info() -> SaveInfo {
    SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    }
}

fn bytes_of(world: &World) -> Vec<u8> {
    save_world(world, &info())
        .expect("saves")
        .to_bytes()
        .expect("writes")
}

fn restored(m: &TestModule, bytes: &[u8]) -> World {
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

#[test]
fn a_fight_with_safety_moves_survives_a_save_and_restore_adr0056() {
    let (m, mut world) = busy(2);
    // Into the fight, with something kept between rounds.
    let mut n = 0;
    while world.tactics_safety().is_empty() && n < 1_200 {
        run(&mut world, 1);
        n += 1;
    }
    assert!(!world.tactics_safety().is_empty(), "a retreat is kept");
    let bytes = bytes_of(&world);
    let mut back = restored(&m, &bytes);
    assert_eq!(
        without_debug(&bytes_of(&back)),
        without_debug(&bytes),
        "byte for byte"
    );
    let ahead = run(&mut world, 900);
    let again = run(&mut back, 900);
    assert_eq!(ahead, again, "the restored fight goes on the same");
    assert_eq!(world.snapshot(), back.snapshot());
}
