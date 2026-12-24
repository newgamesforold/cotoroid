// SPDX-License-Identifier: GPL-3.0-or-later

//! Experience for kills (ADR-0026 amendment 5) on the synthetic module with the synthetic rules tables
//! of `cotoroid-rules` (`cotoroid_rules::testing`: `exptable` levels 1 to 6
//! from 0, 1,000, 3,000, 6,000, 10,000, 15,000; `xptable` row 1 is 20, 40,
//! 80 for ratings 0 to 2, row 2 is 15, 30 and blank). Every number below is
//! computed from those by hand. No game content.

use crate::combat_common;
use crate::party_common;
use crate::scripts_common;

use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_core::{
    LevelUpPolicy, LoadOptions, PlayerSpec, World, determinism_hash, load_module_with_player,
};
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{CoreEvent, EntityId, QueueMode};
use cotoroid_save::native::NativeSave;

use combat_common::{attack, cmd, creature, module, player, queued, until_end};
use party_common::{B, add_creature, by_tag};
use scripts_common::{E, TestModule, act, call, d, tag};

/// A hostile creature with 5 hit points (one hit of the forced rolls kills)
/// and `rating` as its `ChallengeRating`.
fn killable(rating: Option<f32>) -> TestModule {
    let mut m = module();
    m.set("syn_c.utc", "MaxHitPoints", Value::Short(5));
    m.set("syn_c.utc", "HitPoints", Value::Short(5));
    m.set("syn_c.utc", "CurrentHitPoints", Value::Short(5));
    if let Some(r) = rating {
        m.set("syn_c.utc", "ChallengeRating", Value::Float(r));
    }
    m
}

fn load(m: &TestModule) -> World {
    let spec = PlayerSpec {
        appearance: Some(0),
        ..PlayerSpec::default()
    };
    load_module_with_player(
        &m.manager(),
        SYNTHETIC_MODULE,
        0,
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

fn xp(w: &World, e: EntityId) -> i32 {
    w.sheet(e).expect("sheet").progression.experience
}

/// The player attacks the creature at tick 1 with forced faces (hit, 4) and
/// the fight runs until the attack ends; every event.
fn fight(world: &mut World) -> Vec<CoreEvent> {
    world.force_combat_rolls(&[15, 4]);
    let (events, _) = world.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
    let action = queued(&events, 1).unwrap_or_else(|| panic!("accepted: {events:?}"));
    let mut all = events;
    all.extend(until_end(world, action, 400));
    all
}

/// `(creature, change)` of every `ExperienceChanged`.
fn changes(events: &[CoreEvent]) -> Vec<(EntityId, i32)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ExperienceChanged {
                creature, change, ..
            } => Some((*creature, *change)),
            _ => None,
        })
        .collect()
}

fn died(events: &[CoreEvent]) -> bool {
    events.iter().any(|e| matches!(e, CoreEvent::Died { .. }))
}

#[test]
fn a_kill_pays_the_cell_of_the_players_level_and_the_creatures_rating() {
    // Rating 1.0 is column c1; the player is at experience 0, level 1: 40.
    let mut w = load(&killable(Some(1.0)));
    assert_eq!(
        w.sheet(creature()).unwrap().progression.challenge_rating,
        100
    );
    let events = fight(&mut w);
    assert!(died(&events));
    assert_eq!(changes(&events), vec![(player(), 40)]);
    assert_eq!(xp(&w, player()), 40);
    // Rating 2.0 is c2: 80.
    let mut w = load(&killable(Some(2.0)));
    assert_eq!(changes(&fight(&mut w)), vec![(player(), 80)]);
    // The award comes after the death in the event order.
    let mut w = load(&killable(Some(1.0)));
    let events = fight(&mut w);
    let at = |f: fn(&CoreEvent) -> bool| events.iter().position(f).expect("event");
    assert!(
        at(|e| matches!(e, CoreEvent::Died { .. }))
            < at(|e| matches!(e, CoreEvent::ExperienceChanged { .. }))
    );
}

#[test]
fn a_fractional_rating_is_the_column_below_it() {
    for (rating, award) in [(0.33, 20), (0.5, 20), (1.5, 40), (2.5, 80)] {
        let mut w = load(&killable(Some(rating)));
        assert_eq!(
            changes(&fight(&mut w)),
            vec![(player(), award)],
            "rating {rating}"
        );
    }
}

#[test]
fn the_row_is_the_level_the_experience_reaches_not_the_level_taken() {
    // 1,000 experience is level 2 in `exptable` while the player's hit dice
    // are still 1 (the level is pending): row 2 of `xptable`, c1 = 30.
    let mut w = load(&killable(Some(1.0)));
    w.change_experience(player(), 1_000, true);
    assert_eq!(w.sheet(player()).unwrap().hit_dice(), 1);
    let events = fight(&mut w);
    assert_eq!(changes(&events), vec![(player(), 30)]);
    assert_eq!(xp(&w, player()), 1_030);
    // 999 is still level 1: 40.
    let mut w = load(&killable(Some(1.0)));
    w.change_experience(player(), 999, true);
    assert_eq!(changes(&fight(&mut w)), vec![(player(), 40)]);
    // A level above the last row of `xptable` reads the last row: 15,000
    // experience is level 6, row 2 again.
    let mut w = load(&killable(Some(1.0)));
    w.change_experience(player(), 15_000, true);
    assert_eq!(changes(&fight(&mut w)), vec![(player(), 30)]);
}

#[test]
fn a_creature_with_no_cell_pays_nothing_and_a_rating_of_zero_pays_column_zero() {
    // No `ChallengeRating`: 0, which pays at column 0.
    let mut w = load(&killable(None));
    assert_eq!(w.sheet(creature()).unwrap().progression.challenge_rating, 0);
    let events = fight(&mut w);
    assert!(died(&events));
    assert_eq!(changes(&events), vec![(player(), 20)]);
    assert_eq!(xp(&w, player()), 20);
    // A blank cell (row 2, c2): nothing.
    let mut w = load(&killable(Some(2.0)));
    w.change_experience(player(), 1_000, true);
    let events = fight(&mut w);
    assert!(died(&events));
    assert!(changes(&events).is_empty());
}

#[test]
fn a_creature_that_is_not_hostile_pays_nothing() {
    // `FactionID` 2 is the synthetic friendly faction.
    let mut m = killable(Some(1.0));
    m.set("syn_c.utc", "FactionID", Value::Word(2));
    let mut w = load(&m);
    w.force_combat_rolls(&[15, 4]);
    let (events, _) = w.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
    let mut all = events.clone();
    if let Some(action) = queued(&events, 1) {
        all.extend(until_end(&mut w, action, 400));
    }
    // Whether the attack is refused or the creature dies, nothing is paid.
    assert!(changes(&all).is_empty());
    assert_eq!(xp(&w, player()), 0);
}

#[test]
fn a_death_with_no_killer_pays_the_player() {
    // The player is paid whatever killed it.
    let mut m = killable(Some(1.0));
    m.script(
        "kx_load",
        vec![d(
            "ApplyEffectToObject",
            vec![E::I(0), call("EffectDeath", vec![]), tag("SYN_CREATURE")],
        )],
    );
    m.on_module_load("kx_load");
    let mut w = load(&m);
    let mut events = Vec::new();
    for _ in 0..4 {
        events.extend(w.step(&[]).0);
    }
    assert!(died(&events), "{events:?}");
    assert_eq!(changes(&events), vec![(player(), 40)]);
    assert_eq!(xp(&w, player()), 40);
    assert_eq!(w.effect_stats().kill_xp_no_killer, 1);
}

/// The module with a companion `B` near the creature, made a party member by
/// the module load script and, when `send`, sent to attack the creature.
fn companion_module(send: bool) -> TestModule {
    let mut m = killable(Some(1.0));
    add_creature(&mut m, B.0, [1.5, 0.5, 0.0]);
    let mut body = vec![d("AddPartyMember", vec![E::I(2), tag(B.0)])];
    if send {
        body.push(d(
            "AssignCommand",
            vec![
                tag(B.0),
                act(vec![d("ActionAttack", vec![tag("SYN_CREATURE"), E::I(0)])]),
            ],
        ));
    }
    m.script("kx_load", body);
    m.on_module_load("kx_load");
    m
}

#[test]
fn a_companions_kill_pays_the_player_in_full_and_the_party_eighty_percent() {
    let mut w = load(&companion_module(true));
    // The creature is fighting the party (a companion starts no other fight).
    let (creature, leader) = (by_tag(&w, "SYN_CREATURE"), w.control().leader().unwrap());
    w.force_in_combat(creature);
    w.set_combatant_last_target_for_test(creature, leader);
    let b = by_tag(&w, B.0);
    w.force_combat_rolls(&[15, 4]);
    let mut events = Vec::new();
    for _ in 0..600 {
        events.extend(w.step(&[]).0);
        if died(&events) {
            events.extend(w.step(&[]).0);
            break;
        }
    }
    let killer = events.iter().find_map(|e| match e {
        CoreEvent::Died { killer, .. } => Some(*killer),
        _ => None,
    });
    assert_eq!(killer, Some(Some(b)), "the companion struck the blow");
    // Player 40 (nothing is divided by the size of the party); the member
    // 80 % of it, 32.
    assert_eq!(changes(&events), vec![(player(), 40), (b, 32)]);
    assert_eq!((xp(&w, player()), xp(&w, b)), (40, 32));
}

#[test]
fn the_award_is_the_same_for_a_kill_by_the_player_with_a_companion_present() {
    let mut w = load(&companion_module(false));
    let b = by_tag(&w, B.0);
    w.step(&[]);
    // The join lifted B to 80 % of nothing: still 0.
    assert_eq!(xp(&w, b), 0);
    let events = fight(&mut w);
    assert_eq!(changes(&events), vec![(player(), 40), (b, 32)]);
}

#[test]
fn a_kill_by_a_creature_outside_the_party_pays_the_player() {
    // B is not in the party and is ordered to attack the creature: the player
    // is paid in full all the same. B is not
    // in the party, so it gets no share. B joins the faction the creature is
    // hostile to: a script's attack on a friend is refused.
    let mut m = killable(Some(1.0));
    add_creature(&mut m, B.0, [1.5, 0.5, 0.0]);
    m.script(
        "kx_load",
        vec![
            d("ChangeToStandardFaction", vec![tag(B.0), E::I(2)]),
            d(
                "AssignCommand",
                vec![
                    tag(B.0),
                    act(vec![d("ActionAttack", vec![tag("SYN_CREATURE"), E::I(0)])]),
                ],
            ),
        ],
    );
    m.on_module_load("kx_load");
    let mut w = load(&m);
    w.force_combat_rolls(&[15, 4]);
    let mut events = Vec::new();
    for _ in 0..600 {
        events.extend(w.step(&[]).0);
    }
    assert!(died(&events), "the creature was killed by B: {events:?}");
    assert_eq!(changes(&events), vec![(player(), 40)]);
    assert_eq!(xp(&w, player()), 40);
}

#[test]
fn the_rating_and_the_award_survive_a_cotoroid_save() {
    let m = killable(Some(1.5));
    let mut w = load(&m);
    w.step(&[]);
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
    assert_eq!(
        restored
            .sheet(creature())
            .unwrap()
            .progression
            .challenge_rating,
        150
    );
    // Both worlds fight the same fight with the same events and award.
    let a = fight(&mut w);
    let b = fight(&mut restored);
    assert_eq!(changes(&a), vec![(player(), 40)]);
    assert_eq!(changes(&b), changes(&a));
    assert_eq!(a, b);
    assert_eq!(
        determinism_hash(&a, &w.snapshot()).expect("hash"),
        determinism_hash(&b, &restored.snapshot()).expect("hash")
    );
}

#[test]
fn the_automatic_level_up_policy_takes_the_levels_a_kill_reaches() {
    // 990 experience and a kill that pays 40 reaches 1,030: level 2, taken at
    // the end of that tick by the automatic policy.
    let mut w = load(&killable(Some(1.0)));
    w.set_level_up_policy(LevelUpPolicy::Automatic);
    w.change_experience(player(), 990, true);
    let events = fight(&mut w);
    assert_eq!(changes(&events), vec![(player(), 40)]);
    assert_eq!(w.sheet(player()).unwrap().hit_dice(), 2);
}
