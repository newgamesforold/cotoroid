// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Maximum
//! hit points and Force points follow the effective ability modifiers on
//! every taken level, a level-up restores the hit points and adds the net
//! gain of the Force points, and a change of the Constitution modifier moves
//! the current hit points with the maximum. Synthetic tables (`alpha`: hit
//! die 10; `beta`: hit die 8, Force die 6); no game content.

use crate::combat_common;
use crate::scripts_common;

use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_core::{
    AbilityScores, EffectKind, LoadOptions, PlayerSpec, World, load_module_with_player,
};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{CommandOutcome, CoreCommand, CoreEvent, EffectDuration, LevelUpChoices};

use combat_common::{cmd, creature, module, outcome, player};
use scripts_common::{E, St, TestModule, call, d};

const TOUGHNESS: i32 = 84;
const MASTER_TOUGHNESS: i32 = 124;
const CON: i32 = 2;
const WIS: i32 = 4;

fn base() -> TestModule {
    let mut m = module();
    let mut cat = TwoDa::new(vec!["name".into(), "type".into()]);
    for i in 0..10 {
        cat.push_row(vec![Some(format!("n{i}")), Some("Number".into())]);
    }
    m.file("globalcat.2da", cat.to_binary().expect("2da"));
    m
}

fn give_xp(amount: i32) -> St {
    d(
        "GiveXPToCreature",
        vec![call("GetFirstPC", vec![]), E::I(amount)],
    )
}

/// A world with a player of `classes` and the six `scores` (str, dex, con,
/// int, wis, cha); `xp` experience given by the module-load script.
fn load(classes: &[&str], scores: [i32; 6], xp: i32) -> World {
    let mut m = base();
    if xp > 0 {
        m.script("syn_load", vec![give_xp(xp)]);
        m.on_module_load("syn_load");
    }
    let spec = PlayerSpec {
        classes: classes.iter().map(|c| c.parse().expect("class")).collect(),
        appearance: Some(0),
        abilities: Some(AbilityScores::from_array(scores)),
        ..PlayerSpec::default()
    };
    let mut world = load_module_with_player(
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
    .world;
    // The picks of level 1 are not what these tests measure.
    let mut sheet = world.sheet(player()).cloned().expect("sheet");
    sheet.progression.skills.clear();
    sheet.progression.skill_points = 0;
    sheet.progression.feat_picks = [0, 0];
    assert_eq!(world.restore_sheets([(player(), sheet)]), 0);
    for _ in 0..2 {
        world.step(&[]);
    }
    world
}

fn with_feats(world: &mut World, feats: &[i32]) {
    assert!(world.test_edit_sheet(player(), |s| s.progression.feats.extend_from_slice(feats)));
}

fn max_hp(world: &World) -> i32 {
    world.derived(player()).expect("derived").max_hit_points
}

fn max_fp(world: &World) -> i32 {
    world.derived(player()).expect("derived").max_force_points
}

fn current_hp(world: &World) -> i32 {
    world.sheet(player()).expect("sheet").hit_points
}

fn current_fp(world: &World) -> i32 {
    world.sheet(player()).expect("sheet").force_points
}

fn give(world: &mut World, kind: EffectKind) -> u64 {
    world
        .test_apply_effect(player(), kind, EffectDuration::Permanent, 0, None)
        .expect("kept")
}

fn level_up(world: &mut World, id: u64, choices: LevelUpChoices) -> Vec<CoreEvent> {
    let (events, _) = world.step(&[cmd(
        id,
        CoreCommand::LevelUp {
            actor: player(),
            choices,
        },
    )]);
    assert_eq!(
        outcome(&events, id),
        Some(CommandOutcome::Accepted { action: None })
    );
    events
}

// ---- the sum over the levels --------------------------------------------------

#[test]
fn a_scout_with_toughness_has_44_at_level_4() {
    // The spec's Scout 4, Constitution 14: 4 x (8 + 2) = 40, 44 with Toughness.
    let mut world = load(&["beta:4"], [10, 10, 14, 10, 10, 10], 0);
    assert_eq!(max_hp(&world), 40);
    with_feats(&mut world, &[TOUGHNESS]);
    assert_eq!(max_hp(&world), 44);
}

#[test]
fn the_shown_maxima_are_the_derived_ones_not_the_stored_base() {
    // The sheet stores 40; Toughness and Force Sensitive are added only when
    // the maximum is read. Every display (the status query the hit-point
    // bars and the party rows read) shows the derived figures.
    let mut world = load(&["beta:1"], [10, 10, 14, 10, 14, 12], 1000);
    level_up(&mut world, 1, LevelUpChoices::default());
    let (hp_without, fp_without) = (max_hp(&world), max_fp(&world));
    assert!(fp_without > 0, "beta has a Force die");
    let stored = world.sheet(player()).unwrap().max_hit_points;
    with_feats(&mut world, &[TOUGHNESS, FORCE_SENSITIVE]);
    // Toughness: 1 on each of 2 levels.
    assert_eq!(max_hp(&world), stored + 2);
    assert_eq!(world.sheet(player()).unwrap().max_hit_points, stored);
    let shown = world.max_vitality(player()).expect("a sheet");
    assert_eq!(shown, (hp_without + 2, fp_without + 40));
    let status = world.character_status_view(player()).expect("status");
    assert_eq!(status.max_hp, hp_without + 2);
}

#[test]
fn a_multiclass_player_sums_each_class_die() {
    // The spec's second example in the synthetic classes: beta 4 (8 + 2) and
    // alpha 2 (10 + 2) = 40 + 24 = 64; Toughness adds 1 on each of 6 levels.
    let mut world = load(&["beta:4", "alpha:2"], [10, 10, 14, 10, 10, 10], 0);
    assert_eq!(max_hp(&world), 64);
    with_feats(&mut world, &[TOUGHNESS]);
    assert_eq!(max_hp(&world), 70);
}

#[test]
fn master_toughness_is_two_a_level_and_improved_adds_nothing() {
    let mut world = load(&["beta:4"], [10, 10, 14, 10, 10, 10], 0);
    with_feats(&mut world, &[123]);
    assert_eq!(max_hp(&world), 40, "Improved Toughness gives no hit points");
    with_feats(&mut world, &[MASTER_TOUGHNESS]);
    assert_eq!(max_hp(&world), 48, "Master Toughness 2 x 4 levels");
}

#[test]
fn a_constitution_loss_lowers_every_level() {
    // A loss of 8 takes Constitution 14 to 6 (-2): 4 x (8 - 2). The floor of
    // 1 a level is pinned in the unit tests of `derived.rs`.
    let mut world = load(&["beta:4"], [10, 10, 14, 10, 10, 10], 0);
    give(
        &mut world,
        EffectKind::AbilityDecrease {
            ability: CON,
            amount: 8,
        },
    );
    assert_eq!(max_hp(&world), 24);
}

#[test]
fn another_creature_follows_the_modifier_times_its_dice() {
    // For a creature that is not the player the change is the modifier
    // times its dice (no per-level floor).
    let mut world = load(&["beta:1"], [10, 10, 14, 10, 10, 10], 0);
    assert!(world.test_edit_sheet(creature(), |s| {
        s.abilities = AbilityScores::from_array([10, 10, 10, 10, 10, 10]);
        s.max_hit_points = 30;
        s.hit_points = 30;
        assert!(s.add_class_levels(1, 3));
    }));
    let (stored, dice) = (30, 3);
    world.test_apply_effect(
        creature(),
        EffectKind::AbilityIncrease {
            ability: CON,
            amount: 4,
        },
        EffectDuration::Permanent,
        0,
        None,
    );
    let after = world.derived(creature()).expect("derived").max_hit_points;
    assert_eq!(after, stored + 2 * dice, "+4 Constitution is +2 a level");
}

// ---- nothing accumulated, the past levels follow ------------------------------

#[test]
fn a_constitution_effect_scales_every_level() {
    let mut world = load(&["beta:4"], [10, 10, 14, 10, 10, 10], 0);
    let id = give(
        &mut world,
        EffectKind::AbilityIncrease {
            ability: CON,
            amount: 4,
        },
    );
    assert_eq!(max_hp(&world), 40 + 4 * 2, "+2 modifier on 4 levels");
    world.test_remove_effect(player(), id);
    assert_eq!(max_hp(&world), 40);
}

#[test]
fn a_base_constitution_change_moves_every_past_level() {
    let mut world = load(&["beta:4"], [10, 10, 14, 10, 10, 10], 0);
    world.test_set_base_abilities(
        player(),
        AbilityScores::from_array([10, 10, 16, 10, 10, 10]),
    );
    assert_eq!(max_hp(&world), 44, "+1 modifier on 4 levels");
    assert_eq!(current_hp(&world), 44, "the current points move with it");
    // A change that keeps the modifier changes nothing.
    world.test_set_base_abilities(
        player(),
        AbilityScores::from_array([10, 10, 17, 10, 10, 10]),
    );
    assert_eq!(max_hp(&world), 44);
    // And down again.
    world.test_set_base_abilities(
        player(),
        AbilityScores::from_array([10, 10, 12, 10, 10, 10]),
    );
    assert_eq!(max_hp(&world), 36);
}

#[test]
fn the_ability_point_of_a_level_moves_the_levels_before_it() {
    // Level 4 (6000 XP) from level 3 with Constitution 15 (+2): the point
    // makes it 16 (+3). Before: 3 x 10 = 30. After: 4 x (8 + 3) = 44.
    let mut world = load(&["beta:3"], [10, 10, 15, 10, 10, 10], 6000);
    assert_eq!(max_hp(&world), 30);
    level_up(
        &mut world,
        1,
        LevelUpChoices {
            abilities: vec![(2, 1)],
            fill_automatic: true,
            ..LevelUpChoices::default()
        },
    );
    assert_eq!(world.sheet(player()).unwrap().hit_dice(), 4);
    assert_eq!(world.sheet(player()).unwrap().abilities.constitution, 16);
    assert_eq!(max_hp(&world), 44);
}

// ---- a level-up restores the hit points --------------------------------------

#[test]
fn committing_a_level_makes_the_current_hit_points_the_new_maximum() {
    let mut world = load(&["beta:1"], [10, 10, 12, 10, 10, 10], 1000);
    assert_eq!(max_hp(&world), 9);
    // Hurt: the points below the maximum are not kept by the level.
    assert!(world.test_edit_sheet(player(), |s| s.hit_points = 3));
    with_feats(&mut world, &[TOUGHNESS]);
    let events = level_up(&mut world, 1, LevelUpChoices::default());
    // Level 2: 2 x (8 + 1) + 2 Toughness.
    assert_eq!(max_hp(&world), 20);
    assert_eq!(current_hp(&world), 20);
    let gained = events.iter().find_map(|e| match e {
        CoreEvent::LevelGained {
            hit_points,
            max_hit_points,
            ..
        } => Some((*hit_points, *max_hit_points)),
        _ => None,
    });
    assert_eq!(gained, Some((20 - 10, 20)), "the maximum's own gain");
}

// ---- the Force points --------------------------------------------------------

#[test]
fn a_jedi_level_adds_the_force_die_and_both_modifiers() {
    // Beta: Force die 6. Wisdom 14 (+2), Charisma 12 (+1): 6 + 2 + 1 = 9.
    let mut world = load(&["beta:1"], [10, 10, 12, 10, 14, 12], 1000);
    level_up(&mut world, 1, LevelUpChoices::default());
    assert_eq!(world.sheet(player()).unwrap().max_force_points, 9);
    assert_eq!(max_fp(&world), 9);
    assert_eq!(current_fp(&world), 9);
}

#[test]
fn a_jedi_level_gives_at_least_one_force_point() {
    // Wisdom 3 (-4) and Charisma 3 (-4): 6 - 8 is below 1, so the stored
    // sheet keeps the one-point floor of a level; the derived maximum is
    // raised to the total of 2 levels (the level floor).
    let mut world = load(&["beta:1"], [10, 10, 12, 10, 3, 3], 1000);
    level_up(&mut world, 1, LevelUpChoices::default());
    assert_eq!(world.sheet(player()).unwrap().max_force_points, 1);
    assert_eq!(max_fp(&world), 2);
}

#[test]
fn a_class_without_a_force_die_gives_no_force_points() {
    // Alpha has no Force die (the droid case): the modifiers add nothing.
    let mut world = load(&["alpha:1"], [10, 10, 12, 10, 18, 18], 1000);
    level_up(&mut world, 1, LevelUpChoices::default());
    assert_eq!(max_fp(&world), 0);
    assert_eq!(current_fp(&world), 0);
}

#[test]
fn the_current_force_points_rise_by_the_net_gain_not_to_the_maximum() {
    let mut world = load(&["beta:1"], [10, 10, 12, 10, 14, 12], 1000);
    level_up(&mut world, 1, LevelUpChoices::default());
    assert_eq!((current_fp(&world), max_fp(&world)), (9, 9));
    // Spend 5, then take level 3 (3000 XP): the maximum rises by 9.
    assert!(world.test_edit_sheet(player(), |s| s.force_points = 4));
    assert!(world.test_edit_sheet(player(), |s| s.progression.experience = 3000));
    level_up(&mut world, 2, LevelUpChoices::default());
    assert_eq!(max_fp(&world), 18);
    assert_eq!(current_fp(&world), 4 + 9, "4 held plus the net gain of 9");
}

#[test]
fn an_effect_on_wisdom_and_charisma_scales_every_jedi_level() {
    // Two Jedi levels (6 + 2 + 1 each = 18); +4 Wisdom is +2 on each.
    let mut world = load(&["beta:2"], [10, 10, 12, 10, 14, 12], 0);
    // Creation gives no Force points: the stored maximum is what the levels
    // would have given.
    assert!(world.test_edit_sheet(player(), |s| s.max_force_points = 18));
    assert_eq!(max_fp(&world), 18);
    let id = give(
        &mut world,
        EffectKind::AbilityIncrease {
            ability: WIS,
            amount: 4,
        },
    );
    assert_eq!(max_fp(&world), 22);
    world.test_remove_effect(player(), id);
    assert_eq!(max_fp(&world), 18);
}

#[test]
fn a_base_charisma_change_moves_every_jedi_level() {
    let mut world = load(&["beta:3"], [10, 10, 12, 10, 14, 12], 0);
    assert!(world.test_edit_sheet(player(), |s| {
        s.max_force_points = 27;
        s.force_points = 27;
    }));
    world.test_set_base_abilities(
        player(),
        AbilityScores::from_array([10, 10, 12, 10, 14, 16]),
    );
    assert_eq!(max_fp(&world), 27 + 3 * 2, "Charisma +2 on 3 levels");
    assert_eq!(current_fp(&world), 33);
}

// ---- the current points follow a Constitution change ----------------

#[test]
fn a_constitution_effect_moves_the_current_hit_points_with_the_maximum() {
    let mut world = load(&["beta:4"], [10, 10, 14, 10, 10, 10], 0);
    assert!(world.test_edit_sheet(player(), |s| s.hit_points = 25));
    let id = give(
        &mut world,
        EffectKind::AbilityIncrease {
            ability: CON,
            amount: 4,
        },
    );
    assert_eq!((current_hp(&world), max_hp(&world)), (33, 48));
    world.test_remove_effect(player(), id);
    assert_eq!((current_hp(&world), max_hp(&world)), (25, 40));
}

#[test]
fn a_constitution_loss_that_takes_the_hit_points_to_zero_kills() {
    let mut world = load(&["beta:4"], [10, 10, 14, 10, 10, 10], 0);
    assert!(world.test_edit_sheet(player(), |s| s.hit_points = 6));
    // -4 Constitution is -2 a level, 8 in all.
    give(
        &mut world,
        EffectKind::AbilityDecrease {
            ability: CON,
            amount: 4,
        },
    );
    assert_eq!(current_hp(&world), 0);
    let events = world.test_take_events();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::Died { entity, .. } if *entity == player())),
        "the creature died"
    );
}

#[test]
fn minimum_health_protection_holds_it_at_one() {
    let mut world = load(&["beta:4"], [10, 10, 14, 10, 10, 10], 0);
    assert!(world.test_edit_sheet(player(), |s| {
        s.hit_points = 6;
        s.min_one_hp = true;
    }));
    give(
        &mut world,
        EffectKind::AbilityDecrease {
            ability: CON,
            amount: 4,
        },
    );
    assert_eq!(current_hp(&world), 1);
    let events = world.test_take_events();
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, CoreEvent::Died { entity, .. } if *entity == player())),
        "protected"
    );
}

#[test]
fn an_effect_on_another_ability_leaves_the_current_hit_points() {
    let mut world = load(&["beta:4"], [10, 10, 14, 10, 10, 10], 0);
    assert!(world.test_edit_sheet(player(), |s| s.hit_points = 25));
    give(
        &mut world,
        EffectKind::AbilityIncrease {
            ability: 0,
            amount: 4,
        },
    );
    assert_eq!((current_hp(&world), max_hp(&world)), (25, 40));
}

// ---- the loader stores the base ----------------------------------------------

fn template(fields: &[(&str, cotoroid_formats::gff::Value)]) -> cotoroid_formats::gff::Struct {
    use cotoroid_formats::gff::{Struct, Value};
    let mut s = Struct::new(0);
    let mut class = Struct::new(0);
    class.push("Class", Value::Int(1));
    class.push("ClassLevel", Value::Short(5));
    s.push("ClassList", Value::List(vec![class]));
    s.push("Con", Value::Byte(14));
    for (label, v) in fields {
        s.push(*label, v.clone());
    }
    s
}

#[test]
fn a_template_stores_the_base_and_the_base_modifier_not_the_feats() {
    use cotoroid_core::{CreatureSheet, SheetReport};
    use cotoroid_formats::gff::Value;
    // Written max 65 = 40 + 5 x (2 + 1 Toughness); the sheet keeps 40 + 5 x 2.
    let t = template(&[
        ("HitPoints", Value::Short(40)),
        ("MaxHitPoints", Value::Short(65)),
        ("CurrentHitPoints", Value::Short(40)),
    ]);
    let mut s = CreatureSheet::from_utc(Some(&t), None, &mut SheetReport::default());
    // Built as written (the kit digests this); settled when it enters a world.
    assert_eq!((s.hit_points, s.max_hit_points), (40, 65));
    s.settle_template_vitality(None);
    // A current value at the base is the full written maximum.
    assert_eq!((s.hit_points, s.max_hit_points), (65, 50));
    s.settle_template_vitality(None);
    assert_eq!((s.hit_points, s.max_hit_points), (65, 50), "once");
    // Without `HitPoints` the written maximum is what is kept.
    let t = template(&[("MaxHitPoints", Value::Short(65))]);
    let mut s = CreatureSheet::from_utc(Some(&t), None, &mut SheetReport::default());
    s.settle_template_vitality(None);
    assert_eq!((s.hit_points, s.max_hit_points), (65, 65));
}

/// `CurrentHitPoints` counts no bonus, as `HitPoints` does: a template
/// creature starts at `MaxHitPoints` less what its current value is below its
/// base, never above `MaxHitPoints` (KotOR.js `getHP`; ADR-0021 decision 2).
#[test]
fn a_template_current_value_counts_no_bonus() {
    use cotoroid_core::{CreatureSheet, SheetReport};
    use cotoroid_formats::gff::Value;
    let start = |cur: i16| {
        let t = template(&[
            ("HitPoints", Value::Short(72)),
            ("MaxHitPoints", Value::Short(108)),
            ("CurrentHitPoints", Value::Short(cur)),
        ]);
        let mut s = CreatureSheet::from_utc(Some(&t), None, &mut SheetReport::default());
        s.settle_template_vitality(None);
        s.hit_points
    };
    assert_eq!(start(72), 108, "at the base: full");
    assert_eq!(start(62), 98, "ten below the base: ten below full");
    assert_eq!(start(108), 108, "never above the written maximum");
    // Without `CurrentHitPoints` the creature starts full.
    let t = template(&[
        ("HitPoints", Value::Short(72)),
        ("MaxHitPoints", Value::Short(108)),
    ]);
    let mut s = CreatureSheet::from_utc(Some(&t), None, &mut SheetReport::default());
    s.settle_template_vitality(None);
    assert_eq!(s.hit_points, 108);
}

#[test]
fn a_spawned_template_with_a_feat_has_the_right_derived_max() {
    use cotoroid_formats::gff::Value;
    let mut m = base();
    m.set(
        "syn_c.utc",
        "ClassList",
        Value::List(vec![{
            let mut c = cotoroid_formats::gff::Struct::new(0);
            c.push("Class", Value::Int(1));
            c.push("ClassLevel", Value::Short(4));
            c
        }]),
    );
    m.set("syn_c.utc", "Con", Value::Byte(14));
    m.set("syn_c.utc", "HitPoints", Value::Short(40));
    m.set("syn_c.utc", "MaxHitPoints", Value::Short(200));
    m.set("syn_c.utc", "CurrentHitPoints", Value::Short(200));
    m.set(
        "syn_c.utc",
        "FeatList",
        Value::List(vec![{
            let mut f = cotoroid_formats::gff::Struct::new(0);
            f.push("Feat", Value::Word(84));
            f
        }]),
    );
    let world = combat_common::load(&m, 0);
    let sheet = world.sheet(creature()).expect("sheet");
    let (dice, con) = (sheet.hit_dice(), sheet.abilities.constitution_modifier());
    assert!(dice > 0);
    assert_eq!(sheet.max_hit_points, 40 + dice * con, "base and Con only");
    assert!(sheet.template_hit_points.is_none());
    // Toughness is added once, by the derived view.
    let derived = world.derived(creature()).expect("derived").max_hit_points;
    assert_eq!(derived, 40 + dice * con + dice);
    assert_eq!(sheet.hit_points, derived, "full: the derived maximum");
}

// ---- Force Sensitive and the templates ------------------------------

const FORCE_SENSITIVE: i32 = 116;

#[test]
fn force_sensitive_adds_forty_when_the_maximum_is_read() {
    let mut world = load(&["beta:1"], [10, 10, 12, 10, 14, 12], 1000);
    level_up(&mut world, 1, LevelUpChoices::default());
    let (read, stored) = (
        max_fp(&world),
        world.sheet(player()).unwrap().max_force_points,
    );
    with_feats(&mut world, &[FORCE_SENSITIVE]);
    assert_eq!(max_fp(&world), read + 40);
    assert_eq!(world.sheet(player()).unwrap().max_force_points, stored);
}

#[test]
fn restoring_force_reaches_the_forty_of_force_sensitive() {
    let mut world = load(&["beta:1"], [10, 10, 12, 10, 14, 12], 1000);
    level_up(&mut world, 1, LevelUpChoices::default());
    with_feats(&mut world, &[FORCE_SENSITIVE]);
    world.test_apply_effect(
        player(),
        EffectKind::HealForcePoints { amount: 1000 },
        EffectDuration::Instant,
        0,
        None,
    );
    assert_eq!(current_fp(&world), max_fp(&world));
    assert!(max_fp(&world) >= 40);
}

fn settled(
    fields: &[(&str, cotoroid_formats::gff::Value)],
    class: i32,
    wis: i32,
    cha: i32,
) -> (i32, i32) {
    let world = load(&["beta:1"], [10, 10, 10, 10, 10, 10], 0);
    let t = template(fields);
    use cotoroid_core::{CreatureSheet, SheetReport};
    let mut s = CreatureSheet::from_utc(Some(&t), None, &mut SheetReport::default());
    s.classes.clear();
    assert!(s.add_class_levels(class, 3));
    s.abilities = AbilityScores::from_array([10, 10, 10, 10, wis, cha]);
    s.settle_template_vitality(world.rules());
    (s.force_points, s.max_force_points)
}

#[test]
fn a_templates_force_points_gain_both_modifiers_when_placed() {
    use cotoroid_formats::gff::Value;
    let f = [
        ("ForcePoints", Value::Short(18)),
        ("CurrentForce", Value::Short(18)),
    ];
    // Wisdom +1, Charisma +2, three levels of the Force class.
    assert_eq!(settled(&f, 1, 12, 15), (27, 27));
    // Never below the total level.
    assert_eq!(settled(&f, 1, 3, 3), (3, 3));
    // A template written with no points still gets the modifiers.
    let none = [("ForcePoints", Value::Short(0))];
    assert_eq!(settled(&none, 1, 12, 15), (9, 9));
    // A class without a Force die has none.
    assert_eq!(settled(&f, 0, 12, 15), (0, 0));
}

/// The Force points of the module's creature when it is placed by the GIT,
/// with `class` for three levels.
fn placed_force(class: i32, wis: u8, cha: u8) -> (i32, i32) {
    use cotoroid_formats::gff::Value;
    let mut m = base();
    m.set(
        "syn_c.utc",
        "ClassList",
        Value::List(vec![{
            let mut c = cotoroid_formats::gff::Struct::new(0);
            c.push("Class", Value::Int(class));
            c.push("ClassLevel", Value::Short(3));
            c
        }]),
    );
    m.set("syn_c.utc", "Wis", Value::Byte(wis));
    m.set("syn_c.utc", "Cha", Value::Byte(cha));
    m.set("syn_c.utc", "ForcePoints", Value::Short(18));
    m.set("syn_c.utc", "CurrentForce", Value::Short(18));
    let world = combat_common::load(&m, 0);
    let sheet = world.sheet(creature()).expect("sheet");
    assert!(sheet.template_force_points.is_none(), "settled once placed");
    (sheet.force_points, sheet.max_force_points)
}

#[test]
fn a_creature_placed_by_the_git_has_its_force_points_settled() {
    // Wisdom +1, Charisma +2 on three levels of the Force class: 18 + 9.
    assert_eq!(placed_force(1, 12, 15), (27, 27));
    // Never below the total level.
    assert_eq!(placed_force(1, 3, 3), (3, 3));
}

#[test]
fn a_creature_placed_by_the_git_with_no_force_class_has_none() {
    assert_eq!(placed_force(0, 12, 15), (0, 0));
}

#[test]
fn settling_without_the_rules_keeps_the_force_points_for_later() {
    use cotoroid_core::{CreatureSheet, SheetReport};
    use cotoroid_formats::gff::Value;
    let world = load(&["beta:1"], [10, 10, 10, 10, 10, 10], 0);
    let t = template(&[("ForcePoints", Value::Short(18))]);
    let mut s = CreatureSheet::from_utc(Some(&t), None, &mut SheetReport::default());
    s.classes.clear();
    assert!(s.add_class_levels(0, 3));
    s.settle_template_vitality(None);
    assert_eq!(s.template_force_points, Some(18), "kept with no rules");
    s.settle_template_vitality(world.rules());
    assert_eq!(s.max_force_points, 0, "settled once the rules are there");
    assert!(s.template_force_points.is_none());
}
