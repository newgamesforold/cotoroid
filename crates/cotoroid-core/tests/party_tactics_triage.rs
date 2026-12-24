// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! ADR-0056, phase 3: with Smart party tactics, companions heal whoever is
//! hurt (the best placed healer, the most efficient heal, Force before
//! packs), buff at a fight's start, pick their targets (the leader's, a
//! finishing blow, a foe on a hurt member, never a held foe while another is
//! free), and join the party's fights when idle. With Classic nothing changes.
//!
//! The companions `SYN_M` and `SYN_B` join the party at load; the hostiles
//! `SYN_H` and `SYN_G` stand across the room (factions 2 and 1 of the
//! synthetic `repute.2da`). The companions either attack the enemy they see
//! (`Hook::Plain`) or have no scripts at all (`Hook::Idle`). The synthetic
//! `spells.2da` has two heals, a defence buff, a pack's heal and a grenade; what each
//! does is only in its synthetic impact script, never in the code under test
//! (no row is named there). Synthetic content only.

use crate::combat_common;
use crate::dialogue_common;
use crate::perception_common;
use crate::scripts_common;

use cotoroid_core::ai::probe::{Boost, ProbeAim};
use cotoroid_core::ai::support::{
    BUFF_ROUNDS_CAP, boost_value, choose_target, heal_pending, most_hurt, needs_heal, triage,
};
use cotoroid_core::ai::tactics::{decides_for, smart_member};
use cotoroid_core::combat::ROUND_TICKS;
use cotoroid_core::items::store::{Item, ItemLocation};
use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::world_save::without_debug;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_core::{EffectKind, ItemProp, World};
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{
    Command, CommandId, CommandOutcome, CompanionItems, CoreCommand, CoreEvent, EffectDuration,
    EntityId, ItemId, PartyTactics, QueueMode, RejectReason, UseRefusal,
};
use cotoroid_save::native::NativeSave;

use combat_common::{add_rules_tables, cmd, combat_model, outcome};
use perception_common::{add_creature, by_tag, obj, set_creature};
use scripts_common::{E, St, TestModule, act, call, d, s};

// ---- the synthetic powers -------------------------------------------------------

/// Row 0: heals its target 30 hit points, 5 Force points.
const HEAL: i32 = 0;
/// Row 1: heals its target 100 hit points, 20 Force points.
const BIG_HEAL: i32 = 1;
/// Row 2: defence +20 on its target for 30 s, 2 Force points.
const ARMOUR: i32 = 2;
/// Row 3: a pack's heal, 25 hit points.
const PACK: i32 = 3;
/// Row 4: a grenade's blast, 20 damage to its target (hostile).
const FRAG: i32 = 4;
/// Row 5: defence +20 on its target for 30 s, 2 Force points, range `P`
/// (personal: self-only, ADR-0028 amendment 8).
const WARD: i32 = 5;
/// Row 6: an item's shield, defence +20 on its target for 30 s, range `T`
/// and `itemtargeting` 1 (used on oneself only).
const SHIELD: i32 = 6;
/// Row 7: a pack whose script heals its user (`OBJECT_SELF`), as the
/// content's medpacs do, though its row allows other targets.
const SELF_PACK: i32 = 7;
/// Row 8: a pack whose script heals the object of its user's cast
/// (`GetSpellTarget(OBJECT_SELF)`), as KotOR II's medpacs do.
const AIMED_PACK: i32 = 8;
/// The synthetic activation property (`ITEM_PROPERTY_ACTIVATE_ITEM`).
const ACTIVATE: i32 = 10;
/// A base item without equipment slots (a consumable).
const CONSUMABLE: i32 = 3;
/// Every creature's hit points.
const HP: i16 = 200;

fn spells_2da() -> Vec<u8> {
    let row = |label: &'static str, points: &'static str, impact: &'static str| {
        [
            label, "50", points, "****", "1", "ip0", "0x1408", "3", "M", impact, "170", "1330",
            "0", "hand", "0", "0x00", "****",
        ]
    };
    let rows = [
        row("Heal", "5", "syn_heal"),
        row("BigHeal", "20", "syn_bigheal"),
        row("Armour", "2", "syn_armour"),
        row("Pack", "0", "syn_pack"),
    ];
    let frag = [
        "Frag", "50", "0", "****", "1", "ip0", "0x1101", "3", "L", "syn_frag", "170", "1330", "0",
        "hand", "1", "0x00", "****",
    ];
    let ward = [
        "Ward",
        "50",
        "2",
        "****",
        "1",
        "ip0",
        "0x1408",
        "3",
        "P",
        "syn_armour",
        "170",
        "1330",
        "0",
        "hand",
        "0",
        "0x00",
        "****",
    ];
    let shield = [
        "Shield",
        "50",
        "0",
        "****",
        "1",
        "ip0",
        "0x1808",
        "3",
        "T",
        "syn_armour",
        "170",
        "1330",
        "0",
        "hand",
        "0",
        "0x00",
        "1",
    ];
    let self_pack = [
        "SelfPack",
        "50",
        "0",
        "****",
        "1",
        "ip0",
        "0x1408",
        "3",
        "M",
        "syn_selfpack",
        "170",
        "1330",
        "0",
        "hand",
        "0",
        "0x00",
        "****",
    ];
    let mut aimed_pack = self_pack;
    aimed_pack[0] = "AimedPack";
    aimed_pack[9] = "syn_aimedpack";
    let rows: Vec<[&str; 17]> = rows
        .into_iter()
        .chain([frag, ward, shield, self_pack, aimed_pack])
        .collect();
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
            "itemtargeting",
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

fn heal(n: i32) -> St {
    apply(0, call("EffectHeal", vec![E::I(n)]), target(), 0.0)
}

/// What the companions do when they see an enemy.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Hook {
    /// `ActionAttack(enemy)` on perception.
    Plain,
    /// No scripts.
    Idle,
}

/// The module: the companions `SYN_M` (1.5, 1.5) and `SYN_B` (2.5, 1.5), the
/// hostiles `SYN_H` (1.5, 3.5) and `SYN_G` (2.5, 3.5), [`HP`] hit points
/// each. `extra` is appended to the module-load script.
fn module(hook: Hook, extra: Vec<St>) -> TestModule {
    let mut m = perception_common::module();
    add_rules_tables(&mut m);
    m.file("spells.2da", spells_2da());
    m.file("syn_mc.mdl", combat_model());
    add_creature(&mut m, "syn_m", "SYN_M", (1.5, 1.5, 0.0), 2, Some(3));
    add_creature(&mut m, "syn_b", "SYN_B", (2.5, 1.5, 0.0), 2, Some(3));
    add_creature(&mut m, "syn_h", "SYN_H", (1.5, 3.5, 0.0), 1, Some(3));
    add_creature(&mut m, "syn_g", "SYN_G", (2.5, 3.5, 0.0), 1, Some(3));
    for t in ["syn_m", "syn_b", "syn_h", "syn_g"] {
        for label in ["MaxHitPoints", "CurrentHitPoints", "HitPoints"] {
            set_creature(&mut m, t, label, Value::Short(HP));
        }
    }
    m.script("syn_heal", vec![heal(30)]);
    m.script("syn_bigheal", vec![heal(100)]);
    m.script("syn_pack", vec![heal(25)]);
    m.script(
        "syn_selfpack",
        vec![apply(
            0,
            call("EffectHeal", vec![E::I(25)]),
            E::SelfObj,
            0.0,
        )],
    );
    m.script(
        "syn_aimedpack",
        vec![apply(
            0,
            call("EffectHeal", vec![E::I(25)]),
            call("GetSpellTarget", vec![E::SelfObj]),
            0.0,
        )],
    );
    m.script(
        "syn_frag",
        vec![apply(
            0,
            call("EffectDamage", vec![E::I(20)]),
            target(),
            0.0,
        )],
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
    if hook == Hook::Plain {
        let perceived = || call("GetLastPerceived", vec![]);
        m.script(
            "syn_pt_notice",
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
        m.hook("syn_m.utc", "ScriptOnNotice", "syn_pt_notice");
        m.hook("syn_b.utc", "ScriptOnNotice", "syn_pt_notice");
    }
    let mut body = vec![
        d("AddPartyMember", vec![E::I(2), obj("SYN_M")]),
        d("AddPartyMember", vec![E::I(3), obj("SYN_B")]),
    ];
    body.extend(extra);
    m.script("syn_pt_join", body);
    m.on_module_load("syn_pt_join");
    m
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
    world
}

fn set(world: &mut World, tactics: PartyTactics) {
    let (events, _) = world.step(&[cmd(900, CoreCommand::SetPartyTactics { tactics })]);
    assert!(matches!(
        outcome(&events, 900),
        Some(CommandOutcome::Accepted { .. })
    ));
}

/// The party: the player, `SYN_M`, `SYN_B`; and the hostiles `SYN_H`,
/// `SYN_G`.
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

/// Sets `id` to `percent` of its maximum hit points.
fn hurt(world: &mut World, id: EntityId, percent: i32) {
    let max = world.max_vitality(id).unwrap().0;
    let fp = world.sheet(id).unwrap().force_points;
    let max_fp = world.sheet(id).unwrap().max_force_points;
    world.test_set_points(id, max * percent / 100, fp, max_fp);
}

/// Gives `id` `force` Force points (and that maximum), keeping its hit points.
fn force(world: &mut World, id: EntityId, force: i32) {
    let hp = world.sheet(id).unwrap().hit_points;
    world.test_set_points(id, hp, force, force.max(1));
}

/// A world of `hook` with `extra` at load, set to `tactics` (one tick).
fn setup(hook: Hook, extra: Vec<St>, tactics: PartyTactics, seed: u64) -> (World, Cast) {
    let m = module(hook, extra);
    let mut world = load(&m, seed);
    let c = cast_of(&world);
    set(&mut world, tactics);
    (world, c)
}

/// A pack (one unit) whose activation power is [`PACK`] in `owner`'s
/// inventory.
fn pack(world: &mut World, owner: EntityId) -> ItemId {
    consumable(world, owner, PACK)
}

/// A consumable (one unit) whose activation power is `power` in `owner`'s
/// inventory.
fn consumable(world: &mut World, owner: EntityId, power: i32) -> ItemId {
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
                subtype: power,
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

/// Steps `n` ticks; no script may abort or call an unimplemented routine.
fn run(world: &mut World, n: u64) -> Vec<CoreEvent> {
    let events = perception_common::run(world, n);
    let stats = world.script_stats().expect("scripts are on");
    assert!(stats.aborted.is_empty(), "aborted: {:?}", stats.aborted);
    assert_eq!(stats.fallback_calls, 0, "{:?}", stats.fallback_by_routine);
    events
}

/// The casts started, as (tick, caster, power, target), in order.
fn casts(events: &[CoreEvent]) -> Vec<(u64, EntityId, i32, Option<EntityId>)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::CastStarted {
                tick,
                caster,
                spell,
                target,
                ..
            } => Some((tick.0, *caster, *spell, *target)),
            _ => None,
        })
        .collect()
}

/// The targets of the attacks `attacker` resolved, in order.
fn hits(events: &[CoreEvent], attacker: EntityId) -> Vec<EntityId> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::AttackResolved {
                attacker: a,
                target,
                ..
            } if *a == attacker => Some(*target),
            _ => None,
        })
        .collect()
}

fn heals_of(events: &[CoreEvent]) -> Vec<(u64, EntityId, i32, Option<EntityId>)> {
    casts(events)
        .into_iter()
        .filter(|c| [HEAL, BIG_HEAL, PACK].contains(&c.2))
        .collect()
}

// ---- triage -------------------------------------------------------------------

#[test]
fn the_best_healer_heals_the_most_hurt_member_below_the_threshold_adr0056() {
    let (mut world, c) = setup(Hook::Plain, vec![], PartyTactics::Smart, 0);
    world.learn_power(c.m, HEAL);
    force(&mut world, c.m, 50);
    hurt(&mut world, c.player, 35);
    hurt(&mut world, c.b, 95);
    let before = world.sheet(c.player).unwrap().hit_points;
    assert!(needs_heal(&world, c.player) && !needs_heal(&world, c.b));
    assert_eq!(most_hurt(&world), Some(c.player));
    let events = run(&mut world, 600);
    let heals = heals_of(&events);
    assert_eq!(
        heals.first().map(|h| (h.1, h.2, h.3)),
        Some((c.m, HEAL, Some(c.player))),
        "{heals:?}"
    );
    assert!(
        heals.iter().all(|h| h.3 != Some(c.b)),
        "never the member at 95%: {heals:?}"
    );
    let stats = world.ai_stats();
    assert!(stats.tactics_heals + stats.tactics_rest_heals >= 1);
    assert!(
        world.sheet(c.player).unwrap().hit_points
            >= (before + 30).min(world.max_vitality(c.player).unwrap().0),
        "the heal landed"
    );

    // Nobody below the threshold: no heal at all.
    let (mut world, c) = setup(Hook::Plain, vec![], PartyTactics::Smart, 0);
    world.learn_power(c.m, HEAL);
    force(&mut world, c.m, 50);
    hurt(&mut world, c.b, 95);
    hurt(&mut world, c.player, 60);
    assert_eq!(most_hurt(&world), None);
    let events = run(&mut world, 600);
    assert!(heals_of(&events).is_empty(), "{:?}", heals_of(&events));
    let stats = world.ai_stats();
    assert_eq!((stats.tactics_heals, stats.tactics_rest_heals), (0, 0));
}

#[test]
fn the_companion_with_more_force_points_heals_and_only_once_adr0056() {
    let (mut world, c) = setup(Hook::Plain, vec![], PartyTactics::Smart, 0);
    for id in [c.m, c.b] {
        world.learn_power(id, HEAL);
    }
    force(&mut world, c.m, 10);
    force(&mut world, c.b, 40);
    hurt(&mut world, c.player, 35);
    let events = run(&mut world, 900);
    let heals = heals_of(&events);
    assert_eq!(heals.len(), 1, "one heal is enough: {heals:?}");
    assert_eq!(heals[0].1, c.b, "the member with more Force points");
    assert_eq!(heals[0].3, Some(c.player));
}

#[test]
fn a_pending_heal_moves_triage_to_the_next_member_adr0056() {
    let (mut world, c) = setup(Hook::Plain, vec![], PartyTactics::Smart, 0);
    world.learn_power(c.m, HEAL);
    force(&mut world, c.m, 50);
    hurt(&mut world, c.player, 30);
    hurt(&mut world, c.b, 40);
    let mut first = None;
    for _ in 0..600 {
        let (events, _) = world.step(&[]);
        if let Some(h) = heals_of(&events).first() {
            first = Some(*h);
            break;
        }
    }
    let first = first.expect("a heal started");
    assert_eq!((first.1, first.3), (c.m, Some(c.player)));
    assert!(heal_pending(&world, c.player), "the cast is on its way");
    assert_eq!(most_hurt(&world), Some(c.b), "the next member is next");
    let events = run(&mut world, 900);
    assert!(
        heals_of(&events).iter().any(|h| h.3 == Some(c.b)),
        "the second member is healed after"
    );
}

#[test]
fn a_force_heal_is_used_before_a_pack_and_a_pack_without_force_points_adr0056() {
    // Force points enough: the Force heal, the pack is kept.
    let (mut world, c) = setup(Hook::Plain, vec![], PartyTactics::Smart, 0);
    world.learn_power(c.m, HEAL);
    force(&mut world, c.m, 50);
    let item = pack(&mut world, c.player);
    hurt(&mut world, c.player, 35);
    let events = run(&mut world, 600);
    let heals = heals_of(&events);
    assert_eq!(heals.first().map(|h| h.2), Some(HEAL), "{heals:?}");
    assert!(world.item(item).is_some(), "the pack is kept");

    // No Force points: the party's pack.
    let (mut world, c) = setup(Hook::Plain, vec![], PartyTactics::Smart, 0);
    world.learn_power(c.m, HEAL);
    force(&mut world, c.m, 0);
    let item = pack(&mut world, c.player);
    hurt(&mut world, c.player, 35);
    let events = run(&mut world, 600);
    let heals = heals_of(&events);
    let first = heals.first().copied().expect("a heal");
    assert_eq!((first.2, first.3), (PACK, Some(c.player)), "{heals:?}");
    assert!([c.m, c.b].contains(&first.1), "a companion used it");
    assert!(world.item(item).is_none(), "the one pack was spent");
}

/// (ADR-0056 decision 17) With companions' healing items off, a companion
/// leaves the pack alone however hurt the player is; the pack stays.
#[test]
fn companions_leave_the_pack_when_their_healing_items_are_off_adr0056() {
    let (mut world, c) = setup(Hook::Plain, vec![], PartyTactics::Smart, 0);
    let held = pack(&mut world, c.m);
    assert_eq!(
        world.friendly_item_kind(held),
        Some(cotoroid_core::ai::FriendlyItem::Healing),
        "a pack is a healing item"
    );
    let off = CompanionItems {
        healing: false,
        buffs: true,
    };
    world.step(&[Command {
        id: CommandId(900),
        body: CoreCommand::SetCompanionItems { items: off },
    }]);
    assert_eq!(world.companion_items(), off);
    hurt(&mut world, c.player, 35);
    hurt(&mut world, c.m, 35);
    let events = run(&mut world, 600);
    let heals = heals_of(&events);
    assert!(
        heals.iter().all(|h| h.2 != PACK || h.1 == c.player),
        "no companion used a pack: {heals:?}"
    );
}

/// (ADR-0056 decision 17) Buff items off keeps healing items in use.
#[test]
fn buff_items_off_keeps_the_pack_in_use_adr0056() {
    let (mut world, c) = setup(Hook::Plain, vec![], PartyTactics::Smart, 0);
    let item = pack(&mut world, c.player);
    world.step(&[Command {
        id: CommandId(900),
        body: CoreCommand::SetCompanionItems {
            items: CompanionItems {
                healing: true,
                buffs: false,
            },
        },
    }]);
    hurt(&mut world, c.player, 35);
    let events = run(&mut world, 600);
    let heals = heals_of(&events);
    assert!(heals.iter().any(|h| h.2 == PACK), "{heals:?}");
    assert!(world.item(item).is_none(), "the pack was spent");
}

/// A pack whose script heals its user is refused when
/// the player aims it at a companion (it would heal the player and leave the
/// companion as it was); used on oneself it is accepted, and a pack whose
/// script heals its target may still go to a companion.
#[test]
fn a_pack_that_heals_its_user_is_refused_on_another_member() {
    let (mut world, c) = setup(Hook::Idle, vec![], PartyTactics::Classic, 0);
    let mine = consumable(&mut world, c.player, SELF_PACK);
    let other = pack(&mut world, c.player);
    hurt(&mut world, c.m, 35);
    hurt(&mut world, c.player, 35);
    let use_on = |world: &mut World, id: u64, item: ItemId, target: EntityId| {
        let (events, _) = world.step(&[Command {
            id: CommandId(id),
            body: CoreCommand::UseItem {
                actor: c.player,
                item,
                target,
                queue: QueueMode::Free,
            },
        }]);
        events.into_iter().find_map(|e| match e {
            CoreEvent::CommandResult { id: i, outcome, .. } if i == CommandId(id) => Some(outcome),
            _ => None,
        })
    };
    assert_eq!(
        use_on(&mut world, 901, mine, c.m),
        Some(CommandOutcome::Rejected(RejectReason::CannotUse(
            UseRefusal::SelfOnly
        ))),
    );
    assert!(world.item(mine).is_some(), "nothing was spent");
    assert!(matches!(
        use_on(&mut world, 902, other, c.m),
        Some(CommandOutcome::Accepted { .. })
    ));
    assert!(matches!(
        use_on(&mut world, 903, mine, c.player),
        Some(CommandOutcome::Accepted { .. })
    ));
}

/// (Amendment 2) The content's medpacs heal their user only. The leader is
/// the most hurt and nobody can heal it: a companion below the threshold
/// still heals itself.
#[test]
fn a_leader_nobody_can_heal_does_not_keep_a_companion_from_its_medpac_adr0056_a2() {
    let (mut world, c) = setup(Hook::Plain, vec![], PartyTactics::Smart, 0);
    consumable(&mut world, c.player, SELF_PACK);
    hurt(&mut world, c.player, 25);
    hurt(&mut world, c.m, 35);
    assert_eq!(most_hurt(&world), Some(c.player));
    let events = run(&mut world, 600);
    let used: Vec<_> = casts(&events)
        .into_iter()
        .filter(|k| k.2 == SELF_PACK)
        .map(|k| (k.1, k.3))
        .collect();
    assert_eq!(used, [(c.m, Some(c.m))]);
}

/// (Amendment 2) A companion who is busy healing the most hurt member does
/// not keep another from its own medpac: one healer each.
#[test]
fn each_hurt_member_has_a_healer_of_its_own_adr0056_a2() {
    let (mut world, c) = setup(Hook::Idle, vec![], PartyTactics::Smart, 0);
    world.learn_power(c.b, HEAL);
    force(&mut world, c.b, 50);
    consumable(&mut world, c.player, SELF_PACK);
    hurt(&mut world, c.player, 25);
    hurt(&mut world, c.m, 35);
    // The probes of one tick are limited: ask until both are known.
    let mut picks = (None, None);
    for _ in 0..8 {
        picks = (
            triage(&mut world, c.b, None, false).map(|p| (p.talent.spell, p.target)),
            triage(&mut world, c.m, None, false).map(|p| (p.talent.spell, p.target)),
        );
        if picks.0.is_some() && picks.1.is_some() {
            break;
        }
        world.step(&[]);
    }
    assert_eq!(
        picks,
        (Some((HEAL, c.player)), Some((SELF_PACK, c.m))),
        "the Force healer the leader, the other itself"
    );
}

/// (Amendment 3) A pack whose script heals the target of the cast is known
/// to heal: a hurt companion uses it, and the player may give it to one.
#[test]
fn a_pack_that_heals_the_casts_target_is_used_and_may_be_given_adr0056_a3() {
    let (mut world, c) = setup(Hook::Plain, vec![], PartyTactics::Smart, 0);
    consumable(&mut world, c.player, AIMED_PACK);
    hurt(&mut world, c.m, 35);
    let events = run(&mut world, 600);
    let used: Vec<_> = casts(&events)
        .into_iter()
        .filter(|k| k.2 == AIMED_PACK)
        .map(|k| (k.1, k.3))
        .collect();
    assert_eq!(used.len(), 1, "{used:?}");
    assert_eq!(used[0].1, Some(c.m), "the hurt companion is healed");

    let (world, c) = setup(Hook::Idle, vec![], PartyTactics::Classic, 0);
    assert!(!world.serves_user_only(c.player, AIMED_PACK, c.m));
    assert!(world.serves_user_only(c.player, SELF_PACK, c.m), "control");
}

#[test]
fn a_pack_is_still_used_with_grenades_in_the_pack_adr0056() {
    // (Decision 12) The party holds a pack and a grenade, one each in the
    // player's and a companion's inventory: the pack heals the hurt
    // player, the grenades are never thrown.
    let (mut world, c) = setup(Hook::Plain, vec![], PartyTactics::Smart, 0);
    let item = pack(&mut world, c.player);
    let frags = [
        consumable(&mut world, c.player, FRAG),
        consumable(&mut world, c.m, FRAG),
    ];
    hurt(&mut world, c.player, 35);
    let events = run(&mut world, 600);
    let heals = heals_of(&events);
    let first = heals.first().copied().expect("a heal");
    assert_eq!((first.2, first.3), (PACK, Some(c.player)), "{heals:?}");
    assert!(world.item(item).is_none(), "the pack was spent");
    assert!(
        casts(&events).iter().all(|k| k.2 != FRAG),
        "{:?}",
        casts(&events)
    );
    for f in frags {
        assert!(world.item(f).is_some(), "the grenades are kept");
    }
}

#[test]
fn the_cheaper_heal_per_point_is_chosen_adr0056() {
    // 30 for 5 points beats 100 for 20 points when 130 are missing.
    let (mut world, c) = setup(Hook::Plain, vec![], PartyTactics::Smart, 0);
    world.learn_power(c.m, HEAL);
    world.learn_power(c.m, BIG_HEAL);
    force(&mut world, c.m, 50);
    hurt(&mut world, c.player, 35);
    let events = run(&mut world, 600);
    assert_eq!(heals_of(&events).first().map(|h| h.2), Some(HEAL));
}

// ---- buffs --------------------------------------------------------------------

#[test]
fn a_buff_profile_and_value_come_from_its_script_adr0056() {
    let (mut world, c) = setup(Hook::Idle, vec![], PartyTactics::Smart, 0);
    world.learn_power(c.m, ARMOUR);
    force(&mut world, c.m, 50);
    run(&mut world, 120);
    let probe = world
        .probe_talent(
            c.m,
            ARMOUR,
            ProbeAim {
                target: c.player,
                hurt: true,
                canonical: true,
            },
        )
        .expect("a script to ask");
    let boost = probe.failed.get(&c.player).map(|t| t.boost).unwrap();
    assert_eq!(boost.defence, 20);
    assert_eq!(boost.ticks, 30 * 60);
    // Values: nothing for nothing, temporary hit points once, a defence
    // bonus by the damage it saves a round, times the rounds.
    let none = Boost::default();
    assert_eq!(boost_value(&world, c.m, c.player, &none, 5), 0);
    let temp = Boost {
        temp_hp: 10,
        ..Boost::default()
    };
    assert_eq!(boost_value(&world, c.m, c.player, &temp, 5), 10_000);
    let saves = Boost {
        saves: 4,
        ..Boost::default()
    };
    assert_eq!(boost_value(&world, c.m, c.player, &saves, 5), 0, "unvalued");
    let one = boost_value(&world, c.m, c.player, &boost, 1);
    assert!(one > 0, "the defence saves damage");
    assert_eq!(
        boost_value(&world, c.m, c.player, &boost, BUFF_ROUNDS_CAP),
        one * i64::try_from(BUFF_ROUNDS_CAP).unwrap()
    );
}

/// (ADR-0056 decision 17) A shield or an immunity is valued only against the
/// damage type the foes' weapons deal: an energy shield is worth nothing
/// against a foe that hits with a blade, and the same shield over that
/// blade's type is worth what it absorbs.
#[test]
fn a_shield_is_valued_only_against_the_foes_damage_type_adr0056() {
    let (mut world, c) = setup(Hook::Idle, vec![], PartyTactics::Smart, 0);
    run(&mut world, 120);
    let foe_types = world.weapon_profile(c.h).damage_type | world.weapon_profile(c.g).damage_type;
    assert!(foe_types > 0, "the foes deal a typed damage");
    let other = !foe_types & 0xFFFF;
    let shield = |types: i32| Boost {
        absorb: 5,
        absorb_types: types,
        ..Boost::default()
    };
    let immune = |types: i32| Boost {
        immunity: 50,
        immunity_types: types,
        ..Boost::default()
    };
    let v = |b: &Boost| boost_value(&world, c.m, c.player, b, 3);
    assert!(
        v(&shield(foe_types)) > 0,
        "a shield over the foes' type absorbs"
    );
    assert_eq!(
        v(&shield(other)),
        0,
        "a shield over other types absorbs nothing"
    );
    assert_eq!(
        v(&shield(0)),
        v(&shield(foe_types)),
        "an untyped shield takes every type"
    );
    assert!(v(&immune(foe_types)) > 0);
    assert_eq!(v(&immune(other)), 0);
}

#[test]
fn a_buff_is_cast_at_fight_start_and_not_again_while_it_lasts_adr0056() {
    let (mut world, c) = setup(Hook::Plain, vec![], PartyTactics::Smart, 0);
    world.learn_power(c.m, ARMOUR);
    force(&mut world, c.m, 50);
    let events = run(&mut world, 1200);
    let buffs: Vec<_> = casts(&events)
        .into_iter()
        .filter(|x| x.1 == c.m && x.2 == ARMOUR)
        .collect();
    assert!(!buffs.is_empty(), "a buff at the start of the fight");
    let first_attack = events
        .iter()
        .find_map(|e| match e {
            CoreEvent::AttackResolved { attacker, tick, .. } if *attacker == c.m => Some(tick.0),
            _ => None,
        })
        .unwrap_or(u64::MAX);
    assert!(buffs[0].0 < first_attack, "before its first attack");
    // 30 s outlasts the run: never twice on one member.
    let mut on: Vec<Option<EntityId>> = buffs.iter().map(|b| b.3).collect();
    let n = on.len();
    on.sort();
    on.dedup();
    assert_eq!(on.len(), n, "one buff per member: {buffs:?}");
    assert!(world.ai_stats().tactics_buffs >= 1);
}

// ---- targeting ----------------------------------------------------------------

/// A world where both hostiles are seen and nobody fights yet.
fn quiet(seed: u64) -> (World, Cast) {
    let (mut world, c) = setup(Hook::Idle, vec![], PartyTactics::Smart, seed);
    run(&mut world, 3 * cotoroid_core::PERCEPTION_PERIOD_TICKS);
    assert!(decides_for(&world, c.m, c.h) && decides_for(&world, c.m, c.g));
    (world, c)
}

#[test]
fn a_companion_focuses_on_the_leaders_target_adr0056() {
    let (mut world, c) = quiet(0);
    assert_eq!(choose_target(&world, c.m, c.h), c.h, "its own by default");
    let (events, _) = world.step(&[cmd(
        1,
        CoreCommand::Attack {
            actor: c.player,
            target: c.g,
            queue: QueueMode::Replace,
        },
    )]);
    assert!(matches!(
        outcome(&events, 1),
        Some(CommandOutcome::Accepted { .. })
    ));
    assert_eq!(world.attempted_attack_target(c.player), Some(c.g));
    assert_eq!(choose_target(&world, c.m, c.h), c.g, "the leader's target");
}

#[test]
fn a_nearly_dead_foe_is_finished_first_adr0056() {
    let (mut world, c) = quiet(0);
    world.test_set_points(c.g, 1, 0, 1);
    assert_eq!(choose_target(&world, c.m, c.h), c.g);
}

#[test]
fn a_foe_on_the_most_hurt_member_is_peeled_off_adr0056() {
    let (mut world, c) = setup(
        Hook::Idle,
        vec![attacks_at(0.5, "SYN_G", obj("SYN_B"))],
        PartyTactics::Smart,
        0,
    );
    hurt(&mut world, c.b, 30);
    run(&mut world, 3 * cotoroid_core::PERCEPTION_PERIOD_TICKS);
    assert_eq!(world.attempted_attack_target(c.g), Some(c.b));
    assert_eq!(choose_target(&world, c.m, c.h), c.g);
}

#[test]
fn a_held_foe_is_left_alone_unless_it_is_the_only_one_adr0056() {
    let (mut world, c) = quiet(0);
    world.test_set_points(c.g, 1, 0, 1);
    world.test_apply_effect(
        c.g,
        EffectKind::State(cotoroid_core::effects::kind::StateKind::Paralyze),
        EffectDuration::Permanent,
        0,
        None,
    );
    assert_eq!(choose_target(&world, c.m, c.h), c.h, "not the held one");
    assert_eq!(
        choose_target(&world, c.m, c.g),
        c.h,
        "even when the script named it"
    );
    world.test_set_points(c.h, 0, 0, 1);
    world.test_apply_effect(
        c.h,
        EffectKind::State(cotoroid_core::effects::kind::StateKind::Paralyze),
        EffectDuration::Permanent,
        0,
        None,
    );
    // Both held: the script's stays.
    assert_eq!(choose_target(&world, c.m, c.g), c.g);
}

// ---- joining -----------------------------------------------------

#[test]
fn an_idle_companion_joins_when_the_leader_is_attacked_ca3_adr0056() {
    let extra = || vec![attacks_at(1.0, "SYN_H", call("GetFirstPC", vec![]))];
    let (mut world, c) = setup(Hook::Idle, extra(), PartyTactics::Smart, 0);
    let events = run(&mut world, 900);
    assert!(
        hits(&events, c.h).contains(&c.player),
        "the leader is attacked"
    );
    assert!(!hits(&events, c.m).is_empty(), "the companion joins");
    assert!(world.ai_stats().tactics_joins >= 1);

    let (mut world, c) = setup(Hook::Idle, extra(), PartyTactics::Classic, 0);
    let events = run(&mut world, 900);
    assert!(hits(&events, c.h).contains(&c.player));
    assert!(hits(&events, c.m).is_empty(), "Classic: it stands by");
    assert_eq!(world.ai_stats().tactics_joins, 0);
}

#[test]
fn an_idle_companion_joins_when_the_leader_attacks_a_seen_foe_ca4_adr0056() {
    for tactics in [PartyTactics::Smart, PartyTactics::Classic] {
        let (mut world, c) = setup(Hook::Idle, vec![], tactics, 0);
        run(&mut world, 3 * cotoroid_core::PERCEPTION_PERIOD_TICKS);
        let (events, _) = world.step(&[cmd(
            1,
            CoreCommand::Attack {
                actor: c.player,
                target: c.h,
                queue: QueueMode::Replace,
            },
        )]);
        assert!(matches!(
            outcome(&events, 1),
            Some(CommandOutcome::Accepted { .. })
        ));
        let events = run(&mut world, 900);
        let joined = !hits(&events, c.m).is_empty();
        assert_eq!(joined, tactics == PartyTactics::Smart, "{tactics:?}");
    }
}

#[test]
fn nobody_joins_in_solo_mode_or_a_conversation_adr0056() {
    let attack = || attacks_at(1.0, "SYN_H", call("GetFirstPC", vec![]));
    // Solo mode.
    let (mut world, c) = setup(
        Hook::Idle,
        vec![d("SetSoloMode", vec![E::I(1)]), attack()],
        PartyTactics::Smart,
        0,
    );
    let events = run(&mut world, 900);
    assert!(hits(&events, c.h).contains(&c.player));
    assert!(hits(&events, c.m).is_empty() && hits(&events, c.b).is_empty());
    assert_eq!(world.ai_stats().tactics_joins, 0);

    // A conversation holds the party.
    let mut m = module(
        Hook::Idle,
        vec![
            d(
                "AssignCommand",
                vec![
                    obj("SYN_G"),
                    act(vec![d(
                        "ActionStartConversation",
                        vec![call("GetFirstPC", vec![]), s(dialogue_common::DLG)],
                    )]),
                ],
            ),
            attack(),
        ],
    );
    m.file(
        &format!("{}.dlg", dialogue_common::DLG),
        dialogue_common::bytes(&dialogue_common::two_step()),
    );
    let mut world = load(&m, 0);
    let c = cast_of(&world);
    set(&mut world, PartyTactics::Smart);
    let events = run(&mut world, 900);
    assert!(world.dialogue().is_some_and(|d| d.active.is_some()));
    assert!(hits(&events, c.m).is_empty() && hits(&events, c.b).is_empty());
    assert_eq!(world.ai_stats().tactics_joins, 0);
}

#[test]
fn the_leader_and_a_member_with_orders_are_left_alone_adr0056() {
    let (mut world, c) = quiet(0);
    assert!(smart_member(&world, c.m));
    assert!(!smart_member(&world, c.player), "the leader");
    // The player takes the companion, orders an attack on H, switches back.
    let mut events = world
        .step(&[cmd(1, CoreCommand::SetLeader { actor: c.m })])
        .0;
    assert!(!smart_member(&world, c.m), "a companion led by the player");
    events.extend(
        world
            .step(&[cmd(
                2,
                CoreCommand::Attack {
                    actor: c.m,
                    target: c.h,
                    queue: QueueMode::Replace,
                },
            )])
            .0,
    );
    events.extend(
        world
            .step(&[cmd(3, CoreCommand::SetLeader { actor: c.player })])
            .0,
    );
    for id in 1..=3 {
        assert!(
            matches!(outcome(&events, id), Some(CommandOutcome::Accepted { .. })),
            "{id}"
        );
    }
    assert!(!smart_member(&world, c.m), "its order is the player's");
    // The leader now attacks G; the companion keeps the player's order.
    world.step(&[cmd(
        4,
        CoreCommand::Attack {
            actor: c.player,
            target: c.g,
            queue: QueueMode::Replace,
        },
    )]);
    hurt(&mut world, c.player, 30);
    let events = run(&mut world, 360);
    assert!(
        hits(&events, c.m).iter().all(|t| *t == c.h),
        "the order stands"
    );
    assert!(heals_of(&events).iter().all(|h| h.1 != c.m));
    let stats = world.ai_stats();
    assert_eq!(
        (stats.tactics_retargets, stats.tactics_heals),
        (0, 0),
        "{stats:?}"
    );
}

// ---- Classic, determinism and saves -----------------------------------------------

/// A fight with every phase-3 decision in play: two hostiles attacking the
/// party, a hurt leader, a healer with a buff, a pack.
fn busy(tactics: Option<PartyTactics>, seed: u64) -> (TestModule, World) {
    let extra = vec![
        attacks_at(1.0, "SYN_H", call("GetFirstPC", vec![])),
        attacks_at(1.5, "SYN_G", obj("SYN_B")),
    ];
    let m = module(Hook::Plain, extra);
    let mut world = load(&m, seed);
    let c = cast_of(&world);
    world.learn_power(c.m, HEAL);
    world.learn_power(c.m, ARMOUR);
    force(&mut world, c.m, 60);
    pack(&mut world, c.player);
    hurt(&mut world, c.player, 40);
    let first = match tactics {
        Some(t) => CoreCommand::SetPartyTactics { tactics: t },
        None => CoreCommand::Wait,
    };
    world.step(&[cmd(900, first)]);
    (m, world)
}

#[test]
fn classic_is_unchanged_by_phase_3_adr0056() {
    let fight = |given: bool| {
        let (_, mut world) = busy(given.then_some(PartyTactics::Classic), 3);
        let events = run(&mut world, 1200);
        (events, world.snapshot(), world.ai_stats().clone())
    };
    let (a, sa, xa) = fight(false);
    let (b, sb, xb) = fight(true);
    assert_eq!(a, b);
    assert_eq!(sa, sb);
    assert_eq!(xa, xb);
    assert_eq!(
        (
            xa.tactics_heals,
            xa.tactics_buffs,
            xa.tactics_retargets,
            xa.tactics_joins,
            xa.tactics_rest_heals
        ),
        (0, 0, 0, 0, 0)
    );
}

#[test]
fn the_same_seed_gives_the_same_smart_fight_with_triage_adr0056() {
    let fight = |seed: u64| {
        let (_, mut world) = busy(Some(PartyTactics::Smart), seed);
        let events = run(&mut world, 1500);
        (events, world.ai_stats().clone(), world.snapshot())
    };
    let (e1, s1, n1) = fight(5);
    let (e2, s2, n2) = fight(5);
    assert!(
        s1.tactics_heals + s1.tactics_buffs > 0,
        "the tactician supported: {s1:?}"
    );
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
fn a_smart_fight_with_triage_survives_a_save_and_restore_adr0056() {
    let (m, mut world) = busy(Some(PartyTactics::Smart), 2);
    run(&mut world, 250);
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
    let stats = world.ai_stats();
    assert!(stats.tactics_heals + stats.tactics_buffs + stats.tactics_joins > 0);
    let _ = ROUND_TICKS;
}

// ---- ADR-0028 amendment 8: self-only powers and items ------------------------

#[test]
fn a_self_only_buff_is_cast_on_its_user_only_adr0028() {
    let (mut world, c) = setup(Hook::Plain, vec![], PartyTactics::Smart, 0);
    world.learn_power(c.m, WARD);
    force(&mut world, c.m, 50);
    let events = run(&mut world, 1200);
    let wards: Vec<_> = casts(&events)
        .into_iter()
        .filter(|x| x.1 == c.m && x.2 == WARD)
        .collect();
    assert!(!wards.is_empty(), "the ward is used");
    assert!(
        wards.iter().all(|x| x.3 == Some(c.m)),
        "on its user only: {wards:?}"
    );
    assert_eq!(
        world.power_stats().self_only_turned,
        0,
        "the tactician never aimed it elsewhere"
    );
}

#[test]
fn a_shield_from_the_pack_goes_on_its_user_only_adr0028() {
    let (mut world, c) = setup(Hook::Plain, vec![], PartyTactics::Smart, 0);
    consumable(&mut world, c.player, SHIELD);
    consumable(&mut world, c.player, SHIELD);
    consumable(&mut world, c.player, SHIELD);
    let events = run(&mut world, 1200);
    let shields: Vec<_> = casts(&events)
        .into_iter()
        .filter(|x| x.2 == SHIELD)
        .collect();
    assert!(!shields.is_empty(), "the shield is used");
    assert!(
        shields.iter().all(|x| x.3 == Some(x.1)),
        "never on another member: {shields:?}"
    );
    assert_eq!(
        world.power_stats().self_only_turned,
        0,
        "the tactician never aimed it elsewhere"
    );
}

/// A script's `AssignCommand(who, ActionCastSpellAtObject(spell, at))`.
fn script_cast(who: &str, spell: i32, at: E) -> St {
    d(
        "AssignCommand",
        vec![
            obj(who),
            act(vec![d(
                "ActionCastSpellAtObject",
                vec![E::I(spell), at, E::I(0), E::I(1), E::I(0), E::I(0), E::I(0)],
            )]),
        ],
    )
}

#[test]
fn a_script_aiming_a_self_only_power_elsewhere_lands_on_the_aimed_creature() {
    let (mut world, c) = setup(
        Hook::Idle,
        vec![script_cast("SYN_M", WARD, call("GetFirstPC", vec![]))],
        PartyTactics::Classic,
        0,
    );
    let events = run(&mut world, 600);
    let wards: Vec<_> = casts(&events).into_iter().filter(|x| x.2 == WARD).collect();
    assert_eq!(wards.len(), 1, "{wards:?}");
    assert_eq!(wards[0].1, c.m);
    assert_eq!(wards[0].3, Some(c.player), "on what the script aimed at");
    // Still recorded, so a chain run can see the content doing it.
    assert_eq!(world.power_stats().self_only_turned, 1);
    let turns = &world.power_stats().self_only_turns;
    assert_eq!(turns.len(), 1);
    assert_eq!((turns[0].caster, turns[0].spell), (c.m, WARD));
    assert_eq!(turns[0].aimed, cotoroid_core::CastTarget::Object(c.player));
    assert!(!turns[0].script.is_empty(), "the running script is named");
}

#[test]
fn a_personal_power_aimed_at_another_creature_has_touch_range() {
    // SYN_M stands 1 m from SYN_B and about 2.8 m from SYN_G, further than
    // touch (2.25 m) and the two personal spaces less 0.1 m each.
    let start_of = |at: &str| {
        let (mut world, c) = setup(
            Hook::Idle,
            vec![script_cast("SYN_M", WARD, obj(at))],
            PartyTactics::Classic,
            0,
        );
        let events = run(&mut world, 900);
        let wards: Vec<_> = casts(&events)
            .into_iter()
            .filter(|x| x.1 == c.m && x.2 == WARD)
            .collect();
        assert_eq!(wards.len(), 1, "{at}: {wards:?}");
        wards[0].0
    };
    let near = start_of("SYN_B");
    let far = start_of("SYN_G");
    let itself = start_of("SYN_M");
    assert!(
        far > near + 5,
        "the caster walks to the far creature first: near {near}, far {far}"
    );
    assert!(
        itself <= near,
        "aimed at the caster there is no approach: self {itself}, near {near}"
    );
}

#[test]
fn a_script_using_a_self_only_item_talent_on_another_creature_lands_there() {
    let use_shield = d(
        "DelayCommand",
        vec![
            E::F(2.0),
            act(vec![d(
                "AssignCommand",
                vec![
                    obj("SYN_M"),
                    act(vec![d(
                        "ActionUseTalentOnObject",
                        vec![
                            call("TalentSpell", vec![E::I(SHIELD)]),
                            call("GetFirstPC", vec![]),
                        ],
                    )]),
                ],
            )]),
        ],
    );
    let m = module(Hook::Idle, vec![use_shield]);
    let mut world = load(&m, 0);
    let c = cast_of(&world);
    set(&mut world, PartyTactics::Classic);
    consumable(&mut world, c.m, SHIELD);
    let events = run(&mut world, 900);
    let shields: Vec<_> = casts(&events)
        .into_iter()
        .filter(|x| x.2 == SHIELD)
        .collect();
    assert_eq!(shields.len(), 1, "{shields:?}");
    assert_eq!((shields[0].1, shields[0].3), (c.m, Some(c.player)));
}

#[test]
fn a_player_order_aiming_a_self_only_power_or_item_elsewhere_is_refused_adr0028() {
    use cotoroid_protocol::{CastRefusal, RejectReason, UseRefusal};
    let (mut world, c) = setup(Hook::Idle, vec![], PartyTactics::Classic, 0);
    run(&mut world, 2);
    world.learn_power(c.player, WARD);
    force(&mut world, c.player, 50);
    let shield = consumable(&mut world, c.player, SHIELD);
    // What the item can be aimed at says the same.
    let options = world.item_options_view(c.player, shield).expect("options");
    assert!(options.legal_target_kinds.self_target);
    assert!(!options.legal_target_kinds.creature);
    let order = |id: u64, body: CoreCommand, world: &mut World| {
        let (events, _) = world.step(&[cmd(id, body)]);
        outcome(&events, id)
    };
    let refused = |r| Some(CommandOutcome::Rejected(r));
    assert_eq!(
        order(
            1,
            CoreCommand::CastPower {
                actor: c.player,
                power: WARD,
                target: c.m,
                queue: QueueMode::Replace,
            },
            &mut world,
        ),
        refused(RejectReason::CannotCast(CastRefusal::SelfOnly))
    );
    assert_eq!(
        order(
            2,
            CoreCommand::UseItem {
                actor: c.player,
                item: shield,
                target: c.m,
                queue: QueueMode::Replace,
            },
            &mut world,
        ),
        refused(RejectReason::CannotUse(UseRefusal::SelfOnly))
    );
    assert!(matches!(
        order(
            3,
            CoreCommand::UseItem {
                actor: c.player,
                item: shield,
                target: c.player,
                queue: QueueMode::Replace,
            },
            &mut world,
        ),
        Some(CommandOutcome::Accepted { .. })
    ));
}
