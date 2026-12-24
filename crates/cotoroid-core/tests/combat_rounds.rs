// SPDX-License-Identifier: GPL-3.0-or-later

//! Combat rounds (ADR-0022 amendment 12, `specs/combat.md`
//! section 13, amendment 13): one attack whatever the base attack bonus,
//! the off hand and its two-weapon penalties by feat, the six attack modes,
//! initiative, determinism and a save in the middle of a round. The numbers
//! pinned here are provisional and unverified.
//! Synthetic module and tables only.

use crate::combat_common;
use crate::scripts_common;

use std::collections::BTreeMap;

use cotoroid_core::combat::OffHand;
use cotoroid_core::combat::rounds::spread_hits;
use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_core::{LoadOptions, PlayerSpec, World, load_module_with_player};
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{
    AttackMode, AttackRefusal, CommandOutcome, CoreCommand, CoreEvent, EntityId, Modifier,
    ModifierSource, QueueMode, RejectReason, WeaponSource,
};
use cotoroid_save::native::NativeSave;

use combat_common::*;
use scripts_common::TestModule;

/// The combat module with a creature that lasts (500 hit points).
fn tough_module() -> TestModule {
    let mut m = module();
    m.set("syn_c.utc", "MaxHitPoints", Value::Short(500));
    m.set("syn_c.utc", "CurrentHitPoints", Value::Short(500));
    m.set("syn_c.utc", "HitPoints", Value::Short(500));
    m
}

/// Loads `m` with a player of `classes` (e.g. `"alpha:6"`).
fn load_with(m: &TestModule, seed: u64, classes: &[&str]) -> World {
    let spec = PlayerSpec {
        appearance: Some(0),
        classes: classes.iter().map(|c| c.parse().expect("class")).collect(),
        ..PlayerSpec::default()
    };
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

/// One resolved attack, as the tests read it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Swing {
    tick: u64,
    attacker: EntityId,
    round: u32,
    attack: u32,
    off_hand: bool,
    mode: Option<AttackMode>,
    roll: u32,
    threat: bool,
    bonus: Vec<Modifier>,
    defence: Vec<Modifier>,
    damage: Vec<Modifier>,
    hit_tick: u64,
}

fn swings(events: &[CoreEvent]) -> Vec<Swing> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::AttackResolved {
                tick,
                attacker,
                round,
                attack,
                off_hand,
                mode,
                roll,
                threat,
                bonus_modifiers,
                defence_modifiers,
                damage,
                hit_tick,
                ..
            } => Some(Swing {
                tick: tick.0,
                attacker: *attacker,
                round: *round,
                attack: *attack,
                off_hand: *off_hand,
                mode: *mode,
                roll: *roll,
                threat: *threat,
                bonus: bonus_modifiers.clone(),
                defence: defence_modifiers.clone(),
                damage: damage
                    .as_ref()
                    .map(|d| d.modifiers.clone())
                    .unwrap_or_default(),
                hit_tick: hit_tick.0,
            }),
            _ => None,
        })
        .collect()
}

fn value(list: &[Modifier], source: ModifierSource) -> i32 {
    list.iter()
        .filter(|m| m.source == source)
        .map(|m| m.value)
        .sum()
}

fn by_round(s: &[Swing], who: EntityId, round: u32) -> Vec<Swing> {
    s.iter()
        .filter(|x| x.attacker == who && x.round == round)
        .cloned()
        .collect()
}

/// The player attacks the creature with `body` at tick 1 and the world runs
/// `ticks` ticks; every event.
fn fight(world: &mut World, body: CoreCommand, ticks: u64) -> Vec<CoreEvent> {
    let mut out = world.step(&[cmd(1, body)]).0;
    out.extend(idle(world, ticks));
    out
}

fn mode_attack(mode: AttackMode) -> CoreCommand {
    CoreCommand::ModeAttack {
        actor: player(),
        target: creature(),
        mode,
        queue: QueueMode::Replace,
    }
}

/// The base attack bonus adds accuracy, never an attack.
#[test]
fn a_higher_base_attack_bonus_adds_accuracy_not_attacks() {
    let m = tough_module();
    for (level, bab) in [(5, 5), (6, 6)] {
        let mut w = load_with(&m, 3, &[&format!("alpha:{level}")]);
        let s = swings(&fight(&mut w, attack(creature(), QueueMode::Replace), 400));
        for round in [1, 2] {
            let r = by_round(&s, player(), round);
            assert_eq!(r.len(), 1, "level {level} round {round}: {r:?}");
            assert_eq!(value(&r[0].bonus, ModifierSource::BaseAttackBonus), bab);
            assert_eq!(value(&r[0].bonus, ModifierSource::Iterative), 0);
        }
        assert!(s.iter().all(|x| {
            !x.bonus
                .iter()
                .any(|m| m.source == ModifierSource::Iterative)
        }));
    }
}

#[test]
fn each_attack_of_a_round_lands_at_its_own_tick() {
    let m = tough_module();
    let mut w = load_with(&m, 3, &["alpha:6"]);
    // A light off hand with master two-weapon fighting: main 0, off -2.
    w.set_test_off_hand(player(), light_off_hand());
    w.grant_test_feats(player(), &[3, 9, 85]);
    // Both attacks hit: 15 then 15, each with its 1d4 damage die.
    w.force_combat_rolls(&[15, 2, 15, 3]);
    let events = fight(&mut w, attack(creature(), QueueMode::Replace), 200);
    let s = by_round(&swings(&events), player(), 1);
    assert_eq!(s.len(), 2);
    let hits: Vec<u64> = damaged(&events)
        .iter()
        .filter(|d| d.1 == creature())
        .map(|d| d.0)
        .collect();
    assert_eq!(hits, vec![s[0].hit_tick, s[1].hit_tick], "{events:#?}");
    assert!(s[0].hit_tick < s[1].hit_tick);
    // The clip's one `hit` event carries the first; the off hand is spread
    // over the rest of the round.
    let start = s[0].tick;
    assert_eq!(
        vec![s[0].hit_tick - start, s[1].hit_tick - start],
        spread_hits(&[HIT_TICKS], 2)
    );
}

fn light_off_hand() -> OffHand {
    OffHand {
        profile: cotoroid_core::combat::WeaponProfile {
            source: WeaponSource::Test,
            ..cotoroid_core::combat::WeaponProfile::unarmed(1)
        },
        light: true,
    }
}

#[test]
fn an_off_hand_attacks_with_the_two_weapon_penalties_of_its_feats() {
    let m = tough_module();
    // (main, off) penalties for two-weapon ranks 0 to 3, a light off hand
    // easing the main hand's penalty by 2.
    let want = [(-4, -10), (-4, -6), (-2, -4), (0, -2)];
    let chains: [&[i32]; 4] = [&[], &[3], &[3, 9], &[3, 9, 85]];
    for (feats, (main, off)) in chains.into_iter().zip(want) {
        // Beta: no two-weapon feat granted by the class (alpha grants row 3).
        let mut w = load_with(&m, 3, &["beta:2"]);
        w.set_test_off_hand(player(), light_off_hand());
        w.grant_test_feats(player(), feats);
        assert_eq!(usize::from(w.two_weapon_rank(player())), feats.len());
        let s = swings(&fight(&mut w, attack(creature(), QueueMode::Replace), 200));
        let r = by_round(&s, player(), 1);
        assert_eq!(r.len(), 2, "{feats:?}: {r:?}");
        assert!(!r[0].off_hand && r[1].off_hand);
        assert_eq!(
            value(&r[0].bonus, ModifierSource::TwoWeapon),
            main,
            "{feats:?}"
        );
        assert_eq!(
            value(&r[1].bonus, ModifierSource::TwoWeapon),
            off,
            "{feats:?}"
        );
        // The off hand adds the full Strength modifier to its damage.
        let strength = value(&r[0].bonus, ModifierSource::Strength);
        if !r[1].damage.is_empty() {
            assert_eq!(value(&r[1].damage, ModifierSource::Strength), strength);
        }
    }
    // A heavy off hand eases neither hand.
    let mut w = load_with(&m, 3, &["beta:2"]);
    w.set_test_off_hand(
        player(),
        OffHand {
            light: false,
            ..light_off_hand()
        },
    );
    let s = swings(&fight(&mut w, attack(creature(), QueueMode::Replace), 200));
    let r = by_round(&s, player(), 1);
    assert_eq!(value(&r[0].bonus, ModifierSource::TwoWeapon), -6);
    assert_eq!(value(&r[1].bonus, ModifierSource::TwoWeapon), -10);
}

/// A positive Strength modifier goes in full onto an
/// off-hand melee hit (not halved).
#[test]
fn an_off_hand_hit_takes_the_full_strength_modifier() {
    let m = tough_module();
    // Strength 16: +3.
    let spec = PlayerSpec {
        appearance: Some(0),
        classes: vec!["beta:2".parse().expect("class")],
        abilities: Some(cotoroid_core::creature::AbilityScores {
            strength: 16,
            ..cotoroid_core::creature::AbilityScores::default()
        }),
        ..PlayerSpec::default()
    };
    let mut w = load_module_with_player(
        &m.manager(),
        SYNTHETIC_MODULE,
        3,
        &LoadOptions {
            scripts: ScriptConfig {
                mode: ScriptMode::Strict,
                ..ScriptConfig::default()
            },
        },
        &spec,
    )
    .expect("loads")
    .world;
    w.set_test_off_hand(player(), light_off_hand());
    w.grant_test_feats(player(), &[3, 9, 85]);
    // Both attacks hit (15, a damage die each).
    w.force_combat_rolls(&[15, 2, 15, 3]);
    let s = swings(&fight(&mut w, attack(creature(), QueueMode::Replace), 200));
    let r = by_round(&s, player(), 1);
    assert_eq!(r.len(), 2, "{r:?}");
    assert!(!r[1].damage.is_empty(), "the off hand hit: {r:?}");
    assert_eq!(value(&r[0].damage, ModifierSource::Strength), 3);
    assert_eq!(
        value(&r[1].damage, ModifierSource::Strength),
        value(&r[0].damage, ModifierSource::Strength)
    );
}

#[test]
fn a_mode_needs_its_feat_and_a_weapon_of_its_kind() {
    let m = tough_module();
    let mut w = load_with(&m, 3, &["alpha:2"]);
    let refused = RejectReason::CannotAttack(AttackRefusal::ModeUnavailable);
    let (events, _) = w.step(&[cmd(1, mode_attack(AttackMode::Flurry))]);
    assert_eq!(outcome(&events, 1), Some(CommandOutcome::Rejected(refused)));
    // With the feat, a melee mode with a melee weapon is accepted.
    w.grant_test_feats(player(), &[11]);
    let (events, _) = w.step(&[cmd(2, mode_attack(AttackMode::Flurry))]);
    assert!(matches!(
        outcome(&events, 2),
        Some(CommandOutcome::Accepted { action: Some(_) })
    ));
    // A ranged mode with a melee weapon is not.
    w.grant_test_feats(player(), &[30]);
    let (events, _) = w.step(&[cmd(3, mode_attack(AttackMode::RapidShot))]);
    assert_eq!(outcome(&events, 3), Some(CommandOutcome::Rejected(refused)));
    // The highest rank the actor has is the one used.
    w.grant_test_feats(player(), &[91]);
    assert_eq!(
        w.mode_rank(player(), AttackMode::Flurry).map(|m| m.rank),
        Some(2)
    );
    assert_eq!(w.mode_rank(player(), AttackMode::PowerAttack), None);
}

#[test]
fn flurry_adds_an_attack_and_costs_attack_and_defence_for_one_round() {
    let m = tough_module();
    let mut w = load_with(&m, 3, &["alpha:2"]);
    w.grant_test_feats(player(), &[11]);
    // The creature fights back, so its attacks meet the flurry's defence.
    w.queue_reciprocal_attack_for_test(creature(), player());
    let events = fight(&mut w, mode_attack(AttackMode::Flurry), 600);
    let s = swings(&events);
    let first = by_round(&s, player(), 1);
    assert_eq!(first.len(), 2, "{first:?}");
    for x in &first {
        assert_eq!(x.mode, Some(AttackMode::Flurry));
        assert_eq!(value(&x.bonus, ModifierSource::AttackMode), -4);
    }
    // The mode lasts one round.
    let second = by_round(&s, player(), 2);
    assert_eq!(second.len(), 1, "{second:?}");
    assert_eq!(second[0].mode, None);
    // The creature's attacks during the player's flurry round meet a defence
    // 4 lower; after it, the ordinary one.
    let (start, end) = (first[0].tick, first[0].tick + 179);
    let against: Vec<&Swing> = s.iter().filter(|x| x.attacker == creature()).collect();
    assert!(!against.is_empty(), "the creature attacked");
    for x in against {
        let during = (start..=end).contains(&x.tick) && x.tick > start;
        let want = if during { -4 } else { 0 };
        if x.tick != start {
            assert_eq!(value(&x.defence, ModifierSource::AttackMode), want, "{x:?}");
        }
    }
    assert_eq!(w.last_combat_feat(player()), Some(11));
    assert_eq!(w.combat_stats().mode_rounds.get("flurry1"), Some(&1));
}

#[test]
fn power_attack_trades_attack_for_damage_by_rank() {
    for (feats, rank_damage) in [(&[28][..], 5), (&[28, 17][..], 8), (&[28, 17, 83][..], 10)] {
        let m = tough_module();
        let mut w = load_with(&m, 3, &["alpha:2"]);
        w.grant_test_feats(player(), feats);
        // A hit: 18 and a damage die.
        w.force_combat_rolls(&[18, 2]);
        let s = swings(&fight(&mut w, mode_attack(AttackMode::PowerAttack), 200));
        let r = by_round(&s, player(), 1);
        assert_eq!(r.len(), 1);
        assert_eq!(value(&r[0].bonus, ModifierSource::AttackMode), -3);
        assert_eq!(value(&r[0].damage, ModifierSource::AttackMode), rank_damage);
    }
}

#[test]
fn critical_strike_widens_the_threat_range() {
    let m = tough_module();
    // Unarmed threatens only on a natural 20; Critical Strike doubles it, so
    // a natural 19 threatens.
    let mut w = load_with(&m, 3, &["alpha:2"]);
    w.force_combat_rolls(&[19, 1, 2]);
    let s = swings(&fight(&mut w, attack(creature(), QueueMode::Replace), 10));
    assert!(!s[0].threat, "an ordinary 19 does not threaten unarmed");
    let mut w = load_with(&m, 3, &["alpha:2"]);
    w.grant_test_feats(player(), &[8]);
    w.force_combat_rolls(&[19, 1, 2]);
    let s = swings(&fight(&mut w, mode_attack(AttackMode::CriticalStrike), 10));
    assert_eq!(s[0].roll, 19);
    assert!(s[0].threat, "{:?}", s[0]);
    assert_eq!(s[0].mode, Some(AttackMode::CriticalStrike));
}

#[test]
fn rapid_shot_rides_two_rolls_on_a_ranged_round() {
    let m = tough_module();
    let mut w = load_with(&m, 3, &["alpha:2"]);
    let blaster = cotoroid_core::combat::WeaponProfile {
        source: WeaponSource::Test,
        dice: 1,
        sides: 6,
        damage_type: 1,
        threat: 1,
        multiplier: 2,
        ranged: true,
        range_mm: 15_000,
        gap_mm: None,
        base_factor: 1,
    };
    w.set_test_weapon(player(), blaster);
    w.grant_test_feats(player(), &[30]);
    let s = swings(&fight(&mut w, mode_attack(AttackMode::RapidShot), 200));
    let r = by_round(&s, player(), 1);
    assert_eq!(r.len(), 2, "{r:?}");
    assert!(r.iter().all(|x| x.mode == Some(AttackMode::RapidShot)));
    assert_eq!(value(&r[0].bonus, ModifierSource::AttackMode), -4);
    assert_eq!(
        value(&r[0].bonus, ModifierSource::Dexterity),
        value(&r[1].bonus, ModifierSource::Dexterity)
    );
    // A melee mode with the blaster is refused.
    w.grant_test_feats(player(), &[11]);
    let (events, _) = w.step(&[cmd(9, mode_attack(AttackMode::Flurry))]);
    assert_eq!(
        outcome(&events, 9),
        Some(CommandOutcome::Rejected(RejectReason::CannotAttack(
            AttackRefusal::ModeUnavailable
        )))
    );
}

/// The tick each fighter's first round starts, and the contests.
fn first_rounds(events: &[CoreEvent]) -> (Option<u64>, Option<u64>, Vec<EntityId>) {
    let s = swings(events);
    let start = |who| s.iter().find(|x| x.attacker == who).map(|x| x.tick);
    let firsts = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::InitiativeRolled { first, .. } => Some(*first),
            _ => None,
        })
        .collect();
    (start(player()), start(creature()), firsts)
}

#[test]
fn initiative_decides_who_swings_first_when_both_start_together() {
    for (player_roll, creature_roll, first) in [(20, 1, player()), (1, 20, creature())] {
        let m = tough_module();
        let mut w = load_with(&m, 3, &["alpha:2"]);
        w.set_test_initiative(player(), player_roll);
        w.set_test_initiative(creature(), creature_roll);
        w.queue_reciprocal_attack_for_test(creature(), player());
        let events = fight(&mut w, attack(creature(), QueueMode::Replace), 30);
        let (p, c, firsts) = first_rounds(&events);
        assert_eq!(firsts, vec![first], "one contest, {first:?} first");
        let (p, c) = (p.expect("player swung"), c.expect("creature swung"));
        if first == player() {
            assert!(p < c, "player {p}, creature {c}");
        } else {
            assert!(c < p, "player {p}, creature {c}");
        }
        assert_eq!(w.combat_stats().initiative_contests, 1);
    }
}

#[test]
fn the_initiative_draw_is_seeded_and_pure() {
    let m = tough_module();
    let a = load_with(&m, 3, &["alpha:2"]);
    let b = load_with(&m, 3, &["alpha:2"]);
    let rolls = |w: &World| -> Vec<u32> {
        vec![
            w.initiative_roll(player(), creature()),
            w.initiative_roll(creature(), player()),
        ]
    };
    assert_eq!(rolls(&a), rolls(&b));
    assert!(
        (4..16).any(|seed| rolls(&a) != rolls(&load_with(&m, seed, &["alpha:2"]))),
        "the seed moves it"
    );
    assert!(rolls(&a).iter().all(|r| (1..=20).contains(r)));
    // Reading it does not move any stream.
    assert_eq!(a.combat_stream_positions(), b.combat_stream_positions());
}

/// A fight with an off hand and a mode: the events and the snapshot after
/// 900 ticks.
fn busy_fight(seed: u64) -> (Vec<CoreEvent>, String) {
    let m = tough_module();
    let mut w = load_with(&m, seed, &["alpha:6"]);
    w.set_test_off_hand(player(), light_off_hand());
    w.grant_test_feats(player(), &[3, 11]);
    w.queue_reciprocal_attack_for_test(creature(), player());
    let events = fight(&mut w, mode_attack(AttackMode::Flurry), 900);
    let hash = cotoroid_core::determinism_hash(&events, &w.snapshot()).expect("hash");
    (events, hash)
}

#[test]
fn the_same_seed_gives_the_same_rounds_and_hash() {
    let (events, hash) = busy_fight(11);
    let (again, hash_again) = busy_fight(11);
    assert_eq!(events, again);
    assert_eq!(hash, hash_again);
    let (_, other) = busy_fight(12);
    assert_ne!(hash, other, "another seed fights another fight");
    // The fight has every kind of attack.
    let s = swings(&events);
    assert!(s.iter().any(|x| x.off_hand));
    assert!(s.iter().any(|x| x.mode == Some(AttackMode::Flurry)));
    // Flurry round: main, flurry extra, off hand.
    let first = by_round(&s, player(), 1);
    assert_eq!(first.len(), 3, "{first:?}");
    assert_eq!(
        first
            .iter()
            .map(|x| (x.attack, x.off_hand))
            .collect::<Vec<_>>(),
        vec![(0, false), (1, false), (2, true)]
    );
    // The mode's penalty is on every roll, the off hand's too.
    assert!(
        first
            .iter()
            .all(|x| value(&x.bonus, ModifierSource::AttackMode) == -4)
    );
}

#[test]
fn a_save_in_the_middle_of_a_round_with_extra_attacks_resumes_it() {
    let m = tough_module();
    let mut w = load_with(&m, 7, &["alpha:6"]);
    w.set_test_off_hand(player(), light_off_hand());
    w.grant_test_feats(player(), &[3, 11]);
    let mut whole = w.step(&[cmd(1, mode_attack(AttackMode::Flurry))]).0;
    // Into the first round: past the first hit, before the later ones.
    whole.extend(idle(&mut w, 60));
    let s = by_round(&swings(&whole), player(), 1);
    assert_eq!(s.len(), 3, "{s:?}");
    let now = w.tick().0;
    assert!(
        s[0].hit_tick <= now && s[1].hit_tick > now,
        "{s:?} at {now}"
    );

    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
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
    let tail = idle(&mut w, 600);
    let again = idle(&mut restored, 600);
    assert_eq!(tail, again, "the restored round lands the same hits");
    let landed: BTreeMap<u64, i32> = damaged(&tail)
        .iter()
        .filter(|d| d.1 == creature())
        .map(|d| (d.0, d.2))
        .collect();
    for x in &s[1..] {
        let hit = x.damage.is_empty() || landed.contains_key(&x.hit_tick);
        assert!(hit, "{x:?} landed after the restore: {landed:?}");
    }
}

// ---------------------------------------------------------------------
// The mode stun of Critical Strike and Sniper Shot
// (provisional, unverified).

/// A blaster for the ranged mode-stun tests.
fn stun_blaster() -> cotoroid_core::combat::WeaponProfile {
    cotoroid_core::combat::WeaponProfile {
        source: WeaponSource::Test,
        dice: 1,
        sides: 6,
        damage_type: 1,
        threat: 1,
        multiplier: 2,
        ranged: true,
        range_mm: 15_000,
        gap_mm: None,
        base_factor: 1,
    }
}

/// The Fortitude saves the creature made in `events`: (dc, roll, result).
fn stun_saves(events: &[CoreEvent]) -> Vec<(i32, Option<u32>, cotoroid_protocol::SaveResult)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::SavingThrowRolled {
                creature: c,
                save: cotoroid_protocol::SaveKind::Fortitude,
                dc,
                roll,
                result,
                ..
            } if *c == creature() => Some((*dc, *roll, *result)),
            _ => None,
        })
        .collect()
}

/// The stun effects applied to the creature in `events`.
fn stuns_applied(events: &[CoreEvent]) -> Vec<(u64, Option<EntityId>)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::EffectApplied {
                target,
                kind: cotoroid_protocol::EffectKind::Stunned,
                creator,
                expires,
                tick,
                ..
            } if *target == creature() => Some((expires.map_or(0, |x| x.0 - tick.0), *creator)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_critical_strike_hit_stuns_on_a_failed_fortitude_save() {
    let m = tough_module();
    let mut w = load_with(&m, 3, &["alpha:10"]);
    w.grant_test_feats(player(), &[8]);
    // Attack 15 (an ordinary hit, no threat), damage 2, then the save: a 1.
    w.force_combat_rolls(&[15, 2, 1]);
    let events = fight(&mut w, mode_attack(AttackMode::CriticalStrike), 200);
    let saves = stun_saves(&events);
    assert_eq!(saves.len(), 1, "{saves:?}");
    let strength = w.derived(player()).expect("derived").values.modifiers.str;
    // The difficulty is the total level plus Strength, with no added ten.
    assert_eq!(saves[0].0, 10 + strength);
    assert_eq!(saves[0].2, cotoroid_protocol::SaveResult::Failed);
    // Six seconds, made by the attacker.
    assert_eq!(stuns_applied(&events), vec![(360, Some(player()))]);
    assert_eq!(w.combat_stats().mode_stun_applied, 1);
}

#[test]
fn a_passed_fortitude_save_leaves_no_stun() {
    let m = tough_module();
    let mut w = load_with(&m, 3, &["alpha:10"]);
    w.grant_test_feats(player(), &[8]);
    w.force_combat_rolls(&[15, 2, 20]);
    let events = fight(&mut w, mode_attack(AttackMode::CriticalStrike), 200);
    let saves = stun_saves(&events);
    assert_eq!(saves.len(), 1, "{saves:?}");
    assert_ne!(saves[0].2, cotoroid_protocol::SaveResult::Failed);
    assert!(stuns_applied(&events).is_empty());
    assert_eq!(w.combat_stats().mode_stun_resisted, 1);
}

#[test]
fn a_missed_first_attack_asks_no_stun() {
    let m = tough_module();
    let mut w = load_with(&m, 3, &["alpha:10"]);
    w.grant_test_feats(player(), &[8]);
    // A natural 1 misses.
    w.force_combat_rolls(&[1, 2, 1]);
    let events = fight(&mut w, mode_attack(AttackMode::CriticalStrike), 200);
    assert!(stun_saves(&events).is_empty());
    assert!(stuns_applied(&events).is_empty());
}

#[test]
fn a_target_immune_to_stun_is_not_asked() {
    let m = tough_module();
    let mut w = load_with(&m, 3, &["alpha:10"]);
    w.grant_test_feats(player(), &[8]);
    w.test_apply_effect(
        creature(),
        cotoroid_core::EffectKind::Immunity { immunity: 12 },
        cotoroid_protocol::EffectDuration::Permanent,
        0,
        None,
    )
    .expect("immunity");
    w.force_combat_rolls(&[15, 2, 1]);
    let events = fight(&mut w, mode_attack(AttackMode::CriticalStrike), 200);
    assert!(stun_saves(&events).is_empty(), "no save is made");
    assert!(stuns_applied(&events).is_empty());
    assert_eq!(w.combat_stats().mode_stun_immune, 1);
}

#[test]
fn only_the_first_attack_of_a_mode_round_asks_the_stun_and_an_ordinary_round_none() {
    let m = tough_module();
    // A Critical Strike round (one attack) asks once; the next round of the
    // same action is ordinary and asks nothing.
    let mut w = load_with(&m, 3, &["alpha:10"]);
    w.grant_test_feats(player(), &[8]);
    w.force_combat_rolls(&[15, 2, 20, 15, 2, 1, 1]);
    let events = fight(&mut w, mode_attack(AttackMode::CriticalStrike), 400);
    assert_eq!(stun_saves(&events).len(), 1, "{:?}", stun_saves(&events));
    // Flurry (two attacks) never asks it.
    let mut w = load_with(&m, 3, &["alpha:10"]);
    w.grant_test_feats(player(), &[11]);
    w.force_combat_rolls(&[15, 2, 15, 2, 1, 1]);
    let events = fight(&mut w, mode_attack(AttackMode::Flurry), 200);
    assert!(stun_saves(&events).is_empty());
    // An ordinary attack never asks it.
    let mut w = load_with(&m, 3, &["alpha:10"]);
    w.force_combat_rolls(&[15, 2, 1, 1]);
    let events = fight(&mut w, attack(creature(), QueueMode::Replace), 200);
    assert!(stun_saves(&events).is_empty());
}

#[test]
fn sniper_shot_uses_intelligence_and_stuns_on_a_failed_save() {
    let m = tough_module();
    let mut w = load_with(&m, 3, &["alpha:10"]);
    w.set_test_weapon(player(), stun_blaster());
    w.grant_test_feats(player(), &[31]);
    w.force_combat_rolls(&[15, 2, 1]);
    let events = fight(&mut w, mode_attack(AttackMode::SniperShot), 300);
    let saves = stun_saves(&events);
    assert_eq!(saves.len(), 1, "{saves:?}");
    let int = w.derived(player()).expect("derived").values.modifiers.int;
    assert_eq!(saves[0].0, 10 + int);
    assert_eq!(saves[0].2, cotoroid_protocol::SaveResult::Failed);
    assert_eq!(stuns_applied(&events), vec![(360, Some(player()))]);
}

// The attack round of KotOR II (ADR-0022 amendment 39).

use cotoroid_core::combat::WeaponProfile;
use cotoroid_resources::GameId;

/// [`load_with`] as `game`, with the player's Strength and Dexterity.
fn load_as(game: GameId, class: &str, strength: i32, dexterity: i32) -> World {
    let mut w = load_with(&tough_module(), 3, &[class]);
    w.set_game_for_test(game);
    w.test_edit_sheet(player(), |s| {
        s.abilities.strength = strength;
        s.abilities.dexterity = dexterity;
    });
    w
}

#[test]
fn in_kotor_two_an_off_hand_hit_takes_half_a_strength_bonus_and_a_whole_penalty() {
    for (game, strength, main, off) in [
        (GameId::K2, 20, 5, 2),
        (GameId::K2, 6, -2, -2),
        (GameId::K1, 20, 5, 5),
    ] {
        let mut w = load_as(game, "beta:10", strength, 10);
        w.set_test_off_hand(player(), light_off_hand());
        w.grant_test_feats(player(), &[3, 9, 85]);
        w.force_combat_rolls(&[19, 2, 19, 3]);
        let s = swings(&fight(&mut w, attack(creature(), QueueMode::Replace), 200));
        let r = by_round(&s, player(), 1);
        assert_eq!(r.len(), 2);
        assert!(!r[1].damage.is_empty(), "the off hand hit: {r:?}");
        let strength = |x: &Swing| value(&x.damage, ModifierSource::Strength);
        assert_eq!((strength(&r[0]), strength(&r[1])), (main, off), "{game}");
        // Only the damage: the attack roll takes the modifier whole.
        assert_eq!(value(&r[1].bonus, ModifierSource::Strength), main);
    }
}

#[test]
fn superior_two_weapon_fighting_eases_the_hands_by_its_highest_rank() {
    let chains: [(&[i32], (i32, i32)); 4] = [
        (&[], (0, -2)),
        (&[159], (1, -2)),
        (&[159, 160], (2, -2)),
        (&[159, 160, 161], (2, -1)),
    ];
    for (feats, want) in chains {
        for (game, want) in [(GameId::K2, want), (GameId::K1, (0, -2))] {
            let mut w = load_as(game, "beta:2", 10, 10);
            w.set_test_off_hand(player(), light_off_hand());
            w.grant_test_feats(player(), &[3, 9, 85]);
            w.grant_test_feats(player(), feats);
            let s = swings(&fight(&mut w, attack(creature(), QueueMode::Replace), 200));
            let r = by_round(&s, player(), 1);
            let hand = |i: usize| value(&r[i].bonus, ModifierSource::TwoWeapon);
            assert_eq!((hand(0), hand(1)), want, "{game} {feats:?}");
        }
    }
    // With one weapon the feats give nothing.
    let mut w = load_as(GameId::K2, "beta:2", 10, 10);
    w.grant_test_feats(player(), &[159, 160, 161]);
    let s = swings(&fight(&mut w, attack(creature(), QueueMode::Replace), 200));
    assert_eq!(value(&s[0].bonus, ModifierSource::TwoWeapon), 0);
}

#[test]
fn in_kotor_two_effects_give_at_most_two_extra_attacks_beside_a_modes_own() {
    for (game, plain, flurry) in [(GameId::K2, 3, 4), (GameId::K1, 5, 6)] {
        let mut w = load_as(game, "alpha:2", 10, 10);
        w.grant_test_feats(player(), &[11]);
        for attacks in [1, 3] {
            w.test_apply_effect(
                player(),
                cotoroid_core::EffectKind::ModifyAttacks { attacks },
                cotoroid_protocol::EffectDuration::Permanent,
                0,
                None,
            );
        }
        let attacks = |mode| {
            w.attack_preview(player(), creature(), mode)
                .expect("preview")
                .attacks
        };
        assert_eq!(attacks(None), plain, "{game}");
        assert_eq!(attacks(Some(AttackMode::Flurry)), flurry, "{game}");
    }
}

#[test]
fn in_kotor_two_the_power_modes_raise_the_critical_multiplier() {
    for (game, raised) in [(GameId::K2, 1), (GameId::K1, 0)] {
        let mut w = load_as(game, "alpha:2", 10, 10);
        w.grant_test_feats(player(), &[28, 11]);
        let multiplier = |mode| {
            w.attack_preview(player(), creature(), mode)
                .expect("preview")
                .critical_multiplier
        };
        let plain = multiplier(None);
        assert_eq!(multiplier(Some(AttackMode::PowerAttack)), plain + raised);
        assert_eq!(multiplier(Some(AttackMode::Flurry)), plain);
    }
}

/// The pushes applied to the creature: how long each holds it.
fn pushes(events: &[CoreEvent]) -> Vec<u64> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::EffectApplied {
                target,
                kind: cotoroid_protocol::EffectKind::ForcePushed,
                expires,
                tick,
                ..
            } if *target == creature() => Some(expires.map_or(0, |x| x.0 - tick.0)),
            _ => None,
        })
        .collect()
}

#[test]
fn in_kotor_two_a_critical_power_attack_knocks_down_on_a_failed_save() {
    // A natural 20, its confirmation, the damage dice (one set rolled), then
    // the save: a 1.
    let rolls = &[20, 19, 2, 1, 1, 1, 1];
    let mut w = load_as(GameId::K2, "alpha:10", 16, 12);
    w.grant_test_feats(player(), &[28]);
    w.force_combat_rolls(rolls);
    let before = w.placement(creature()).expect("creature").0;
    let events = fight(&mut w, mode_attack(AttackMode::PowerAttack), 200);
    let saves = stun_saves(&events);
    assert_eq!(saves.len(), 1, "{saves:?}");
    // The level and twice the Strength modifier, with no added ten.
    assert_eq!(saves[0].0, 10 + 2 * 3);
    assert_eq!(pushes(&events), vec![6]);
    assert!(stuns_applied(&events).is_empty());
    assert_ne!(w.placement(creature()).expect("creature").0, before);

    // KotOR I's power modes ask nothing.
    let mut w = load_as(GameId::K1, "alpha:10", 16, 12);
    w.grant_test_feats(player(), &[28]);
    w.force_combat_rolls(rolls);
    let events = fight(&mut w, mode_attack(AttackMode::PowerAttack), 200);
    assert!(stun_saves(&events).is_empty() && pushes(&events).is_empty());
}

#[test]
fn an_ordinary_power_hit_a_passed_save_and_an_immune_target_give_no_knockdown() {
    let load = || {
        let mut w = load_as(GameId::K2, "alpha:10", 16, 12);
        w.grant_test_feats(player(), &[28]);
        w
    };
    let power = || mode_attack(AttackMode::PowerAttack);
    // An ordinary hit does not ask.
    let mut w = load();
    w.force_combat_rolls(&[15, 2, 1]);
    assert!(stun_saves(&fight(&mut w, power(), 170)).is_empty());
    // A passed save.
    let mut w = load();
    w.force_combat_rolls(&[20, 19, 2, 20, 20, 20]);
    let events = fight(&mut w, power(), 170);
    assert_eq!(stun_saves(&events).len(), 1);
    assert!(pushes(&events).is_empty());
    // An immunity to knockdown: no save is made.
    let mut w = load();
    w.test_apply_effect(
        creature(),
        cotoroid_core::EffectKind::Immunity { immunity: 28 },
        cotoroid_protocol::EffectDuration::Permanent,
        0,
        None,
    )
    .expect("immunity");
    w.force_combat_rolls(&[20, 19, 2, 1, 1, 1]);
    let events = fight(&mut w, power(), 170);
    assert!(stun_saves(&events).is_empty() && pushes(&events).is_empty());
}

#[test]
fn in_kotor_two_a_critical_power_blast_asks_with_twice_the_dexterity() {
    let mut w = load_as(GameId::K2, "alpha:10", 10, 18);
    w.set_test_weapon(player(), stun_blaster());
    w.grant_test_feats(player(), &[29]);
    w.force_combat_rolls(&[20, 19, 2, 1, 1, 1]);
    let events = fight(&mut w, mode_attack(AttackMode::PowerBlast), 200);
    let saves = stun_saves(&events);
    assert_eq!(saves.len(), 1, "{saves:?}");
    assert_eq!(saves[0].0, 10 + 2 * 4);
}

// ---- KotOR II's damage feats and bare hands (ADR-0022 amendment 45) -----

/// The damage range of a plain hit and of a critical one of the player.
fn damage_ranges(game: GameId, feats: &[i32], weapon: Option<WeaponProfile>) -> [(i32, i32); 2] {
    let mut w = load_as(game, "alpha:10", 10, 10);
    w.grant_test_feats(player(), feats);
    if let Some(weapon) = weapon {
        w.set_test_weapon(player(), weapon);
    }
    let p = w
        .attack_preview(player(), creature(), None)
        .expect("preview");
    [p.damage, p.critical_damage].map(|d| (d.min, d.max))
}

#[test]
fn in_kotor_two_the_prestige_damage_feats_add_two_a_rank_and_a_critical_multiplies_them() {
    let sword = WeaponProfile {
        source: cotoroid_protocol::WeaponSource::Test,
        ..WeaponProfile::unarmed(1)
    };
    let blaster = WeaponProfile {
        ranged: true,
        ..sword
    };
    let gain = |game, feats: &[i32], weapon| {
        let [plain, critical] = damage_ranges(game, &[], Some(weapon));
        let [with, with_critical] = damage_ranges(game, feats, Some(weapon));
        assert_eq!(with.1 - plain.1, with.0 - plain.0);
        assert_eq!(with_critical.0 - critical.0, 2 * (with.0 - plain.0));
        with.0 - plain.0
    };
    let k2 = GameId::K2;
    for (feats, melee, ranged) in [
        (&[172][..], 2, 0),
        (&[172, 173], 4, 0),
        (&[172, 173, 174], 6, 0),
        (&[153], 2, 2),
        (&[153, 154, 155], 6, 6),
    ] {
        assert_eq!(gain(k2, feats, sword), melee, "{feats:?}");
        assert_eq!(gain(k2, feats, blaster), ranged, "{feats:?}");
        assert_eq!(gain(GameId::K1, feats, sword), 0, "not in KotOR I");
    }
}

#[test]
fn in_kotor_two_the_unarmed_feats_add_a_die_a_tier_to_bare_hands() {
    let specialist: Vec<i32> = (212..=219).collect();
    let k2 = GameId::K2;
    assert_eq!(damage_ranges(k2, &[], None)[0], (1, 4));
    for tier in 1..=8 {
        let n = i32::try_from(tier).unwrap();
        let [hit, critical] = damage_ranges(k2, &specialist[..tier], None);
        assert_eq!(hit, (1 + n, 4 * (1 + n)));
        assert_eq!(critical, (2 * (1 + n), 8 * (1 + n)));
    }
    // Echani Strike stacks with them.
    let both: Vec<i32> = [209, 210, 211, 212, 213, 214, 215].into();
    assert_eq!(damage_ranges(k2, &both, None)[0], (8, 32));
    assert_eq!(damage_ranges(GameId::K1, &both, None)[0], (1, 4));
    // A weapon takes none of it.
    let sword = WeaponProfile {
        source: cotoroid_protocol::WeaponSource::Test,
        ..WeaponProfile::unarmed(1)
    };
    assert_eq!(damage_ranges(k2, &both, Some(sword))[0], (1, 4));
}

#[test]
fn in_kotor_two_echani_strike_knocks_down_at_its_chance_on_a_failed_save() {
    let run = |game, feats: &[i32], chance: u32, save: u32| {
        let mut w = load_as(game, "alpha:10", 10, 10);
        w.grant_test_feats(player(), feats);
        // A bonus of 5 and more lets a 20 pass the difficulty of 25.
        w.test_edit_sheet(creature(), |s| s.abilities.constitution = 20);
        // The attack, its die, a die a tier, then the chance and the save.
        let mut rolls = vec![19, 1];
        rolls.extend(feats.iter().map(|_| 1));
        rolls.extend([chance, save]);
        w.force_combat_rolls(&rolls);
        let attack = CoreCommand::Attack {
            actor: player(),
            target: creature(),
            queue: QueueMode::Replace,
        };
        let events = fight(&mut w, attack, 170);
        (stun_saves(&events), pushes(&events))
    };
    for (feats, chance) in [(&[209][..], 10), (&[209, 210], 15), (&[209, 210, 211], 20)] {
        let (saves, pushed) = run(GameId::K2, feats, chance, 1);
        assert_eq!(saves.len(), 1, "{feats:?}");
        assert_eq!(saves[0].0, 10 + 15);
        assert_eq!(pushed, vec![6]);
        let (saves, pushed) = run(GameId::K2, feats, chance + 1, 1);
        assert!(saves.is_empty() && pushed.is_empty(), "{feats:?}");
    }
    let (saves, pushed) = run(GameId::K2, &[209], 1, 20);
    assert_eq!((saves.len(), pushed.len()), (1, 0), "a passed save");
    let (saves, _) = run(GameId::K1, &[], 1, 1);
    assert!(saves.is_empty());
}
