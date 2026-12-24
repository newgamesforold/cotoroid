// SPDX-License-Identifier: GPL-3.0-or-later

//! LTR reader and name generator over synthetic, hand-built tables.

use cotoroid_formats::ltr::{self, LetterSet, Ltr, LtrError, generate};
use proptest::prelude::*;

/// A cumulative run that always picks `letter` (zeros before, ones from it).
fn only(n: usize, letter: usize) -> Vec<f32> {
    (0..n)
        .map(|i| if i >= letter { 1.0 } else { 0.0 })
        .collect()
}

/// A cumulative run that is uniform over all letters.
fn uniform(n: usize) -> Vec<f32> {
    (0..n).map(|i| (i + 1) as f32 / n as f32).collect()
}

fn set(start: Vec<f32>, mid: Vec<f32>, end: Vec<f32>) -> LetterSet {
    LetterSet { start, mid, end }
}

/// Raw file bytes for `n` letters, every run produced by `run`.
fn bytes_with(n: usize, run: impl Fn() -> Vec<f32>) -> Vec<u8> {
    let mut out = b"LTR V1.0".to_vec();
    out.push(n as u8);
    for _ in 0..(1 + n + n * n) * 3 {
        for v in run() {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    out
}

fn uniform_ltr(n: usize) -> Ltr {
    Ltr::parse(&bytes_with(n, || uniform(n))).expect("uniform table parses")
}

/// Every letter after the first is `a`; the first is `k`.
fn kaaa(n: usize) -> Ltr {
    let a = || set(only(n, 0), only(n, 0), only(n, 0));
    Ltr::from_parts(
        n,
        set(only(n, 10), only(n, 10), only(n, 10)),
        vec![a(); n],
        vec![a(); n * n],
    )
    .expect("shape is right")
}

#[test]
fn parses_and_round_trips() {
    for n in [26, 28] {
        let bytes = bytes_with(n, || uniform(n));
        let l = Ltr::parse(&bytes).expect("parse");
        assert_eq!(l.letter_count(), n);
        assert_eq!(l.to_bytes(), bytes);
        assert_eq!(Ltr::parse(&l.to_bytes()).expect("again"), l);
    }
}

#[test]
fn trailing_bytes_are_ignored() {
    let mut bytes = bytes_with(26, || uniform(26));
    bytes.extend_from_slice(&[1, 2, 3]);
    assert!(Ltr::parse(&bytes).is_ok());
}

#[test]
fn letters_map_to_characters() {
    let l = uniform_ltr(28);
    assert_eq!(l.letter(0), Some('a'));
    assert_eq!(l.letter(25), Some('z'));
    assert_eq!(l.letter(26), Some('\''));
    assert_eq!(l.letter(27), Some('-'));
    assert_eq!(l.letter(28), None);
    assert_eq!(uniform_ltr(26).letter(26), None);
}

#[test]
fn malformed_inputs_are_errors() {
    assert!(matches!(Ltr::parse(b""), Err(LtrError::TooShort { .. })));
    assert!(matches!(
        Ltr::parse(b"LTR V1.0"),
        Err(LtrError::TooShort { .. })
    ));
    let mut bad = bytes_with(26, || uniform(26));
    bad[0] = b'X';
    assert!(matches!(Ltr::parse(&bad), Err(LtrError::BadHeader { .. })));
    let mut ver = bytes_with(26, || uniform(26));
    ver[7] = b'1';
    assert!(matches!(Ltr::parse(&ver), Err(LtrError::BadHeader { .. })));
    let mut count = bytes_with(26, || uniform(26));
    count[8] = 27;
    assert!(matches!(
        Ltr::parse(&count),
        Err(LtrError::UnsupportedLetterCount { count: 27 })
    ));
    let good = bytes_with(26, || uniform(26));
    for cut in [9, 10, good.len() / 2, good.len() - 1] {
        assert!(
            matches!(Ltr::parse(&good[..cut]), Err(LtrError::Truncated { .. })),
            "cut {cut}"
        );
    }
}

#[test]
fn bad_probabilities_are_errors() {
    for bad in [f32::NAN, f32::INFINITY, -0.5, 2.0] {
        let mut bytes = bytes_with(26, || uniform(26));
        bytes[9..13].copy_from_slice(&bad.to_le_bytes());
        assert!(
            matches!(Ltr::parse(&bytes), Err(LtrError::BadProbability { .. })),
            "{bad}"
        );
    }
    // The last float of the file is checked too.
    let mut bytes = bytes_with(26, || uniform(26));
    let end = bytes.len();
    bytes[end - 4..].copy_from_slice(&f32::NAN.to_le_bytes());
    assert!(matches!(
        Ltr::parse(&bytes),
        Err(LtrError::BadProbability { offset, .. }) if offset == (end - 4) as u64
    ));
}

#[test]
fn degenerate_tables_give_empty_names() {
    let zeros = Ltr::parse(&bytes_with(26, || vec![0.0; 26])).expect("parse");
    for seed in 0..20 {
        assert_eq!(generate(&zeros, seed, 8), "");
    }
    assert_eq!(generate(&uniform_ltr(26), 1, 0), "");
}

#[test]
fn fixed_chain_is_capitalised_and_bounded() {
    let l = kaaa(26);
    for seed in 0..50 {
        let name = generate(&l, seed, 7);
        assert!(name.len() >= 4 && name.len() <= 7, "{name}");
        assert!(name.starts_with('K'), "{name}");
        assert!(name[1..].chars().all(|c| c == 'a'), "{name}");
    }
    assert_eq!(generate(&l, 3, 1), "K");
    assert_eq!(generate(&l, 3, 2).len(), 2);
}

#[test]
fn same_seed_same_name_and_seeds_vary() {
    let l = uniform_ltr(26);
    assert_eq!(generate(&l, 42, 8), generate(&l, 42, 8));
    let names: std::collections::BTreeSet<String> = (0..40).map(|s| generate(&l, s, 8)).collect();
    assert!(names.len() > 10, "{names:?}");
}

#[test]
fn twenty_eight_letter_names_never_start_with_punctuation() {
    let l = uniform_ltr(28);
    for seed in 0..500 {
        let name = generate(&l, seed, 10);
        assert!(!name.is_empty());
        assert!(name.chars().next().is_some_and(|c| c.is_ascii_uppercase()));
        assert!(
            name.chars()
                .all(|c| c.is_ascii_alphabetic() || c == '\'' || c == '-')
        );
    }
}

#[test]
fn twenty_six_letter_names_are_letters_only() {
    let l = uniform_ltr(26);
    for seed in 0..200 {
        assert!(
            generate(&l, seed, 12)
                .chars()
                .all(|c| c.is_ascii_alphabetic())
        );
    }
}

#[test]
fn magic_constant() {
    assert_eq!(ltr::MAGIC, *b"LTR V1.0");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn parse_never_panics(data in proptest::collection::vec(any::<u8>(), 0..400)) {
        let _ = Ltr::parse(&data);
    }

    #[test]
    fn parse_never_panics_with_valid_header(
        n in prop::sample::select(vec![26u8, 28u8]),
        tail in proptest::collection::vec(any::<u8>(), 0..2000),
    ) {
        let mut data = b"LTR V1.0".to_vec();
        data.push(n);
        data.extend_from_slice(&tail);
        let _ = Ltr::parse(&data);
    }

    #[test]
    fn generate_is_bounded_and_deterministic(
        seed in any::<u64>(),
        max_len in 0usize..40,
        n in prop::sample::select(vec![26usize, 28]),
    ) {
        let l = uniform_ltr(n);
        let a = generate(&l, seed, max_len);
        prop_assert_eq!(&a, &generate(&l, seed, max_len));
        prop_assert!(a.len() <= max_len);
        if max_len > 0 {
            prop_assert!(!a.is_empty());
        }
    }

    #[test]
    fn generate_on_random_valid_tables_never_panics(
        seed in any::<u64>(),
        max_len in 0usize..20,
        vals in proptest::collection::vec(0.0f32..=1.0, 26),
    ) {
        let mut sorted = vals;
        sorted.sort_by(|a, b| a.partial_cmp(b).expect("finite"));
        let l = Ltr::parse(&bytes_with(26, || sorted.clone())).expect("valid");
        let name = generate(&l, seed, max_len);
        prop_assert!(name.len() <= max_len);
    }
}
