// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared content for the player-action tests (ADR-0030) on the synthetic
//! combat module: a synthetic `spells.2da` with an item power that heals,
//! an item power that hurts and a Force power, their impact scripts, the
//! module's item-activation hook, a locked door and a locked container, the
//! player with a power and skill ranks, items made with `add_item`, and
//! command and event helpers. Nothing here comes from game content.

#![allow(dead_code, unreachable_pub)]

use cotoroid_core::items::store::{Item, ItemLocation};
use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_core::{ItemProp, LoadOptions, PlayerSpec, World, load_module_with_player};
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{
    CommandOutcome, CoreCommand, CoreEvent, EntityId, ItemId, QueueMode, RejectReason, ScriptSource,
};

use crate::combat_common::{self, cmd, idle, player};
use crate::interact_common::move_object;
use crate::scripts_common::{E, St, TestModule, call, d, s};

// ---- the synthetic content ----------------------------------------------------------

/// Spell 0: a hostile Force power, 5 points, medium range, 90 ticks to the
/// effect; its impact script damages the target by 3.
pub const ZAP: i32 = 0;
/// Spell 1: an item power (no points), touch range, 90 ticks; its impact
/// script heals the target by 7.
pub const MEDPAC: i32 = 1;
/// Spell 2: an item power, long range, 90 ticks; its impact script damages
/// the target by 4.
pub const GRENADE: i32 = 2;
/// The activation property id (`ITEM_PROPERTY_ACTIVATE_ITEM` of the
/// synthetic declarations).
pub const ACTIVATE: i32 = 10;
/// The synthetic Security skill row (`SKILL_SECURITY` of the declarations).
pub const SECURITY_ROW: i32 = 1;

pub fn spells_2da() -> Vec<u8> {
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
        &[
            &[
                "Zap", "50", "5", "****", "1", "ip0", "0x1101", "3", "M", "syn_zap", "170", "1330",
                "0", "hand", "1",
            ],
            &[
                "ItemMed", "51", "0", "****", "4", "ip1", "0x1408", "3", "T", "syn_heal", "170",
                "1330", "0", "hand", "0",
            ],
            &[
                "ItemNade", "52", "0", "****", "4", "ip2", "0x1101", "3", "L", "syn_nade", "170",
                "1330", "0", "throw", "1",
            ],
        ],
    )
    .to_binary()
    .expect("2da")
}

pub fn pc() -> E {
    call("GetFirstPC", vec![])
}

pub fn target() -> E {
    call("GetSpellTargetObject", vec![])
}

pub fn effect_on_target(effect: E) -> St {
    d(
        "ApplyEffectToObject",
        vec![E::I(0), effect, target(), E::F(0.0)],
    )
}

pub fn module_local(slot: i32, e: E) -> St {
    d(
        "SetLocalNumber",
        vec![call("GetModule", vec![]), E::I(slot), e],
    )
}

/// The module with the synthetic powers and scripts:
/// `syn_zap` (damage 3), `syn_heal` (heal 7), `syn_nade` (damage 4), the
/// module's `Mod_OnActvtItem` hook `syn_act` (records in the module's local
/// numbers: 0 the activated item is valid, 1 the activator is the player,
/// 2 the target is valid, 3 its stack size), the door's `OnUnlock`,
/// `OnOpen` and `OnFailToOpen` and the container's `OnDamaged` and
/// `OnDeath`.
pub fn module() -> TestModule {
    let mut m = combat_common::module();
    m.file("spells.2da", spells_2da());
    m.script(
        "syn_zap",
        vec![effect_on_target(call("EffectDamage", vec![E::I(3)]))],
    );
    m.script(
        "syn_heal",
        vec![effect_on_target(call("EffectHeal", vec![E::I(7)]))],
    );
    m.script(
        "syn_nade",
        vec![effect_on_target(call("EffectDamage", vec![E::I(4)]))],
    );
    m.script(
        "syn_act",
        vec![
            module_local(
                0,
                call("GetIsObjectValid", vec![call("GetItemActivated", vec![])]),
            ),
            module_local(1, call("GetIsPC", vec![call("GetItemActivator", vec![])])),
            module_local(
                2,
                call(
                    "GetIsObjectValid",
                    vec![call("GetItemActivatedTarget", vec![])],
                ),
            ),
            module_local(
                3,
                call("GetItemStackSize", vec![call("GetItemActivated", vec![])]),
            ),
        ],
    );
    m.hook("module.ifo", "Mod_OnActvtItem", "syn_act");
    // Scripts that record what happened in the globals: the door's unlock
    // (syn_num 9), open (syn_flag), failed open (syn_num 7); the container's
    // damage (syn_num 5) and death (syn_text unused; syn_flag true).
    m.script(
        "syn_unlock",
        vec![d("SetLocalNumber", vec![E::SelfObj, E::I(0), E::I(9)])],
    );
    m.script(
        "syn_hurt",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(5)])],
    );
    m.script(
        "syn_dead",
        vec![d("SetGlobalBoolean", vec![s("syn_flag"), E::I(1)])],
    );
    m.script(
        "syn_open_door",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(3)])],
    );
    m.hook("syn_d.utd", "OnUnlock", "syn_unlock");
    m.hook("syn_d.utd", "OnOpen", "syn_open_door");
    m.hook("syn_p.utp", "OnDamaged", "syn_hurt");
    m.hook("syn_p.utp", "OnDeath", "syn_dead");
    // Both the door and the container sit within reach of the player.
    move_object(&mut m, "Door List", 0, 1.0, -1.0);
    move_object(&mut m, "Placeable List", 0, 1.0, 1.0);
    m
}

/// A door locked with a Security DC of 15, no key.
pub fn locked_door(m: &mut TestModule) {
    m.set("syn_d.utd", "Locked", Value::Byte(1));
    m.set("syn_d.utd", "OpenLockDC", Value::Byte(15));
    m.set("syn_d.utd", "Lockable", Value::Byte(1));
}

/// A container locked with a DC of 15, 15 hit points and hardness 2.
pub fn locked_container(m: &mut TestModule) {
    m.set("syn_p.utp", "Locked", Value::Byte(1));
    m.set("syn_p.utp", "Lockable", Value::Byte(1));
    m.set("syn_p.utp", "OpenLockDC", Value::Byte(15));
    m.set("syn_p.utp", "HP", Value::Short(15));
    m.set("syn_p.utp", "CurrentHP", Value::Short(15));
    m.set("syn_p.utp", "Hardness", Value::Byte(2));
    m.set("syn_p.utp", "HasInventory", Value::Byte(1));
}

/// The player of these tests: class `Beta` at level 2, the Force power
/// `ZAP` with `points` Force points, and `ranks` ranks of the synthetic
/// Security skill.
pub fn spec(points: i32, ranks: i32) -> PlayerSpec {
    let mut s = PlayerSpec {
        classes: vec!["beta:2".parse().expect("class")],
        appearance: Some(0),
        ..PlayerSpec::default()
    }
    .with_force(vec![ZAP], points);
    // Named even at 0 ranks, so the level-1 template (ADR-0044)
    // does not give the player Security ranks of its own.
    s.skills = vec![(SECURITY_ROW, ranks)];
    s
}

pub fn load_with(m: &TestModule, spec: &PlayerSpec, seed: u64) -> World {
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
        spec,
    )
    .expect("loads")
    .world
}

pub fn load(m: &TestModule) -> World {
    load_with(m, &spec(10, 10), 0)
}

/// An item in the player's pack with an activation property of `spell`.
pub fn give(world: &mut World, spell: i32, stack: u32, charges: i32) -> ItemId {
    give_base(world, spell, 0, stack, charges)
}

/// [`give`] with the item's base item row.
pub fn give_base(
    world: &mut World,
    spell: i32,
    base_item: i32,
    stack: u32,
    charges: i32,
) -> ItemId {
    world
        .add_item(Item {
            template: None,
            tag: "SYN_USABLE".into(),
            base_item,
            stack_size: stack,
            charges,
            plot: false,
            identified: true,
            stolen: false,
            droppable: true,
            non_equippable: false,
            properties: 1,
            props: vec![ItemProp {
                name: ACTIVATE,
                subtype: spell,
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
            location: ItemLocation::Inventory(player()),
        })
        .expect("the player holds items")
}

pub fn use_item(item: ItemId, target: EntityId) -> CoreCommand {
    CoreCommand::UseItem {
        actor: player(),
        item,
        target,
        queue: QueueMode::Replace,
    }
}

pub fn cast_power(power: i32, target: EntityId) -> CoreCommand {
    CoreCommand::CastPower {
        actor: player(),
        power,
        target,
        queue: QueueMode::Replace,
    }
}

pub fn security(target: EntityId) -> CoreCommand {
    CoreCommand::Security {
        actor: player(),
        target,
        queue: QueueMode::Replace,
    }
}

pub fn bash(target: EntityId) -> CoreCommand {
    CoreCommand::Bash {
        actor: player(),
        target,
        queue: QueueMode::Replace,
    }
}

/// Sends `body` at the next tick; the result and the events of that tick.
pub fn send(world: &mut World, id: u64, body: CoreCommand) -> (CommandOutcome, Vec<CoreEvent>) {
    let (events, _) = world.step(&[cmd(id, body)]);
    let outcome = combat_common::outcome(&events, id).expect("a result");
    (outcome, events)
}

pub fn rejected(outcome: CommandOutcome) -> RejectReason {
    match outcome {
        CommandOutcome::Rejected(r) => r,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

pub fn run(world: &mut World, n: u64) -> Vec<CoreEvent> {
    let events = idle(world, n);
    let stats = world.script_stats().expect("scripts are on");
    assert!(stats.aborted.is_empty(), "aborted: {:?}", stats.aborted);
    assert_eq!(stats.fallback_calls, 0, "{:?}", stats.fallback_by_routine);
    events
}

pub fn module_slot(world: &World, i: u8) -> i8 {
    world
        .scripts()
        .and_then(|s| s.module.locals.numbers.get(&i).copied())
        .unwrap_or(0)
}

pub fn item_used(events: &[CoreEvent]) -> Vec<(u64, i32, i32, u32, bool)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ItemUsed {
                tick,
                spell,
                charges_left,
                stack_left,
                consumed,
                ..
            } => Some((tick.0, *spell, *charges_left, *stack_left, *consumed)),
            _ => None,
        })
        .collect()
}

pub fn script_runs(events: &[CoreEvent]) -> Vec<(u64, ScriptSource)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ScriptRan { tick, source, .. } => Some((tick.0, *source)),
            _ => None,
        })
        .collect()
}

pub fn hp(world: &World, id: EntityId) -> i32 {
    world.sheet(id).map_or(-1, |s| s.hit_points)
}

/// Hurts the player by `n` at load.
pub fn hurt_player_on_load(m: &mut TestModule, n: i32) {
    m.script(
        "syn_ua_load",
        vec![d(
            "ApplyEffectToObject",
            vec![
                E::I(0),
                call("EffectDamage", vec![E::I(n)]),
                pc(),
                E::F(0.0),
            ],
        )],
    );
    m.on_module_load("syn_ua_load");
}
