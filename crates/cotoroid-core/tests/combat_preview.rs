// SPDX-License-Identifier: GPL-3.0-or-later

//! `Query::AttackPreview` and `Query::Quickbar` (ADR-0047 section 5) on the
//! synthetic module. The preview must agree with the rounds `start_round`
//! resolves, and neither query may change anything. Nothing here comes from
//! game content.

use crate::combat_common;
use crate::scripts_common;
use crate::use_common;

use cotoroid_core::combat::WeaponProfile;
use cotoroid_core::items::store::{Item, ItemLocation};
use cotoroid_core::{ItemProp, ROUND_TICKS, World};
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{
    AttackMode, AttackPreviewRefusal, AttackPreviewView, AttackRefusal, CoreCommand, CoreEvent,
    EntityId, ItemId, ModifierSource, PreviewTermKind, Query, QueryResult, QueueMode, QuickGroup,
    QuickbarEntry, WeaponSource,
};

use combat_common::{attack, cmd, creature, door, idle, player};
use scripts_common::TestModule;
use use_common::{ACTIVATE, GRENADE, MEDPAC, load, module};

/// A creature that outlasts any run of these tests.
fn tough() -> TestModule {
    let mut m = module();
    for key in ["MaxHitPoints", "CurrentHitPoints", "HitPoints"] {
        m.set("syn_c.utc", key, Value::Short(30_000));
    }
    m
}

fn world_with_seed(seed: u64) -> World {
    use_common::load_with(&tough(), &use_common::spec(10, 10), seed)
}

fn preview(
    world: &World,
    target: EntityId,
    mode: Option<AttackMode>,
) -> Result<AttackPreviewView, AttackPreviewRefusal> {
    let answers = world.query(&[Query::AttackPreview {
        actor: player(),
        target,
        mode,
    }]);
    let [QueryResult::AttackPreview(answer)] = answers.as_slice() else {
        panic!("{answers:?}");
    };
    answer.clone()
}

fn quickbar(world: &World) -> Vec<QuickbarEntry> {
    let answers = world.query(&[Query::Quickbar { actor: player() }]);
    let [QueryResult::Quickbar(entries)] = answers.as_slice() else {
        panic!("{answers:?}");
    };
    entries.clone()
}

/// One resolved attack of the player: `(hit, critical, damage total)`.
fn resolved(events: &[CoreEvent]) -> Vec<(bool, bool, Option<i32>)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::AttackResolved {
                attacker,
                hit,
                critical,
                damage,
                ..
            } if *attacker == player() => Some((*hit, *critical, damage.as_ref().map(|d| d.total))),
            _ => None,
        })
        .collect()
}

fn sword() -> WeaponProfile {
    WeaponProfile {
        source: WeaponSource::Test,
        dice: 2,
        sides: 6,
        damage_type: 4,
        threat: 3,
        multiplier: 3,
        ranged: false,
        range_mm: 2_000,
        gap_mm: None,
        base_factor: 1,
    }
}

/// Runs many rounds of `body` against the creature and checks every resolved
/// attack against `view`.
fn agrees(world: &mut World, view: &AttackPreviewView, body: CoreCommand) {
    let mut events = world.step(&[cmd(1, body)]).0;
    events.extend(idle(world, 300 * ROUND_TICKS));
    check(&resolved(&events), view);
}

/// Every attack in `swings` lies in the preview's ranges and their rates are
/// near the stated per cents.
fn check(swings: &[(bool, bool, Option<i32>)], view: &AttackPreviewView) {
    assert!(
        swings.len() >= 150,
        "only {} attacks resolved: the fight ended early",
        swings.len()
    );
    let mut hits = 0u32;
    let mut crits = 0u32;
    for (hit, critical, damage) in swings {
        if !hit {
            assert!(damage.is_none());
            continue;
        }
        hits += 1;
        let total = damage.expect("a hit has damage");
        if *critical {
            crits += 1;
            assert!(
                (view.critical_damage.min..=view.critical_damage.max).contains(&total),
                "critical {total} outside {:?}",
                view.critical_damage
            );
        } else {
            assert!(
                (view.damage.min..=view.damage.max).contains(&total),
                "damage {total} outside {:?}",
                view.damage
            );
        }
    }
    let n = u32::try_from(swings.len()).expect("small");
    // Four standard deviations of a binomial at p = 1/2, in per cent.
    let tolerance = 200.0 / f64::from(n).sqrt();
    let rate = f64::from(hits) * 100.0 / f64::from(n);
    assert!(
        (rate - f64::from(view.hit_percent)).abs() <= tolerance,
        "hit rate {rate:.1} against stated {} (tolerance {tolerance:.1}, {n} attacks)",
        view.hit_percent
    );
    let crit_rate = f64::from(crits) * 100.0 / f64::from(n);
    assert!(
        (crit_rate - f64::from(view.critical_percent)).abs() <= tolerance,
        "critical rate {crit_rate:.1} against stated {}",
        view.critical_percent
    );
}

#[test]
fn the_preview_agrees_with_many_resolved_rounds_for_several_seeds() {
    for seed in [1, 2, 3, 4, 5] {
        let mut world = world_with_seed(seed);
        world.set_test_weapon(player(), sword());
        let view = preview(&world, creature(), None).expect("a preview");
        assert_eq!(view.attacks, 1);
        assert!(!view.ranged);
        assert_eq!(view.critical_multiplier, 3);
        assert_eq!(view.threat_from, 18);
        assert!((5..=95).contains(&view.hit_percent), "{view:?}");
        agrees(&mut world, &view, attack(creature(), QueueMode::Replace));
    }
}

#[test]
fn the_preview_of_a_mode_agrees_with_its_resolved_rounds() {
    let (mut swings, mut views) = (Vec::new(), Vec::new());
    let m = tough();
    for seed in 100..400 {
        let mut world = use_common::load_with(&m, &use_common::spec(10, 10), seed);
        world.set_test_weapon(player(), sword());
        let plain = preview(&world, creature(), None).expect("plain");
        let feat = world.mode_feats(AttackMode::PowerAttack)[0];
        world.grant_test_feats(player(), &[feat]);
        let view = preview(&world, creature(), Some(AttackMode::PowerAttack)).expect("mode");
        assert_eq!(view.mode, Some(AttackMode::PowerAttack));
        assert_eq!(view.attack_bonus, plain.attack_bonus - 3);
        assert_eq!(view.damage.min, plain.damage.min + 5);
        assert_eq!(view.damage.max, plain.damage.max + 5);
        assert!(
            view.terms.iter().any(|t| t.kind == PreviewTermKind::Attack
                && t.source == Some(ModifierSource::AttackMode)
                && t.value == -3),
            "{:?}",
            view.terms
        );
        // A mode lasts one round, so each seed gives one attack.
        let mut swing = resolved(
            &world
                .step(&[cmd(
                    1,
                    CoreCommand::ModeAttack {
                        actor: player(),
                        target: creature(),
                        mode: AttackMode::PowerAttack,
                        queue: QueueMode::Replace,
                    },
                )])
                .0,
        );
        for _ in 0..ROUND_TICKS - 20 {
            if !swing.is_empty() {
                break;
            }
            swing = resolved(&world.step(&[]).0);
        }
        swings.extend(swing.into_iter().take(1));
        views.push(view);
    }
    assert!(views.windows(2).all(|w| w[0] == w[1]));
    check(&swings, &views[0]);
}

#[test]
fn the_terms_add_up_to_the_stated_bonus_and_defence_and_the_needed_roll() {
    let world = world_with_seed(1);
    let view = preview(&world, creature(), None).expect("a preview");
    let sum = |kind| {
        view.terms
            .iter()
            .filter(|t| t.kind == kind)
            .map(|t| t.value)
            .sum::<i32>()
    };
    assert_eq!(sum(PreviewTermKind::Attack), view.attack_bonus);
    assert_eq!(sum(PreviewTermKind::Defence), view.defence);
    assert!(
        view.terms
            .iter()
            .any(|t| t.source == Some(ModifierSource::DefenceBase))
    );
    // The lowest natural roll that hits: a 20 always does, a 1 never.
    let needed = i32::try_from(view.needed_roll).expect("small");
    assert!((2..=20).contains(&needed));
    assert!(needed + view.attack_bonus >= view.defence || needed == 20);
    assert!(needed == 2 || needed - 1 + view.attack_bonus < view.defence);
    assert_eq!(view.hit_percent, (21 - view.needed_roll) * 5);
    assert_eq!(view.miss_percent, 0);
    assert!(!view.assured && !view.deflected);
}

#[test]
fn a_ranged_weapon_uses_dexterity_and_a_mode_of_the_wrong_kind_is_refused() {
    let mut world = world_with_seed(1);
    let blaster = WeaponProfile {
        ranged: true,
        range_mm: 15_000,
        sides: 8,
        dice: 1,
        ..sword()
    };
    world.set_test_weapon(player(), blaster);
    let view = preview(&world, creature(), None).expect("a preview");
    assert!(view.ranged);
    assert_eq!(view.damage.min, 1);
    assert!(
        view.terms
            .iter()
            .any(|t| t.kind == PreviewTermKind::Attack
                && t.source == Some(ModifierSource::Dexterity))
    );
    assert!(
        !view
            .terms
            .iter()
            .any(|t| t.source == Some(ModifierSource::Strength))
    );
    // A melee mode with a blaster, even with the feat: unavailable.
    let feat = world.mode_feats(AttackMode::Flurry)[0];
    world.grant_test_feats(player(), &[feat]);
    assert_eq!(
        preview(&world, creature(), Some(AttackMode::Flurry)),
        Err(AttackPreviewRefusal::Attack(AttackRefusal::ModeUnavailable))
    );
    // And a mode the actor has no feat for.
    assert_eq!(
        preview(&world, creature(), Some(AttackMode::RapidShot)),
        Err(AttackPreviewRefusal::Attack(AttackRefusal::ModeUnavailable))
    );
}

#[test]
fn a_flurry_previews_one_more_attack_at_its_penalty() {
    let mut world = world_with_seed(1);
    let plain = preview(&world, creature(), None).expect("plain");
    let feat = world.mode_feats(AttackMode::Flurry)[0];
    world.grant_test_feats(player(), &[feat]);
    let view = preview(&world, creature(), Some(AttackMode::Flurry)).expect("flurry");
    assert_eq!(view.attacks, plain.attacks + 1);
    assert!(view.attack_bonus < plain.attack_bonus);
}

#[test]
fn a_target_that_cannot_be_attacked_is_a_refusal_not_a_panic() {
    let world = world_with_seed(1);
    assert_eq!(
        preview(&world, player(), None),
        Err(AttackPreviewRefusal::Attack(AttackRefusal::SelfTarget))
    );
    assert_eq!(
        preview(&world, door(), None),
        Err(AttackPreviewRefusal::Attack(AttackRefusal::NotACreature))
    );
    assert_eq!(
        preview(&world, EntityId::new(9_999, 0), None),
        Err(AttackPreviewRefusal::UnknownTarget)
    );
    let answers = world.query(&[Query::AttackPreview {
        actor: EntityId::new(9_999, 0),
        target: creature(),
        mode: None,
    }]);
    assert_eq!(
        answers,
        vec![QueryResult::AttackPreview(Err(
            AttackPreviewRefusal::UnknownActor
        ))]
    );
}

#[test]
fn a_dead_target_is_refused() {
    let mut m = module();
    for key in ["MaxHitPoints", "CurrentHitPoints", "HitPoints"] {
        m.set("syn_c.utc", key, Value::Short(1));
    }
    let mut world = load(&m);
    world.force_combat_rolls(&[19, 1, 6, 6, 6, 6, 6, 6]);
    world.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
    // Up to the death: the body is removed 3 s later (ADR-0025 am. 18).
    for _ in 0..2 * ROUND_TICKS {
        if world.is_dead(creature()) {
            break;
        }
        idle(&mut world, 1);
    }
    assert!(world.is_dead(creature()));
    assert_eq!(
        preview(&world, creature(), None),
        Err(AttackPreviewRefusal::Attack(AttackRefusal::Dead))
    );
}

/// The two queries leave the world and the next step exactly as they were.
#[test]
fn the_queries_change_neither_the_next_step_nor_the_world() {
    let run = |ask: bool| {
        let mut world = world_with_seed(7);
        world.set_test_weapon(player(), sword());
        let feat = world.mode_feats(AttackMode::PowerAttack)[0];
        world.grant_test_feats(player(), &[feat]);
        give(&mut world, 5, MEDPAC, 2);
        let mut log = Vec::new();
        let mut script = vec![vec![cmd(1, attack(creature(), QueueMode::Replace))]];
        script.extend((0..3 * ROUND_TICKS).map(|_| Vec::new()));
        for commands in script {
            if ask {
                let _ = preview(&world, creature(), None);
                let _ = preview(&world, creature(), Some(AttackMode::PowerAttack));
                let _ = preview(&world, player(), None);
                let _ = quickbar(&world);
                let _ = world.query(&[Query::CombatStatus]);
            }
            log.push(world.step(&commands));
        }
        (log, world.snapshot(), world.combat_draws())
    };
    let (quiet, quiet_snap, quiet_draws) = run(false);
    let (asked, asked_snap, asked_draws) = run(true);
    assert_eq!(quiet, asked, "events and snapshots, tick by tick");
    assert_eq!(quiet_snap, asked_snap);
    assert_eq!(quiet_draws, asked_draws, "no die was drawn");
}

// ---- the quickbar ---------------------------------------------------------------------

/// An item of `base_item` in the player's pack whose activation property
/// casts `spell` (none when `spell` is negative).
fn give(world: &mut World, base_item: i32, spell: i32, stack: u32) -> ItemId {
    let props = if spell >= 0 {
        vec![ItemProp {
            name: ACTIVATE,
            subtype: spell,
            uses_per_day: None,
            upgrade: None,
            ..Default::default()
        }]
    } else {
        Vec::new()
    };
    world
        .add_item(Item {
            template: None,
            tag: "SYN_QB".into(),
            base_item,
            stack_size: stack,
            charges: 0,
            plot: false,
            identified: true,
            stolen: false,
            droppable: true,
            non_equippable: false,
            properties: u32::from(spell >= 0),
            props,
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
fn the_quickbar_groups_by_base_item_and_counts_across_stacks() {
    let mut world = world_with_seed(1);
    assert_eq!(quickbar(&world), Vec::new(), "nothing held");
    let first_med = give(&mut world, 5, MEDPAC, 3);
    let _second_med = give(&mut world, 5, MEDPAC, 2);
    let nade = give(&mut world, 6, GRENADE, 4);
    let _plain = give(&mut world, 7, -1, 9);
    let _unknown_power = give(&mut world, 8, 99, 1);
    let bar = quickbar(&world);
    assert_eq!(
        bar,
        vec![
            QuickbarEntry {
                base_item: 5,
                power: MEDPAC,
                count: 5,
                item: first_med,
                hostile: false,
                thrown: false,
                healing: true,
                group: QuickGroup::Healing,
                self_only: false,
            },
            QuickbarEntry {
                base_item: 6,
                power: GRENADE,
                count: 4,
                item: nade,
                hostile: true,
                thrown: true,
                healing: false,
                group: QuickGroup::Grenades,
                self_only: false,
            },
        ]
    );
}

#[test]
fn the_quickbar_counts_drop_when_an_item_is_used() {
    let mut world = world_with_seed(1);
    let a = give(&mut world, 5, MEDPAC, 2);
    let b = give(&mut world, 5, MEDPAC, 1);
    let count = |w: &World| quickbar(w).first().map_or(0, |e| e.count);
    assert_eq!(count(&world), 3);
    for (i, expect) in [2u32, 1, 0].into_iter().enumerate() {
        let id = 10 + u64::try_from(i).expect("small");
        // The representative is the lowest id still held.
        let item = quickbar(&world).first().map_or(b, |e| e.item);
        assert!(item == a || item == b);
        let (outcome, _) = use_common::send(&mut world, id, use_common::use_item(item, player()));
        assert!(
            matches!(outcome, cotoroid_protocol::CommandOutcome::Accepted { .. }),
            "{outcome:?}"
        );
        use_common::run(&mut world, 3 * ROUND_TICKS);
        assert_eq!(count(&world), expect, "after use {}", i + 1);
    }
    assert!(quickbar(&world).is_empty(), "the last unit is gone");
}
