// SPDX-License-Identifier: GPL-3.0-or-later

//! KotOR II prestige progression in the rules crate (register `PRES-`): the Force die and the power picks come from the
//! class row, a classes table without KotOR I's `effcrlvl` columns loads,
//! and the game's traits decide which `usertype`s are Force powers and which
//! `spells` column a class reads its level gate from. Synthetic tables only.

use cotoroid_resources::{GameId, GameTraits};
use cotoroid_rules::testing::{synthetic_source, table};
use cotoroid_rules::{ClassId, ClassLevel, PickState, RulesTables, SpellId};

const ALPHA: ClassId = ClassId(0);
const BETA: ClassId = ClassId(1);

fn leaked(traits: GameTraits) -> &'static GameTraits {
    Box::leak(Box::new(traits))
}

/// The synthetic classes without the `effcrlvl01` column (KotOR II's table
/// has none), and `beta` naming its own power-gain column.
fn k2_shaped() -> RulesTables {
    let mut source = synthetic_source();
    let mut rebuilt = source.remove("classes").expect("classes");
    let drop = rebuilt
        .column_index("effcrlvl01")
        .expect("synthetic column");
    rebuilt.columns.remove(drop);
    for row in &mut rebuilt.rows {
        row.cells.remove(drop);
    }
    // Beta reads a power column of its own.
    let col = rebuilt.column_index("spellgaintable").expect("column");
    rebuilt.rows[1].cells[col] = Some("k2beta".to_owned());
    assert!(rebuilt.column_index("effcrlvl01").is_none());
    source.insert("classes", rebuilt);
    source.insert(
        "classpowergain",
        table(
            &["label", "bb", "k2beta"],
            &[
                &["1", "1", "2"],
                &["2", "1", "1"],
                &["3", "2", "1"],
                &["4", "1", "2"],
                &["5", "1", "1"],
                &["6", "2", "1"],
            ],
        ),
    );
    RulesTables::load(&source).expect("a table without effcrlvl loads")
}

#[test]
fn a_classes_table_without_effcrlvl_loads_and_gives_the_force_die() {
    let t = k2_shaped();
    let gain = |class: ClassId| t.level_gain(&[], class, 0, 0).expect("gain").force_points;
    assert_eq!(gain(BETA), 6, "forcedie of the class row");
    assert_eq!(gain(ALPHA), 0, "no Force die, no points");
    assert_eq!(t.force_die(BETA).expect("die"), 6);
}

#[test]
fn power_picks_come_from_the_column_the_class_row_names() {
    let t = k2_shaped();
    let picks: Vec<i32> = (1..=6)
        .map(|l| t.powers_gained_at(BETA, l).expect("level").expect("column"))
        .collect();
    assert_eq!(picks, [2, 1, 1, 2, 1, 1]);
    assert_eq!(t.powers_gained_at(ALPHA, 1).expect("level"), None);
    let gain = t
        .level_gain(&[ClassLevel::new(BETA, 3)], BETA, 0, 0)
        .expect("gain");
    assert_eq!(gain.power_picks, 2, "class level 4");
}

fn with_user_types(rules: &mut RulesTables) {
    // Rebuilt through the loader: the spells table gains a `usertype` 5 row
    // and a column no class label ends with.
    let mut source = synthetic_source();
    source.insert(
        "spells",
        table(
            &[
                "label",
                "name",
                "forcepoints",
                "usertype",
                "prerequisites",
                "beta",
                "special",
            ],
            &[
                &["TypeOne", "50", "1", "1", "****", "0", "3"],
                &["TypeFive", "51", "1", "5", "****", "0", "5"],
                &["TypeTwo", "52", "1", "2", "****", "0", "0"],
            ],
        ),
    );
    let report = RulesTables::load_report(&source);
    *rules = report.tables;
}

fn state(level: u32, powers: &[i32]) -> PickState<'_> {
    PickState {
        character_level: level,
        feats: &[],
        ranks: &[],
        powers,
        player: true,
    }
}

#[test]
fn the_games_user_types_decide_what_a_force_power_is() {
    let mut t = k2_shaped();
    with_user_types(&mut t);
    let learnable =
        |t: &RulesTables, spell: u32| t.power_learnable(BETA, SpellId(spell), &state(9, &[]));
    // Without a game, KotOR I's: 1 only.
    assert!(learnable(&t, 0));
    assert!(!learnable(&t, 1));
    t.set_game_traits(GameId::K1.traits());
    assert!(!learnable(&t, 1));
    t.set_game_traits(GameId::K2.traits());
    assert!(learnable(&t, 0) && learnable(&t, 1));
    assert!(!learnable(&t, 2), "usertype 2 is never offered");
}

#[test]
fn a_class_the_game_names_a_column_for_reads_it_and_the_total_level_gates() {
    let mut t = k2_shaped();
    with_user_types(&mut t);
    let mut traits = GameId::K2.traits().clone();
    traits.power_level_columns = &[(1, "special")];
    t.set_game_traits(leaked(traits));
    // `special` is 3 for TypeOne and 5 for TypeFive: the total hit dice must
    // reach it (the state's character level is the total).
    let at = |level: u32| -> Vec<u32> {
        t.power_candidates(BETA, &state(level, &[]))
            .into_iter()
            .map(|s| s.0)
            .collect()
    };
    assert_eq!(at(2), Vec::<u32>::new());
    assert_eq!(at(3), [0]);
    assert_eq!(at(4), [0]);
    assert_eq!(at(5), [0, 1]);
}

#[test]
fn a_named_column_the_table_lacks_falls_back_to_the_label() {
    let mut t = k2_shaped();
    with_user_types(&mut t);
    let mut traits = GameId::K2.traits().clone();
    traits.power_level_columns = &[(1, "nosuchcolumn")];
    t.set_game_traits(leaked(traits));
    // `beta` is the end of the label: both rows have 0 there.
    assert_eq!(t.power_candidates(BETA, &state(1, &[])).len(), 2);
}

/// `Granted` is out of reach of `beta` and open to the class that reads
/// `special`; `Upgrade` needs it and is out of reach of both; `Plain` is open
/// to both.
fn with_powers_out_of_reach() -> RulesTables {
    let mut source = synthetic_source();
    source.insert(
        "spells",
        table(
            &[
                "label",
                "name",
                "forcepoints",
                "usertype",
                "prerequisites",
                "beta",
                "special",
            ],
            &[
                &["Granted", "50", "1", "1", "****", "-1", "1"],
                &["Upgrade", "51", "1", "1", "0", "-1", "-1"],
                &["Plain", "52", "1", "1", "****", "0", "0"],
            ],
        ),
    );
    RulesTables::load(&source).expect("loads")
}

#[test]
fn a_negative_level_keeps_a_power_from_the_class_at_every_level() {
    for game in [GameId::K1, GameId::K2] {
        let mut t = with_powers_out_of_reach();
        t.set_game_traits(game.traits());
        for level in [1, 20, 50] {
            assert_eq!(
                t.power_candidates(BETA, &state(level, &[])),
                [SpellId(2)],
                "{game:?} level {level}"
            );
            // Knowing the first of the line opens no pick of the next.
            assert!(!t.power_learnable(BETA, SpellId(1), &state(level, &[0])));
        }
        // The automatic picks leave them out too, with picks to spare.
        assert_eq!(t.auto_power_picks(BETA, &state(50, &[]), 3), [SpellId(2)]);
    }
}

#[test]
fn a_negative_level_of_one_class_does_not_bind_another() {
    let mut t = with_powers_out_of_reach();
    let mut traits = GameId::K2.traits().clone();
    traits.power_level_columns = &[(1, "special")];
    t.set_game_traits(leaked(traits));
    assert_eq!(
        t.power_candidates(BETA, &state(1, &[])),
        [SpellId(0), SpellId(2)]
    );
    assert!(!t.power_learnable(BETA, SpellId(1), &state(50, &[0])));
}
