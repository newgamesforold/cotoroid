// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! ADR-0056 decision 13 (phase 5): per-member stances, each companion's
//! intent, and the opt-in enemy tactician.
//!
//! Room 0 of the synthetic area is an open 6 x 10 m floor. The companions
//! `SYN_M` and `SYN_B` join the party at load (faction 2 of the synthetic
//! `repute.2da`); the hostiles `SYN_H`, `SYN_G` (and, for the cost guard,
//! `SYN_E2`..) are faction 1. The synthetic `spells.2da` below has a heal, a
//! defence buff, a pack's heal, a stun, a bolt and a blast; what each does is
//! only in its synthetic impact script, never in the code under test (no row
//! is named there). Synthetic content only.

use crate::combat_common;
use crate::interact_common;
use crate::perception_common;
use crate::scripts_common;

use cotoroid_core::ai::enemy::smart_enemy;
use cotoroid_core::ai::stance::knobs;
use cotoroid_core::ai::support::best_buff;
use cotoroid_core::ai::tactics::{
    MAX_PROBE_RUNS_PER_TICK, TalentUse, choose_attack_mode, talent_value,
};
use cotoroid_core::items::store::{Item, ItemLocation};
use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::WALKABLE_MATERIAL;
use cotoroid_core::world_save::without_debug;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world, state_hash};
use cotoroid_core::{EffectKind, ItemProp, World, determinism_hash};
use cotoroid_formats::gff::Value;
use cotoroid_formats::walkmesh::{Walkmesh, WalkmeshKind};
use cotoroid_protocol::{
    AttackMode, CommandOutcome, CoreCommand, CoreEvent, EffectDuration, EnemyTactics, EntityId,
    ItemId, PartyIntent, PartyStance, PartyTactics, RejectReason,
};
use cotoroid_save::native::NativeSave;

use combat_common::{add_rules_tables, cmd, combat_model, outcome};
use interact_common::move_object;
use perception_common::{add_creature, by_tag, obj, set_creature};
use scripts_common::{E, St, TestModule, act, call, d};

// ---- the synthetic powers -------------------------------------------------------

/// Row 0: heals its target 30 hit points, 5 Force points.
const HEAL: i32 = 0;
/// Row 1: defence +20 on its target for 30 s, 2 Force points.
const ARMOUR: i32 = 1;
/// Row 2: a pack's heal, 25 hit points.
const PACK: i32 = 2;
/// Row 3: stuns its target for 12 s, 2 Force points (hostile).
const STUN: i32 = 3;
/// Row 4: 40 damage to its target, 10 Force points (hostile).
const BOLT: i32 = 4;
/// Row 5: 15 damage to every creature within 2 m of its target (hostile).
const BLAST: i32 = 5;
/// The attack-power category a talent search asks for.
const POWER_CATEGORY: i32 = 0x1101;
/// The synthetic activation property (`ITEM_PROPERTY_ACTIVATE_ITEM`).
const ACTIVATE: i32 = 10;
/// A base item without equipment slots (a consumable).
const CONSUMABLE: i32 = 3;
/// Every creature's hit points.
const HP: i16 = 200;

fn open_room(w: u32, h: u32) -> Vec<u8> {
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
    let row = |label: &'static str,
               points: &'static str,
               category: &'static str,
               range: &'static str,
               impact: &'static str,
               hostile: &'static str| {
        [
            label, "50", points, "****", "1", "ip0", category, "3", range, impact, "170", "1330",
            "0", "hand", hostile, "0x00",
        ]
    };
    let rows = [
        row("Heal", "5", "0x1408", "M", "syn_heal", "0"),
        row("Armour", "2", "0x1408", "M", "syn_armour", "0"),
        row("Pack", "0", "0x1408", "M", "syn_pack", "0"),
        row("Stun", "2", "0x1101", "M", "syn_stun", "1"),
        row("Bolt", "10", "0x1101", "M", "syn_bolt", "1"),
        row("Blast", "0", "****", "L", "syn_blast", "1"),
    ];
    let refs: Vec<&[&str]> = rows.iter().map(|r| r.as_slice()).collect();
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
        &refs,
    )
    .to_binary()
    .expect("2da")
}

fn target() -> E {
    call("GetSpellTargetObject", vec![])
}

fn apply(duration: i32, effect: E, on: E, seconds: f32) -> St {
    d(
        "ApplyEffectToObject",
        vec![E::I(duration), effect, on, E::F(seconds)],
    )
}

fn shape(first: bool) -> E {
    call(
        if first {
            "GetFirstObjectInShape"
        } else {
            "GetNextObjectInShape"
        },
        vec![
            E::I(4),
            E::F(2.0),
            call("GetSpellTargetLocation", vec![]),
            E::I(0),
            E::I(1),
            E::V(0.0, 0.0, 0.0),
        ],
    )
}

/// What the hostiles do.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Foes {
    /// No scripts.
    Idle,
    /// Use `TalentFeat(feat)` on `SYN_M` when they see it and after each
    /// round.
    Flurry(i32),
    /// Use `TalentSpell(BLAST)` on `SYN_M` when they see it.
    BlastAtM,
    /// Ask for their best attack power and use it on what they see (else
    /// attack it); attack the player after each round.
    Query,
}

/// What a test puts in the room (metres).
#[derive(Clone)]
struct Scene {
    m: (f32, f32),
    b: Option<(f32, f32)>,
    foes: Vec<(f32, f32)>,
    foe_hook: Foes,
    /// The companions attack the enemy they see.
    attack: bool,
    /// ... and `SYN_H` again after each round.
    end_round: bool,
    extra: Vec<St>,
}

impl Default for Scene {
    fn default() -> Self {
        Self {
            m: (1.5, 1.5),
            b: Some((2.5, 1.5)),
            foes: vec![(1.5, 3.5), (2.5, 3.5)],
            foe_hook: Foes::Idle,
            attack: true,
            end_round: false,
            extra: Vec::new(),
        }
    }
}

fn foe_names(k: usize) -> (String, String) {
    match k {
        0 => ("syn_h".into(), "SYN_H".into()),
        1 => ("syn_g".into(), "SYN_G".into()),
        _ => (format!("syn_e{k}"), format!("SYN_E{k}")),
    }
}

fn seen_enemy(body: Vec<St>) -> St {
    let perceived = call("GetLastPerceived", vec![]);
    St::If(
        call("GetLastPerceptionSeen", vec![]),
        vec![St::If(
            call("GetIsEnemy", vec![perceived, E::SelfObj]),
            body,
            vec![],
        )],
        vec![],
    )
}

fn module(scene: &Scene) -> TestModule {
    let mut m = perception_common::module();
    add_rules_tables(&mut m);
    m.file("syn_r0.wok", open_room(6, 10));
    m.file("syn_mc.mdl", combat_model());
    m.file("spells.2da", spells_2da());
    move_object(&mut m, "Creature List", 0, 40.0, 40.0);
    move_object(&mut m, "Placeable List", 0, 40.0, 40.0);
    move_object(&mut m, "Placeable List", 1, 41.0, 40.0);
    move_object(&mut m, "TriggerList", 0, 40.0, 40.0);
    m.script(
        "syn_heal",
        vec![apply(0, call("EffectHeal", vec![E::I(30)]), target(), 0.0)],
    );
    m.script(
        "syn_pack",
        vec![apply(0, call("EffectHeal", vec![E::I(25)]), target(), 0.0)],
    );
    m.script(
        "syn_armour",
        vec![apply(
            1,
            call("EffectACIncrease", vec![E::I(20), E::I(0), E::I(0)]),
            target(),
            30.0,
        )],
    );
    m.script(
        "syn_stun",
        vec![apply(1, call("EffectStunned", vec![]), target(), 12.0)],
    );
    m.script(
        "syn_bolt",
        vec![apply(
            0,
            call("EffectDamage", vec![E::I(40)]),
            target(),
            0.0,
        )],
    );
    let hit = |k: usize| apply(0, call("EffectDamage", vec![E::I(15)]), E::Var(k), 0.0);
    m.script(
        "syn_blast",
        vec![
            St::Local(shape(true)),
            hit(0),
            St::Local(shape(false)),
            hit(1),
            St::Local(shape(false)),
            hit(2),
            St::Local(shape(false)),
            hit(3),
        ],
    );
    add_creature(
        &mut m,
        "syn_m",
        "SYN_M",
        (scene.m.0, scene.m.1, 0.0),
        2,
        Some(3),
    );
    let mut members = vec!["syn_m".to_owned()];
    if let Some((x, y)) = scene.b {
        add_creature(&mut m, "syn_b", "SYN_B", (x, y, 0.0), 2, Some(3));
        members.push("syn_b".into());
    }
    let mut foes = Vec::new();
    for (k, (x, y)) in scene.foes.iter().enumerate() {
        let (name, tag) = foe_names(k);
        add_creature(&mut m, &name, &tag, (*x, *y, 0.0), 1, Some(3));
        foes.push(name);
    }
    for t in members.iter().chain(&foes) {
        for label in ["MaxHitPoints", "CurrentHitPoints", "HitPoints"] {
            set_creature(&mut m, t, label, Value::Short(HP));
        }
    }
    let perceived = || call("GetLastPerceived", vec![]);
    if scene.attack {
        m.script(
            "syn_st_notice",
            vec![seen_enemy(vec![d(
                "ActionAttack",
                vec![perceived(), E::I(0)],
            )])],
        );
        m.script(
            "syn_st_endr",
            vec![
                d("ClearAllActions", vec![]),
                d("ActionAttack", vec![obj("SYN_H"), E::I(0)]),
            ],
        );
        for t in &members {
            let utc = format!("{t}.utc");
            m.hook(&utc, "ScriptOnNotice", "syn_st_notice");
            if scene.end_round {
                m.hook(&utc, "ScriptEndRound", "syn_st_endr");
            }
        }
    }
    let best = || {
        St::Local(call(
            "GetCreatureTalentBest",
            vec![
                E::I(POWER_CATEGORY),
                E::I(20),
                E::SelfObj,
                E::I(0),
                E::I(-1),
                E::I(-1),
            ],
        ))
    };
    let (notice, end_round) = match scene.foe_hook {
        Foes::Idle => (None, None),
        Foes::Flurry(feat) => {
            let flurry = || {
                d(
                    "ActionUseTalentOnObject",
                    vec![call("TalentFeat", vec![E::I(feat)]), obj("SYN_M")],
                )
            };
            (
                Some(vec![seen_enemy(vec![flurry()])]),
                Some(vec![d("ClearAllActions", vec![]), flurry()]),
            )
        }
        Foes::BlastAtM => (
            Some(vec![seen_enemy(vec![d(
                "ActionUseTalentOnObject",
                vec![call("TalentSpell", vec![E::I(BLAST)]), obj("SYN_M")],
            )])]),
            None,
        ),
        Foes::Query => (
            Some(vec![
                best(),
                seen_enemy(vec![St::If(
                    call("GetIsTalentValid", vec![E::Var(0)]),
                    vec![d("ActionUseTalentOnObject", vec![E::Var(0), perceived()])],
                    vec![d("ActionAttack", vec![perceived(), E::I(0)])],
                )]),
            ]),
            Some(vec![
                d("ClearAllActions", vec![]),
                d("ActionAttack", vec![call("GetFirstPC", vec![]), E::I(0)]),
            ]),
        ),
    };
    if let Some(body) = notice {
        m.script("syn_foe_notice", body);
        for f in &foes {
            m.hook(&format!("{f}.utc"), "ScriptOnNotice", "syn_foe_notice");
        }
    }
    if let Some(body) = end_round {
        m.script("syn_foe_endr", body);
        for f in &foes {
            m.hook(&format!("{f}.utc"), "ScriptEndRound", "syn_foe_endr");
        }
    }
    let mut body = vec![d("AddPartyMember", vec![E::I(2), obj("SYN_M")])];
    if scene.b.is_some() {
        body.push(d("AddPartyMember", vec![E::I(3), obj("SYN_B")]));
    }
    body.extend(scene.extra.iter().cloned());
    m.script("syn_st_join", body);
    m.on_module_load("syn_st_join");
    m
}

/// Loads the module and steps one tick, so the companions have joined the
/// party (the module-load script runs in the first tick).
fn load(m: &TestModule, seed: u64) -> World {
    let mut world = m
        .load_seeded(
            ScriptConfig {
                mode: ScriptMode::Strict,
                ..ScriptConfig::default()
            },
            seed,
        )
        .world;
    perception_common::engage_hostiles(&mut world);
    world.step(&[]);
    world
}

/// Steps once with `commands` (ids from 900); every one is accepted.
fn send(world: &mut World, commands: Vec<CoreCommand>) {
    let batch: Vec<_> = commands
        .into_iter()
        .enumerate()
        .map(|(k, c)| cmd(900 + u64::try_from(k).unwrap(), c))
        .collect();
    let ids: Vec<u64> = (0..batch.len()).map(|k| 900 + k as u64).collect();
    let (events, _) = world.step(&batch);
    for id in ids {
        assert!(
            matches!(outcome(&events, id), Some(CommandOutcome::Accepted { .. })),
            "{:?}",
            outcome(&events, id)
        );
    }
}

fn tactics(t: PartyTactics) -> CoreCommand {
    CoreCommand::SetPartyTactics { tactics: t }
}

fn stance(member: EntityId, s: PartyStance) -> CoreCommand {
    CoreCommand::SetPartyStance { member, stance: s }
}

fn enemies(t: EnemyTactics) -> CoreCommand {
    CoreCommand::SetEnemyTactics { tactics: t }
}

/// Steps `n` ticks; no script may abort or call an unimplemented routine.
fn run(world: &mut World, n: u64) -> Vec<CoreEvent> {
    let events = perception_common::run(world, n);
    let stats = world.script_stats().expect("scripts are on");
    assert!(stats.aborted.is_empty(), "aborted: {:?}", stats.aborted);
    assert_eq!(stats.fallback_calls, 0, "{:?}", stats.fallback_by_routine);
    events
}

/// Sets `id` to `percent` of its maximum hit points.
fn hurt(world: &mut World, id: EntityId, percent: i32) {
    let max = world.max_vitality(id).unwrap().0;
    let s = world.sheet(id).unwrap();
    let (fp, max_fp) = (s.force_points, s.max_force_points);
    world.test_set_points(id, max * percent / 100, fp, max_fp);
}

/// Gives `id` `force` Force points (and that maximum), keeping its hit points.
fn force(world: &mut World, id: EntityId, force: i32) {
    let hp = world.sheet(id).unwrap().hit_points;
    world.test_set_points(id, hp, force, force.max(1));
}

fn power(spell: i32) -> TalentUse {
    TalentUse {
        spell,
        item: None,
        special: false,
    }
}

/// A pack (one unit) whose activation power is [`PACK`] in `owner`'s
/// inventory.
fn pack(world: &mut World, owner: EntityId) -> ItemId {
    world
        .add_item(Item {
            template: None,
            tag: "SYN_PACK".into(),
            base_item: CONSUMABLE,
            stack_size: 1,
            charges: 0,
            plot: false,
            identified: true,
            stolen: false,
            droppable: false,
            non_equippable: false,
            properties: 1,
            props: vec![ItemProp {
                name: ACTIVATE,
                subtype: PACK,
                uses_per_day: None,
                upgrade: None,
                ..Default::default()
            }],
            model_variation: 1,
            texture_variation: 0,
            value: 0,
            text: None,
            upgrades: Vec::new(),
            arrived: 0,
            location: ItemLocation::Inventory(owner),
        })
        .expect("the owner holds items")
}

/// The casts started, as (caster, power, target), in order.
fn casts(events: &[CoreEvent]) -> Vec<(EntityId, i32, Option<EntityId>)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::CastStarted {
                caster,
                spell,
                target,
                ..
            } => Some((*caster, *spell, *target)),
            _ => None,
        })
        .collect()
}

/// The mode of each round `attacker` fought (its first attack).
fn round_modes(events: &[CoreEvent], attacker: EntityId) -> Vec<Option<AttackMode>> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::AttackResolved {
                attacker: a,
                attack: 0,
                mode,
                ..
            } if *a == attacker => Some(*mode),
            _ => None,
        })
        .collect()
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

/// The party: the player, `SYN_M`, `SYN_B`; the hostiles `SYN_H`, `SYN_G`.
struct Cast {
    player: EntityId,
    m: EntityId,
    b: EntityId,
    h: EntityId,
    g: EntityId,
}

fn cast_of(world: &World) -> Cast {
    Cast {
        player: world.control().leader().expect("a leader"),
        m: by_tag(world, "SYN_M"),
        b: by_tag(world, "SYN_B"),
        h: by_tag(world, "SYN_H"),
        g: by_tag(world, "SYN_G"),
    }
}

// ---- stances ------------------------------------------------------------------------

/// A fight with every phase-3 decision in play: the hostiles attack the
/// player and `SYN_B`, the player is hurt, `SYN_M` heals, buffs and stuns,
/// a pack is in the player's inventory.
fn busy(seed: u64) -> (TestModule, World, Cast) {
    let attacks_at = |sec: f32, who: &str, target: E| {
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
    };
    let scene = Scene {
        extra: vec![
            attacks_at(1.0, "SYN_H", call("GetFirstPC", vec![])),
            attacks_at(1.5, "SYN_G", obj("SYN_B")),
        ],
        ..Scene::default()
    };
    let m = module(&scene);
    let mut world = load(&m, seed);
    let c = cast_of(&world);
    for p in [HEAL, ARMOUR, STUN] {
        world.learn_power(c.m, p);
    }
    force(&mut world, c.m, 60);
    pack(&mut world, c.player);
    hurt(&mut world, c.player, 40);
    (m, world, c)
}

#[test]
fn balanced_is_the_default_byte_for_byte_adr0056() {
    // Nothing but Balanced ever set (the same commands, so the command
    // counters match)...
    let (_, mut a, c) = busy(4);
    send(
        &mut a,
        vec![
            tactics(PartyTactics::Smart),
            stance(c.m, PartyStance::Balanced),
        ],
    );
    send(&mut a, vec![stance(c.m, PartyStance::Balanced)]);
    // ... and a stance set, then set back to Balanced.
    let (_, mut b, c) = busy(4);
    send(
        &mut b,
        vec![
            tactics(PartyTactics::Smart),
            stance(c.m, PartyStance::Support),
        ],
    );
    assert_eq!(b.party_stance(c.m), PartyStance::Support);
    send(&mut b, vec![stance(c.m, PartyStance::Balanced)]);
    assert!(b.snapshot().party_stances.is_empty());
    assert_eq!(state_hash(&a, None).unwrap(), state_hash(&b, None).unwrap());
    let ea = run(&mut a, 1500);
    let eb = run(&mut b, 1500);
    assert_eq!(ea, eb, "the same fight");
    assert_eq!(a.snapshot(), b.snapshot());
    assert_eq!(
        determinism_hash(&ea, &a.snapshot()).unwrap(),
        determinism_hash(&eb, &b.snapshot()).unwrap()
    );
    assert_eq!(a.ai_stats(), b.ai_stats());
    assert_eq!(state_hash(&a, None).unwrap(), state_hash(&b, None).unwrap());
    let s = a.ai_stats();
    assert!(
        s.tactics_heals + s.tactics_buffs > 0,
        "the tactician supported"
    );
    assert_eq!(
        (
            s.tactics_aggressive_decisions,
            s.tactics_support_decisions,
            s.tactics_conserve_decisions
        ),
        (0, 0, 0)
    );
}

#[test]
fn aggressive_keeps_no_force_reserve_and_buffs_itself_adr0056() {
    let (_, mut world, c) = busy(0);
    world.learn_power(c.m, BOLT);
    send(&mut world, vec![tactics(PartyTactics::Smart)]);
    run(&mut world, 120);
    // 12 points: the bolt (10) would leave 2, under the heal (5).
    force(&mut world, c.m, 12);
    assert_eq!(
        talent_value(&world, c.m, power(BOLT), c.h),
        None,
        "reserve kept"
    );
    send(&mut world, vec![stance(c.m, PartyStance::Aggressive)]);
    assert!(knobs(&world, c.m).reserve_heals == 0);
    assert!(
        talent_value(&world, c.m, power(BOLT), c.h).is_some_and(|v| v > 0),
        "no reserve"
    );
    // Its buffs go on itself only.
    force(&mut world, c.m, 60);
    if let Some(pick) = best_buff(&mut world, c.m, None, c.h) {
        assert_eq!(pick.target, c.m, "{pick:?}");
    }
    let events = run(&mut world, 900);
    for k in casts(&events) {
        if k.0 == c.m && k.1 == ARMOUR {
            assert_eq!(k.2, Some(c.m), "an Aggressive buff on itself: {k:?}");
        }
    }
    assert!(world.ai_stats().tactics_aggressive_decisions > 0);
}

/// `SYN_M` at (3, 6), badly hurt, with `SYN_H` 1.5 m north attacking it.
fn hurt_and_pressed(stance_of_m: Option<PartyStance>) -> (World, EntityId) {
    let attacks_at = d(
        "DelayCommand",
        vec![
            E::F(0.5),
            act(vec![d(
                "AssignCommand",
                vec![
                    obj("SYN_H"),
                    act(vec![d("ActionAttack", vec![obj("SYN_M"), E::I(0)])]),
                ],
            )]),
        ],
    );
    let scene = Scene {
        m: (3.0, 6.0),
        b: Some((5.0, 3.0)),
        foes: vec![(3.0, 7.5)],
        end_round: true,
        extra: vec![attacks_at],
        ..Scene::default()
    };
    let m = module(&scene);
    let mut world = load(&m, 0);
    let member = by_tag(&world, "SYN_M");
    let mut commands = vec![tactics(PartyTactics::Smart)];
    commands.extend(stance_of_m.map(|s| stance(member, s)));
    send(&mut world, commands);
    hurt(&mut world, member, 10);
    (world, member)
}

#[test]
fn aggressive_never_retreats_adr0056() {
    let (mut world, _) = hurt_and_pressed(None);
    run(&mut world, 600);
    assert!(
        world.ai_stats().tactics_retreats >= 1,
        "Balanced falls back"
    );
    let (mut world, _) = hurt_and_pressed(Some(PartyStance::Aggressive));
    run(&mut world, 600);
    let s = world.ai_stats();
    assert_eq!(s.tactics_retreats, 0, "{s:?}");
    assert!(s.tactics_aggressive_decisions > 0, "{s:?}");
    assert!(world.tactics_safety().is_empty());
}

#[test]
fn support_heals_at_seventy_per_cent_and_balanced_does_not_adr0056() {
    let heals = |s: Option<PartyStance>| {
        let m = module(&Scene::default());
        let mut world = load(&m, 0);
        let c = cast_of(&world);
        world.learn_power(c.m, HEAL);
        force(&mut world, c.m, 50);
        hurt(&mut world, c.player, 60);
        let mut commands = vec![tactics(PartyTactics::Smart)];
        commands.extend(s.map(|s| stance(c.m, s)));
        send(&mut world, commands);
        let events = run(&mut world, 600);
        casts(&events)
            .into_iter()
            .filter(|k| k.1 == HEAL && k.2 == Some(c.player))
            .count()
    };
    assert_eq!(heals(None), 0, "60% is above the Balanced threshold");
    assert!(
        heals(Some(PartyStance::Support)) >= 1,
        "Support heals at 60%"
    );
}

#[test]
fn conserve_keeps_packs_unless_the_target_is_below_a_quarter_adr0056() {
    let pack_used = |percent: i32, s: Option<PartyStance>| {
        let m = module(&Scene::default());
        let mut world = load(&m, 0);
        let c = cast_of(&world);
        let item = pack(&mut world, c.player);
        hurt(&mut world, c.player, percent);
        let mut commands = vec![tactics(PartyTactics::Smart)];
        for who in [c.m, c.b] {
            commands.extend(s.map(|s| stance(who, s)));
        }
        send(&mut world, commands);
        run(&mut world, 600);
        world.item(item).is_none()
    };
    assert!(pack_used(35, None), "Balanced uses the pack at 35%");
    assert!(
        !pack_used(35, Some(PartyStance::Conserve)),
        "Conserve keeps it at 35%"
    );
    assert!(
        pack_used(20, Some(PartyStance::Conserve)),
        "Conserve uses it below 25%"
    );
}

#[test]
fn conserve_spends_force_on_holds_only_and_attacks_plainly_adr0056() {
    let m = module(&Scene::default());
    let mut world = load(&m, 0);
    let c = cast_of(&world);
    for p in [BOLT, STUN] {
        world.learn_power(c.m, p);
    }
    force(&mut world, c.m, 60);
    let flurry = world.mode_feats(AttackMode::Flurry)[0];
    world.grant_test_feats(c.m, &[flurry]);
    send(&mut world, vec![tactics(PartyTactics::Smart)]);
    assert!(talent_value(&world, c.m, power(BOLT), c.h).is_some());
    assert!(talent_value(&world, c.m, power(STUN), c.h).is_some());
    send(&mut world, vec![stance(c.m, PartyStance::Conserve)]);
    assert_eq!(talent_value(&world, c.m, power(BOLT), c.h), None);
    assert!(
        talent_value(&world, c.m, power(STUN), c.h).is_some(),
        "a hold"
    );
    assert_eq!(choose_attack_mode(&world, c.m, c.h), None, "plain attacks");
}

#[test]
fn a_stance_survives_save_restore_and_rejoining_adr0056() {
    let rejoin = vec![
        d(
            "DelayCommand",
            vec![E::F(2.0), act(vec![d("RemovePartyMember", vec![E::I(2)])])],
        ),
        d(
            "DelayCommand",
            vec![
                E::F(4.0),
                act(vec![d("AddPartyMember", vec![E::I(2), obj("SYN_M")])]),
            ],
        ),
    ];
    let scene = Scene {
        extra: rejoin,
        foe_hook: Foes::Idle,
        attack: false,
        ..Scene::default()
    };
    let m = module(&scene);
    let mut world = load(&m, 0);
    let c = cast_of(&world);
    send(
        &mut world,
        vec![
            tactics(PartyTactics::Smart),
            stance(c.m, PartyStance::Support),
        ],
    );
    // Not a member: refused.
    let (events, _) = world.step(&[cmd(950, stance(c.h, PartyStance::Aggressive))]);
    assert_eq!(
        outcome(&events, 950),
        Some(CommandOutcome::Rejected(RejectReason::NotInParty))
    );
    let listed = |w: &World| {
        w.snapshot()
            .party_stances
            .iter()
            .any(|v| v.member == c.m && v.stance == PartyStance::Support)
    };
    assert!(listed(&world));
    // Saved and restored.
    let bytes = bytes_of(&world);
    let back = restored(&m, &bytes);
    assert_eq!(
        without_debug(&bytes_of(&back)),
        without_debug(&bytes),
        "byte for byte"
    );
    assert_eq!(back.party_stance(c.m), PartyStance::Support);
    assert!(listed(&back));
    // Out of the party and back.
    let mut left = false;
    for _ in 0..400 {
        run(&mut world, 1);
        if !world.control().in_party(c.m) {
            left = true;
            assert!(!listed(&world), "only members are listed");
        }
    }
    assert!(left, "it left the party");
    assert!(world.control().in_party(c.m), "it came back");
    assert_eq!(world.party_stance(c.m), PartyStance::Support);
    assert!(listed(&world));
}

#[test]
fn classic_ignores_stances_adr0056() {
    let fight = |stances: bool| {
        let (_, mut world, c) = busy(3);
        let mut commands = vec![tactics(PartyTactics::Classic)];
        if stances {
            commands.push(stance(c.m, PartyStance::Aggressive));
            commands.push(stance(c.b, PartyStance::Conserve));
        } else {
            commands.push(CoreCommand::Wait);
            commands.push(CoreCommand::Wait);
        }
        let batch: Vec<_> = commands
            .into_iter()
            .enumerate()
            .map(|(k, c)| cmd(900 + k as u64, c))
            .collect();
        world.step(&batch);
        let events = run(&mut world, 1200);
        let entities = world.snapshot().entities;
        (events, entities, world.ai_stats().clone())
    };
    let (ea, na, sa) = fight(false);
    let (eb, nb, sb) = fight(true);
    assert_eq!(ea, eb);
    assert_eq!(na, nb);
    assert_eq!(sa, sb);
    assert_eq!(
        (
            sb.tactics_aggressive_decisions,
            sb.tactics_conserve_decisions,
            sb.tactics_heals
        ),
        (0, 0, 0)
    );
}

// ---- intent -------------------------------------------------------------------------

fn intent_of(world: &World, member: EntityId) -> Option<PartyIntent> {
    world
        .snapshot()
        .party_intents
        .iter()
        .find(|v| v.member == member)
        .map(|v| v.intent)
}

#[test]
fn intent_shows_a_heal_and_an_attack_and_clears_when_they_end_adr0056() {
    let m = module(&Scene::default());
    let mut world = load(&m, 0);
    let c = cast_of(&world);
    world.learn_power(c.m, HEAL);
    force(&mut world, c.m, 50);
    hurt(&mut world, c.player, 35);
    send(&mut world, vec![tactics(PartyTactics::Smart)]);
    let healing = PartyIntent::Heal {
        power: HEAL,
        target: Some(c.player),
        item: None,
    };
    let mut saw_heal = false;
    for _ in 0..600 {
        run(&mut world, 1);
        if intent_of(&world, c.m) == Some(healing) {
            saw_heal = true;
            break;
        }
    }
    assert!(saw_heal, "the heal is shown while it is on its way");
    // Not in the hash: the same hash with the intents left out.
    let snap = world.snapshot();
    assert!(!snap.party_intents.is_empty());
    let mut plain = snap.clone();
    plain.party_intents.clear();
    assert_eq!(
        determinism_hash(&[], &snap).unwrap(),
        determinism_hash(&[], &plain).unwrap()
    );
    // Not in the save: a restored world reads the same intent from its queue.
    let back = restored(&m, &bytes_of(&world));
    assert_eq!(back.snapshot().party_intents, snap.party_intents);
    // The heal ends: its intent goes.
    let mut ended = false;
    for _ in 0..600 {
        run(&mut world, 1);
        if intent_of(&world, c.m) != Some(healing) {
            ended = true;
            break;
        }
    }
    assert!(ended, "the heal's intent clears");
    // Then it fights: an attack (or the join before it) on a hostile.
    let mut foe = None;
    for _ in 0..600 {
        run(&mut world, 1);
        match intent_of(&world, c.m) {
            Some(PartyIntent::Attack { target, .. }) => {
                foe = Some(target);
                break;
            }
            Some(PartyIntent::Join { target }) => foe = Some(target),
            _ => {}
        }
    }
    let foe = foe.expect("an attack is shown");
    assert!([c.h, c.g].contains(&foe));
    // The foe dies: that attack ends and its intent goes.
    world.test_apply_effect(foe, EffectKind::Death, EffectDuration::Instant, 0, None);
    run(&mut world, 30);
    assert!(world.is_dead(foe));
    assert!(
        !matches!(
            intent_of(&world, c.m),
            Some(PartyIntent::Attack { target, .. } | PartyIntent::Join { target }) if target == foe
        ),
        "{:?}",
        intent_of(&world, c.m)
    );
}

#[test]
fn classic_and_the_leader_have_no_intent_adr0056() {
    let (_, mut world, c) = busy(1);
    for _ in 0..600 {
        run(&mut world, 1);
        assert!(world.snapshot().party_intents.is_empty(), "Classic");
    }
    send(&mut world, vec![tactics(PartyTactics::Smart)]);
    let mut any = false;
    for _ in 0..600 {
        run(&mut world, 1);
        let snap = world.snapshot();
        assert!(snap.party_intents.iter().all(|v| v.member != c.player));
        any |= !snap.party_intents.is_empty();
    }
    assert!(any, "Smart companions show what they do");
}

// ---- enemy tactics ------------------------------------------------------------------

/// Pins `a`'s attack bonus against `t` to `attack` and `t`'s defence to
/// `defence`, through effects.
fn pin(world: &mut World, a: EntityId, t: EntityId, attack: i32, defence: i32) {
    let effect = |w: &mut World, id, kind| {
        w.test_apply_effect(id, kind, EffectDuration::Permanent, 0, None);
    };
    let p = world.attack_preview(a, t, None).expect("preview");
    let delta = attack - p.attack_bonus;
    if delta > 0 {
        effect(
            world,
            a,
            EffectKind::AttackIncrease {
                amount: delta,
                modifier_type: 0,
            },
        );
    } else if delta < 0 {
        effect(
            world,
            a,
            EffectKind::AttackDecrease {
                amount: -delta,
                modifier_type: 0,
            },
        );
    }
    let delta = defence - p.defence;
    if delta > 0 {
        effect(
            world,
            t,
            EffectKind::DefenceIncrease {
                amount: delta,
                modify_type: 0,
                damage_type: 0,
            },
        );
    } else if delta < 0 {
        effect(
            world,
            t,
            EffectKind::DefenceDecrease {
                amount: -delta,
                modify_type: 0,
                damage_type: 0,
            },
        );
    }
    let p = world.attack_preview(a, t, None).expect("preview");
    assert_eq!((p.attack_bonus, p.defence), (attack, defence), "pinned");
}

/// One hostile, `SYN_H`, that knows Flurry and uses it on `SYN_M` every
/// round, with attack +12 against `SYN_M`'s `defence`. Companions do not
/// attack.
fn flurry_fight(defence: i32, seed: u64) -> (TestModule, World, EntityId, EntityId) {
    let flurry = {
        let world = load(&module(&Scene::default()), 0);
        world.mode_feats(AttackMode::Flurry)[0]
    };
    let scene = Scene {
        foes: vec![(1.5, 3.0)],
        foe_hook: Foes::Flurry(flurry),
        attack: false,
        ..Scene::default()
    };
    let m = module(&scene);
    let mut world = load(&m, seed);
    let (member, h) = (by_tag(&world, "SYN_M"), by_tag(&world, "SYN_H"));
    world.grant_test_feats(h, &[flurry]);
    // Enough hit points for a long fight.
    world.test_set_points(member, 2_000, 0, 1);
    pin(&mut world, h, member, 12, defence);
    (m, world, member, h)
}

fn flurries(events: &[CoreEvent], h: EntityId) -> (usize, usize) {
    let modes = round_modes(events, h);
    let f = modes
        .iter()
        .filter(|m| **m == Some(AttackMode::Flurry))
        .count();
    (f, modes.len())
}

#[test]
fn smart_enemies_stop_using_flurry_against_a_high_defence_adr0056() {
    let (_, mut world, _, h) = flurry_fight(29, 0);
    send(&mut world, vec![enemies(EnemyTactics::Classic)]);
    let (f, n) = flurries(&run(&mut world, 900), h);
    assert!(n > 0 && f > 0, "Classic: the script's Flurry ({f} of {n})");

    let (_, mut world, _, h) = flurry_fight(29, 0);
    send(&mut world, vec![enemies(EnemyTactics::Smart)]);
    assert!(smart_enemy(&world, h));
    let (f, n) = flurries(&run(&mut world, 900), h);
    assert!(n > 0, "it fought");
    assert_eq!(f, 0, "Smart: plain attacks against defence 29 ({n} rounds)");
    let s = world.ai_stats();
    assert!(s.enemy_tactics_changed > 0, "{s:?}");
    assert_eq!(s.tactics_changed + s.tactics_kept, 0, "not the party's");

    // Against defence 10 Flurry pays: Smart keeps it.
    let (_, mut world, _, h) = flurry_fight(10, 0);
    send(&mut world, vec![enemies(EnemyTactics::Smart)]);
    let (f, _) = flurries(&run(&mut world, 900), h);
    assert!(f > 0, "Smart uses Flurry where it pays");
}

#[test]
fn classic_enemies_are_unchanged_adr0056() {
    let fight = |given: bool| {
        let (_, mut world, _, h) = flurry_fight(29, 2);
        let first = if given {
            enemies(EnemyTactics::Classic)
        } else {
            CoreCommand::Wait
        };
        world.step(&[cmd(900, first)]);
        let events = run(&mut world, 900);
        let modes = round_modes(&events, h);
        (
            events,
            world.snapshot().entities,
            world.ai_stats().clone(),
            modes,
        )
    };
    let (ea, na, sa, ma) = fight(false);
    let (eb, nb, sb, mb) = fight(true);
    assert_eq!(ea, eb);
    assert_eq!(na, nb);
    assert_eq!(sa, sb);
    assert_eq!(ma, mb);
    assert_eq!(
        (
            sa.enemy_tactics_kept,
            sa.enemy_tactics_changed,
            sa.enemy_tactics_attacks_replaced,
            sa.enemy_tactics_talents_chosen
        ),
        (0, 0, 0, 0)
    );
}

/// `SYN_H` uses the blast on `SYN_M` while its ally `SYN_G` stands beside
/// `SYN_M` (the blast reaches 2 m); `SYN_H` itself is 3.5 m away.
fn blast_fight(t: EnemyTactics) -> (World, Cast) {
    let scene = Scene {
        m: (3.0, 6.0),
        b: Some((5.5, 1.0)),
        foes: vec![(3.0, 9.5), (3.5, 6.5)],
        foe_hook: Foes::BlastAtM,
        attack: false,
        // Solo mode keeps the companions where they stand.
        extra: vec![d("SetSoloMode", vec![E::I(1)])],
        ..Scene::default()
    };
    let m = module(&scene);
    let mut world = load(&m, 0);
    let c = cast_of(&world);
    world.learn_power(c.h, BLAST);
    send(&mut world, vec![enemies(t)]);
    (world, c)
}

#[test]
fn smart_enemies_do_not_blast_their_allies_adr0056() {
    let (mut world, c) = blast_fight(EnemyTactics::Classic);
    let events = run(&mut world, 600);
    assert!(
        casts(&events).iter().any(|k| k.0 == c.h && k.1 == BLAST),
        "Classic: the script's blast, ally or not"
    );

    let (mut world, c) = blast_fight(EnemyTactics::Smart);
    assert_eq!(
        talent_value(&world, c.h, power(BLAST), c.m),
        None,
        "its ally is in the blast"
    );
    let events = run(&mut world, 600);
    assert!(
        casts(&events).iter().all(|k| !(k.0 == c.h && k.1 == BLAST)),
        "{:?}",
        casts(&events)
    );
    assert!(world.ai_stats().tactics_friendly_fire_refused > 0);
    let _ = c.g;
}

#[test]
fn the_same_seed_gives_the_same_fight_with_smart_enemies_adr0056() {
    let fight = |seed: u64| {
        let (_, mut world, _, _) = flurry_fight(29, seed);
        send(
            &mut world,
            vec![tactics(PartyTactics::Smart), enemies(EnemyTactics::Smart)],
        );
        let events = run(&mut world, 1200);
        (events, world.ai_stats().clone(), world.snapshot())
    };
    let (e1, s1, n1) = fight(7);
    let (e2, s2, n2) = fight(7);
    assert!(s1.enemy_tactics_changed + s1.enemy_tactics_kept > 0);
    assert_eq!(e1, e2);
    assert_eq!(s1, s2);
    assert_eq!(n1, n2);
}

#[test]
fn a_fight_with_smart_enemies_survives_a_save_and_restore_adr0056() {
    let (m, mut world, _, _) = flurry_fight(29, 2);
    send(&mut world, vec![enemies(EnemyTactics::Smart)]);
    run(&mut world, 250);
    assert_eq!(world.enemy_tactics(), EnemyTactics::Smart);
    let bytes = bytes_of(&world);
    let mut back = restored(&m, &bytes);
    assert_eq!(
        without_debug(&bytes_of(&back)),
        without_debug(&bytes),
        "byte for byte"
    );
    assert_eq!(back.enemy_tactics(), EnemyTactics::Smart);
    let ahead = run(&mut world, 600);
    let again = run(&mut back, 600);
    assert_eq!(ahead, again, "the restored fight goes on the same");
    assert_eq!(world.snapshot(), back.snapshot());
}

#[test]
fn many_smart_enemies_keep_the_probe_budget_adr0056() {
    // Eight hostiles, each with a stun and a bolt and Force points, asking
    // for their best power: the tactician copies the world at most
    // `MAX_PROBE_RUNS_PER_TICK` times a tick however many decide.
    let foes: Vec<(f32, f32)> = (0..8u8)
        .map(|k| (0.5 + f32::from(k % 4) * 1.5, 8.0 + f32::from(k / 4)))
        .collect();
    let scene = Scene {
        foes,
        foe_hook: Foes::Query,
        ..Scene::default()
    };
    let m = module(&scene);
    let mut world = load(&m, 1);
    for k in 0..8 {
        let id = by_tag(&world, &foe_names(k).1);
        for p in [STUN, BOLT] {
            world.learn_power(id, p);
        }
        world.test_set_points(id, i32::from(HP), 60, 60);
    }
    send(
        &mut world,
        vec![tactics(PartyTactics::Smart), enemies(EnemyTactics::Smart)],
    );
    let mut last = world.ai_stats().tactics_probe_runs;
    for _ in 0..1200 {
        world.step(&[]);
        let runs = world.ai_stats().tactics_probe_runs;
        assert!(
            runs - last <= u64::from(MAX_PROBE_RUNS_PER_TICK),
            "{} copies in one tick",
            runs - last
        );
        last = runs;
    }
    let s = world.ai_stats();
    assert!(
        s.enemy_tactics_kept
            + s.enemy_tactics_changed
            + s.enemy_tactics_attacks_replaced
            + s.enemy_tactics_talents_chosen
            > 0,
        "the enemies decided: {s:?}"
    );
    assert!(
        s.tactics_talent_values > last,
        "values reuse profiles: {} values, {last} copies",
        s.tactics_talent_values
    );
}
