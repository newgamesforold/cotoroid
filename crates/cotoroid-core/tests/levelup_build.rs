// SPDX-License-Identifier: GPL-3.0-or-later

//! Level-up build rules in the core crate (the two-class limit, the
//! character name). The rules-table rules (power lists and the like) are tested in `cotoroid-rules`. Synthetic data
//! only.

use cotoroid_core::creation::{CreationIssue, NameFilter, name_issues};
use cotoroid_core::creature::{CreatureSheet, MAX_CLASSES, PlayerName};

#[test]
fn a_creature_holds_at_most_two_classes() {
    assert_eq!(MAX_CLASSES, 2);
    let mut sheet = CreatureSheet::default();
    assert!(sheet.add_class_levels(0, 3));
    assert!(sheet.add_class_levels(3, 1));
    // A third class is refused and the sheet is unchanged.
    assert!(!sheet.add_class_levels(5, 1));
    assert!(!sheet.insert_class(5));
    assert_eq!(sheet.classes.len(), 2);
    // More levels in a held class are still accepted.
    assert!(sheet.add_class_levels(3, 2));
    assert_eq!(sheet.level_by_class(3), 3);
}

#[test]
fn a_class_list_from_a_save_keeps_two_classes_and_counts_the_rest() {
    let (sheet, skipped) = CreatureSheet::from_class_list([(2, 8), (4, 3), (1, 1)]);
    assert_eq!(sheet.classes.len(), 2);
    assert_eq!(skipped, 1);
    assert_eq!(sheet.hit_dice(), 11);
}

#[test]
fn a_typed_name_gets_a_capital_first_letter() {
    let name = PlayerName {
        first: "revan".to_owned(),
        last: "dark".to_owned(),
    };
    let n = name.capitalised();
    assert_eq!((n.first.as_str(), n.last.as_str()), ("Revan", "dark"));
    // Already capital, empty and non-ASCII initials.
    let again = n.capitalised();
    assert_eq!(again, n);
    let empty = PlayerName::default().capitalised();
    assert_eq!(empty.first, "");
    let accent = PlayerName {
        first: "\u{e9}lan".to_owned(),
        last: String::new(),
    };
    assert_eq!(accent.capitalised().first, "\u{c9}lan");
}

#[test]
fn a_blank_name_is_refused() {
    let filter = NameFilter::default();
    let blank = PlayerName {
        first: "   ".to_owned(),
        last: String::new(),
    };
    assert!(name_issues(&blank, &filter).contains(&CreationIssue::NameEmpty));
    let empty = PlayerName::default();
    assert!(name_issues(&empty, &filter).contains(&CreationIssue::NameEmpty));
    let ok = PlayerName {
        first: "Ana".to_owned(),
        last: String::new(),
    };
    assert!(name_issues(&ok, &filter).is_empty());
    // Eighteen characters fit, nineteen do not.
    let long = |n: usize| PlayerName {
        first: "a".repeat(n),
        last: String::new(),
    };
    assert!(name_issues(&long(18), &filter).is_empty());
    assert_eq!(
        name_issues(&long(19), &filter),
        vec![CreationIssue::NameTooLong(19)]
    );
}
