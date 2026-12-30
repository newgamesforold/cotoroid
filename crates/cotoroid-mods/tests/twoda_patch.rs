// SPDX-License-Identifier: GPL-3.0-or-later

//! The `[2DAList]` patcher on synthetic tables, plus one run through the
//! apply engine on a tiny fake install (no game content).

#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::{Path, PathBuf};

use cotoroid_formats::tlk::{Tlk, TlkRecord};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_mods::apply::{ActiveMod, ModStatus, resolve};
use cotoroid_mods::detect::detect;
use cotoroid_mods::patcher::memory::{Memory2daValue, PatcherMemory};
use cotoroid_mods::patcher::model::{
    PatchTarget, RowTarget, RowTargetKind, RowTargetValue, RowValue, TwoDaModifier, TwoDaMods,
};
use cotoroid_mods::patcher::twoda_patch::apply_2da;
use cotoroid_mods::patcher::{LogLevel, PatchLog};
use cotoroid_mods::reconcile::default_options;
use cotoroid_mods::vfs::VirtualInstall;
use proptest::prelude::*;

// ---- builders --------------------------------------------------------------

fn s(x: &str) -> Option<String> {
    Some(x.to_owned())
}

/// label, name, id; rows labelled alpha/beta/gamma like the label column.
fn table() -> TwoDa {
    let mut t = TwoDa::new(vec!["label".into(), "name".into(), "id".into()]);
    t.push_row(vec![s("alpha"), s("10"), s("5")]);
    t.push_row(vec![s("beta"), None, s("7")]);
    t.push_row(vec![s("gamma"), s("30"), s("2")]);
    for r in &mut t.rows {
        r.label = r.cells[0].clone().unwrap();
    }
    t
}

fn mods(name: &str, modifiers: Vec<TwoDaModifier>) -> TwoDaMods {
    TwoDaMods {
        target: PatchTarget::new(name, false, "Override"),
        modifiers,
    }
}

fn c(v: &str) -> RowValue {
    RowValue::Constant(v.to_owned())
}

fn cells(pairs: &[(&str, RowValue)]) -> Vec<(String, RowValue)> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect()
}

fn by_index(i: i64) -> RowTarget {
    RowTarget {
        kind: RowTargetKind::RowIndex,
        value: RowTargetValue::Index(i),
    }
}

fn by_label(l: &str) -> RowTarget {
    RowTarget {
        kind: RowTargetKind::RowLabel,
        value: RowTargetValue::Text(l.to_owned()),
    }
}

fn by_label_column(l: &str) -> RowTarget {
    RowTarget {
        kind: RowTargetKind::LabelColumn,
        value: RowTargetValue::Text(l.to_owned()),
    }
}

fn change(target: RowTarget, cells: Vec<(String, RowValue)>) -> TwoDaModifier {
    TwoDaModifier::ChangeRow {
        identifier: "change".into(),
        target,
        cells,
        store_2da: vec![],
        store_tlk: vec![],
    }
}

fn add(
    exclusive: Option<&str>,
    label: Option<&str>,
    cells: Vec<(String, RowValue)>,
) -> TwoDaModifier {
    TwoDaModifier::AddRow {
        identifier: "add".into(),
        exclusive_column: exclusive.map(str::to_owned),
        row_label: label.map(str::to_owned),
        cells,
        store_2da: vec![],
        store_tlk: vec![],
    }
}

fn copy(
    target: RowTarget,
    exclusive: Option<&str>,
    label: Option<&str>,
    cells: Vec<(String, RowValue)>,
) -> TwoDaModifier {
    TwoDaModifier::CopyRow {
        identifier: "copy".into(),
        target,
        exclusive_column: exclusive.map(str::to_owned),
        row_label: label.map(str::to_owned),
        cells,
        store_2da: vec![],
        store_tlk: vec![],
    }
}

struct Out {
    table: TwoDa,
    log: PatchLog,
    memory: PatcherMemory,
}

fn run_with(
    base: &TwoDa,
    name: &str,
    modifiers: Vec<TwoDaModifier>,
    mut memory: PatcherMemory,
) -> Out {
    let mut log = PatchLog::default();
    let bytes = apply_2da(
        &mods(name, modifiers),
        &base.to_binary().unwrap(),
        &[("upgrade.2da", 32)],
        &mut memory,
        &mut log,
    )
    .unwrap();
    Out {
        table: TwoDa::parse(&bytes).unwrap(),
        log,
        memory,
    }
}

fn run(modifiers: Vec<TwoDaModifier>) -> Out {
    run_with(&table(), "t.2da", modifiers, PatcherMemory::default())
}

fn labels(t: &TwoDa) -> Vec<&str> {
    t.rows.iter().map(|r| r.label.as_str()).collect()
}

fn text(m: &PatcherMemory, token: u32) -> String {
    m.get_2da(token).unwrap().as_text()
}

// ---- ChangeRow and targeting ----------------------------------------------

#[test]
fn change_row_by_index_label_and_label_column() {
    let o = run(vec![
        change(by_index(0), cells(&[("name", c("zero"))])),
        change(by_label("beta"), cells(&[("name", c("one"))])),
        change(by_label_column("gamma"), cells(&[("name", c("two"))])),
    ]);
    assert_eq!(o.log.errors() + o.log.warnings(), 0);
    assert_eq!(o.table.cell_by_name(0, "name"), Some("zero"));
    assert_eq!(o.table.cell_by_name(1, "name"), Some("one"));
    assert_eq!(o.table.cell_by_name(2, "name"), Some("two"));
    // Untouched cells stay.
    assert_eq!(o.table.cell_by_name(0, "id"), Some("5"));
}

#[test]
fn empty_cells_and_star_values() {
    let o = run(vec![
        change(by_index(0), cells(&[("name", c("****")), ("id", c(""))])),
        change(by_index(1), cells(&[("name", c("x"))])),
    ]);
    assert_eq!(o.table.cell_by_name(0, "name"), None);
    assert_eq!(o.table.cell_by_name(0, "id"), None);
    assert_eq!(o.table.cell_by_name(1, "name"), Some("x"));
}

#[test]
fn column_names_match_case_insensitively() {
    let o = run(vec![change(by_index(0), cells(&[("NAME", c("up"))]))]);
    assert_eq!(o.log.errors(), 0);
    assert_eq!(o.table.cell_by_name(0, "name"), Some("up"));
}

#[test]
fn targets_resolve_memory_and_strref_tokens() {
    let mut memory = PatcherMemory::default();
    memory
        .memory_2da
        .insert(1, Memory2daValue::Text("2".into()));
    memory
        .memory_2da
        .insert(2, Memory2daValue::Text("beta".into()));
    memory.memory_str.insert(4, 0);
    let by = |kind, value| RowTarget { kind, value };
    let o = run_with(
        &table(),
        "t.2da",
        vec![
            change(
                by(RowTargetKind::RowIndex, RowTargetValue::Memory2da(1)),
                cells(&[("name", c("m1"))]),
            ),
            change(
                by(RowTargetKind::RowLabel, RowTargetValue::Memory2da(2)),
                cells(&[("name", c("m2"))]),
            ),
            change(
                by(RowTargetKind::RowIndex, RowTargetValue::StrRef(4)),
                cells(&[("name", c("m3"))]),
            ),
        ],
        memory,
    );
    assert_eq!(o.log.errors() + o.log.warnings(), 0);
    assert_eq!(o.table.cell_by_name(2, "name"), Some("m1"));
    assert_eq!(o.table.cell_by_name(1, "name"), Some("m2"));
    assert_eq!(o.table.cell_by_name(0, "name"), Some("m3"));
}

#[test]
fn missing_label_and_label_column_values_warn_and_continue() {
    let o = run(vec![
        change(by_label("nope"), cells(&[("name", c("x"))])),
        change(by_label_column("nope"), cells(&[("name", c("x"))])),
        change(by_index(0), cells(&[("name", c("after"))])),
    ]);
    assert_eq!(o.log.warnings(), 2);
    assert_eq!(o.log.errors(), 0);
    assert_eq!(o.table.cell_by_name(0, "name"), Some("after"));
}

#[test]
fn label_index_needs_a_label_column() {
    let mut t = TwoDa::new(vec!["name".into()]);
    t.push_row(vec![s("a")]);
    let o = run_with(
        &t,
        "t.2da",
        vec![change(by_label_column("a"), cells(&[("name", c("b"))]))],
        PatcherMemory::default(),
    );
    assert_eq!(o.log.warnings(), 1);
    assert_eq!(o.table.cell_by_name(0, "name"), Some("a"));
}

#[test]
fn row_index_past_the_end_or_negative_stops_the_file() {
    for bad in [3, -1] {
        let o = run(vec![
            change(by_index(bad), cells(&[("name", c("x"))])),
            change(by_index(0), cells(&[("name", c("never"))])),
        ]);
        assert_eq!(o.log.errors(), 1, "index {bad}");
        assert_eq!(o.table.cell_by_name(0, "name"), Some("10"));
    }
}

#[test]
fn a_missing_column_is_an_error_and_keeps_earlier_cells() {
    let o = run(vec![change(
        by_index(0),
        cells(&[("name", c("kept")), ("nothere", c("x"))]),
    )]);
    assert_eq!(o.log.errors(), 1);
    let msg = &o
        .log
        .entries
        .iter()
        .find(|e| e.level == LogLevel::Error)
        .unwrap()
        .message;
    assert!(msg.contains("nothere"), "{msg}");
    assert_eq!(o.table.cell_by_name(0, "name"), Some("kept"));
}

// ---- AddRow ----------------------------------------------------------------

#[test]
fn add_row_defaults_the_label_to_the_new_index() {
    let o = run(vec![
        add(None, None, cells(&[("name", c("n"))])),
        add(None, Some("custom"), cells(&[("id", c("9"))])),
    ]);
    assert_eq!(labels(&o.table), ["alpha", "beta", "gamma", "3", "custom"]);
    assert_eq!(o.table.cell_by_name(3, "name"), Some("n"));
    assert_eq!(o.table.cell_by_name(3, "id"), None);
    assert_eq!(o.table.cell_by_name(4, "id"), Some("9"));
}

#[test]
fn add_row_exclusive_column_turns_the_add_into_a_change() {
    let o = run(vec![
        add(
            Some("label"),
            None,
            cells(&[("label", c("beta")), ("name", c("changed"))]),
        ),
        add(
            Some("label"),
            None,
            cells(&[("label", c("delta")), ("name", c("fresh"))]),
        ),
    ]);
    assert_eq!(o.log.errors() + o.log.warnings(), 0);
    assert_eq!(o.table.row_count(), 4);
    assert_eq!(o.table.cell_by_name(1, "name"), Some("changed"));
    assert_eq!(o.table.cell_by_name(1, "id"), Some("7"));
    assert_eq!(o.table.rows[3].label, "3");
    assert_eq!(o.table.cell_by_name(3, "label"), Some("delta"));
}

#[test]
fn exclusive_column_not_among_the_cells_warns() {
    let o = run(vec![add(Some("id"), None, cells(&[("name", c("n"))]))]);
    assert_eq!(o.log.warnings(), 1);
    assert_eq!(o.table.row_count(), 3);
}

#[test]
fn exclusive_match_on_an_empty_cell_value() {
    // beta's name is empty, so an exclusive empty name matches it.
    let o = run(vec![add(
        Some("name"),
        None,
        cells(&[("name", c("")), ("id", c("99"))]),
    )]);
    assert_eq!(o.table.row_count(), 3);
    assert_eq!(o.table.cell_by_name(1, "id"), Some("99"));
}

// ---- CopyRow ---------------------------------------------------------------

#[test]
fn copy_row_copies_then_overrides() {
    let o = run(vec![copy(
        by_label("alpha"),
        None,
        Some("alpha2"),
        cells(&[("id", c("50"))]),
    )]);
    assert_eq!(o.table.row_count(), 4);
    assert_eq!(o.table.rows[3].label, "alpha2");
    assert_eq!(o.table.cell_by_name(3, "label"), Some("alpha"));
    assert_eq!(o.table.cell_by_name(3, "name"), Some("10"));
    assert_eq!(o.table.cell_by_name(3, "id"), Some("50"));
}

#[test]
fn copy_row_exclusive_overwrites_an_existing_row_with_the_source() {
    let o = run(vec![copy(
        by_index(0),
        Some("label"),
        None,
        cells(&[("label", c("gamma")), ("id", c("77"))]),
    )]);
    assert_eq!(o.table.row_count(), 3);
    // gamma took alpha's cells, then the listed ones.
    assert_eq!(o.table.cell_by_name(2, "name"), Some("10"));
    assert_eq!(o.table.cell_by_name(2, "label"), Some("gamma"));
    assert_eq!(o.table.cell_by_name(2, "id"), Some("77"));
    assert_eq!(o.table.rows[2].label, "gamma");
}

#[test]
fn copy_row_without_a_source_warns() {
    let o = run(vec![copy(by_label("nope"), None, None, vec![])]);
    assert_eq!(o.log.warnings(), 1);
    assert_eq!(o.table.row_count(), 3);
}

// ---- values: high(), RowIndex, RowLabel, tokens -----------------------------

#[test]
fn high_takes_column_maximum_plus_one() {
    let o = run(vec![
        add(
            None,
            None,
            cells(&[("id", RowValue::High(Some("id".into())))]),
        ),
        add(
            None,
            None,
            cells(&[("id", RowValue::High(Some("id".into())))]),
        ),
    ]);
    assert_eq!(o.table.cell_by_name(3, "id"), Some("8"));
    assert_eq!(o.table.cell_by_name(4, "id"), Some("9"));
}

#[test]
fn high_over_row_labels_counts_the_row_being_added() {
    // PyKotor adds the row before working values out, so labels "0".."n-1"
    // plus the new row's own default label give n+1.
    let mut t = TwoDa::new(vec!["id".into()]);
    t.push_row(vec![s("1")]);
    t.push_row(vec![s("2")]);
    let o = run_with(
        &t,
        "t.2da",
        vec![add(None, None, cells(&[("id", RowValue::High(None))]))],
        PatcherMemory::default(),
    );
    assert_eq!(o.table.cell_by_name(2, "id"), Some("3"));
}

#[test]
fn row_index_and_row_label_values() {
    let o = run(vec![add(
        None,
        Some("lbl"),
        cells(&[("name", RowValue::RowIndex), ("id", RowValue::RowLabel)]),
    )]);
    assert_eq!(o.table.cell_by_name(3, "name"), Some("3"));
    assert_eq!(o.table.cell_by_name(3, "id"), Some("lbl"));
}

#[test]
fn memory_store_then_use_in_a_later_modifier() {
    let store_idx = TwoDaModifier::AddRow {
        identifier: "a".into(),
        exclusive_column: None,
        row_label: None,
        cells: cells(&[("name", c("made"))]),
        store_2da: vec![(1, RowValue::RowIndex), (2, RowValue::RowLabel)],
        store_tlk: vec![],
    };
    let o = run(vec![
        store_idx,
        // 2DAMEMORY1 is the new row's index: change it by index.
        change(
            RowTarget {
                kind: RowTargetKind::RowIndex,
                value: RowTargetValue::Memory2da(1),
            },
            cells(&[("id", RowValue::Memory2da(2))]),
        ),
    ]);
    assert_eq!(o.log.errors() + o.log.warnings(), 0);
    assert_eq!(text(&o.memory, 1), "3");
    assert_eq!(o.table.cell_by_name(3, "id"), Some("3"));
}

#[test]
fn change_row_stores_cells_into_memory() {
    let m = TwoDaModifier::ChangeRow {
        identifier: "c".into(),
        target: by_label("alpha"),
        cells: vec![],
        store_2da: vec![(5, RowValue::RowCell("name".into()))],
        store_tlk: vec![(6, RowValue::RowCell("id".into()))],
    };
    let o = run(vec![m]);
    assert_eq!(text(&o.memory, 5), "10");
    assert_eq!(o.memory.get_str(6).unwrap(), 5);
}

#[test]
fn strref_token_in_a_cell() {
    let mut memory = PatcherMemory::default();
    memory.memory_str.insert(3, 123_456);
    let o = run_with(
        &table(),
        "t.2da",
        vec![change(by_index(1), cells(&[("name", RowValue::StrRef(3))]))],
        memory,
    );
    assert_eq!(o.table.cell_by_name(1, "name"), Some("123456"));
}

#[test]
fn undefined_tokens_and_bad_strref_stores_are_errors() {
    let o = run(vec![change(
        by_index(0),
        cells(&[("name", RowValue::Memory2da(9))]),
    )]);
    assert_eq!(o.log.errors(), 1);
    assert_eq!(o.table.cell_by_name(0, "name"), Some("10"));

    let m = TwoDaModifier::ChangeRow {
        identifier: "c".into(),
        target: by_label("alpha"),
        cells: vec![],
        store_2da: vec![],
        store_tlk: vec![(1, RowValue::RowLabel)],
    };
    assert_eq!(run(vec![m]).log.errors(), 1);
}

#[test]
fn a_field_path_in_memory_cannot_be_used() {
    let mut memory = PatcherMemory::default();
    memory.memory_2da.insert(
        1,
        Memory2daValue::FieldPath(cotoroid_mods::patcher::model::GffPath::parse("A\\B")),
    );
    let o = run_with(
        &table(),
        "t.2da",
        vec![change(
            by_index(0),
            cells(&[("name", RowValue::Memory2da(1))]),
        )],
        memory,
    );
    assert_eq!(o.log.errors(), 1);
}

// ---- AddColumn -------------------------------------------------------------

fn add_column(
    header: &str,
    default: &str,
    index_insert: Vec<(u64, RowValue)>,
    label_insert: Vec<(String, RowValue)>,
    store_2da: Vec<(u32, String)>,
) -> TwoDaModifier {
    TwoDaModifier::AddColumn {
        identifier: "col".into(),
        header: header.into(),
        default: default.into(),
        index_insert,
        label_insert,
        store_2da,
    }
}

#[test]
fn add_column_with_default_index_and_label_entries_and_stores() {
    let o = run(vec![add_column(
        "extra",
        "d",
        vec![(0, c("i0"))],
        vec![("gamma".into(), c("lg"))],
        vec![(1, "I0".into()), (2, "Lgamma".into()), (3, "I1".into())],
    )]);
    assert_eq!(o.log.errors() + o.log.warnings(), 0);
    assert_eq!(o.table.columns, ["label", "name", "id", "extra"]);
    assert_eq!(o.table.cell_by_name(0, "extra"), Some("i0"));
    assert_eq!(o.table.cell_by_name(1, "extra"), Some("d"));
    assert_eq!(o.table.cell_by_name(2, "extra"), Some("lg"));
    assert_eq!(text(&o.memory, 1), "i0");
    assert_eq!(text(&o.memory, 2), "lg");
    assert_eq!(text(&o.memory, 3), "d");
}

#[test]
fn add_column_empty_default_and_token_values() {
    let mut memory = PatcherMemory::default();
    memory.memory_str.insert(1, 77);
    memory
        .memory_2da
        .insert(2, Memory2daValue::Text("from_mem".into()));
    let o = run_with(
        &table(),
        "t.2da",
        vec![add_column(
            "extra",
            "",
            vec![(0, RowValue::StrRef(1)), (1, RowValue::Memory2da(2))],
            vec![],
            vec![],
        )],
        memory,
    );
    assert_eq!(o.table.cell_by_name(0, "extra"), Some("77"));
    assert_eq!(o.table.cell_by_name(1, "extra"), Some("from_mem"));
    assert_eq!(o.table.cell_by_name(2, "extra"), None);
}

#[test]
fn add_column_errors() {
    // An existing header is an error that stops the file.
    let o = run(vec![add_column("name", "x", vec![], vec![], vec![])]);
    assert_eq!(o.log.errors(), 1);
    // A row index past the end is an error.
    let o = run(vec![add_column(
        "e",
        "x",
        vec![(9, c("v"))],
        vec![],
        vec![],
    )]);
    assert_eq!(o.log.errors(), 1);
    // An unknown label warns (the column stays).
    let o = run(vec![add_column(
        "e",
        "x",
        vec![],
        vec![("zzz".into(), c("v"))],
        vec![],
    )]);
    assert_eq!(o.log.warnings(), 1);
    assert_eq!(o.table.columns.len(), 4);
    // A store that is neither I# nor L<label> warns.
    let o = run(vec![add_column(
        "e",
        "x",
        vec![],
        vec![],
        vec![(1, "Q1".into())],
    )]);
    assert_eq!(o.log.warnings(), 1);
}

// ---- file-level ------------------------------------------------------------

#[test]
fn row_caps_refuse_the_whole_file() {
    let mut t = TwoDa::new(vec!["id".into()]);
    for i in 0..32 {
        t.push_row(vec![Some(i.to_string())]);
    }
    let mut log = PatchLog::default();
    let m = mods(
        "UPGRADE.2da",
        vec![add(None, None, cells(&[("id", c("x"))]))],
    );
    let err = apply_2da(
        &m,
        &t.to_binary().unwrap(),
        &[("upgrade.2da", 32)],
        &mut PatcherMemory::default(),
        &mut log,
    )
    .unwrap_err();
    assert!(err.to_string().contains("max row count of 32"), "{err}");
    // Without caps, as in KotOR II, so is any length.
    assert!(
        apply_2da(
            &m,
            &t.to_binary().unwrap(),
            &[],
            &mut PatcherMemory::default(),
            &mut log
        )
        .is_ok()
    );
    // The same table under another name is fine.
    let ok = mods("other.2da", m.modifiers.clone());
    assert!(
        apply_2da(
            &ok,
            &t.to_binary().unwrap(),
            &[("upgrade.2da", 32)],
            &mut PatcherMemory::default(),
            &mut log
        )
        .is_ok()
    );
}

#[test]
fn a_file_that_is_not_a_2da_is_an_error() {
    let mut log = PatchLog::default();
    let err = apply_2da(
        &mods("t.2da", vec![]),
        b"nope",
        &[("upgrade.2da", 32)],
        &mut PatcherMemory::default(),
        &mut log,
    )
    .unwrap_err();
    assert!(err.to_string().contains("t.2da"), "{err}");
}

#[test]
fn output_is_deterministic_binary() {
    let m = vec![add(None, None, cells(&[("name", c("n"))]))];
    let a = run(m.clone());
    let b = run(m);
    assert_eq!(a.table, b.table);
}

// ---- through the engine ----------------------------------------------------

fn write(path: &Path, bytes: impl AsRef<[u8]>) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

struct Fx {
    dir: tempfile::TempDir,
}

impl Fx {
    fn new() -> Self {
        let fx = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        let mut t = Tlk::new(0);
        t.push(TlkRecord::with_text("zero").unwrap());
        write(&fx.base().join("dialog.tlk"), t.to_bytes().unwrap());
        write(&fx.base().join("Override/filler.tga"), b"x");
        fx
    }

    fn base(&self) -> PathBuf {
        self.dir.path().join("base")
    }

    fn vfs(&self) -> VirtualInstall {
        VirtualInstall::open(&self.base(), &self.dir.path().join("cache")).unwrap()
    }

    fn patcher(&self, name: &str, ini: &str, files: &[(&str, Vec<u8>)]) -> PathBuf {
        let root = self.dir.path().join("mods").join(name);
        write(&root.join("tslpatchdata/changes.ini"), ini);
        for (f, b) in files {
            write(&root.join("tslpatchdata").join(f), b);
        }
        root
    }
}

fn active(root: &Path) -> ActiveMod {
    let d = detect(root).unwrap();
    ActiveMod {
        name: root.file_name().unwrap().to_string_lossy().into_owned(),
        sha256: "-".into(),
        root: Some(root.to_path_buf()),
        options: default_options(&d.options),
        detection: Some(d),
        strict_shadowing: false,
    }
}

const INI: &str = "[2DAList]\nTable0=spells.2da\n\
    [spells.2da]\nChangeRow0=c\nAddRow0=a\nAddColumn0=k\n\
    [c]\nRowLabel=beta\nname=edited\n2DAMEMORY1=RowIndex\n\
    [a]\nlabel=delta\nid=high()\nname=2DAMEMORY1\n\
    [k]\nColumnLabel=extra\nDefaultValue=****\nI0=first\nL3=last\n";

fn check_patched(t: &TwoDa) {
    assert_eq!(t.columns, ["label", "name", "id", "extra"]);
    assert_eq!(t.row_count(), 4);
    assert_eq!(t.cell_by_name(1, "name"), Some("edited"));
    assert_eq!(t.cell_by_name(3, "label"), Some("delta"));
    assert_eq!(t.cell_by_name(3, "id"), Some("8"));
    assert_eq!(t.cell_by_name(3, "name"), Some("1"));
    assert_eq!(t.cell_by_name(0, "extra"), Some("first"));
    assert_eq!(t.cell_by_name(1, "extra"), None);
    assert_eq!(t.cell_by_name(3, "extra"), Some("last"));
}

#[test]
fn a_2dalist_entry_patches_the_mods_own_copy_when_the_destination_lacks_it() {
    let fx = Fx::new();
    let m = fx.patcher(
        "tables",
        INI,
        &[("spells.2da", table().to_binary().unwrap())],
    );
    let mut vfs = fx.vfs();
    let plan = resolve(&mut vfs, &[active(&m)]);
    assert_eq!(
        plan.mods[0].status,
        ModStatus::Applied,
        "{:?}",
        plan.mods[0].log
    );
    let out = vfs.read("override/spells.2da").unwrap().unwrap();
    check_patched(&TwoDa::parse(&out).unwrap());
}

#[test]
fn a_2dalist_entry_patches_the_destinations_copy() {
    let fx = Fx::new();
    write(
        &fx.base().join("Override/spells.2da"),
        table().to_binary().unwrap(),
    );
    // The mod ships a different table that must be ignored.
    let mut other = TwoDa::new(vec!["label".into()]);
    other.push_row(vec![s("zzz")]);
    let m = fx.patcher("tables", INI, &[("spells.2da", other.to_binary().unwrap())]);
    let mut vfs = fx.vfs();
    let plan = resolve(&mut vfs, &[active(&m)]);
    assert_eq!(
        plan.mods[0].status,
        ModStatus::Applied,
        "{:?}",
        plan.mods[0].log
    );
    let out = vfs.read("override/spells.2da").unwrap().unwrap();
    check_patched(&TwoDa::parse(&out).unwrap());
}

#[test]
fn engine_reports_a_critical_2da_failure_as_an_error() {
    let fx = Fx::new();
    let ini =
        "[2DAList]\nTable0=spells.2da\n[spells.2da]\nChangeRow0=c\n[c]\nRowIndex=0\nbogus=1\n";
    let m = fx.patcher("bad", ini, &[("spells.2da", table().to_binary().unwrap())]);
    let mut vfs = fx.vfs();
    let plan = resolve(&mut vfs, &[active(&m)]);
    assert!(plan.mods[0].blocks_apply());
    assert!(
        plan.mods[0]
            .log
            .entries
            .iter()
            .any(|e| e.level == LogLevel::Error && e.message.contains("bogus"))
    );
}

// ---- proptest --------------------------------------------------------------

fn arb_value() -> impl Strategy<Value = RowValue> {
    prop_oneof![
        "[a-z0-9*]{0,5}".prop_map(RowValue::Constant),
        (0u32..4).prop_map(RowValue::Memory2da),
        (0u32..4).prop_map(RowValue::StrRef),
        prop_oneof![
            Just(None),
            Just(Some("id".to_owned())),
            Just(Some("zz".to_owned()))
        ]
        .prop_map(RowValue::High),
        Just(RowValue::RowIndex),
        Just(RowValue::RowLabel),
        prop_oneof![Just("name".to_owned()), Just("zz".to_owned())].prop_map(RowValue::RowCell),
    ]
}

fn arb_cells() -> impl Strategy<Value = Vec<(String, RowValue)>> {
    proptest::collection::vec(
        (
            prop_oneof![
                Just("label".to_owned()),
                Just("name".to_owned()),
                Just("id".to_owned()),
                Just("zz".to_owned())
            ],
            arb_value(),
        ),
        0..4,
    )
}

fn arb_target() -> impl Strategy<Value = RowTarget> {
    prop_oneof![
        (-2i64..6).prop_map(by_index),
        "[a-z]{0,6}".prop_map(|l| by_label(&l)),
        "[a-z]{0,6}".prop_map(|l| by_label_column(&l)),
        (0u32..4).prop_map(|t| RowTarget {
            kind: RowTargetKind::RowIndex,
            value: RowTargetValue::Memory2da(t)
        }),
        (0u32..4).prop_map(|t| RowTarget {
            kind: RowTargetKind::RowLabel,
            value: RowTargetValue::StrRef(t)
        }),
    ]
}

fn arb_excl() -> impl Strategy<Value = Option<String>> {
    prop_oneof![
        Just(None),
        Just(Some("label".to_owned())),
        Just(Some("id".to_owned())),
        Just(Some("zz".to_owned()))
    ]
}

fn arb_label() -> impl Strategy<Value = Option<String>> {
    prop_oneof![Just(None), "[a-z0-9]{0,4}".prop_map(Some)]
}

fn arb_modifier() -> impl Strategy<Value = TwoDaModifier> {
    prop_oneof![
        (arb_target(), arb_cells(), arb_stores(), arb_stores()).prop_map(
            |(target, cells, store_2da, store_tlk)| TwoDaModifier::ChangeRow {
                identifier: "p".into(),
                target,
                cells,
                store_2da,
                store_tlk
            }
        ),
        (
            arb_excl(),
            arb_label(),
            arb_cells(),
            arb_stores(),
            arb_stores()
        )
            .prop_map(
                |(exclusive_column, row_label, cells, store_2da, store_tlk)| {
                    TwoDaModifier::AddRow {
                        identifier: "p".into(),
                        exclusive_column,
                        row_label,
                        cells,
                        store_2da,
                        store_tlk,
                    }
                }
            ),
        (
            arb_target(),
            arb_excl(),
            arb_label(),
            arb_cells(),
            arb_stores(),
            arb_stores()
        )
            .prop_map(
                |(target, exclusive_column, row_label, cells, store_2da, store_tlk)| {
                    TwoDaModifier::CopyRow {
                        identifier: "p".into(),
                        target,
                        exclusive_column,
                        row_label,
                        cells,
                        store_2da,
                        store_tlk,
                    }
                }
            ),
        (
            prop_oneof![Just("name".to_owned()), "[a-z]{1,4}".prop_map(String::from)],
            "[a-z*]{0,3}",
            proptest::collection::vec((0u64..6, arb_value()), 0..3),
            proptest::collection::vec(("[a-z]{0,5}", arb_value()), 0..3),
            proptest::collection::vec((0u32..4, "[ILQ][a-z0-9]{0,4}".prop_map(String::from)), 0..3),
        )
            .prop_map(|(header, default, index_insert, label_insert, store_2da)| {
                TwoDaModifier::AddColumn {
                    identifier: "p".into(),
                    header,
                    default,
                    index_insert,
                    label_insert,
                    store_2da,
                }
            }),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn arbitrary_modifier_sequences_never_panic(
        modifiers in proptest::collection::vec(arb_modifier(), 0..8)
    ) {
        let mut memory = PatcherMemory::default();
        memory.memory_2da.insert(0, Memory2daValue::Text("1".into()));
        memory.memory_str.insert(0, 2);
        let mut log = PatchLog::default();
        let result = apply_2da(
            &mods("p.2da", modifiers),
            &table().to_binary().unwrap(), &[("upgrade.2da", 32)],
            &mut memory,
            &mut log,
        );
        // Whatever happened, a returned table parses again.
        if let Ok(bytes) = result {
            prop_assert!(TwoDa::parse(&bytes).is_ok());
        }
    }
}

fn arb_stores() -> impl Strategy<Value = Vec<(u32, RowValue)>> {
    proptest::collection::vec((0u32..4, arb_value()), 0..2)
}
