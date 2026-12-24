// SPDX-License-Identifier: GPL-3.0-or-later

//! Property tests: nothing panics on arbitrary table bytes or arbitrary cells,
//! and the small pure functions satisfy their algebraic laws.

use cotoroid_formats::twoda::TwoDa;
use cotoroid_rules::cell::{parse_int, parse_milli};
use cotoroid_rules::testing::synthetic_source;
use cotoroid_rules::{
    ClassId, ClassLevel, Dice, DiceSpec, FetchedTable, MapSource, RecordedDice, RecordingDice,
    RulesError, RulesTables, SeededDice, TableSource, ability_modifier,
};
use proptest::prelude::*;

/// Serves the same arbitrary bytes for every table name.
struct BytesSource(Vec<u8>);

impl TableSource for BytesSource {
    fn fetch(&self, name: &str) -> Result<Option<FetchedTable>, RulesError> {
        let table = TwoDa::parse(&self.0).map_err(|source| RulesError::Parse {
            table: name.to_owned(),
            source,
        })?;
        Ok(Some(FetchedTable {
            table,
            provider: "bytes".into(),
            layer: "bytes".into(),
            shadowed: Vec::new(),
        }))
    }
}

fn junk_cell() -> impl Strategy<Value = Option<String>> {
    prop_oneof![
        3 => Just(None),
        3 => (-1_000i64..1_000).prop_map(|n| Some(n.to_string())),
        1 => Just(Some("0x".to_owned())),
        1 => Just(Some("0xFFFFFFFFFFFFFFFF".to_owned())),
        1 => Just(Some("99999999999999999999".to_owned())),
        1 => Just(Some("-2147483649".to_owned())),
        1 => Just(Some("1.5".to_owned())),
        1 => Just(Some("-.".to_owned())),
        1 => Just(Some("é\u{00ff}".to_owned())),
        2 => "[ -~]{0,12}".prop_map(Some),
    ]
}

const MUTABLE: &[&str] = &[
    "classes",
    "exptable",
    "xptable",
    "feat",
    "skills",
    "baseitems",
    "racialtypes",
    "creaturesize",
    "appearance",
    "featgain",
    "classpowergain",
    "acbonus",
    "spells",
    "t_atk_a",
    "t_atk_b",
    "t_st_a",
    "t_st_b",
    "t_st_c",
];

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn arbitrary_bytes_never_panic_the_loader(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
        let report = RulesTables::load_report(&BytesSource(bytes));
        // Whatever happened, the report is internally consistent.
        for status in &report.statuses {
            prop_assert_eq!(status.is_ok(), status.error.is_none());
        }
    }

    #[test]
    fn bytes_that_look_like_a_2da_never_panic_the_loader(
        columns in proptest::collection::vec("[a-z_0-9]{1,10}", 0..8),
        rows in proptest::collection::vec(proptest::collection::vec(junk_cell(), 8), 0..8),
    ) {
        let mut t = TwoDa::new(columns.clone());
        for row in rows {
            t.push_row(row.into_iter().take(columns.len()).chain(std::iter::repeat(None)).take(columns.len()).collect());
        }
        if let Ok(bytes) = t.to_binary() {
            let _ = RulesTables::load_report(&BytesSource(bytes));
        }
    }

    #[test]
    fn corrupting_cells_of_a_valid_set_never_panics_loading_or_calculating(
        edits in proptest::collection::vec((0..MUTABLE.len(), 0usize..12, 0usize..30, junk_cell()), 1..12),
        levels in proptest::collection::vec((0u32..5, 0u32..30), 0..4),
        xp in any::<i64>(),
        con in -20i32..40,
    ) {
        let mut source: MapSource = synthetic_source();
        for (which, row, col, value) in edits {
            let name = MUTABLE[which];
            if let Some(t) = source.get_mut(name)
                && row < t.rows.len()
                && col < t.columns.len()
            {
                    t.rows[row].cells[col] = value;
            }
        }
        let report = RulesTables::load_report(&source);
        let tables = report.tables;
        let list: Vec<ClassLevel> = levels.iter().map(|(c, l)| ClassLevel::new(ClassId(*c), *l)).collect();
        let _ = tables.base_attack_bonus(&list);
        let _ = tables.saving_throws(&list);
        let _ = tables.hit_points(&list, con);
        let _ = tables.level_for_xp(xp);
        let _ = tables.xp_for_level(5);
        for class in 0..4 {
            for level in [0u32, 1, 3, 6, 7, u32::MAX] {
                let id = ClassId(class);
                let _ = tables.feats_granted_at(id, level);
                let _ = tables.feats_granted_through(id, level);
                let _ = tables.feat_slots_at(id, level);
                let _ = tables.powers_gained_at(id, level);
                let _ = tables.defense_bonus(id, level);
                let _ = tables.skill_points_for_level(id, con, level == 1);
            }
        }
        let _ = tables.level_cap();
        let _ = tables.cross_check();
    }

    #[test]
    fn parse_int_and_parse_milli_never_panic(text in "\\PC{0,40}") {
        let _ = parse_int(&text);
        let _ = parse_milli(&text);
    }

    #[test]
    fn parse_int_round_trips_decimal_and_hex(n in any::<i64>()) {
        prop_assert_eq!(parse_int(&n.to_string()), Some(n));
        if n >= 0 {
            prop_assert_eq!(parse_int(&format!("0x{n:X}")), Some(n));
        }
    }

    #[test]
    fn parse_milli_agrees_with_an_integer_reference(
        negative in any::<bool>(),
        whole in 0u32..2_000_000,
        frac in "[0-9]{0,6}",
    ) {
        let text = format!("{}{whole}.{frac}", if negative { "-" } else { "" });
        // Reference: exact rational rounding to nearest thousandth, ties to even.
        let padded = format!("{frac:0<6}");
        let digits: u64 = padded.parse().unwrap(); // frac as millionths
        let (mut thousandths, rem) = (digits / 1000, digits % 1000);
        let base = u64::from(whole) * 1000 + thousandths;
        thousandths = base;
        if rem > 500 || (rem == 500 && thousandths % 2 == 1) {
            thousandths += 1;
        }
        let expected = i64::try_from(thousandths).unwrap() * if negative { -1 } else { 1 };
        prop_assert_eq!(parse_milli(&text), i32::try_from(expected).ok());
    }

    #[test]
    fn ability_modifier_is_a_floor_division(score in -10_000i32..10_000) {
        let m = i64::from(ability_modifier(score));
        let d = i64::from(score) - 10;
        prop_assert!(2 * m <= d && d < 2 * m + 2);
        prop_assert_eq!(ability_modifier(score + 2), ability_modifier(score) + 1);
    }

    #[test]
    fn xp_to_level_is_monotonic(a in 0i64..40_000, b in 0i64..40_000) {
        let tables = RulesTables::load(&synthetic_source()).unwrap();
        let (low, high) = if a <= b { (a, b) } else { (b, a) };
        prop_assert!(tables.level_for_xp(low).unwrap() <= tables.level_for_xp(high).unwrap());
    }

    #[test]
    fn multiclass_bab_is_the_sum_of_the_single_class_values(
        a in 0u32..=6, b in 0u32..=6, c in 0u32..=6,
    ) {
        let tables = RulesTables::load(&synthetic_source()).unwrap();
        let single = |class: u32, levels: u32| tables.base_attack_bonus(&[ClassLevel::new(ClassId(class), levels)]).unwrap();
        let together = tables
            .base_attack_bonus(&[
                ClassLevel::new(ClassId(0), a),
                ClassLevel::new(ClassId(1), b),
                ClassLevel::new(ClassId(2), c),
            ])
            .unwrap();
        prop_assert_eq!(together, single(0, a) + single(1, b) + single(2, c));
    }

    #[test]
    fn dice_spec_text_round_trips(count in 0u32..=1024, sides in 1u32..=1_000_000, bonus in -100_000i32..100_000) {
        let spec = DiceSpec::new(count, sides, bonus).unwrap();
        prop_assert_eq!(spec.to_string().parse::<DiceSpec>(), Ok(spec));
    }

    #[test]
    fn seeded_rolls_stay_inside_the_spec_and_replay_exactly(
        seed in any::<u64>(),
        count in 0u32..40,
        sides in 1u32..200,
        bonus in -50i32..50,
    ) {
        let spec = DiceSpec::new(count, sides, bonus).unwrap();
        let mut recording = RecordingDice::new(SeededDice::from_seed(seed));
        let first = recording.roll(&spec).unwrap();
        prop_assert!(first.total >= spec.min() && first.total <= spec.max());
        prop_assert_eq!(first.dice.len(), count as usize);
        let mut replay = RecordedDice::from_log(recording.log());
        prop_assert_eq!(replay.roll(&spec), Ok(first.clone()));
        prop_assert_eq!(SeededDice::from_seed(seed).roll(&spec), Ok(first));
    }

    #[test]
    fn arbitrary_dice_text_never_panics(text in "\\PC{0,30}") {
        let _ = text.parse::<DiceSpec>();
    }
}
