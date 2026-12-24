// SPDX-License-Identifier: GPL-3.0-or-later

//! Player actions (ADR-0030, `specs/items.md` section 10,
//! `specs/interaction.md` section 8) on the synthetic combat module: a
//! synthetic `spells.2da` with an item power that heals, an item power that
//! hurts and a Force power; items with an activation property made with
//! `add_item`; the module's item-activation hook; a locked door and a locked
//! container with hit points; the four commands, their refusals, the events
//! and the saved shapes. Tests that pin a provisional choice say so.

use crate::combat_common;
use crate::control_common;
use crate::interact_common;
use crate::scripts_common;
use crate::use_common;

use cotoroid_core::combat::WeaponProfile;
use cotoroid_core::items::store::{Item, ItemLocation};
use cotoroid_core::{Durability, ItemProp, LockInfo, ROUND_TICKS, World};
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{
    ActionId, AttackEndReason, CastFailure, CastRefusal, CommandOutcome, CoreCommand, CoreEvent,
    DefaultAction, EntityId, ExtraAction, InteractEffect, InteractionFailure, ItemId, LockRefusal,
    ObjectAction, Query, QueryResult, QueueMode, RejectReason, ScriptHook, ScriptSource, Tick,
    UnlockMethod, UseRefusal, WeaponSource,
};

use combat_common::{cmd, creature, idle, player};
use interact_common::{door, move_object, plc};
use scripts_common::{E, TestModule, call, d, s, tag};

use use_common::*;

// ---- using an item --------------------------------------------------------------------

#[test]
fn a_medpac_heals_through_its_impact_script_and_spends_one_unit() {
    let mut m = module();
    hurt_player_on_load(&mut m, 10);
    let mut world = load(&m);
    run(&mut world, 3);
    let max = world.sheet(player()).expect("sheet").max_hit_points;
    assert_eq!(hp(&world, player()), max - 10);
    let item = give(&mut world, MEDPAC, 3, 0);
    assert!(world.item_usable(item));
    assert_eq!(world.item_activation_spell(item), Some(MEDPAC));
    let (outcome, mut events) = send(&mut world, 1, use_item(item, player()));
    let CommandOutcome::Accepted {
        action: Some(action),
    } = outcome
    else {
        panic!("accepted with an action: {outcome:?}");
    };
    // The cast of the power: started at once (a self target is in range),
    // 170 + 1,330 ms (90 ticks) to the effect.
    let start = events
        .iter()
        .find_map(|e| match e {
            CoreEvent::CastStarted {
                tick,
                action: a,
                spell,
                cost,
                impact_tick,
                ..
            } if *a == action => Some((tick.0, *spell, *cost, impact_tick.0)),
            _ => None,
        })
        .or_else(|| {
            events.extend(run(&mut world, 3));
            events.iter().find_map(|e| match e {
                CoreEvent::CastStarted {
                    tick,
                    spell,
                    cost,
                    impact_tick,
                    ..
                } => Some((tick.0, *spell, *cost, impact_tick.0)),
                _ => None,
            })
        })
        .expect("the cast started");
    assert_eq!((start.1, start.2), (MEDPAC, 0), "an item costs no points");
    assert_eq!(start.3, start.0 + 90);
    // Nothing is spent before the effect.
    events.extend(run(&mut world, start.3 - start.0 - 1));
    assert!(item_used(&events).is_empty());
    assert_eq!(world.item(item).expect("item").stack_size, 3);
    events.extend(run(&mut world, 2));
    assert_eq!(item_used(&events), vec![(start.3, MEDPAC, 0, 2, false)]);
    assert_eq!(world.item(item).expect("item").stack_size, 2);
    // The content's impact script healed the player.
    assert_eq!(hp(&world, player()), max - 3);
    assert!(script_runs(&events).contains(&(start.3, ScriptSource::Spell(MEDPAC))));
    // The module's hook ran in the same tick, with the item, the activator
    // and the target; the stack was already down by one.
    assert!(
        script_runs(&events).contains(&(start.3, ScriptSource::Hook(ScriptHook::ActivateItem)))
    );
    assert_eq!(
        [0, 1, 2, 3].map(|i| module_slot(&world, i)),
        [1, 1, 1, 2],
        "activated valid, activator is the player, target valid, stack 2"
    );
}

#[test]
fn the_last_unit_is_destroyed_after_the_activation_hook_has_run() {
    let mut m = module();
    hurt_player_on_load(&mut m, 5);
    let mut world = load(&m);
    run(&mut world, 3);
    let item = give(&mut world, MEDPAC, 1, 0);
    let (outcome, mut events) = send(&mut world, 1, use_item(item, player()));
    assert!(matches!(outcome, CommandOutcome::Accepted { .. }));
    events.extend(run(&mut world, 120));
    let used = item_used(&events);
    assert_eq!(used.len(), 1);
    assert_eq!((used[0].3, used[0].4), (0, true), "the last unit: consumed");
    // The hook saw a valid item (its stack still 1) and the item is gone
    // right after.
    assert_eq!(module_slot(&world, 0), 1);
    assert_eq!(module_slot(&world, 3), 1);
    assert!(world.item(item).is_none(), "destroyed after the hook");
    assert_eq!(world.item_stats().destroyed, 1);
}

#[test]
fn a_grenade_hurts_its_target_and_a_charged_item_spends_charges_first() {
    let m = module();
    let mut world = load(&m);
    let before = hp(&world, creature());
    let item = give(&mut world, GRENADE, 2, 2);
    let (outcome, mut events) = send(&mut world, 1, use_item(item, creature()));
    assert!(matches!(outcome, CommandOutcome::Accepted { .. }));
    events.extend(run(&mut world, 120));
    // First use: a charge of one unit goes, and the other is put aside.
    assert_eq!(
        item_used(&events)
            .iter()
            .map(|u| (u.2, u.3, u.4))
            .collect::<Vec<_>>(),
        vec![(1, 1, false)]
    );
    assert_eq!(hp(&world, creature()), before - 4);
    // The cast is a round long: wait it out, then use it again.
    events.extend(run(&mut world, ROUND_TICKS));
    let (outcome, mut events2) = send(&mut world, 2, use_item(item, creature()));
    assert!(matches!(outcome, CommandOutcome::Accepted { .. }));
    events2.extend(run(&mut world, 120));
    // The last charge takes the unit with it. The other is still unused.
    assert_eq!(
        item_used(&events2)
            .iter()
            .map(|u| (u.2, u.3, u.4))
            .collect::<Vec<_>>(),
        vec![(0, 0, true)]
    );
    assert!(world.item(item).is_none());
    let rest = world.inventory_of(player()).iter();
    let rest: Vec<(u32, i32)> = rest
        .filter_map(|i| world.item(*i))
        .filter(|i| i.charges > 0)
        .map(|i| (i.stack_size, i.charges))
        .collect();
    assert_eq!(rest, [(1, 2)]);
    assert_eq!(hp(&world, creature()), before - 8);
}

/// A stack is worth its units times their charges, used straight from the
/// pack through the quickbar as a player does.
#[test]
fn three_units_of_five_charges_give_fifteen_uses() {
    let mut world = load(&module());
    give(&mut world, MEDPAC, 3, 5);
    let mut uses = 0;
    while let Some(entry) = world.quickbar_view(player()).first().cloned() {
        assert!(uses < 20, "the stack never runs out");
        let (outcome, mut events) = send(&mut world, 1 + uses, use_item(entry.item, player()));
        assert!(
            matches!(outcome, CommandOutcome::Accepted { .. }),
            "{outcome:?}"
        );
        events.extend(run(&mut world, 2 * ROUND_TICKS));
        assert_eq!(item_used(&events).len(), 1);
        uses += 1;
        let units: u32 = world.quickbar_view(player()).iter().map(|e| e.count).sum();
        assert_eq!(u64::from(units), 3 - uses / 5, "after use {uses}");
    }
    assert_eq!(uses, 15);
}

#[test]
fn use_item_refusals_are_command_results_and_change_nothing() {
    let mut world = load(&module());
    let usable = give(&mut world, MEDPAC, 2, 0);
    // Not usable: no activation property.
    let plain = world
        .add_item(Item {
            template: None,
            tag: "SYN_PLAIN".into(),
            base_item: 0,
            stack_size: 1,
            charges: 0,
            plot: false,
            identified: true,
            stolen: false,
            droppable: true,
            non_equippable: false,
            properties: 0,
            props: Vec::new(),
            model_variation: 1,
            texture_variation: 0,
            value: 0,
            text: None,
            upgrades: Vec::new(),
            arrived: 0,
            location: ItemLocation::Inventory(player()),
        })
        .expect("item");
    // A power the table does not have.
    let odd = give(&mut world, 77, 1, 0);
    // An item the creature (not a party member) holds.
    let theirs = world
        .add_item(Item {
            template: None,
            tag: "SYN_THEIRS".into(),
            base_item: 0,
            stack_size: 1,
            charges: 0,
            plot: false,
            identified: true,
            stolen: false,
            droppable: true,
            non_equippable: false,
            properties: 1,
            props: vec![ItemProp {
                name: ACTIVATE,
                subtype: MEDPAC,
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
            location: ItemLocation::Inventory(creature()),
        })
        .expect("item");
    assert!(world.item_usable(usable) && !world.item_usable(plain) && !world.item_usable(odd));
    let cases = [
        (
            use_item(plain, player()),
            RejectReason::CannotUse(UseRefusal::NotUsable),
        ),
        (
            use_item(odd, player()),
            RejectReason::CannotUse(UseRefusal::UnknownPower),
        ),
        (
            use_item(theirs, player()),
            RejectReason::CannotUse(UseRefusal::NotPossessed),
        ),
        (
            use_item(ItemId(9_999), player()),
            RejectReason::CannotUse(UseRefusal::NoSuchItem),
        ),
        (
            use_item(usable, EntityId::new(500, 0)),
            RejectReason::UnknownTarget,
        ),
        (
            CoreCommand::UseItem {
                actor: creature(),
                item: usable,
                target: player(),
                queue: QueueMode::Replace,
            },
            RejectReason::NotInParty,
        ),
    ];
    for (i, (body, reason)) in cases.into_iter().enumerate() {
        let (outcome, events) = send(&mut world, 10 + i as u64, body);
        assert_eq!(rejected(outcome), reason, "case {i}");
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, CoreEvent::CastStarted { .. })),
            "a refused use starts nothing"
        );
    }
    assert_eq!(world.item(usable).expect("item").stack_size, 2);
}

#[test]
fn an_item_destroyed_before_its_power_takes_effect_fails_the_cast() {
    let mut world = load(&module());
    let item = give(&mut world, MEDPAC, 1, 0);
    let (outcome, mut events) = send(&mut world, 1, use_item(item, player()));
    assert!(matches!(outcome, CommandOutcome::Accepted { .. }));
    events.extend(run(&mut world, 20));
    assert!(world.destroy_item(item));
    events.extend(run(&mut world, 100));
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::CastFailed {
            reason: CastFailure::ItemGone,
            ..
        }
    )));
    assert!(item_used(&events).is_empty());
}

// ---- the player's powers ----------------------------------------------------------------

#[test]
fn the_player_casts_a_power_it_knows_and_pays_when_its_conjuration_completes() {
    let mut world = load_with(&module(), &spec(12, 0), 0);
    let before = hp(&world, creature());
    let (outcome, mut events) = send(&mut world, 1, cast_power(ZAP, creature()));
    let CommandOutcome::Accepted { action: Some(_) } = outcome else {
        panic!("accepted: {outcome:?}");
    };
    // The cast starts in the command's own step; it is paid when its 170 ms
    // conjuration completes.
    assert_eq!(world.sheet(player()).expect("sheet").force_points, 12);
    events.extend(run(&mut world, 10));
    assert_eq!(world.sheet(player()).expect("sheet").force_points, 7);
    events.extend(run(&mut world, 190));
    let done: Vec<(i32, i32, i32)> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::CastCompleted {
                spell,
                spent,
                force_points,
                ..
            } => Some((*spell, *spent, *force_points)),
            _ => None,
        })
        .collect();
    assert_eq!(done, vec![(ZAP, 5, 7)]);
    assert_eq!(
        hp(&world, creature()),
        before - 3,
        "the impact script's damage"
    );
    // The query lists it, affordable, with its cost and reach.
    let QueryResult::Powers(list) = &world.query(&[Query::Powers { owner: player() }])[0] else {
        panic!("powers");
    };
    assert_eq!(list.len(), 1);
    assert_eq!(
        (list[0].spell, list[0].cost, list[0].affordable),
        (ZAP, 5, true)
    );
    assert_eq!(list[0].range_mm, Some(15_000));
    assert!(list[0].hostile);
    // A power that names no prerequisite is the first of its own line
    // (ADR-0047 amendment 7).
    assert_eq!((list[0].line, list[0].tier), (ZAP, 0));
}

#[test]
fn cast_power_refusals_carry_the_reason_and_the_cost() {
    let mut world = load_with(&module(), &spec(3, 0), 0);
    let (outcome, _) = send(&mut world, 1, cast_power(ZAP, creature()));
    assert_eq!(
        rejected(outcome),
        RejectReason::CannotCast(CastRefusal::NotEnoughForcePoints { needed: 5, had: 3 })
    );
    let (outcome, _) = send(&mut world, 2, cast_power(77, creature()));
    assert_eq!(
        rejected(outcome),
        RejectReason::CannotCast(CastRefusal::NotAPower)
    );
    // Known to nobody: a power the player was not given.
    let (outcome, _) = send(&mut world, 3, cast_power(MEDPAC, creature()));
    assert_eq!(
        rejected(outcome),
        RejectReason::CannotCast(CastRefusal::NotKnown)
    );
    let (outcome, _) = send(&mut world, 4, cast_power(ZAP, EntityId::new(500, 0)));
    assert_eq!(rejected(outcome), RejectReason::UnknownTarget);
    assert_eq!(world.sheet(player()).expect("sheet").force_points, 3);
}

#[test]
fn a_hostile_power_or_item_is_refused_on_a_creature_that_is_not_an_enemy() {
    // As the player's Attack: a creature of a neutral faction is no target
    // for a hostile power or a grenade, and nothing changes.
    let mut m = module();
    m.set("syn_c.utc", "FactionID", Value::Word(5));
    let mut world = load_with(&m, &spec(12, 0), 0);
    let before = hp(&world, creature());
    let item = give(&mut world, GRENADE, 1, 0);
    let not_hostile = RejectReason::CannotAttack(cotoroid_protocol::AttackRefusal::NotHostile);
    let (outcome, _) = send(&mut world, 1, cast_power(ZAP, creature()));
    assert_eq!(rejected(outcome), not_hostile);
    let (outcome, _) = send(&mut world, 2, use_item(item, creature()));
    assert_eq!(rejected(outcome), not_hostile);
    run(&mut world, 200);
    assert_eq!(hp(&world, creature()), before);
    assert_eq!(world.sheet(player()).expect("sheet").force_points, 12);
    assert_eq!(world.item(item).expect("kept").stack_size, 1);
    // The same creature as an enemy takes both.
    let mut world = load_with(&module(), &spec(12, 0), 0);
    let item = give(&mut world, GRENADE, 1, 0);
    let (outcome, _) = send(&mut world, 1, cast_power(ZAP, creature()));
    assert!(matches!(outcome, CommandOutcome::Accepted { .. }));
    run(&mut world, 200 + ROUND_TICKS);
    let (outcome, _) = send(&mut world, 2, use_item(item, creature()));
    assert!(matches!(outcome, CommandOutcome::Accepted { .. }));
}

/// The player is offered the droid powers on
/// droids only and those of the living on the living only, by `exclusion`.
#[test]
fn a_power_is_cast_only_on_the_kind_of_creature_it_is_for() {
    let with = |exclusion: &str, race: i32| {
        let mut m = module();
        let mut table = cotoroid_formats::twoda::TwoDa::parse(&spells_2da()).expect("2da");
        table.columns.push("exclusion".to_owned());
        for row in &mut table.rows {
            row.cells.push(Some(exclusion.to_owned()));
        }
        m.file("spells.2da", table.to_binary().expect("2da"));
        let mut world = load_with(&m, &spec(12, 0), 0);
        assert!(world.test_edit_sheet(creature(), |s| s.race = race));
        send(&mut world, 1, cast_power(ZAP, creature())).0
    };
    let (living, droid) = (6, 5);
    let refused = |o, why| assert_eq!(rejected(o), RejectReason::CannotCast(why));
    refused(with("0x01", living), CastRefusal::DroidsOnly);
    refused(with("0x02", droid), CastRefusal::NotOnDroids);
    for (exclusion, race) in [
        ("0x01", droid),
        ("0x02", living),
        ("0x00", droid),
        ("0x00", living),
    ] {
        let outcome = with(exclusion, race);
        assert!(
            matches!(outcome, CommandOutcome::Accepted { .. }),
            "{exclusion} {race}"
        );
    }
}

// ---- locks: Security ------------------------------------------------------------------------

fn unlock_attempts(events: &[CoreEvent]) -> Vec<(UnlockMethod, Option<u32>, i32, i32, bool)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::UnlockAttempted {
                method,
                roll,
                bonus,
                dc,
                success,
                ..
            } => Some((*method, *roll, *bonus, *dc, *success)),
            _ => None,
        })
        .collect()
}

fn completed(events: &[CoreEvent]) -> Vec<(DefaultAction, InteractEffect, Vec<ScriptHook>)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::InteractionCompleted {
                act, effect, hooks, ..
            } => Some((*act, *effect, hooks.clone())),
            _ => None,
        })
        .collect()
}

fn num(world: &World, name: &str) -> Option<i8> {
    world
        .scripts()
        .and_then(|s| s.globals.numbers.get(name).copied())
}

#[test]
fn security_opens_a_lock_with_a_skill_check_then_unlocks_then_opens() {
    let mut m = module();
    locked_door(&mut m);
    let mut world = load(&m);
    assert!(world.is_locked(door()));
    // Skill = 10 ranks + the key ability modifier of the synthetic skill.
    let bonus = world.security_value(player()).expect("derived view");
    assert!(bonus >= 10, "ranks count: {bonus}");
    // A d20 that reaches DC 15 exactly.
    let roll = (15 - bonus).clamp(1, 20) as u32;
    world.force_in_combat(player());
    world.force_combat_rolls(&[roll]);
    let (outcome, mut events) = send(&mut world, 1, security(door()));
    let CommandOutcome::Accepted {
        action: Some(action),
    } = outcome
    else {
        panic!("accepted: {outcome:?}");
    };
    events.extend(run(&mut world, 240));
    assert_eq!(
        unlock_attempts(&events),
        vec![(UnlockMethod::Security, Some(roll), bonus, 15, true)]
    );
    assert!(!world.is_locked(door()));
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::LockChanged {
            entity,
            locked: false,
            by: Some(by),
            ..
        } if *entity == door() && *by == player()
    )));
    // The default act followed: the door opened; OnUnlock came before OnOpen.
    assert_eq!(
        completed(&events),
        vec![(
            DefaultAction::Open,
            InteractEffect::DoorOpened,
            vec![ScriptHook::Unlock, ScriptHook::Open]
        )]
    );
    assert!(world.interactable(door()).expect("door").open);
    let door_local = world
        .scripts()
        .and_then(|s| s.objects.get(&door()))
        .and_then(|o| o.locals.numbers.get(&0).copied());
    assert_eq!(door_local, Some(9), "OnUnlock ran");
    assert_eq!(num(&world, "syn_num"), Some(3), "OnOpen ran after it");
    assert!(
        events.iter().any(
            |e| matches!(e, CoreEvent::InteractionCompleted { action: a, .. } if *a == action)
        )
    );
    assert_eq!(
        world.interactable(door()).expect("door").last_unlocked_by,
        Some(player())
    );
}

#[test]
fn a_failed_security_check_leaves_the_lock_fires_on_fail_to_open_and_may_be_retried() {
    let mut m = module();
    locked_door(&mut m);
    m.hook("syn_d.utd", "OnFailToOpen", "syn_fail_open");
    m.script(
        "syn_fail_open",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(7)])],
    );
    let mut world = load(&m);
    let bonus = world.security_value(player()).expect("derived view");
    let fail = (14 - bonus).max(1) as u32;
    assert!(
        i64::from(fail) + i64::from(bonus) < 15,
        "a roll that misses"
    );
    world.force_in_combat(player());
    world.force_combat_rolls(&[fail]);
    let (outcome, mut events) = send(&mut world, 1, security(door()));
    assert!(matches!(outcome, CommandOutcome::Accepted { .. }));
    events.extend(run(&mut world, 240));
    assert_eq!(
        unlock_attempts(&events),
        vec![(UnlockMethod::Security, Some(fail), bonus, 15, false)]
    );
    assert!(world.is_locked(door()));
    assert_eq!(
        completed(&events),
        vec![(
            DefaultAction::Security,
            InteractEffect::PickFailed,
            vec![ScriptHook::FailToOpen]
        )]
    );
    assert_eq!(num(&world, "syn_num"), Some(7));
    // Retries are free and unlimited: the next attempt rolls again.
    let pass = (15 - bonus).clamp(1, 20) as u32;
    world.force_in_combat(player());
    world.force_combat_rolls(&[pass]);
    let (outcome, mut events) = send(&mut world, 2, security(door()));
    assert!(matches!(outcome, CommandOutcome::Accepted { .. }));
    events.extend(run(&mut world, 120));
    assert!(!world.is_locked(door()));
    assert_eq!(unlock_attempts(&events).len(), 1);
}

#[test]
fn outside_combat_security_rolls_a_fixed_twenty_and_draws_no_die() {
    let mut m = module();
    locked_door(&mut m);
    let mut world = load(&m);
    let bonus = world.security_value(player()).expect("derived view");
    assert!(!world.in_combat(player()));
    // A forced face is never consumed: the roll is 20, not a die.
    world.force_combat_rolls(&[1]);
    let draws = world.combat_draws();
    let (outcome, mut events) = send(&mut world, 1, security(door()));
    assert!(matches!(outcome, CommandOutcome::Accepted { .. }));
    events.extend(run(&mut world, 240));
    assert_eq!(
        unlock_attempts(&events),
        vec![(UnlockMethod::Security, Some(20), bonus, 15, true)]
    );
    assert_eq!(world.combat_draws(), draws, "no die drawn");
    assert!(!world.is_locked(door()));
}

#[test]
fn outside_combat_security_is_exactly_twenty_plus_skill_against_the_dc() {
    // The synthetic door's DC is 15; the player's skill value is `bonus`.
    // 20 + bonus reaches 15 for any bonus of -5 or more, so raise the DC.
    let mut m = module();
    locked_door(&mut m);
    let probe = load(&m);
    let bonus = probe.security_value(player()).expect("derived view");
    for (dc, opens) in [(20 + bonus, true), (21 + bonus, false)] {
        let mut m = module();
        locked_door(&mut m);
        m.set("syn_d.utd", "OpenLockDC", Value::Byte(dc as u8));
        let mut world = load(&m);
        let (_, mut events) = send(&mut world, 1, security(door()));
        events.extend(run(&mut world, 240));
        assert_eq!(
            unlock_attempts(&events),
            vec![(UnlockMethod::Security, Some(20), bonus, dc, opens)],
            "dc {dc}"
        );
        assert_eq!(world.is_locked(door()), !opens);
    }
}

#[test]
fn in_combat_security_draws_one() {
    let mut m = module();
    locked_door(&mut m);
    let mut world = load(&m);
    let bonus = world.security_value(player()).expect("derived view");
    world.force_in_combat(player());
    assert!(world.in_combat(player()));
    world.force_combat_rolls(&[3]);
    let draws = world.combat_draws();
    let (_, mut events) = send(&mut world, 1, security(door()));
    events.extend(run(&mut world, 240));
    assert_eq!(
        unlock_attempts(&events),
        vec![(UnlockMethod::Security, Some(3), bonus, 15, 3 + bonus >= 15)]
    );
    assert_eq!(world.combat_draws(), draws + 1, "one die drawn");
}

#[test]
fn security_refusals_follow_the_check_order() {
    let mut m = module();
    locked_door(&mut m);
    // The container: not locked at all.
    let mut world = load(&m);
    let (o, _) = send(&mut world, 1, security(plc()));
    assert_eq!(
        rejected(o),
        RejectReason::CannotUnlock(LockRefusal::NotLocked)
    );
    let (o, _) = send(&mut world, 2, security(creature()));
    assert_eq!(
        rejected(o),
        RejectReason::CannotUnlock(LockRefusal::NotLockable)
    );
    let (o, _) = send(&mut world, 3, security(EntityId::new(500, 0)));
    assert_eq!(rejected(o), RejectReason::UnknownTarget);
    // No ranks in a skill that cannot be used untrained.
    let mut untrained = load_with(&m, &spec(10, 0), 0);
    assert!(untrained.security_untrained(player()));
    let (o, _) = send(&mut untrained, 1, security(door()));
    assert_eq!(
        rejected(o),
        RejectReason::CannotUnlock(LockRefusal::Untrained)
    );
    // A lock that only its key opens.
    let mut keyed = m.clone();
    keyed.set("syn_d.utd", "KeyRequired", Value::Byte(1));
    let mut world = load(&keyed);
    let (o, _) = send(&mut world, 1, security(door()));
    assert_eq!(
        rejected(o),
        RejectReason::CannotUnlock(LockRefusal::KeyRequired)
    );
}

#[test]
fn a_key_in_the_pack_opens_a_door_that_names_it_and_may_be_spent() {
    let mut m = module();
    locked_door(&mut m);
    m.set("syn_d.utd", "KeyRequired", Value::Byte(1));
    m.set("syn_d.utd", "KeyName", Value::ExoString("SYN_Key".into()));
    m.set("syn_d.utd", "AutoRemoveKey", Value::Byte(1));
    let key = |world: &mut World, tag: &str| {
        world
            .add_item(Item {
                template: None,
                tag: tag.into(),
                base_item: 0,
                stack_size: 1,
                charges: 0,
                plot: false,
                identified: true,
                stolen: false,
                droppable: true,
                non_equippable: false,
                properties: 0,
                props: Vec::new(),
                model_variation: 1,
                texture_variation: 0,
                value: 0,
                text: None,
                upgrades: Vec::new(),
                arrived: 0,
                location: ItemLocation::Inventory(player()),
            })
            .expect("item")
    };
    // Without the key the door fails to open, as before.
    let mut world = load(&m);
    let wrong = key(&mut world, "SYN_OTHER");
    let (outcome, mut events) = send(
        &mut world,
        1,
        CoreCommand::Interact {
            actor: player(),
            target: door(),
            queue: QueueMode::Replace,
        },
    );
    assert!(matches!(outcome, CommandOutcome::Accepted { .. }));
    events.extend(run(&mut world, 240));
    assert!(world.is_locked(door()));
    assert!(unlock_attempts(&events).is_empty());
    assert!(world.item(wrong).is_some());
    // With the key (tag compared ignoring case) the lock opens and the act
    // goes on; the key is spent.
    let mut world = load(&m);
    let k = key(&mut world, "syn_KEY");
    let (outcome, mut events) = send(
        &mut world,
        1,
        CoreCommand::Interact {
            actor: player(),
            target: door(),
            queue: QueueMode::Replace,
        },
    );
    assert!(matches!(outcome, CommandOutcome::Accepted { .. }));
    events.extend(run(&mut world, 240));
    assert_eq!(
        unlock_attempts(&events),
        vec![(UnlockMethod::Key, None, 0, 15, true)]
    );
    assert!(!world.is_locked(door()));
    assert!(world.interactable(door()).expect("door").open);
    assert!(world.item(k).is_none(), "AutoRemoveKey spent the key");
    assert_eq!(
        completed(&events)[0].2,
        vec![ScriptHook::Unlock, ScriptHook::Open]
    );
}

// ---- locks: Bash ------------------------------------------------------------------------------

fn damages(events: &[CoreEvent]) -> Vec<(i32, i32)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::Damaged {
                target,
                applied,
                hit_points,
                ..
            } if *target == plc() => Some((*applied, *hit_points)),
            _ => None,
        })
        .collect()
}

#[test]
fn bashing_a_locked_container_takes_hit_points_less_hardness_until_it_breaks() {
    let mut m = module();
    locked_container(&mut m);
    let mut world = load(&m);
    world.set_test_weapon(
        player(),
        WeaponProfile {
            source: WeaponSource::Unarmed,
            dice: 1,
            sides: 8,
            damage_type: 1,
            threat: 1,
            multiplier: 2,
            ranged: false,
            range_mm: 2_000,
            gap_mm: None,
            base_factor: 1,
        },
    );
    let d = world.durability(plc()).copied().expect("durability");
    assert_eq!(
        (d.max_hp, d.hp, d.hardness, d.destroyed),
        (15, 15, 2, false)
    );
    // Four rounds: each a hit (d20 = 12) of a d8 = 6, minus hardness 2.
    let mut rolls = Vec::new();
    for _ in 0..6 {
        rolls.extend([12, 6]);
    }
    world.force_combat_rolls(&rolls);
    let (outcome, mut events) = send(&mut world, 1, bash(plc()));
    let CommandOutcome::Accepted {
        action: Some(action),
    } = outcome
    else {
        panic!("accepted: {outcome:?}");
    };
    events.extend(run(&mut world, 5 * ROUND_TICKS));
    let hits = damages(&events);
    // 6 - STR modifier... at least the pieces: every applied is raw - 2.
    assert!(hits.len() >= 2, "hits: {hits:?}");
    assert_eq!(hits.last().expect("a hit").1, 0, "destroyed: {hits:?}");
    assert!(
        hits.windows(2).all(|w| w[1].1 < w[0].1),
        "falling: {hits:?}"
    );
    let str_mod = world
        .derived(player())
        .expect("derived")
        .values
        .modifiers
        .str;
    assert_eq!(
        hits[0].0,
        6 + str_mod - 2,
        "6 plus Strength, less hardness 2"
    );
    // Destroyed: Died, unlocked, open, OnDeath ran; the attack ended.
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::Died { entity, .. } if *entity == plc()))
    );
    assert!(!world.is_locked(plc()));
    assert!(world.interactable(plc()).expect("plc").open);
    assert!(world.object_destroyed(plc()));
    assert_eq!(
        world
            .scripts()
            .and_then(|s| s.globals.booleans.get("syn_flag").copied()),
        Some(true)
    );
    assert_eq!(
        num(&world, "syn_num"),
        Some(5),
        "OnDamaged ran for the blows before the last"
    );
    let end = events.iter().find_map(|e| match e {
        CoreEvent::AttackEnded {
            action: a, reason, ..
        } if *a == action => Some(*reason),
        _ => None,
    });
    assert_eq!(end, Some(AttackEndReason::TargetDead));
    // It cannot be bashed again.
    let (o, _) = send(&mut world, 2, bash(plc()));
    assert_eq!(
        rejected(o),
        RejectReason::CannotUnlock(LockRefusal::Destroyed)
    );
}

/// Bashes `plc()` until it is destroyed (forced hits of 6 on its 15 hit
/// points, hardness 2).
fn bash_to_pieces(world: &mut World) {
    world.set_test_weapon(
        player(),
        WeaponProfile {
            source: WeaponSource::Unarmed,
            dice: 1,
            sides: 8,
            damage_type: 1,
            threat: 1,
            multiplier: 2,
            ranged: false,
            range_mm: 2_000,
            gap_mm: None,
            base_factor: 1,
        },
    );
    let mut rolls = Vec::new();
    for _ in 0..6 {
        rolls.extend([12, 6]);
    }
    world.force_combat_rolls(&rolls);
    let (outcome, _) = send(world, 1, bash(plc()));
    assert!(matches!(outcome, CommandOutcome::Accepted { .. }));
    run(world, 5 * ROUND_TICKS);
    assert!(world.object_destroyed(plc()));
}

#[test]
fn a_destroyed_placeable_with_nothing_inside_offers_no_action() {
    // A locked, useable placeable with no inventory (an egg, a crate of
    // scenery): before the bash its default is Use; once destroyed it offers
    // nothing, so it takes no hover or click and its `OnUsed` cannot run.
    let mut m = module();
    locked_container(&mut m);
    m.set("syn_p.utp", "HasInventory", Value::Byte(0));
    m.set("syn_p.utp", "Useable", Value::Byte(1));
    let mut world = load(&m);
    assert_eq!(
        world.default_action(player(), plc()),
        Ok(DefaultAction::Use)
    );
    bash_to_pieces(&mut world);
    assert_eq!(
        world.default_action(player(), plc()),
        Err(RejectReason::CannotInteract(
            cotoroid_protocol::Unavailable::NotUseable
        ))
    );
    let aff = world
        .affordances(player())
        .into_iter()
        .find(|a| a.target == plc())
        .expect("listed");
    assert_eq!(aff.action, None);
    assert!(aff.unavailable.is_some(), "no hover: {aff:?}");
    let (o, _) = send(
        &mut world,
        2,
        CoreCommand::Interact {
            actor: player(),
            target: plc(),
            queue: QueueMode::Replace,
        },
    );
    assert_eq!(
        rejected(o),
        RejectReason::CannotInteract(cotoroid_protocol::Unavailable::NotUseable)
    );
}

#[test]
fn a_destroyed_container_still_opens_to_be_emptied() {
    let mut m = module();
    locked_container(&mut m);
    m.set("syn_p.utp", "Useable", Value::Byte(1));
    let mut world = load(&m);
    assert_eq!(
        world.default_action(player(), plc()),
        Ok(DefaultAction::OpenContainer)
    );
    bash_to_pieces(&mut world);
    assert_eq!(
        world.default_action(player(), plc()),
        Ok(DefaultAction::OpenContainer)
    );
}

#[test]
fn hardness_can_take_a_whole_blow_and_a_blow_below_it_does_nothing() {
    let mut m = module();
    locked_container(&mut m);
    let mut world = load(&m);
    world.set_test_weapon(
        player(),
        WeaponProfile {
            source: WeaponSource::Unarmed,
            dice: 1,
            sides: 8,
            damage_type: 1,
            threat: 1,
            multiplier: 2,
            ranged: false,
            range_mm: 2_000,
            gap_mm: None,
            base_factor: 1,
        },
    );
    world.force_combat_rolls(&[12, 1]);
    let (outcome, mut events) = send(&mut world, 1, bash(plc()));
    assert!(matches!(outcome, CommandOutcome::Accepted { .. }));
    events.extend(run(&mut world, 100));
    assert_eq!(damages(&events), vec![(0, 15)], "1 less hardness 2 is 0");
    assert_eq!(world.durability(plc()).expect("d").hp, 15);
}

/// The roll is against a defence of 0, so a low roll
/// connects and only a 1 misses.
#[test]
fn a_blow_at_an_object_meets_no_defence_and_only_a_one_misses() {
    for (roll, hits) in [(2, true), (1, false)] {
        let mut m = module();
        locked_container(&mut m);
        let mut world = load(&m);
        world.force_combat_rolls(&[roll, 6]);
        let (outcome, mut events) = send(&mut world, 1, bash(plc()));
        assert!(matches!(outcome, CommandOutcome::Accepted { .. }));
        events.extend(run(&mut world, 100));
        assert_eq!(!damages(&events).is_empty(), hits, "a roll of {roll}");
    }
}

#[test]
fn bash_refusals_follow_the_check_order() {
    let mut m = module();
    // Not locked.
    let mut world = load(&m);
    let (o, _) = send(&mut world, 1, bash(plc()));
    assert_eq!(
        rejected(o),
        RejectReason::CannotUnlock(LockRefusal::NotLocked)
    );
    let (o, _) = send(&mut world, 2, bash(creature()));
    assert_eq!(
        rejected(o),
        RejectReason::CannotUnlock(LockRefusal::NotLockable)
    );
    // A plot object cannot be bashed.
    locked_container(&mut m);
    let mut plot = m.clone();
    plot.set("syn_p.utp", "Plot", Value::Byte(1));
    let mut world = load(&plot);
    let (o, _) = send(&mut world, 1, bash(plc()));
    assert_eq!(rejected(o), RejectReason::CannotUnlock(LockRefusal::Plot));
    // No hit points at all.
    let mut none = module();
    none.set("syn_p.utp", "Locked", Value::Byte(1));
    let mut world = load(&none);
    assert!(world.durability(plc()).is_none());
    let (o, _) = send(&mut world, 1, bash(plc()));
    assert_eq!(
        rejected(o),
        RejectReason::CannotUnlock(LockRefusal::Unbreakable)
    );
    // Static.
    let mut stat = m.clone();
    stat.set("syn_p.utp", "Static", Value::Byte(1));
    let mut world = load(&stat);
    let (o, _) = send(&mut world, 1, bash(plc()));
    assert_eq!(
        rejected(o),
        RejectReason::CannotUnlock(LockRefusal::NotLockable)
    );
}

#[test]
fn a_locked_object_offers_security_and_bash_with_their_refusals() {
    let mut m = module();
    locked_container(&mut m);
    m.set("syn_p.utp", "Plot", Value::Byte(1));
    locked_door(&mut m);
    let world = load(&m);
    let QueryResult::Affordances(list) = world
        .query(&[Query::Affordances { actor: player() }])
        .remove(0)
    else {
        panic!("affordances");
    };
    let of = |id: EntityId| list.iter().find(|a| a.target == id).expect("listed");
    let (c, dr) = (of(plc()), of(door()));
    assert_eq!(c.locked, Some(true));
    assert_eq!(
        c.extra,
        vec![
            ExtraAction {
                action: ObjectAction::Security,
                unavailable: None
            },
            ExtraAction {
                action: ObjectAction::Bash,
                unavailable: Some(RejectReason::CannotUnlock(LockRefusal::Plot))
            }
        ]
    );
    // The door has no hit points in this module: Security only is accepted.
    assert_eq!(dr.extra.len(), 2);
    assert!(dr.extra[0].unavailable.is_none());
    assert!(dr.extra[1].unavailable.is_some());
    // A creature has none.
    assert!(of(creature()).extra.is_empty());
}

// ---- scripts -----------------------------------------------------------------------------------

#[test]
fn action_unlock_object_runs_the_security_act_for_its_caller() {
    let mut m = module();
    locked_door(&mut m);
    m.script(
        "syn_ua_unlock",
        vec![d(
            "AssignCommand",
            vec![
                pc(),
                scripts_common::act(vec![d("ActionUnlockObject", vec![tag("SYN_DOOR")])]),
            ],
        )],
    );
    m.on_module_load("syn_ua_unlock");
    let mut world = load(&m);
    let bonus = world.security_value(player()).expect("derived view");
    world.force_in_combat(player());
    world.force_combat_rolls(&[(15 - bonus).clamp(1, 20) as u32]);
    let events = run(&mut world, 240);
    assert_eq!(unlock_attempts(&events).len(), 1);
    assert!(!world.is_locked(door()));
}

/// A door already open has nothing to pick: a scripted unlock rolls nothing and
/// does not fire `OnFailToOpen`, even when the door opened while still locked.
#[test]
fn a_scripted_unlock_of_an_open_door_does_nothing() {
    let mut m = module();
    locked_door(&mut m);
    m.hook("syn_d.utd", "OnFailToOpen", "syn_fail_open");
    m.script(
        "syn_fail_open",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(7)])],
    );
    m.script(
        "syn_ua_open",
        vec![
            d(
                "AssignCommand",
                vec![
                    tag("SYN_DOOR"),
                    scripts_common::act(vec![d("ActionOpenDoor", vec![tag("SYN_DOOR")])]),
                ],
            ),
            d(
                "DelayCommand",
                vec![
                    E::F(0.5),
                    scripts_common::act(vec![d(
                        "AssignCommand",
                        vec![
                            pc(),
                            scripts_common::act(vec![d(
                                "ActionUnlockObject",
                                vec![tag("SYN_DOOR")],
                            )]),
                        ],
                    )]),
                ],
            ),
        ],
    );
    m.on_module_load("syn_ua_open");
    let mut world = load(&m);
    let events = run(&mut world, 240);
    assert!(unlock_attempts(&events).is_empty());
    assert!(
        completed(&events)
            .iter()
            .all(|(_, effect, _)| *effect != InteractEffect::PickFailed)
    );
    assert_eq!(
        num(&world, "syn_num"),
        Some(3),
        "the seeded value: no hook ran"
    );
}

/// A door that unlocks itself from its own script (a cutscene where a
/// character "works" the lock, run in the door's context) has no skill to
/// roll: the unlock succeeds whatever the dice say.
#[test]
fn a_door_unlocking_itself_by_script_always_succeeds() {
    let mut m = module();
    locked_door(&mut m);
    m.script(
        "syn_ua_selfunl",
        vec![d(
            "AssignCommand",
            vec![
                tag("SYN_DOOR"),
                scripts_common::act(vec![d("ActionUnlockObject", vec![tag("SYN_DOOR")])]),
            ],
        )],
    );
    m.on_module_load("syn_ua_selfunl");
    let mut world = load(&m);
    // The worst possible roll: a creature would fail.
    world.force_combat_rolls(&[1]);
    let events = run(&mut world, 240);
    let attempts = unlock_attempts(&events);
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].1, None, "no die was rolled");
    assert!(attempts[0].4, "the unlock succeeded");
    assert!(!world.is_locked(door()));
}

// ---- state: serde, paused, determinism --------------------------------------------------------

#[test]
fn the_new_state_round_trips_through_serde() {
    let item = Item {
        template: Some("t".into()),
        tag: "T".into(),
        base_item: 3,
        stack_size: 2,
        charges: 1,
        plot: false,
        identified: true,
        stolen: false,
        droppable: true,
        non_equippable: false,
        properties: 1,
        props: vec![ItemProp {
            name: ACTIVATE,
            subtype: 64,
            uses_per_day: Some(3),
            upgrade: Some(2),
            ..Default::default()
        }],
        model_variation: 1,
        texture_variation: 0,
        value: 0,
        text: None,
        upgrades: Vec::new(),
        arrived: 0,
        location: ItemLocation::Inventory(player()),
    };
    let json = serde_json::to_string(&item).unwrap();
    assert_eq!(serde_json::from_str::<Item>(&json).unwrap(), item);
    // An item saved before props existed reads with none.
    let mut v: serde_json::Value = serde_json::from_str(&json).unwrap();
    v.as_object_mut().unwrap().remove("props");
    assert!(serde_json::from_value::<Item>(v).unwrap().props.is_empty());
    let mut m = module();
    locked_container(&mut m);
    let mut world = load(&m);
    let before = world.interactable(plc()).expect("plc").clone();
    assert_eq!(
        before.lock.as_ref().map(|l| (l.open_dc, l.lockable)),
        Some((15, true))
    );
    assert_eq!(
        before.durability,
        Some(Durability {
            max_hp: 15,
            hp: 15,
            hardness: 2,
            min_one_hp: false,
            destroyed: false
        })
    );
    let json = serde_json::to_string(&before).unwrap();
    assert_eq!(
        serde_json::from_str::<cotoroid_core::Interactable>(&json).unwrap(),
        before
    );
    let lock = LockInfo {
        lockable: true,
        key_required: true,
        key_tag: Some("k".into()),
        open_dc: 9,
        grade: 2,
        grade_mod: 3,
        met_at: Some(4),
        close_dc: 1,
        auto_remove_key: true,
    };
    let json = serde_json::to_string(&lock).unwrap();
    assert_eq!(serde_json::from_str::<LockInfo>(&json).unwrap(), lock);
    // A cast of an item in a queue.
    let item_id = give(&mut world, MEDPAC, 1, 0);
    send(&mut world, 1, use_item(item_id, player()));
    let queue = world
        .scripts()
        .and_then(|s| s.objects.get(&player()))
        .map(|o| o.actions.clone())
        .expect("queue");
    let json = serde_json::to_string(&queue).unwrap();
    let back: std::collections::VecDeque<cotoroid_core::script::QueuedAction> =
        serde_json::from_str(&json).unwrap();
    assert_eq!(back, queue);
}

#[test]
fn a_paused_world_takes_both_queue_forms_and_no_movement() {
    // ADR-0013 decision 6 amendment 2: the `Replace` form of a
    // queueing command is admissible while paused; it was refused before.
    let mut m = module();
    locked_door(&mut m);
    let mut world = load(&m);
    let item = give(&mut world, MEDPAC, 1, 0);
    let append = |body: CoreCommand| match body {
        CoreCommand::UseItem {
            actor,
            item,
            target,
            ..
        } => CoreCommand::UseItem {
            actor,
            item,
            target,
            queue: QueueMode::Append,
        },
        other => other,
    };
    let before = world.snapshot().tick;
    let (events, snap) = world.apply(&[cmd(1, use_item(item, player()))]);
    assert!(matches!(
        combat_common::outcome(&events, 1),
        Some(CommandOutcome::Accepted { action: Some(_) })
    ));
    assert_eq!(snap.tick, before, "no time passes");
    let (events, _) = world.apply(&[cmd(2, append(use_item(item, player())))]);
    assert!(matches!(
        combat_common::outcome(&events, 2),
        Some(CommandOutcome::Accepted { action: Some(_) })
    ));
    // A steer is still refused while paused.
    let (events, _) = world.apply(&[cmd(
        3,
        control_common::steer(player(), 0, cotoroid_protocol::Gait::Run),
    )]);
    assert_eq!(
        rejected(combat_common::outcome(&events, 3).expect("result")),
        RejectReason::NotWhilePaused
    );
    let _ = ActionId(0);
    let _ = (InteractionFailure::TargetGone, Tick(0));
}

#[test]
fn an_item_used_while_paused_in_a_round_runs_after_the_round_once_unpaused() {
    // The player is in the middle of a committed round of an attack and the
    // clock is held (the inventory is open). The medpac is used with
    // `Replace`, as the Godot stepper sends it: it is accepted at the held
    // tick, the round plays out and the attack ends with it
    // (`Cancelled(Replaced)`), and the cast of the item power starts after
    // that; the item is spent after the cast, not while paused. The run is
    // the run of the same command given on the first unpaused tick.
    let mut m = module();
    hurt_player_on_load(&mut m, 8);
    let mut world = load(&m);
    run(&mut world, 3);
    let item = give(&mut world, MEDPAC, 2, 0);
    let (e, _) = world.step(&[cmd(
        1,
        combat_common::attack(creature(), QueueMode::Replace),
    )]);
    let attack = combat_common::queued(&e, 1).expect("the attack is queued");
    let mut events = e;
    for _ in 0..400 {
        if !combat_common::resolved(&events).is_empty() {
            break;
        }
        events.extend(world.step(&[]).0);
    }
    assert_eq!(combat_common::resolved(&events).len(), 1, "a round started");
    events.extend(run(&mut world, 10));
    let mut stepped = world.clone();
    let tick = world.snapshot().tick;
    let use_it = [cmd(2, use_item(item, player()))];

    // Paused: accepted, and nothing happens at the held tick.
    let (e, snap) = world.apply(&use_it);
    assert_eq!(snap.tick, tick);
    assert!(
        matches!(
            combat_common::outcome(&e, 2),
            Some(CommandOutcome::Accepted { action: Some(_) })
        ),
        "{e:?}"
    );
    assert!(
        !e.iter().any(|x| matches!(
            x,
            CoreEvent::CastStarted { .. }
                | CoreEvent::ItemUsed { .. }
                | CoreEvent::AttackEnded { .. }
        )),
        "the round is kept, the item not yet used: {e:?}"
    );
    assert_eq!(world.item(item).expect("item").stack_size, 2);

    // Unpaused: the round ends first, then the item power starts.
    let (mut after, _) = world.step(&[]);
    for _ in 0..ROUND_TICKS + 200 {
        after.extend(world.step(&[]).0);
    }
    let round_end = combat_common::ended(&after, attack).expect("the attack ended");
    assert_eq!(
        round_end.1,
        AttackEndReason::Cancelled(cotoroid_protocol::CancelCause::Replaced)
    );
    let cast = after
        .iter()
        .find_map(|x| match x {
            CoreEvent::CastStarted { tick, spell, .. } => Some((tick.0, *spell)),
            _ => None,
        })
        .expect("the item power started");
    assert_eq!(cast.1, MEDPAC);
    assert!(
        cast.0 >= round_end.0,
        "the cast ({}) starts after the round ended ({})",
        cast.0,
        round_end.0
    );
    assert_eq!(item_used(&after).len(), 1);
    assert_eq!(world.item(item).expect("item").stack_size, 1);

    // The same command on the first unpaused tick gives the same run.
    let (first, _) = stepped.step(&use_it);
    assert!(matches!(
        combat_common::outcome(&first, 2),
        Some(CommandOutcome::Accepted { action: Some(_) })
    ));
    let mut stepped_events = Vec::new();
    for _ in 0..ROUND_TICKS + 200 {
        stepped_events.extend(stepped.step(&[]).0);
    }
    // One tick of the step went to the command, one to the paused world's
    // first `step(&[])`: they have run the same number of ticks by now.
    assert_eq!(world.snapshot(), stepped.snapshot());
}

#[test]
fn the_same_commands_give_the_same_events() {
    let run_once = || {
        let mut m = module();
        locked_door(&mut m);
        locked_container(&mut m);
        hurt_player_on_load(&mut m, 6);
        let mut world = load(&m);
        let heal = give(&mut world, MEDPAC, 2, 0);
        let mut all = Vec::new();
        for (i, body) in [
            use_item(heal, player()),
            security(door()),
            bash(plc()),
            cast_power(ZAP, creature()),
        ]
        .into_iter()
        .enumerate()
        {
            all.extend(world.step(&[cmd(i as u64 + 1, body)]).0);
            all.extend(idle(&mut world, 400));
        }
        serde_json::to_string(&all).expect("events")
    };
    assert_eq!(run_once(), run_once());
}

// ---- the remaining provisional choices ------------------------------------------------------

#[test]
fn a_party_members_pack_is_the_partys() {
    let mut m = module();
    m.script(
        "syn_ua_party",
        vec![d("AddPartyMember", vec![E::I(1), tag("SYN_CREATURE")])],
    );
    m.on_module_load("syn_ua_party");
    let mut world = load(&m);
    run(&mut world, 3);
    let held = world
        .add_item(Item {
            template: None,
            tag: "SYN_THEIRS".into(),
            base_item: 0,
            stack_size: 2,
            charges: 0,
            plot: false,
            identified: true,
            stolen: false,
            droppable: true,
            non_equippable: false,
            properties: 1,
            props: vec![ItemProp {
                name: ACTIVATE,
                subtype: MEDPAC,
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
            location: ItemLocation::Inventory(creature()),
        })
        .expect("the creature holds items");
    assert!(world.party_holds_item(held), "the creature is in the party");
    let (outcome, mut events) = send(&mut world, 1, use_item(held, player()));
    assert!(
        matches!(outcome, CommandOutcome::Accepted { .. }),
        "{outcome:?}"
    );
    events.extend(run(&mut world, 150));
    assert_eq!(item_used(&events).len(), 1);
    assert_eq!(world.item(held).expect("item").stack_size, 1);
}

#[test]
fn script_damage_effects_do_nothing_to_an_object() {
    let mut m = module();
    locked_container(&mut m);
    m.script(
        "syn_ua_blast",
        vec![d(
            "ApplyEffectToObject",
            vec![
                E::I(0),
                call("EffectDamage", vec![E::I(9)]),
                tag("SYN_PLC"),
                E::F(0.0),
            ],
        )],
    );
    m.on_module_load("syn_ua_blast");
    let mut world = load(&m);
    run(&mut world, 5);
    assert_eq!(world.durability(plc()).expect("durability").hp, 15);
    assert_eq!(
        world.use_stats().object_hits,
        0,
        "no hit reached the object"
    );
    assert!(!world.object_destroyed(plc()));
}

#[test]
fn security_reaches_a_door_from_two_metres_and_a_placeable_from_one_and_a_half() {
    // Both objects 1.6 m from the player: inside a door's reach, outside a
    // placeable's.
    let place = |m: &mut TestModule| {
        move_object(m, "Door List", 0, 2.1, 0.5);
        move_object(m, "Placeable List", 0, 2.1, 0.5);
        locked_door(m);
        locked_container(m);
    };
    let mut m = module();
    place(&mut m);
    let mut world = load(&m);
    let here = world.placement(player()).expect("player").0;
    let there = world.placement(door()).expect("door").0;
    let ground =
        (((here.x_mm - there.x_mm).pow(2) + (here.y_mm - there.y_mm).pow(2)) as f64).sqrt() as i64;
    assert!((1_500..2_000).contains(&ground), "{ground} mm");
    let (_, mut events) = send(&mut world, 1, security(door()));
    events.extend(run(&mut world, 120));
    let at = |events: &[CoreEvent]| {
        events.iter().find_map(|e| match e {
            CoreEvent::InteractionCompleted {
                tick,
                approach_ticks,
                ..
            } => Some((tick.0, *approach_ticks)),
            _ => None,
        })
    };
    // In reach: the attempt is the first step, no walk.
    let (tick, approach) = at(&events).expect("door act");
    assert_eq!(approach, 0, "no walk for a door at {ground} mm");
    let attempted = events.iter().find_map(|e| match e {
        CoreEvent::UnlockAttempted { tick, .. } => Some(tick.0),
        _ => None,
    });
    assert_eq!(attempted, Some(tick), "the attempt is the act");
    assert!(tick <= 3, "on arrival: tick {tick}");
    // The placeable at the same distance needs a walk.
    let mut world = load(&m);
    let (_, mut events) = send(&mut world, 1, security(plc()));
    events.extend(run(&mut world, 240));
    let (_, approach) = at(&events).expect("container act");
    assert!(approach > 0, "the container is out of its 1.5 m reach");
}

#[test]
fn an_upgrade_gated_activation_property_is_skipped() {
    let mut world = load(&module());
    let gated = world
        .add_item(Item {
            template: None,
            tag: "SYN_GATED".into(),
            base_item: 0,
            stack_size: 1,
            charges: 0,
            plot: false,
            identified: true,
            stolen: false,
            droppable: true,
            non_equippable: false,
            properties: 2,
            props: vec![ItemProp {
                name: ACTIVATE,
                subtype: MEDPAC,
                uses_per_day: Some(3),
                upgrade: Some(4),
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
        .expect("item");
    assert_eq!(world.item_activation_spell(gated), None);
    assert!(!world.item_usable(gated));
    let (outcome, _) = send(&mut world, 1, use_item(gated, player()));
    assert_eq!(
        rejected(outcome),
        RejectReason::CannotUse(UseRefusal::NotUsable)
    );
}

#[test]
fn an_items_power_costs_no_points_and_needs_no_knowledge() {
    let mut world = load_with(&module(), &spec(0, 0), 0);
    assert!(!world.knows_power(player(), MEDPAC));
    assert_eq!(world.sheet(player()).expect("sheet").force_points, 0);
    let item = give(&mut world, MEDPAC, 1, 0);
    let (outcome, mut events) = send(&mut world, 1, use_item(item, player()));
    assert!(matches!(outcome, CommandOutcome::Accepted { .. }));
    events.extend(run(&mut world, 120));
    assert_eq!(item_used(&events).len(), 1, "it took effect");
    assert_eq!(world.sheet(player()).expect("sheet").force_points, 0);
    // The same power is refused as a Force power the player does not know.
    let (outcome, _) = send(&mut world, 2, cast_power(MEDPAC, player()));
    assert_eq!(
        rejected(outcome),
        RejectReason::CannotCast(CastRefusal::NotKnown)
    );
}

#[test]
fn the_load_counts_locks_and_traps_by_kind() {
    let mut m = module();
    let none = m.load(cotoroid_core::script::ScriptMode::Strict);
    assert_eq!(none.report.use_actions.trap_total(), 0);
    locked_container(&mut m);
    m.set("syn_d.utd", "TrapFlag", Value::Byte(1));
    m.set("syn_p.utp", "TrapFlag", Value::Byte(1));
    m.set("syn_t.utt", "TrapFlag", Value::Byte(1));
    let loaded = m.load(cotoroid_core::script::ScriptMode::Strict);
    let r = &loaded.report.use_actions;
    assert_eq!(r.traps.get("door"), Some(&1));
    assert!(
        r.traps.get("placeable").is_some_and(|n| *n >= 1),
        "{:?}",
        r.traps
    );
    assert_eq!(r.traps.get("trigger"), Some(&1));
    assert_eq!(r.locked, 1, "the container is locked at the load");
    assert_eq!(r.with_hit_points, 1, "the container has hit points");
}

// ---- (ADR-0030 amendment 10) items for one body ---------------------------------------

/// The synthetic `baseitems.2da` with a `droidorhuman` column and two rows
/// appended: a droid-only base item (2) and a human-only one (1). Returns
/// the table and the two rows.
fn body_baseitems() -> (Vec<u8>, i32, i32) {
    let mut t = cotoroid_rules::testing::baseitems();
    t.columns.push("droidorhuman".to_owned());
    for r in &mut t.rows {
        r.cells.push(None);
    }
    let mut add = |value: &str| {
        let mut cells = t.rows[0].cells.clone();
        *cells.last_mut().expect("the new column") = Some(value.to_owned());
        t.push_row(cells);
        i32::try_from(t.rows.len() - 1).expect("row")
    };
    let droid = add("2");
    let human = add("1");
    (t.to_binary().expect("2da"), droid, human)
}

/// A healing item of base item `base` in the player's pack.
fn give_base(world: &mut World, base: i32) -> ItemId {
    world
        .add_item(Item {
            template: None,
            tag: "SYN_KIT".into(),
            base_item: base,
            stack_size: 2,
            charges: 0,
            plot: false,
            identified: true,
            stolen: false,
            droppable: true,
            non_equippable: false,
            properties: 1,
            props: vec![ItemProp {
                name: ACTIVATE,
                subtype: MEDPAC,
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

#[test]
fn a_droid_only_item_is_refused_to_a_non_droid_and_a_droid_heals_itself_with_it_adr30_a10() {
    let mut m = module();
    let (table, droid_row, human_row) = body_baseitems();
    m.file("baseitems.2da", table);
    hurt_player_on_load(&mut m, 10);
    let mut world = load(&m);
    run(&mut world, 3);
    let kit = give_base(&mut world, droid_row);
    let medpac = give_base(&mut world, human_row);
    let before = hp(&world, player());

    // The player is not a droid: the kit is refused and nothing changes.
    let (outcome, events) = send(&mut world, 1, use_item(kit, player()));
    assert_eq!(
        rejected(outcome),
        RejectReason::CannotUse(UseRefusal::DroidOnly)
    );
    assert!(item_used(&events).is_empty());
    assert_eq!(world.item(kit).expect("kit").stack_size, 2);
    // The same on another target: the refusal is about the user.
    let (outcome, _) = send(&mut world, 2, use_item(kit, creature()));
    assert_eq!(
        rejected(outcome),
        RejectReason::CannotUse(UseRefusal::DroidOnly)
    );
    // The bot's view gives it no legal target.
    let opts = world.item_options_view(player(), kit).expect("options");
    assert!(!opts.legal_target_kinds.self_target && !opts.legal_target_kinds.creature);
    // Nor is it a healing item for it; the medpac is (ADR-0035 amendment 3).
    let heals = |world: &World, item| {
        let opts = world.item_options_view(player(), item).expect("options");
        opts.use_category == cotoroid_protocol::ItemUseCategory::HealingItem
    };
    assert!(!heals(&world, kit) && heals(&world, medpac));
    run(&mut world, 120);
    assert_eq!(hp(&world, player()), before, "no heal landed");

    // As a droid the player cannot use the human item, and the kit heals it.
    assert!(world.test_edit_sheet(player(), |s| s.race = 5));
    assert!(heals(&world, kit) && !heals(&world, medpac));
    let (outcome, _) = send(&mut world, 3, use_item(medpac, player()));
    assert_eq!(
        rejected(outcome),
        RejectReason::CannotUse(UseRefusal::NotForDroids)
    );
    let (outcome, mut events) = send(&mut world, 4, use_item(kit, player()));
    assert!(
        matches!(outcome, CommandOutcome::Accepted { .. }),
        "{outcome:?}"
    );
    events.extend(run(&mut world, 120));
    assert_eq!(item_used(&events).len(), 1);
    assert_eq!(hp(&world, player()), before + 7);
}

/// The body an item is made for is its base item's `droidorhuman`, which the
/// quick slots read to offer a droid the repair kits and the living the
/// medpacs.
#[test]
fn an_item_reports_the_body_its_base_item_is_made_for() {
    let mut m = module();
    let (table, droid_row, human_row) = body_baseitems();
    m.file("baseitems.2da", table);
    let mut world = load(&m);
    run(&mut world, 3);
    let kit = give_base(&mut world, droid_row);
    let medpac = give_base(&mut world, human_row);
    assert_eq!(world.item_body_fit(kit), Some(2));
    assert_eq!(world.item_body_fit(medpac), Some(1));
    assert_eq!(world.item_body_fit(cotoroid_protocol::ItemId(99_999)), None);
}

/// (ADR-0056 amendment 1) A droid repair kit's power has its own talent
/// category, and it heals like a medpac's.
#[test]
fn a_droid_repair_kits_category_heals_too_adr56_a1() {
    use cotoroid_core::ai::is_healing_category;
    assert!(is_healing_category(0x1408) && is_healing_category(0x1404));
    // A stim or shield, a grenade, no category.
    assert!(![0x1808, 0x1101, 0].into_iter().any(is_healing_category));
}

// ---- the party joins the leader's bash (ADR-0030 amendment 15) -------------------------------

/// The object member `m`'s current action is a joined bash of, if it is one.
fn joined_bash(world: &World, m: EntityId) -> Option<EntityId> {
    let front = world.scripts()?.objects.get(&m)?.actions.front()?;
    match &front.action {
        cotoroid_core::script::Action::Attack(a) if a.joined => Some(a.target),
        _ => None,
    }
}

#[test]
fn an_idle_companion_joins_the_leaders_bash_and_both_strike_the_container_adr30_a15() {
    let mut m = module();
    locked_container(&mut m);
    let mut world = load(&m);
    let mate = creature();
    world.party_add_member(2, mate).expect("joins");
    world.force_combat_rolls(&[12, 6].repeat(20));
    let (outcome, mut events) = send(&mut world, 1, bash(plc()));
    assert!(
        matches!(outcome, CommandOutcome::Accepted { .. }),
        "{outcome:?}"
    );
    events.extend(run(&mut world, 2));
    assert_eq!(
        joined_bash(&world, mate),
        Some(plc()),
        "the companion joins"
    );
    assert_eq!(world.party().stats().bash_joins, 1);
    events.extend(run(&mut world, 8 * ROUND_TICKS));
    let strikers: std::collections::BTreeSet<EntityId> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::Damaged { target, source, .. } if *target == plc() => *source,
            _ => None,
        })
        .collect();
    assert!(world.object_destroyed(plc()), "broken");
    assert!(strikers.contains(&player()), "{strikers:?}");
    assert!(
        strikers.contains(&mate),
        "the companion struck too: {strikers:?}"
    );
    assert_eq!(joined_bash(&world, mate), None, "the joined bash ended");
    assert_eq!(world.party().stats().bash_joins, 1, "joined once");
}

#[test]
fn a_joined_bash_ends_when_the_leader_stops_bashing_adr30_a15() {
    let mut m = module();
    locked_container(&mut m);
    let mut world = load(&m);
    let mate = creature();
    world.party_add_member(2, mate).expect("joins");
    // Misses only: the container never breaks.
    world.force_combat_rolls(&[1].repeat(200));
    send(&mut world, 1, bash(plc()));
    run(&mut world, 2);
    assert_eq!(joined_bash(&world, mate), Some(plc()));
    let (at, _) = world.placement(player()).expect("player");
    let (outcome, _) = send(
        &mut world,
        2,
        control_common::move_intent(player(), at.x_mm - 500, at.y_mm),
    );
    assert!(
        matches!(outcome, CommandOutcome::Accepted { .. }),
        "{outcome:?}"
    );
    run(&mut world, 2 * ROUND_TICKS);
    assert_eq!(world.party().stats().bash_join_ends, 1);
    assert_eq!(joined_bash(&world, mate), None, "the companion stopped");
    assert!(world.is_locked(plc()));
}

#[test]
fn nobody_joins_a_bash_in_solo_mode_adr30_a15() {
    let mut m = module();
    locked_container(&mut m);
    let mut world = load(&m);
    let mate = creature();
    world.party_add_member(2, mate).expect("joins");
    world.force_combat_rolls(&[1].repeat(200));
    assert!(world.party_set_solo(true));
    send(&mut world, 2, bash(plc()));
    run(&mut world, ROUND_TICKS);
    assert_eq!(joined_bash(&world, mate), None);
    assert_eq!(world.party().stats().bash_joins, 0);
}

/// (ADR-0024 amendment 18, ADR-0030 amendment 28) A door with a link bashed
/// to 0 hit points keeps its lock, stays open, no longer blocks line of
/// sight, and neither a script's close nor its lock changes that. The
/// door's closed walkmesh stands on the plane x = 1 m, y -2 to 0 m (placed
/// at (1, -1) facing a quarter turn).
#[test]
fn a_bashed_linked_door_stays_open_and_locked_whatever_a_script_does_adr30_a28() {
    let mut m = module();
    locked_door(&mut m);
    m.set(
        "syn_d.utd",
        "LinkedTo",
        Value::ExoString("syn_there".into()),
    );
    m.set("syn_d.utd", "HP", Value::Short(1));
    m.set("syn_d.utd", "CurrentHP", Value::Short(1));
    m.set(
        "syn_d.utd",
        "Bearing",
        Value::Float(std::f32::consts::FRAC_PI_2),
    );
    m.file("surfacemat.2da", crate::perception_common::surfacemat());
    m.file(
        "syn_md0.dwk",
        crate::perception_common::door_dwk(cotoroid_core::synthetic::WALL_MATERIAL),
    );
    // 20 s in, long after the bash: unlocked, closed and locked again.
    let shut = scripts_common::act(vec![
        d("SetLocked", vec![tag("SYN_DOOR"), E::I(0)]),
        d(
            "AssignCommand",
            vec![
                tag("SYN_DOOR"),
                scripts_common::act(vec![d("ActionCloseDoor", vec![tag("SYN_DOOR")])]),
            ],
        ),
        d("SetLocked", vec![tag("SYN_DOOR"), E::I(1)]),
    ]);
    m.script("syn_shut", vec![d("DelayCommand", vec![E::F(20.0), shut])]);
    m.on_module_load("syn_shut");
    let mut world = load(&m);
    let (a, b) = (
        cotoroid_protocol::Position::new(0, -1_000, 0),
        cotoroid_protocol::Position::new(2_000, -1_000, 250),
    );
    assert_eq!(world.line_of_sight_between(a, b), Some(false), "closed");
    world.set_test_weapon(
        player(),
        WeaponProfile {
            source: WeaponSource::Unarmed,
            dice: 1,
            sides: 8,
            damage_type: 1,
            threat: 1,
            multiplier: 2,
            ranged: false,
            range_mm: 2_000,
            gap_mm: None,
            base_factor: 1,
        },
    );
    let mut rolls = Vec::new();
    for _ in 0..6 {
        rolls.extend([12, 6]);
    }
    world.force_combat_rolls(&rolls);
    let (outcome, _) = send(&mut world, 1, bash(door()));
    assert!(
        matches!(outcome, CommandOutcome::Accepted { .. }),
        "{outcome:?}"
    );
    run(&mut world, 3 * ROUND_TICKS);
    assert!(world.object_destroyed(door()), "bashed");
    assert!(world.interactable(door()).expect("door").open);
    assert!(world.is_locked(door()), "destruction leaves the lock");
    assert_eq!(world.line_of_sight_between(a, b), Some(true), "bashed open");
    run(&mut world, 22 * 60 - 3 * ROUND_TICKS);
    assert!(
        world.interactable(door()).expect("door").open,
        "a destroyed door cannot be closed again"
    );
    assert!(
        !world.is_locked(door()),
        "a script unlocked it, and it cannot be locked again"
    );
    assert_eq!(world.line_of_sight_between(a, b), Some(true));
    assert_eq!(world.line_of_sight_between(b, a), Some(true));
    assert_eq!(world.segment_blocked(a, b), Some(false));
}

/// (ADR-0030 amendment 28) A door with no link, bashed to 0 hit points, is
/// removed from the world; its `OnDeath` is queued before it goes.
#[test]
fn a_bashed_door_without_a_link_is_removed_adr30_a28() {
    let mut m = module();
    locked_door(&mut m);
    m.set("syn_d.utd", "HP", Value::Short(1));
    m.set("syn_d.utd", "CurrentHP", Value::Short(1));
    let mut world = load(&m);
    world.set_test_weapon(
        player(),
        WeaponProfile {
            source: WeaponSource::Unarmed,
            dice: 1,
            sides: 8,
            damage_type: 1,
            threat: 1,
            multiplier: 2,
            ranged: false,
            range_mm: 2_000,
            gap_mm: None,
            base_factor: 1,
        },
    );
    let mut rolls = Vec::new();
    for _ in 0..6 {
        rolls.extend([12, 6]);
    }
    world.force_combat_rolls(&rolls);
    assert!(world.interactable(door()).is_some());
    let (outcome, _) = send(&mut world, 1, bash(door()));
    assert!(
        matches!(outcome, CommandOutcome::Accepted { .. }),
        "{outcome:?}"
    );
    let events = run(&mut world, 3 * ROUND_TICKS);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::Died { entity, .. } if *entity == door())),
        "{events:?}"
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::EntityDestroyed { entity, .. } if *entity == door())),
        "{events:?}"
    );
    assert!(world.interactable(door()).is_none(), "removed");
}

#[test]
fn working_a_lock_plays_the_models_unlock_clip_and_the_lock_does_not_wait_for_it() {
    for with_clip in [true, false] {
        let mut m = module();
        locked_door(&mut m);
        if with_clip {
            m.file("syn_mc.mdl", crate::traps::disarm_model());
        }
        let mut world = load(&m);
        let (_, mut events) = send(&mut world, 1, security(door()));
        events.extend(run(&mut world, 240));
        let clips: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                CoreEvent::AnimationStarted {
                    tick,
                    entity,
                    animation,
                    looping: false,
                    ticks,
                    ..
                } if *entity == player() && animation == "unlockdr" => Some((*tick, *ticks)),
                _ => None,
            })
            .collect();
        let tried = events.iter().find_map(|e| match e {
            CoreEvent::UnlockAttempted { tick, .. } => Some(*tick),
            _ => None,
        });
        let tried = tried.expect("an attempt");
        if with_clip {
            assert_eq!(clips, vec![(tried, Some(120))]);
        } else {
            assert!(clips.is_empty(), "no clip, no cue");
        }
    }
}
