// SPDX-License-Identifier: GPL-3.0-or-later

//! A bolt the defender sends back (ADR-0022 amendment 42) on the synthetic
//! module: what it does to its shooter, when, and whose doing the scripts say
//! it is. The player shoots at a creature with a lightsaber, or the other way
//! round. No game content.

use crate::combat::{deflecting_module, deflecting_world_of, first_round, give_saber, kill};
use crate::combat_common::{cmd, creature, flag, hp, idle, num, player};
use crate::scripts_common::{E, TestModule, call, d, s};

use cotoroid_core::combat::ranged::bolt_flight_ticks;
use cotoroid_core::effects::remaining::{ShieldRow, ShieldTable};

use cotoroid_core::items::{ItemLocation, slots};
use cotoroid_core::world_save::{
    RestoreContext, RunOrigin, SaveInfo, restore_world, save_world, without_debug,
};
use cotoroid_core::{EffectKind, ItemProp, WeaponProfile, World};
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{
    CoreCommand, CoreEvent, DamageCause, DamagePrevented, Difficulty, EffectDuration, EntityId,
    Facing, Gait, WeaponSource,
};
use cotoroid_resources::GameId;
use cotoroid_save::native::NativeSave;

const ENERGY: i32 = 4096;

/// 1d8 energy; a forced face of 4 makes every shot of these tests a 4.
fn blaster() -> WeaponProfile {
    WeaponProfile {
        source: WeaponSource::Test,
        dice: 1,
        sides: 8,
        damage_type: ENERGY,
        threat: 1,
        multiplier: 2,
        ranged: true,
        range_mm: 15_000,
        gap_mm: None,
        base_factor: 1,
    }
}

fn set_points(world: &mut World, id: EntityId, points: i32) {
    assert!(world.test_edit_sheet(id, |s| {
        s.max_hit_points = points;
        s.hit_points = points;
    }));
}

/// The player with a blaster before a Jedi that sends every bolt back.
fn world_of(m: &TestModule, returns: i32) -> World {
    let mut w = deflecting_world_of(m, Some(returns));
    w.set_test_weapon(player(), blaster());
    set_points(&mut w, player(), 100);
    set_points(&mut w, creature(), 100);
    w
}

fn world() -> World {
    world_of(&deflecting_module(false), 1)
}

fn lasting(world: &mut World, id: EntityId, kind: EffectKind) {
    world
        .test_apply_effect(id, kind, EffectDuration::Permanent, 0, None)
        .expect("kept");
}

/// The player's first shot: its events so far, when the bolt leaves the
/// barrel, when it meets the defender and when it is back.
fn shoot(world: &mut World) -> (Vec<CoreEvent>, u64, u64, u64) {
    let (_, events) = first_round(world, &[15, 4]);
    let (shot, hit) = events
        .iter()
        .find_map(|e| match e {
            CoreEvent::AttackResolved {
                hit,
                hit_tick,
                shots,
                roll_shot,
                ..
            } => {
                assert!(!hit, "a deflected bolt is a miss");
                Some((shots[roll_shot.expect("a shot") as usize].0, hit_tick.0))
            }
            _ => None,
        })
        .expect("a round");
    let at = |id| {
        world
            .snapshot()
            .entities
            .iter()
            .find(|e| e.id == id)
            .expect("there")
            .position
    };
    let flight = bolt_flight_ticks(at(player()), at(creature()));
    assert_eq!(hit, shot + flight);
    (events, shot, hit, shot + 2 * flight)
}

fn run_to(world: &mut World, tick: u64) -> Vec<CoreEvent> {
    let now = world.tick().0;
    idle(world, tick.saturating_sub(now))
}

/// Every `Damaged`: tick, target, source, amount and type.
fn damage(events: &[CoreEvent]) -> Vec<(u64, EntityId, Option<EntityId>, i32, i32)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::Damaged {
                tick,
                target,
                source,
                amount,
                damage_type,
                ..
            } => Some((tick.0, *target, *source, *amount, *damage_type)),
            _ => None,
        })
        .collect()
}

/// What one returned bolt does to the player of `world`.
fn taken(world: &mut World) -> i32 {
    let before = hp(world, player());
    let (_, _, _, back) = shoot(world);
    run_to(world, back);
    before - hp(world, player())
}

#[test]
fn a_returned_bolt_hurts_its_shooter_after_twice_the_flight_in_both_games() {
    for game in [GameId::K1, GameId::K2] {
        let mut w = world();
        w.set_game_for_test(game);
        let (mut events, _, hit, back) = shoot(&mut w);
        assert!(back > hit);
        events.extend(run_to(&mut w, back));
        assert_eq!(
            damage(&events),
            vec![(back, player(), Some(player()), 4, ENERGY)],
            "{game:?}"
        );
        assert!(events.iter().any(|e| matches!(
            e,
            CoreEvent::Damaged {
                cause: DamageCause::Attack(_),
                ..
            }
        )));
        assert_eq!(hp(&w, player()), 96);
        assert_eq!(hp(&w, creature()), 100, "the defender is unhurt");
    }
}

#[test]
fn a_bolt_returned_by_a_clip_with_a_hit_event_comes_back_too() {
    let mut w = world_of(&deflecting_module(true), 1);
    let (_, events) = first_round(&mut w, &[15, 4]);
    let hit = events
        .iter()
        .find_map(|e| match e {
            CoreEvent::AttackResolved { hit_tick, .. } => Some(hit_tick.0),
            _ => None,
        })
        .expect("a round");
    let after = run_to(&mut w, hit + 60);
    let landed = damage(&after);
    assert_eq!(landed.len(), 1, "{landed:?}");
    assert!(landed[0].0 > hit && landed[0].1 == player());
}

/// Whether the player's shot says that its bolt comes back.
fn says_it_returns(events: &[CoreEvent]) -> bool {
    events
        .iter()
        .any(|e| matches!(e, CoreEvent::AttackResolved { bolt_returns, .. } if *bolt_returns))
}

#[test]
fn the_attack_says_whether_its_bolt_comes_back() {
    let (events, ..) = shoot(&mut world());
    assert!(says_it_returns(&events));
    let (events, ..) = shoot(&mut world_of(&deflecting_module(false), 0));
    assert!(!says_it_returns(&events), "a parried bolt");
}

#[test]
fn a_parried_bolt_hurts_nobody() {
    let mut w = world_of(&deflecting_module(false), 0);
    let (mut events, _, _, back) = shoot(&mut w);
    events.extend(run_to(&mut w, back + 10));
    assert!(damage(&events).is_empty());
}

#[test]
fn the_defenders_protections_cut_the_bolt_and_are_used_up_by_it() {
    let mut w = world();
    w.set_shield_table(ShieldTable::from_rows(vec![ShieldRow {
        damage_flags: ENERGY,
        amount: 1,
        permanent: false,
        visual: None,
    }]));
    lasting(
        &mut w,
        creature(),
        EffectKind::ForceShield {
            shield: 0,
            mask: 0,
            remaining: 0,
            permanent: false,
        },
    );
    lasting(
        &mut w,
        creature(),
        EffectKind::DamageReduction {
            amount: 2,
            power: 3,
            limit: 2,
            absorbed: 0,
        },
    );
    assert_eq!(taken(&mut w), 1, "4, less the shield's 1 and the 2");
    assert!(
        !w.effects_of(creature()).iter().any(|e| matches!(
            e.kind,
            EffectKind::ForceShield { .. } | EffectKind::DamageReduction { .. }
        )),
        "both are spent"
    );
}

#[test]
fn the_shooters_resistance_and_immunity_count_and_its_reduction_does_not() {
    let with = |kind| {
        let mut w = world();
        lasting(&mut w, player(), kind);
        taken(&mut w)
    };
    assert_eq!(
        with(EffectKind::DamageResistance {
            damage_type: ENERGY,
            amount: 3,
            limit: 0,
            absorbed: 0,
        }),
        1
    );
    assert_eq!(
        with(EffectKind::DamageImmunityIncrease {
            damage_type: ENERGY,
            percent: 50,
        }),
        2
    );
    assert_eq!(
        with(EffectKind::DamageReduction {
            amount: 3,
            power: 5,
            limit: 0,
            absorbed: 0,
        }),
        4
    );
}

#[test]
fn plot_and_minimum_one_hit_point_protect_on_either_side() {
    // A defender the hit could not hurt sends nothing back.
    let mut w = world();
    assert!(w.test_edit_sheet(creature(), |s| s.plot = true));
    assert_eq!(taken(&mut w), 0);
    let mut w = world();
    assert!(w.test_edit_sheet(creature(), |s| {
        s.min_one_hp = true;
        s.hit_points = 1;
    }));
    assert_eq!(taken(&mut w), 0);
    // The shooter's own flags hold when the bolt arrives.
    let mut w = world();
    assert!(w.test_edit_sheet(player(), |s| s.plot = true));
    assert_eq!(taken(&mut w), 0);
    let mut w = world();
    assert!(w.test_edit_sheet(player(), |s| {
        s.min_one_hp = true;
        s.hit_points = 3;
    }));
    let (_, _, _, back) = shoot(&mut w);
    let events = run_to(&mut w, back);
    assert_eq!(hp(&w, player()), 1);
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::Damaged {
            prevented: Some(DamagePrevented::MinOneHp),
            ..
        }
    )));
}

#[test]
fn the_difficulty_scales_what_a_party_member_gets_back() {
    let mut m = deflecting_module(false);
    m.file(
        "difficultyopt.2da",
        cotoroid_rules::testing::table(
            &["name", "desc", "multiplier"],
            &[
                &["1", "2", "0.5"],
                &["3", "4", "1.0"],
                &["5", "6", "1.5"],
                &["7", "8", "1.0"],
            ],
        )
        .to_binary()
        .expect("2da"),
    );
    for (difficulty, lost) in [(Difficulty::Easy, 2), (Difficulty::Difficult, 6)] {
        let mut w = world_of(&m, 1);
        w.step(&[cmd(900, CoreCommand::SetDifficulty { difficulty })]);
        assert_eq!(taken(&mut w), lost, "{difficulty:?}");
    }
}

#[test]
fn scripts_see_the_shooter_as_its_own_last_damager_and_no_attacker() {
    let mut m = deflecting_module(false);
    // The creature shoots, and its damaged script reports.
    m.script(
        "syn_dmg",
        vec![
            d(
                "SetGlobalBoolean",
                vec![
                    s("syn_flag"),
                    call(
                        "GetIsObjectValid",
                        vec![call("GetLastHostileActor", vec![E::SelfObj])],
                    ),
                ],
            ),
            d(
                "SetGlobalNumber",
                vec![s("syn_num"), call("GetTotalDamageDealt", vec![])],
            ),
        ],
    );
    m.hook("syn_c.utc", "ScriptDamaged", "syn_dmg");
    let mut w = creature_shoots(&m, 100);
    let events = run_until_hurt(&mut w);
    assert_eq!(damage(&events).len(), 1);
    idle(&mut w, 2);
    assert_eq!(num(&w, "syn_num"), Some(4), "the damaged script ran");
    assert_ne!(flag(&w, "syn_flag"), Some(true), "no hostile actor");
    let c = w.combatant(creature()).expect("a fighter");
    assert_eq!(c.last_damager, Some(creature()));
    assert_eq!((c.last_attacker, c.last_hostile_actor), (None, None));
    let jedi = w.combatant(player()).expect("a fighter");
    assert_eq!(jedi.last_attacker, Some(creature()), "still told");
}

/// The creature shoots at the player, who has a lightsaber in the off hand and
/// sends every bolt back. The creature has `points` hit points.
fn creature_shoots(m: &TestModule, points: i32) -> World {
    let mut w = deflecting_world_of(m, None);
    give_saber(&mut w, player(), slots::LEFT_WEAPON);
    assert!(w.test_edit_sheet(player(), |s| s.progression.feats.push(55)));
    lasting(
        &mut w,
        player(),
        EffectKind::AssuredDeflection { returns: 1 },
    );
    w.set_test_weapon(creature(), blaster());
    set_points(&mut w, player(), 100);
    set_points(&mut w, creature(), points);
    w.force_combat_rolls(&[15, 4]);
    w.queue_reciprocal_attack_for_test(creature(), player());
    w
}

fn run_until_hurt(world: &mut World) -> Vec<CoreEvent> {
    let mut events = Vec::new();
    for _ in 0..180 {
        events.extend(world.step(&[]).0);
        if !damage(&events).is_empty() {
            break;
        }
    }
    events
}

#[test]
fn a_foe_killed_by_its_own_bolt_pays_the_player_and_ends_its_attack() {
    let mut m = deflecting_module(false);
    m.set("syn_c.utc", "ChallengeRating", Value::Float(1.0));
    let mut w = creature_shoots(&m, 3);
    let mut events = run_until_hurt(&mut w);
    events.extend(idle(&mut w, 800));
    assert!(w.is_dead(creature()));
    let killers: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::Died { entity, killer, .. } => Some((*entity, *killer)),
            _ => None,
        })
        .collect();
    assert_eq!(killers, vec![(creature(), Some(creature()))]);
    let earned: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ExperienceChanged {
                creature, change, ..
            } => Some((*creature, *change)),
            _ => None,
        })
        .collect();
    assert_eq!(earned, vec![(player(), 40)], "as for any kill");
    assert!(!w.in_combat(player()), "the fight is over");
}

#[test]
fn a_shooter_dead_before_the_bolt_is_back_takes_nothing() {
    let mut w = world();
    let (_, _, hit, back) = shoot(&mut w);
    run_to(&mut w, hit);
    kill(&mut w, player());
    let dropped = w.combat_stats().hits_dropped;
    let events = run_to(&mut w, back + 2);
    assert!(damage(&events).is_empty());
    assert_eq!(w.combat_stats().hits_dropped, dropped + 1);
}

#[test]
fn a_defender_dead_before_the_bolt_arrives_still_sends_it_back() {
    let mut w = world();
    let (_, shot, _, back) = shoot(&mut w);
    run_to(&mut w, shot);
    kill(&mut w, creature());
    run_to(&mut w, back + 2);
    assert!(hp(&w, player()) < 100);
}

#[test]
fn a_shot_cut_short_never_comes_back_and_one_in_the_air_does() {
    let steer = CoreCommand::Steer {
        actor: player(),
        heading: Facing(0),
        gait: Gait::Run,
    };
    let mut w = world();
    let (_, shot, _, back) = shoot(&mut w);
    assert!(shot > w.tick().0 + 1);
    kill(&mut w, player());
    let dropped = w.combat_stats().hits_dropped;
    run_to(&mut w, back + 2);
    let stats = w.combat_stats();
    assert_eq!(stats.hits_dropped, dropped, "it never left the barrel");

    let mut w = world();
    let (_, shot, _, back) = shoot(&mut w);
    run_to(&mut w, shot);
    w.step(&[cmd(99, steer)]);
    run_to(&mut w, back + 2);
    assert_eq!(hp(&w, player()), 96);
}

#[test]
fn the_weapons_on_hit_property_is_tried_on_the_defender_only() {
    let mut w = world();
    // The module has no table of on-hit kinds, so each try is counted as one
    // without a meaning.
    let tries = |w: &World| -> u64 {
        let counts = &w.item_stats().unmodelled;
        counts.get("property:no_meaning").copied().unwrap_or(0)
    };
    wield_on_hit_pistol(&mut w);
    let before = tries(&w);
    let (_, _, hit, back) = shoot(&mut w);
    run_to(&mut w, hit - 1);
    assert_eq!(tries(&w), before);
    run_to(&mut w, hit);
    assert_eq!(tries(&w), before + 1, "as the bolt meets the defender");
    run_to(&mut w, back);
    assert_eq!(tries(&w), before + 1, "and not again on the shooter");
}

/// Swaps the player's pistol for one with an on-hit property.
fn wield_on_hit_pistol(world: &mut World) {
    let held = world
        .item_in_slot(player(), slots::RIGHT_WEAPON)
        .expect("a pistol");
    let mut item = world.item(held).expect("the item").clone();
    item.props = vec![ItemProp {
        name: 32,
        ..ItemProp::default()
    }];
    item.properties = 1;
    item.location = ItemLocation::Inventory(player());
    let item = world.add_item(item).expect("added");
    world.step(&[cmd(
        800,
        CoreCommand::Equip {
            actor: player(),
            item,
            slot: slots::RIGHT_WEAPON,
        },
    )]);
    idle(world, 30);
    assert_eq!(
        world.item_in_slot(player(), slots::RIGHT_WEAPON),
        Some(item)
    );
}

#[test]
fn a_save_keeps_the_bolt_before_the_shot_on_its_way_out_and_on_its_way_back() {
    let m = deflecting_module(false);
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    for leg in 0..3 {
        let mut w = world_of(&m, 1);
        let (_, shot, hit, back) = shoot(&mut w);
        let at = [shot - 1, shot, hit][leg];
        run_to(&mut w, at);
        let bytes = save_world(&w, &info)
            .expect("saves")
            .to_bytes()
            .expect("writes");
        let save = NativeSave::parse(&bytes).expect("parses");
        let mut manager = m.manager();
        let mut restored = restore_world(
            &save,
            RestoreContext {
                manager: &mut manager,
                profile: "synthetic",
                talk: None,
                module_source: None,
            },
        )
        .expect("restores")
        .world;
        let again = save_world(&restored, &info)
            .expect("saves")
            .to_bytes()
            .expect("writes");
        assert_eq!(without_debug(&bytes), without_debug(&again), "leg {leg}");
        let tail = run_to(&mut w, back);
        assert_eq!(tail, run_to(&mut restored, back), "leg {leg}");
        assert_eq!(
            damage(&tail),
            vec![(back, player(), Some(player()), 4, ENERGY)],
            "leg {leg}"
        );
    }
}

#[test]
fn the_attack_preview_of_a_jedi_that_returns_bolts_still_answers() {
    let w = world();
    assert!(w.attack_preview(player(), creature(), None).is_ok());
}
