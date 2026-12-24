// SPDX-License-Identifier: GPL-3.0-or-later

//! KotOR II prestige progression in the world (`specs/creature.md` section 11). Synthetic module and
//! tables: the synthetic classes `alpha` (0) and `beta` (1, Force die 6,
//! spellcaster) and `gamma` (2, made a player class here). No game content.

use std::sync::Arc;

use crate::combat_common;

use cotoroid_core::levelup::ClassChangeRefusal;
use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_core::{AbilityScores, LoadOptions, PlayerSpec, World, load_module_with_player};
use cotoroid_protocol::{CoreCommand, CoreEvent, LevelUpChoices};
use cotoroid_resources::{ClassPowerGrant, GameId};

use combat_common::{cmd, module, player};

/// The synthetic classes with `gamma` a class a character can take.
fn world_of(classes: &[&str], game: GameId) -> World {
    let mut m = module();
    let mut classes_2da = cotoroid_rules::testing::classes();
    let col = classes_2da.column_index("playerclass").expect("column");
    classes_2da.rows[2].cells[col] = Some("1".to_owned());
    m.file("classes.2da", classes_2da.to_binary().expect("2da"));
    let spec = PlayerSpec {
        classes: classes.iter().map(|c| c.parse().expect("class")).collect(),
        appearance: Some(0),
        abilities: Some(AbilityScores::from_array([10, 10, 10, 10, 14, 10])),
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
    world.set_game_for_test(game);
    world
}

fn classes(world: &World) -> Vec<(i32, i16)> {
    world
        .sheet(player())
        .expect("sheet")
        .classes
        .iter()
        .map(|c| (c.class, c.level))
        .collect()
}

fn experience(world: &World) -> i32 {
    world.sheet(player()).expect("sheet").progression.experience
}

fn set_experience(world: &mut World, xp: i32) {
    assert!(world.change_experience(player(), xp, true));
}

/// With two classes held, KotOR II overwrites the second slot
/// with the new class at level 0 and keeps the first; KotOR I refuses.
#[test]
fn add_multi_class_overwrites_the_second_slot_on_kotor_two() {
    let mut k2 = world_of(&["alpha:1", "beta:1"], GameId::K2);
    assert_eq!(classes(&k2), [(0, 1), (1, 1)]);
    assert_eq!(k2.add_multi_class(player(), 2), Ok(()));
    assert_eq!(
        classes(&k2),
        [(0, 1), (2, 0)],
        "slot 1 replaced, slot 0 kept"
    );
    // A class already held changes nothing, and the list stays two long.
    assert_eq!(k2.add_multi_class(player(), 0), Ok(()));
    assert_eq!(classes(&k2), [(0, 1), (2, 0)]);

    let mut k1 = world_of(&["alpha:1", "beta:1"], GameId::K1);
    assert_eq!(
        k1.add_multi_class(player(), 2),
        Err(ClassChangeRefusal::TooManyClasses)
    );
    assert_eq!(classes(&k1), [(0, 1), (1, 1)]);
}

/// The engine asks nothing of level, alignment or Force
/// points beyond a class a character can take.
#[test]
fn add_multi_class_has_no_eligibility_check() {
    let mut w = world_of(&["alpha:1"], GameId::K2);
    // Level 1, neutral: still taken.
    assert_eq!(w.add_multi_class(player(), 1), Ok(()));
    assert_eq!(classes(&w), [(0, 1), (1, 0)]);
    // Only a class a character cannot take is refused (`playerclass`).
    let mut w = world_of(&["alpha:1"], GameId::K2);
    assert_eq!(
        w.add_multi_class(player(), 99),
        Err(ClassChangeRefusal::BadClass)
    );
}

/// The experience is `exptable[hit dice] - experience`, so a
/// creature already past that threshold gets none, where KotOR I reaches the
/// first threshold above the experience held.
#[test]
fn the_experience_grant_is_the_hit_dice_threshold_less_the_experience() {
    // Alpha 2 holds level 2: the next threshold is 3000.
    for (game, held, expected) in [
        (GameId::K2, 1000, 3000),
        (GameId::K1, 1000, 3000),
        // Past level 3's threshold with two hit dice: K2 gives nothing (the
        // delta is negative), K1 reaches the next one above (6000).
        (GameId::K2, 5000, 5000),
        (GameId::K1, 5000, 6000),
    ] {
        let mut w = world_of(&["alpha:2"], game);
        set_experience(&mut w, held);
        assert_eq!(w.add_multi_class(player(), 1), Ok(()), "{game:?}");
        assert_eq!(experience(&w), expected, "{game:?} from {held}");
    }
}

/// An overwrite counts the hit dice after the change.
#[test]
fn an_overwrite_takes_the_experience_to_the_threshold_of_the_hit_dice_left() {
    // Alpha 2 + beta 1 (3 hit dice); gamma takes beta's slot: 2 hit dice, so
    // the grant reaches level 3's threshold from 1000.
    let mut w = world_of(&["alpha:2", "beta:1"], GameId::K2);
    set_experience(&mut w, 1000);
    assert_eq!(w.add_multi_class(player(), 2), Ok(()));
    assert_eq!(classes(&w), [(0, 2), (2, 0)]);
    assert_eq!(experience(&w), 3000);
}

fn level_up_auto(world: &mut World) -> Vec<CoreEvent> {
    world
        .step(&[cmd(
            1,
            CoreCommand::LevelUp {
                actor: player(),
                choices: LevelUpChoices {
                    fill_automatic: true,
                    ..LevelUpChoices::default()
                },
            },
        )])
        .0
}

/// A level in a class with a Force die gives the die plus the
/// Wisdom modifier (+2 here), and a class without one gives none.
#[test]
fn a_level_gives_the_class_force_die_plus_wisdom() {
    let mut w = world_of(&["alpha:1"], GameId::K2);
    assert_eq!(w.add_multi_class(player(), 1), Ok(()));
    let events = level_up_auto(&mut w);
    let force: Vec<i32> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::LevelGained { force_points, .. } => Some(*force_points),
            _ => None,
        })
        .collect();
    assert_eq!(force, [8], "6 + 2: {events:?}");
}

fn custom_traits(
    game: GameId,
    grants: &'static [ClassPowerGrant],
) -> &'static cotoroid_resources::GameTraits {
    let mut t = game.traits().clone();
    t.class_power_grants = grants;
    t.force_user_classes = &[0, 1];
    Box::leak(Box::new(t))
}

fn with_traits(world: &mut World, traits: &'static cotoroid_resources::GameTraits) {
    let mut rules = world.rules().expect("rules").clone();
    rules.set_game_traits(traits);
    world.set_rules(Arc::new(rules));
}

fn powers_of(events: &[CoreEvent]) -> Vec<Vec<i32>> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::LevelGained { powers, .. } => Some(powers.clone()),
            _ => None,
        })
        .collect()
}

/// A milestone power is granted when the class reaches the
/// level, costs no pick, and is known afterwards.
#[test]
fn a_milestone_power_arrives_with_the_class_level() {
    const GRANTS: &[ClassPowerGrant] = &[ClassPowerGrant {
        class: 1,
        class_level: 2,
        spell: 70,
    }];
    let mut w = world_of(&["beta:1"], GameId::K2);
    with_traits(&mut w, custom_traits(GameId::K2, GRANTS));
    set_experience(&mut w, 3000);
    // Level 2 in beta (class level 2): the grant comes with it.
    let events = level_up_auto(&mut w);
    assert!(
        powers_of(&events).iter().any(|p| p.contains(&70)),
        "{events:?}"
    );
    assert!(w.known_level_up_powers(player()).contains(&70));
    // Level 3 does not grant it again.
    let events = level_up_auto(&mut w);
    assert!(
        powers_of(&events).iter().all(|p| !p.contains(&70)),
        "{events:?}"
    );
}

/// KotOR I's schedule is empty, so a level grants nothing
/// outright.
#[test]
fn kotor_one_levels_grant_no_milestone() {
    let mut w = world_of(&["beta:1"], GameId::K1);
    set_experience(&mut w, 3000);
    let events = level_up_auto(&mut w);
    assert_eq!(
        powers_of(&events).len(),
        1,
        "the level was taken: {events:?}"
    );
    assert!(!w.known_level_up_powers(player()).contains(&70));
}

/// KotOR II gives the whole sum of skill points, and a feat held before the
/// level (not one the level itself brings) makes its skill a class skill.
#[test]
fn kotor_two_levels_give_every_skill_point_and_read_the_class_skill_feats() {
    let skill = |game: GameId, feats: &[i32]| {
        let mut w = world_of(&["beta:1"], game);
        with_traits(&mut w, game.traits());
        set_experience(&mut w, 1_000);
        assert!(w.test_edit_sheet(player(), |s| {
            s.progression.skill_points = 0;
            s.progression.feats.extend_from_slice(feats);
        }));
        let options = w.level_up_options(player()).expect("options");
        let beta = options.classes.iter().find(|c| c.class.row == 1);
        let beta = beta.expect("beta").clone();
        let one = beta.skills.iter().find(|s| s.skill.row == 0);
        let one = one.expect("skill row 0").clone();
        (beta.skill_points, one.class_skill, one.cost)
    };
    // beta: base 6, Intelligence 10. Skill row 0 is not its class skill, and
    // feat row 184 makes it one.
    assert_eq!(skill(GameId::K1, &[184]), (3, false, 2));
    assert_eq!(skill(GameId::K2, &[]), (6, false, 2));
    assert_eq!(skill(GameId::K2, &[184]), (6, true, 1));
}
