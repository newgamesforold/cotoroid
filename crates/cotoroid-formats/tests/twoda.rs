// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! 2DA tests on hand-built bytes.

use cotoroid_formats::twoda::{TwoDa, TwoDaError, TwoDaRow};

/// Binary table: columns `ID`, `Name`; three rows labelled 0..2.
///
/// Cell data in first-use order: `10\0` @0, `abc\0` @3, `\0` @7, then an
/// explicit `****\0` @8 (a spelling some writers use for an empty cell).
fn sample_with_stars() -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(b"2DA V2.b\n");
    b.extend_from_slice(b"ID\tName\t\0");
    b.extend_from_slice(&3u32.to_le_bytes());
    b.extend_from_slice(b"0\t1\t2\t");
    for off in [0u16, 3, 0, 7, 8, 3] {
        b.extend_from_slice(&off.to_le_bytes());
    }
    b.extend_from_slice(&13u16.to_le_bytes());
    b.extend_from_slice(b"10\0abc\0\0****\0");
    b
}

/// The same table as a canonical writer would emit it (no `****` entry).
fn sample_canonical() -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(b"2DA V2.b\n");
    b.extend_from_slice(b"ID\tName\t\0");
    b.extend_from_slice(&3u32.to_le_bytes());
    b.extend_from_slice(b"0\t1\t2\t");
    // Row 2 col 0 is empty, which was first used at offset 7.
    for off in [0u16, 3, 0, 7, 7, 3] {
        b.extend_from_slice(&off.to_le_bytes());
    }
    b.extend_from_slice(&8u16.to_le_bytes());
    b.extend_from_slice(b"10\0abc\0\0");
    b
}

fn sample_model() -> TwoDa {
    let mut t = TwoDa::new(vec!["ID".into(), "Name".into()]);
    t.push_row(vec![Some("10".into()), Some("abc".into())]);
    t.push_row(vec![Some("10".into()), None]);
    t.push_row(vec![None, Some("abc".into())]);
    t
}

#[test]
fn parses_the_hand_built_table() {
    let t = TwoDa::parse(&sample_with_stars()).unwrap();
    assert_eq!(t, sample_model());
    assert_eq!(t.row_count(), 3);
    assert_eq!(t.column_count(), 2);
    assert_eq!(t.rows[2].label, "2");
}

#[test]
fn empty_string_and_stars_both_mean_empty() {
    let t = TwoDa::parse(&sample_with_stars()).unwrap();
    assert_eq!(t.cell(1, 1), None, "empty string");
    assert_eq!(t.cell(2, 0), None, "literal ****");
    assert_eq!(t.cell(0, 0), Some("10"));
}

#[test]
fn writer_produces_the_canonical_bytes() {
    assert_eq!(sample_model().to_binary().unwrap(), sample_canonical());
    // Reading the star-spelled file and writing it back canonicalises it.
    let t = TwoDa::parse(&sample_with_stars()).unwrap();
    assert_eq!(t.to_binary().unwrap(), sample_canonical());
    // The canonical form is a fixed point.
    let again = TwoDa::parse(&sample_canonical()).unwrap();
    assert_eq!(again.to_binary().unwrap(), sample_canonical());
}

#[test]
fn lookup_by_index_and_case_insensitive_name() {
    let t = sample_model();
    assert_eq!(t.column_index("name"), Some(1));
    assert_eq!(t.column_index("NAME"), Some(1));
    assert_eq!(t.column_index("Id"), Some(0));
    assert_eq!(t.column_index("nope"), None);
    assert_eq!(t.cell_by_name(0, "NaMe"), Some("abc"));
    assert_eq!(t.cell_by_name(1, "name"), None);
    assert_eq!(t.cell_by_name(9, "name"), None);
    assert_eq!(t.cell(0, 9), None);
}

#[test]
fn duplicate_column_names_resolve_to_the_first() {
    let mut t = TwoDa::new(vec!["A".into(), "a".into()]);
    t.push_row(vec![Some("x".into()), Some("y".into())]);
    assert_eq!(t.cell_by_name(0, "a"), Some("x"));
    let back = TwoDa::parse(&t.to_binary().unwrap()).unwrap();
    assert_eq!(back, t);
}

#[test]
fn windows_1252_cells_round_trip() {
    let mut t = TwoDa::new(vec!["T".into()]);
    t.push_row(vec![Some("caf\u{e9} \u{2019}x\u{2019} \u{20ac}".into())]);
    t.push_row(vec![Some("\u{81}\u{8d}".into())]);
    let bytes = t.to_binary().unwrap();
    assert!(bytes.windows(4).any(|w| w == [b'c', b'a', b'f', 0xE9]));
    assert_eq!(TwoDa::parse(&bytes).unwrap(), t);
}

#[test]
fn custom_row_labels_are_kept() {
    let mut t = TwoDa::new(vec!["A".into()]);
    t.rows.push(TwoDaRow {
        label: "first".into(),
        cells: vec![Some("1".into())],
    });
    t.rows.push(TwoDaRow {
        label: "5".into(),
        cells: vec![None],
    });
    assert_eq!(TwoDa::parse(&t.to_binary().unwrap()).unwrap(), t);
}

#[test]
fn tables_without_rows_or_columns() {
    // No rows: header, column list, row count, no labels, no offsets, size 0.
    let t = TwoDa::new(vec!["A".into(), "B".into()]);
    let bytes = t.to_binary().unwrap();
    assert_eq!(TwoDa::parse(&bytes).unwrap(), t);
    // A writer that omits the (useless) size field is also accepted.
    let short = &bytes[..bytes.len() - 2];
    assert_eq!(TwoDa::parse(short).unwrap(), t);

    // No columns but some rows.
    let mut t = TwoDa::new(Vec::new());
    t.push_row(Vec::new());
    t.push_row(Vec::new());
    let bytes = t.to_binary().unwrap();
    assert_eq!(TwoDa::parse(&bytes).unwrap(), t);

    // Nothing at all.
    let t = TwoDa::default();
    assert_eq!(TwoDa::parse(&t.to_binary().unwrap()).unwrap(), t);
}

#[test]
fn rejects_bad_signature_and_version() {
    assert_eq!(TwoDa::parse(b""), Err(TwoDaError::BadSignature));
    assert_eq!(TwoDa::parse(b"2DA"), Err(TwoDaError::BadSignature));
    assert_eq!(TwoDa::parse(b"GFF V3.2\n"), Err(TwoDaError::BadSignature));
    assert_eq!(
        TwoDa::parse(b"2DA V9.9\n"),
        Err(TwoDaError::UnsupportedVersion(*b"V9.9"))
    );
    assert_eq!(
        TwoDa::parse_binary(b"2DA V2.0\n"),
        Err(TwoDaError::UnsupportedVersion(*b"V2.0"))
    );
    let mut b = sample_canonical();
    b[8] = b' ';
    assert!(matches!(TwoDa::parse(&b), Err(TwoDaError::Malformed(_))));
}

#[test]
fn every_proper_prefix_is_an_error() {
    let bytes = sample_with_stars();
    for len in 0..bytes.len() {
        assert!(TwoDa::parse(&bytes[..len]).is_err(), "prefix {len}");
    }
}

#[test]
fn rejects_absurd_counts() {
    let mut b = sample_canonical();
    // Row count lives right after "ID\tName\t\0" (offset 9 + 9 = 18).
    b[18..22].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(TwoDa::parse(&b), Err(TwoDaError::BadRowCount(_))));
    b[18..22].copy_from_slice(&1_000_000u32.to_le_bytes());
    assert!(matches!(TwoDa::parse(&b), Err(TwoDaError::BadRowCount(_))));

    // Too many columns: 5000 one-letter names.
    let mut big = b"2DA V2.b\n".to_vec();
    for _ in 0..5000 {
        big.extend_from_slice(b"c\t");
    }
    big.push(0);
    big.extend_from_slice(&0u32.to_le_bytes());
    assert_eq!(TwoDa::parse(&big), Err(TwoDaError::TooManyColumns));
}

#[test]
fn rejects_bad_cell_offsets() {
    let mut b = sample_canonical();
    // First offset sits at: header 9 + 9 + 4 + 6 = 28.
    b[28..30].copy_from_slice(&9u16.to_le_bytes());
    assert!(matches!(
        TwoDa::parse(&b),
        Err(TwoDaError::CellOffsetOutOfRange { cell: 0, .. })
    ));

    // Data segment whose last string lacks a terminator.
    let mut b = sample_canonical();
    let n = b.len();
    b[n - 1] = b'x';
    assert!(matches!(
        TwoDa::parse(&b),
        Err(TwoDaError::UnterminatedCell { .. })
    ));
}

#[test]
fn names_and_labels_must_end_in_a_separator() {
    // NUL is a separator like TAB (see the NUL-separated test below); what is
    // rejected is a name or label that never ends.
    let mut b = b"2DA V2.b\n".to_vec();
    b.extend_from_slice(b"AB");
    assert!(matches!(
        TwoDa::parse(&b),
        Err(TwoDaError::Truncated {
            what: "column name",
            ..
        })
    ));

    let mut b = b"2DA V2.b\n\0".to_vec();
    b.extend_from_slice(&1u32.to_le_bytes());
    b.extend_from_slice(b"lbl");
    assert!(matches!(
        TwoDa::parse(&b),
        Err(TwoDaError::Truncated {
            what: "row label",
            ..
        })
    ));
}

#[test]
fn shared_cell_data_cannot_amplify_memory() {
    // One column, 1000 rows, all cells pointing at one 60 000 byte string.
    let rows = 1000u32;
    let mut b = b"2DA V2.b\n".to_vec();
    b.extend_from_slice(b"C\t\0");
    b.extend_from_slice(&rows.to_le_bytes());
    for _ in 0..rows {
        b.extend_from_slice(b"r\t");
    }
    for _ in 0..rows {
        b.extend_from_slice(&0u16.to_le_bytes());
    }
    b.extend_from_slice(&60_001u16.to_le_bytes());
    b.extend(std::iter::repeat_n(b'x', 60_000));
    b.push(0);
    assert_eq!(TwoDa::parse(&b), Err(TwoDaError::BudgetExceeded));
}

#[test]
fn writer_rejects_unrepresentable_tables() {
    let mut t = TwoDa::new(vec!["A".into(), "B".into()]);
    t.rows.push(TwoDaRow {
        label: "0".into(),
        cells: vec![None],
    });
    assert_eq!(
        t.to_binary(),
        Err(TwoDaError::RowWidthMismatch {
            row: 0,
            expected: 2,
            got: 1
        })
    );

    for bad in ["", "****"] {
        let mut t = TwoDa::new(vec!["A".into()]);
        t.push_row(vec![Some(bad.into())]);
        assert_eq!(
            t.to_binary(),
            Err(TwoDaError::AmbiguousCell { row: 0, column: 0 })
        );
    }

    let mut t = TwoDa::new(vec!["A\tB".into()]);
    t.push_row(vec![None]);
    assert!(matches!(t.to_binary(), Err(TwoDaError::Unwritable { .. })));

    let mut t = TwoDa::new(vec!["A".into()]);
    t.push_row(vec![Some("a\0b".into())]);
    assert!(matches!(t.to_binary(), Err(TwoDaError::Unwritable { .. })));

    let mut t = TwoDa::new(vec!["A".into()]);
    t.push_row(vec![Some("\u{4e2d}".into())]);
    assert!(matches!(t.to_binary(), Err(TwoDaError::Unwritable { .. })));

    // A tab is fine inside a cell (cells are NUL-terminated) but not in a label.
    let mut t = TwoDa::new(vec!["A".into()]);
    t.push_row(vec![Some("a\tb".into())]);
    assert_eq!(TwoDa::parse(&t.to_binary().unwrap()).unwrap(), t);
    t.rows[0].label = "x\ty".into();
    assert!(matches!(t.to_binary(), Err(TwoDaError::Unwritable { .. })));
}

#[test]
fn writer_rejects_data_over_64k() {
    let mut t = TwoDa::new(vec!["A".into()]);
    t.push_row(vec![Some("a".repeat(40_000))]);
    t.push_row(vec![Some("b".repeat(40_000))]);
    assert!(matches!(t.to_binary(), Err(TwoDaError::TooLarge(_))));
    // One such cell alone is fine, and just under the limit is too.
    let mut t = TwoDa::new(vec!["A".into()]);
    t.push_row(vec![Some("a".repeat(65_534))]);
    assert_eq!(TwoDa::parse(&t.to_binary().unwrap()).unwrap(), t);
}

// ---- text V2.0 -----------------------------------------------------------

#[test]
fn parses_the_text_shape() {
    let text =
        b"2DA V2.0\r\n\r\n  ID   Name\r\n0 10   abc\r\n1 10   ****\r\n\r\n2 **** \"two words\"\r\n";
    let t = TwoDa::parse(text).unwrap();
    assert_eq!(t.columns, vec!["ID", "Name"]);
    assert_eq!(t.row_count(), 3);
    assert_eq!(t.cell(0, 1), Some("abc"));
    assert_eq!(t.cell(1, 1), None);
    assert_eq!(t.cell(2, 0), None);
    assert_eq!(t.cell(2, 1), Some("two words"));
    assert_eq!(t.rows[2].label, "2");
}

#[test]
fn text_shape_pads_short_rows_and_ignores_extras_and_default_line() {
    let text = b"2DA V2.0\nDEFAULT: 7\nA B C\n0 x\n1 p q r s t\n";
    let t = TwoDa::parse(text).unwrap();
    assert_eq!(t.column_count(), 3);
    assert_eq!(t.rows[0].cells, vec![Some("x".into()), None, None]);
    assert_eq!(
        t.rows[1].cells,
        vec![Some("p".into()), Some("q".into()), Some("r".into())]
    );
}

#[test]
fn text_shape_edge_cases() {
    // Header only.
    let t = TwoDa::parse(b"2DA V2.0\n\nA B\n").unwrap();
    assert_eq!((t.column_count(), t.row_count()), (2, 0));
    // Nothing after the signature.
    let t = TwoDa::parse(b"2DA V2.0").unwrap();
    assert_eq!((t.column_count(), t.row_count()), (0, 0));
    // Tab-separated, tab after the signature word.
    let t = TwoDa::parse(b"2DA\tV2.0\n\nA\tB\n0\tx\ty\n").unwrap();
    assert_eq!(t.cell(0, 1), Some("y"));
    // Unterminated quote swallows the rest of the line only.
    let t = TwoDa::parse(b"2DA V2.0\n\nA\n0 \"abc\n1 z\n").unwrap();
    assert_eq!(t.cell(0, 0), Some("abc"));
    assert_eq!(t.cell(1, 0), Some("z"));
}

/// Some shipped 2DAs (found by the install scan, 13 in `rims/global.rim`)
/// separate column names and row labels with NUL instead of TAB. xoreos reads
/// either (`TwoDAFile::readHeaders2b`, `skipRowNames2b`).
#[test]
fn nul_separated_names_and_labels_parse_like_tab_separated_ones() {
    let build = |sep: u8| {
        let mut b = Vec::new();
        b.extend_from_slice(b"2DA V2.b\n");
        b.extend_from_slice(&[b'I', b'D', sep, b'N', b'a', b'm', b'e', sep, 0]);
        b.extend_from_slice(&2u32.to_le_bytes());
        b.extend_from_slice(&[b'0', sep, b'1', sep]);
        for off in [0u16, 3, 0, 3] {
            b.extend_from_slice(&off.to_le_bytes());
        }
        b.extend_from_slice(&7u16.to_le_bytes());
        b.extend_from_slice(b"10\0abc\0");
        b
    };
    let with_tabs = TwoDa::parse(&build(b'\t')).unwrap();
    let with_nuls = TwoDa::parse(&build(0)).unwrap();
    assert_eq!(with_tabs, with_nuls);
    assert_eq!(with_nuls.columns, ["ID", "Name"]);
    assert_eq!(with_nuls.rows[1].label, "1");
    assert_eq!(with_nuls.cell(1, 1), Some("abc"));
    // Rewriting canonicalises the separators to TAB; the model is unchanged.
    let rewritten = with_nuls.to_binary().unwrap();
    assert_eq!(rewritten, build(b'\t'));
    assert_eq!(TwoDa::parse(&rewritten).unwrap(), with_nuls);
}

/// `sample_with_stars` with the data-size field zeroed, as several KotOR II
/// override files are written: the cell data runs to the end of the file.
fn sample_zero_declared_size() -> Vec<u8> {
    let mut b = sample_with_stars();
    // 9 header + 9 columns + 4 rows count + 6 labels + 12 offsets = 40.
    assert_eq!(&b[40..42], &13u16.to_le_bytes());
    b[40] = 0;
    b[41] = 0;
    b
}

#[test]
fn a_zero_declared_data_size_means_the_rest_of_the_file() {
    let t = TwoDa::parse(&sample_zero_declared_size()).unwrap();
    assert_eq!(t, sample_model());
}

#[test]
fn a_zero_declared_size_still_checks_offsets_against_the_real_data() {
    let mut b = sample_zero_declared_size();
    // Cut the data short so the cell at offset 8 (`****`) lies outside.
    b.truncate(b.len() - 5);
    assert!(matches!(
        TwoDa::parse(&b),
        Err(TwoDaError::CellOffsetOutOfRange { .. })
    ));
    // No data at all after a zero size, with cells to read.
    let mut b = sample_zero_declared_size();
    b.truncate(42);
    assert!(matches!(
        TwoDa::parse(&b),
        Err(TwoDaError::CellOffsetOutOfRange { .. })
    ));
}

#[test]
fn a_wrong_declared_size_does_not_matter() {
    // 7 is what TSLPatcher leaves after appending cell text; 200 is more than
    // the file holds.
    for declared in [7, 200] {
        let mut b = sample_with_stars();
        b[40] = declared;
        assert_eq!(TwoDa::parse(&b).unwrap(), sample_model(), "{declared}");
        // A cell outside the real data is still an error.
        b.truncate(b.len() - 5);
        assert!(matches!(
            TwoDa::parse(&b),
            Err(TwoDaError::CellOffsetOutOfRange { .. })
        ));
    }
}
