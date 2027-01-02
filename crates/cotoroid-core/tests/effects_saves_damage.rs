// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Saving throws without a natural rule, the
//! droid's immunity to mind-affecting saves, the immune result in
//! `GetReflexAdjustedDamage`, the passive feats,
//! the damage resistance of Toughness in the damage order and
//! the single concealment chance. Synthetic tables and module; no game
//! content.

use crate::combat_common;
use crate::interact_common;
use crate::items_common;
use crate::scripts_common;

use cotoroid_core::items::slots;
use cotoroid_core::{EffectKind, World};
use cotoroid_formats::gff::{Struct, Value};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{EffectDuration, SaveKind, SaveResult};
use cotoroid_resources::GameId;

use combat_common::{creature, hp, load, module, player};
use scripts_common::TestModule;

const MIND_AFFECTING: i32 = 10;
const FEAR: i32 = 12;
const UNIVERSAL: i32 = 8;
const DROID: i32 = 5;

fn feat_entry(n: u16) -> Struct {
    let mut s = Struct::new(0);
    s.push("Feat", Value::Word(n));
    s
}

fn with_feats(rows: &[u16]) -> World {
    let mut m = module();
    m.set(
        "syn_c.utc",
        "FeatList",
        Value::List(rows.iter().map(|r| feat_entry(*r)).collect()),
    );
    load(&m, 0)
}

fn give(world: &mut World, id: cotoroid_protocol::EntityId, kind: EffectKind) {
    world.test_apply_effect(id, kind, EffectDuration::Permanent, 0, None);
}

fn make_droid(world: &mut World, id: cotoroid_protocol::EntityId) {
    let mut sheet = world.sheet(id).expect("sheet").clone();
    sheet.race = DROID;
    assert_eq!(world.restore_sheets([(id, sheet)]), 0);
}

/// The save bonus (the sum of the parts) of `id` against no type.
fn save_bonus(world: &World, id: cotoroid_protocol::EntityId, save: SaveKind) -> i32 {
    world
        .save_modifiers(id, save, 0)
        .expect("modifiers")
        .iter()
        .map(|m| m.value)
        .sum()
}

#[test]
fn a_natural_one_can_succeed() {
    let mut world = load(&module(), 0);
    let bonus = save_bonus(&world, creature(), SaveKind::Fortitude);
    world.force_combat_rolls(&[1]);
    // 1 + bonus reaches bonus + 1 exactly.
    let result = world.saving_throw(creature(), SaveKind::Fortitude, bonus + 1, 0);
    assert_eq!(result, Some(SaveResult::Succeeded));
    assert_eq!(world.combat_draws(), 1);
}

#[test]
fn a_natural_twenty_can_fail() {
    let mut world = load(&module(), 0);
    let bonus = save_bonus(&world, creature(), SaveKind::Will);
    world.force_combat_rolls(&[20]);
    let result = world.saving_throw(creature(), SaveKind::Will, bonus + 21, 0);
    assert_eq!(result, Some(SaveResult::Failed));
    assert_eq!(world.combat_draws(), 1);
}

#[test]
fn the_total_decides_at_the_difficulty() {
    let mut world = load(&module(), 0);
    let bonus = save_bonus(&world, creature(), SaveKind::Reflex);
    world.force_combat_rolls(&[10, 10]);
    assert_eq!(
        world.saving_throw(creature(), SaveKind::Reflex, 10 + bonus, 0),
        Some(SaveResult::Succeeded),
        "equal succeeds"
    );
    assert_eq!(
        world.saving_throw(creature(), SaveKind::Reflex, 11 + bonus, 0),
        Some(SaveResult::Failed),
        "one below fails"
    );
}

#[test]
fn a_droid_is_immune_to_a_mind_affecting_save_without_a_roll() {
    let mut world = load(&module(), 0);
    make_droid(&mut world, creature());
    world.force_combat_rolls(&[10, 10]);
    let before = world.combat_draws();
    assert_eq!(
        world.saving_throw(creature(), SaveKind::Will, 99, MIND_AFFECTING),
        Some(SaveResult::Immune)
    );
    assert_eq!(world.combat_draws(), before, "no roll");
    // Another save type rolls as for anyone.
    let r = world.saving_throw(creature(), SaveKind::Will, 99, FEAR);
    assert_eq!(r, Some(SaveResult::Failed));
    assert_eq!(world.combat_draws(), before + 1);
    // So does a creature that is not a droid.
    let r = world.saving_throw(player(), SaveKind::Will, 99, MIND_AFFECTING);
    assert_eq!(r, Some(SaveResult::Failed));
    assert_eq!(world.combat_draws(), before + 2);
}

#[test]
fn an_immune_result_halves_reflex_adjusted_damage() {
    let mut world = load(&module(), 0);
    make_droid(&mut world, creature());
    world.force_combat_rolls(&[1]);
    let before = world.combat_draws();
    assert_eq!(
        world.reflex_adjusted_damage(21, creature(), 99, MIND_AFFECTING),
        10,
        "immune halves, rounded down"
    );
    assert_eq!(world.combat_draws(), before);
    // A failure keeps all of it, a success halves it.
    world.force_combat_rolls(&[1, 20]);
    let bonus = save_bonus(&world, creature(), SaveKind::Reflex);
    assert_eq!(
        world.reflex_adjusted_damage(21, creature(), 50 + bonus, 0),
        21
    );
    assert_eq!(world.reflex_adjusted_damage(21, creature(), bonus, 0), 10);
}

#[test]
fn the_conditioning_chain_gives_the_highest_rank_to_all_saves() {
    let plain = with_feats(&[]);
    let base = |w: &World| {
        [SaveKind::Fortitude, SaveKind::Reflex, SaveKind::Will]
            .map(|s| save_bonus(w, creature(), s))
    };
    let b0 = base(&plain);
    for (rows, rank) in [
        (vec![13u16], 1),
        (vec![21], 2),
        (vec![13, 21], 2),
        (vec![13, 21, 22], 3),
        (vec![22], 3),
    ] {
        let b = base(&with_feats(&rows));
        for i in 0..3 {
            assert_eq!(b[i] - b0[i], rank, "feats {rows:?}, save {i}");
        }
    }
}

#[test]
fn the_jedi_defense_feats_give_no_save_bonus() {
    let b0 = save_bonus(&with_feats(&[]), creature(), SaveKind::Will);
    let w = with_feats(&[55, 1, 24]);
    assert_eq!(save_bonus(&w, creature(), SaveKind::Will), b0);
    assert_eq!(
        save_bonus(&w, creature(), SaveKind::Fortitude),
        save_bonus(&with_feats(&[]), creature(), SaveKind::Fortitude)
    );
    assert!(w.passive_feats(creature()).is_empty());
}

#[test]
fn a_specific_save_feat_gives_two_to_its_own_save() {
    use cotoroid_core::effects::rules::{Passive, passive_save_bonuses};
    use cotoroid_rules::{Bonus, SaveSelector};
    // No K1 row is one; the rule is pinned on the helper.
    let b = passive_save_bonuses(&[
        Passive::Save(SaveSelector::Reflex),
        Passive::Conditioning(2),
    ]);
    assert!(b.contains(&Bonus::Save {
        save: SaveSelector::Reflex,
        save_type: 0,
        value: 2
    }));
    assert!(b.contains(&Bonus::Save {
        save: SaveSelector::All,
        save_type: 0,
        value: 2
    }));
}

/// The effect part of `id`'s Will save against `save_type`.
fn will_effect_part(world: &World, id: cotoroid_protocol::EntityId, save_type: i32) -> i32 {
    world
        .save_modifiers(id, SaveKind::Will, save_type)
        .expect("modifiers")
        .iter()
        .filter(|m| m.source == cotoroid_protocol::ModifierSource::Effect)
        .map(|m| m.value)
        .sum()
}

fn save_effect(value: i32, save_type: i32, decrease: bool) -> EffectKind {
    // SAVING_THROW_WILL is 3 in the routine's numbering.
    let (save, amount) = (3, value);
    if decrease {
        EffectKind::SaveDecrease {
            save,
            amount,
            save_type,
        }
    } else {
        EffectKind::SaveIncrease {
            save,
            amount,
            save_type,
        }
    }
}

#[test]
fn the_net_save_effect_with_typed_bonuses_is_clamped() {
    // Untyped -30 and typed +30 net to 0, not the clamped -20 plus +30.
    let mut world = load(&module(), 0);
    give(&mut world, creature(), save_effect(30, 0, true));
    give(&mut world, creature(), save_effect(30, FEAR, false));
    assert_eq!(will_effect_part(&world, creature(), FEAR), 0);
    assert_eq!(will_effect_part(&world, creature(), 0), -20);
}

#[test]
fn a_lone_typed_save_bonus_is_capped() {
    let mut world = load(&module(), 0);
    give(&mut world, creature(), save_effect(25, FEAR, false));
    assert_eq!(will_effect_part(&world, creature(), FEAR), 20);
    assert_eq!(will_effect_part(&world, creature(), MIND_AFFECTING), 0);
}

fn hp_gain(rows: &[u16]) -> (i32, i32) {
    let plain = with_feats(&[]);
    let w = with_feats(rows);
    let dice = w.sheet(creature()).expect("sheet").hit_dice();
    let gain = w.derived(creature()).unwrap().max_hit_points
        - plain.derived(creature()).unwrap().max_hit_points;
    (gain, dice)
}

#[test]
fn toughness_chain_hit_points_per_level() {
    let (g, dice) = hp_gain(&[84]);
    assert_eq!(g, dice, "Toughness +1 a level");
    assert_eq!(hp_gain(&[124]).0, 2 * dice, "Master alone is +2 in all");
    assert_eq!(hp_gain(&[84, 123, 124]).0, 2 * dice, "the whole chain +2");
    assert_eq!(hp_gain(&[84, 124]).0, 2 * dice);
    assert_eq!(hp_gain(&[123]).0, 0, "Improved gives no hit points");
}

#[test]
fn wookiee_endurance_adds_two_a_level_to_toughness() {
    let (g, dice) = hp_gain(&[95]);
    assert_eq!(g, 2 * dice);
    assert_eq!(hp_gain(&[95, 84]).0, 3 * dice);
    assert_eq!(hp_gain(&[95, 124]).0, 4 * dice);
}

fn universal_hit(world: &mut World, amount: i32) -> i32 {
    let before = hp(world, creature());
    world.test_apply_effect(
        creature(),
        EffectKind::Damage {
            amount,
            damage_type: UNIVERSAL,
            power: 0,
        },
        EffectDuration::Instant,
        0,
        None,
    );
    before - hp(world, creature())
}

#[test]
fn improved_and_master_toughness_take_two_off_a_hit() {
    assert_eq!(universal_hit(&mut with_feats(&[]), 10), 10);
    assert_eq!(universal_hit(&mut with_feats(&[84]), 10), 10, "Toughness");
    assert_eq!(universal_hit(&mut with_feats(&[123]), 10), 8, "Improved");
    assert_eq!(universal_hit(&mut with_feats(&[124]), 10), 8, "Master");
    assert_eq!(
        universal_hit(&mut with_feats(&[123, 124]), 10),
        8,
        "two points, not four"
    );
    assert_eq!(
        universal_hit(&mut with_feats(&[123]), 2),
        0,
        "never below 0"
    );
}

#[test]
fn the_toughness_resistance_follows_the_immunity_and_adds_to_effect_resistance() {
    // Immunity first: 50 per cent of 10 is 5, then 2 off: 3 taken.
    let mut w = with_feats(&[123]);
    give(
        &mut w,
        creature(),
        EffectKind::DamageImmunityIncrease {
            damage_type: UNIVERSAL,
            percent: 50,
        },
    );
    assert_eq!(universal_hit(&mut w, 10), 3);
    // An effect resistance of 3 and the feat's 2: 10 - 3 - 2.
    let mut w = with_feats(&[123]);
    give(
        &mut w,
        creature(),
        EffectKind::DamageResistance {
            damage_type: UNIVERSAL,
            amount: 3,
            limit: 0,
            absorbed: 0,
        },
    );
    assert_eq!(universal_hit(&mut w, 10), 5);
}

#[test]
fn minimum_health_protection_keeps_one_vitality() {
    let mut world = with_feats(&[]);
    let mut sheet = world.sheet(creature()).expect("sheet").clone();
    sheet.min_one_hp = true;
    assert_eq!(world.restore_sheets([(creature(), sheet)]), 0);
    let _ = universal_hit(&mut world, 500);
    assert_eq!(hp(&world, creature()), 1);
}

fn skills_of(rows: &[u16]) -> Vec<i32> {
    with_feats(rows)
        .derived(creature())
        .unwrap()
        .values
        .skills
        .to_vec()
}

#[test]
fn skill_feats_add_one_two_or_three_to_their_group() {
    let plain = skills_of(&[]);
    assert!(plain.len() >= 3);
    // Gear Head covers Computer Use (skill 0) and Repair (row 2 in the
    // synthetic declarations, 5 in K1). The synthetic skills table has three
    // rows, so the Caution and Empathy groups (declared at rows beyond it)
    // are checked for staying out of these only.
    for (rows, skill, rank) in [
        (vec![12u16], 0usize, 1),
        (vec![119], 0, 2),
        (vec![12, 119, 120], 0, 3),
        (vec![120], 2, 3),
    ] {
        let s = skills_of(&rows);
        assert_eq!(s[skill] - plain[skill], rank, "feats {rows:?}");
    }
    assert_eq!(skills_of(&[7, 117, 118, 10, 121, 122]), plain);
}

fn dueling_world(feats: &[u16], sword_wield: &str) -> World {
    // The synthetic sword and the great sword: add a `weaponwield` column.
    let source = TwoDa::parse(&items_common::baseitems()).unwrap();
    let mut cols: Vec<String> = Vec::new();
    for name in [
        "label",
        "equipableslots",
        "stacking",
        "rangedweapon",
        "numdice",
        "dietoroll",
        "critthreat",
        "crithitmult",
        "weapontype",
    ] {
        cols.push(name.to_owned());
    }
    cols.push("weaponwield".to_owned());
    let mut t = TwoDa::new(cols);
    for row in 0..source.row_count() {
        let mut cells: Vec<Option<String>> = (0..source.column_count())
            .map(|c| source.cell(row, c).map(str::to_owned))
            .collect();
        // The sword has the wield given, the rest none.
        cells.push(match row {
            0 => Some(sword_wield.to_owned()),
            _ => None,
        });
        t.push_row(cells);
    }
    let mut m: TestModule = items_common::items_module();
    m.file("baseitems.2da", t.to_binary().unwrap());
    m.set(
        "syn_c.utc",
        "FeatList",
        Value::List(feats.iter().map(|r| feat_entry(*r)).collect()),
    );
    interact_common::load(&m)
}

fn item_of(w: &World, base: i32) -> cotoroid_core::items::ItemId {
    *w.inventory_of(creature())
        .iter()
        .find(|i| w.item(**i).is_some_and(|it| it.base_item == base))
        .expect("item")
}

#[test]
fn dueling_needs_one_one_handed_weapon_and_an_empty_off_hand() {
    let mut w = dueling_world(&[113, 114], "2");
    assert_eq!(w.dueling_rank(creature()), 0, "no weapon");
    let sword = item_of(&w, items_common::SWORD);
    w.equip_item(creature(), sword, slots::RIGHT_WEAPON)
        .unwrap();
    assert_eq!(w.dueling_rank(creature()), 2, "a sword alone: rank 2");
    let plain = dueling_world(&[], "2");
    let mut plain = plain;
    let sword = item_of(&plain, items_common::SWORD);
    plain
        .equip_item(creature(), sword, slots::RIGHT_WEAPON)
        .unwrap();
    assert_eq!(plain.dueling_rank(creature()), 0, "no feat");
    // The defence rises with the rank, the attack comes through the feat
    // bonuses when the rules tables are loaded.
    let dodge = |w: &World| w.derived(creature()).unwrap().values.defence.total();
    assert_eq!(dodge(&w) - dodge(&plain), 2);
    // A double weapon is not one-handed.
    let mut w = dueling_world(&[113], "3");
    let great = item_of(&w, items_common::SWORD);
    w.equip_item(creature(), great, slots::RIGHT_WEAPON)
        .unwrap();
    assert_eq!(w.dueling_rank(creature()), 0);
}

#[test]
fn one_chance_is_the_higher_of_miss_chance_and_concealment() {
    let mut world = load(&module(), 0);
    give(&mut world, player(), EffectKind::MissChance { percent: 40 });
    give(
        &mut world,
        creature(),
        EffectKind::Concealment { percent: 30 },
    );
    let fx = world.attack_effects(player(), creature(), false);
    assert_eq!(fx.miss_percent, 40, "the higher, not combined");
    give(
        &mut world,
        creature(),
        EffectKind::Concealment { percent: 60 },
    );
    assert_eq!(
        world
            .attack_effects(player(), creature(), false)
            .miss_percent,
        60
    );
}

#[test]
fn an_unseen_target_floors_the_concealment_at_fifty() {
    let mut world = load(&module(), 0);
    give(
        &mut world,
        creature(),
        EffectKind::Concealment { percent: 20 },
    );
    give(
        &mut world,
        creature(),
        EffectKind::Invisibility { invisibility: 1 },
    );
    assert_eq!(
        world
            .attack_effects(player(), creature(), false)
            .miss_percent,
        50
    );
    give(
        &mut world,
        creature(),
        EffectKind::Concealment { percent: 70 },
    );
    assert_eq!(
        world
            .attack_effects(player(), creature(), false)
            .miss_percent,
        70,
        "higher concealment stays"
    );
    // See Invisible negates the floor.
    let mut world = load(&module(), 0);
    give(
        &mut world,
        creature(),
        EffectKind::Concealment { percent: 20 },
    );
    give(
        &mut world,
        creature(),
        EffectKind::Invisibility { invisibility: 1 },
    );
    give(&mut world, player(), EffectKind::SeeInvisible);
    assert_eq!(
        world
            .attack_effects(player(), creature(), false)
            .miss_percent,
        20
    );
    // So does True Seeing.
    let mut world = load(&module(), 0);
    give(
        &mut world,
        creature(),
        EffectKind::Invisibility { invisibility: 1 },
    );
    give(&mut world, player(), EffectKind::TrueSeeing);
    assert_eq!(
        world
            .attack_effects(player(), creature(), false)
            .miss_percent,
        0
    );
}

#[test]
fn a_confused_attacker_gets_no_miss_chance_here() {
    // The confused state holds the creature elsewhere; the attack chance has
    // no confused term.
    let mut world = load(&module(), 0);
    give(&mut world, player(), EffectKind::Confused);
    assert_eq!(
        world
            .attack_effects(player(), creature(), false)
            .miss_percent,
        0
    );
}

#[test]
fn wookiee_endurance_resists_two_per_component() {
    assert_eq!(universal_hit(&mut with_feats(&[95]), 10), 8);
    assert_eq!(
        universal_hit(&mut with_feats(&[95, 123]), 10),
        6,
        "each feat subtracts 2"
    );
    assert_eq!(universal_hit(&mut with_feats(&[95]), 1), 0, "never below 0");
}

// ---- KotOR II ---------------------------------------------------------------

fn second_game(rows: &[u16]) -> World {
    let mut w = with_feats(rows);
    w.set_game_for_test(GameId::K2);
    w
}

#[test]
fn kotor_two_evasion_takes_nothing_on_a_passed_reflex_save() {
    let damage = |w: &mut World, roll: u32| {
        let dc = 10 + save_bonus(w, creature(), SaveKind::Reflex);
        w.force_combat_rolls(&[roll]);
        w.reflex_adjusted_damage(21, creature(), dc, 0)
    };
    let mut evader = second_game(&[125]);
    assert_eq!(damage(&mut evader, 10), 0, "passed");
    assert_eq!(damage(&mut evader, 9), 21, "failed: all of it");
    assert_eq!(damage(&mut second_game(&[]), 10), 10, "without the feat");
    assert_eq!(damage(&mut with_feats(&[125]), 10), 10, "KotOR I halves");
    // An immune result counts as passed.
    make_droid(&mut evader, creature());
    assert_eq!(
        evader.reflex_adjusted_damage(21, creature(), 99, MIND_AFFECTING),
        0
    );
}

#[test]
fn kotor_two_survival_raises_the_saves_below_half_vitality() {
    let bonus = |w: &mut World, current: i32| {
        let max = w.derived(creature()).unwrap().max_hit_points;
        assert_eq!(max, 20, "the fixture's maximum");
        assert!(w.test_edit_sheet(creature(), |s| s.hit_points = current));
        will_effect_part(w, creature(), FEAR)
    };
    let mut w = second_game(&[199]);
    // Of 20: from half up nothing, then 1 more for each further tenth lost.
    let got: Vec<i32> = [20, 10, 9, 8, 7, 5, 3, 1]
        .iter()
        .map(|c| bonus(&mut w, *c))
        .collect();
    assert_eq!(got, [0, 0, 1, 1, 2, 3, 4, 5]);
    assert_eq!(bonus(&mut second_game(&[]), 1), 0, "without the feat");
    assert_eq!(
        bonus(&mut with_feats(&[199]), 1),
        0,
        "KotOR I has no such feat"
    );
}

#[test]
fn kotor_two_wookiee_toughness_takes_the_highest_tier_held() {
    let dice = with_feats(&[]).sheet(creature()).unwrap().hit_dice();
    let base = second_game(&[]).derived(creature()).unwrap().max_hit_points;
    for (rows, per_level) in [
        (vec![95u16], 2),
        (vec![95, 224], 3),
        (vec![95, 224, 225], 4),
        (vec![84, 225], 5),
        (vec![124, 225], 6),
    ] {
        let max = second_game(&rows)
            .derived(creature())
            .unwrap()
            .max_hit_points;
        assert_eq!(max - base, per_level * dice, "{rows:?}");
    }
    // Damage: 2; 5 and 5 per cent of the rest; 8 and 10 per cent of it.
    let taken = |rows: &[u16], amount: i32| {
        let mut w = second_game(rows);
        assert!(w.test_edit_sheet(creature(), |s| {
            s.hit_points = 500;
            s.max_hit_points = 500;
        }));
        universal_hit(&mut w, amount)
    };
    assert_eq!(taken(&[95], 60), 58);
    assert_eq!(taken(&[95, 224], 60), 60 - 5 - 2);
    assert_eq!(taken(&[95, 224, 225], 60), 60 - 8 - 5);
    // After the 2 points of Improved Toughness: 18, less 8 and 1.
    assert_eq!(taken(&[123, 225], 20), 9);
    assert_eq!(taken(&[225], 6), 0, "never below 0");
    // The rows mean nothing in KotOR I.
    assert_eq!(hp_gain(&[225]).0, 0);
    assert_eq!(universal_hit(&mut with_feats(&[225]), 10), 10);
}

/// A hit of several damage types loses the feats' points once, the first
/// type first.
#[test]
fn the_damage_feats_come_off_a_hit_once_whatever_its_types() {
    let (blaster, ion) = (4096, 8192);
    for w in [with_feats(&[124]), second_game(&[124])] {
        let plan = w.mitigation_plan(creature(), &[(10, blaster), (6, ion)], 0);
        assert_eq!(plan.out, [8, 6]);
        let plan = w.mitigation_plan(creature(), &[(1, blaster), (6, ion)], 0);
        assert_eq!(plan.out, [0, 5]);
    }
}

#[test]
fn kotor_two_pain_feats_take_a_share_before_toughness_and_resistance() {
    let taken = |rows: &[u16], amount: i32| universal_hit_big(&mut second_game(rows), amount);
    for (rows, left) in [
        (vec![169u16], 57),
        (vec![169, 170], 54),
        (vec![169, 170, 171], 51),
        (vec![150], 57),
        (vec![150, 151, 152], 51),
        // The two lines do not add up.
        (vec![152, 171], 51),
        // 60 less 9, then a tenth, outside the party too.
        (vec![171, 124], 46),
    ] {
        assert_eq!(taken(&rows, 60), left, "{rows:?}");
    }
    assert_eq!(taken(&[169], 19), 19, "the share is rounded down");
    // The resistance comes last: 40 less 6 and 3 and then 20.
    let mut w = second_game(&[171, 124]);
    give(
        &mut w,
        creature(),
        EffectKind::DamageResistance {
            damage_type: UNIVERSAL,
            amount: 20,
            limit: 0,
            absorbed: 0,
        },
    );
    assert_eq!(universal_hit_big(&mut w, 40), 11);
    // The rows mean nothing in KotOR I.
    assert_eq!(universal_hit_big(&mut with_feats(&[171, 152]), 60), 60);
}

/// Toughness takes a tenth of the weapon's own damage, at least 2 points, off a
/// hit in KotOR II, whoever is hit; the share follows the cut of the pain feats.
#[test]
fn toughness_takes_a_tenth_of_the_weapons_own_damage_in_kotor_two() {
    use cotoroid_core::effects::rules::{DamageFeats, Passive, passive_damage_resistance};
    let feats = |cut_percent, toughness_percent| DamageFeats {
        passives: vec![Passive::ImprovedToughness, Passive::MasterToughness],
        cut_percent,
        toughness_percent,
    };
    let left = |f: &DamageFeats, hit: i64| hit - passive_damage_resistance(f, hit, hit);
    assert_eq!(left(&feats(0, 10), 12), 10);
    assert_eq!(left(&feats(0, 10), 70), 63);
    assert_eq!(left(&feats(0, 0), 70), 68);
    assert_eq!(left(&feats(5, 10), 36), 32);
    assert_eq!(left(&feats(15, 10), 74), 57);
    assert_eq!(left(&feats(15, 10), 115), 89);
    // Damage of other types does not count for the tenth, but for the cut.
    assert_eq!(passive_damage_resistance(&feats(0, 10), 62, 39), 3);
    assert_eq!(passive_damage_resistance(&feats(0, 10), 62, 9), 2);
    assert_eq!(passive_damage_resistance(&feats(0, 10), 41, 27), 2);
    assert_eq!(passive_damage_resistance(&feats(0, 10), 47, 31), 3);
    assert_eq!(passive_damage_resistance(&feats(10, 10), 60, 30), 8);
}

fn universal_hit_big(w: &mut World, amount: i32) -> i32 {
    assert!(w.test_edit_sheet(creature(), |s| {
        s.hit_points = 500;
        s.max_hit_points = 500;
    }));
    universal_hit(w, amount)
}
