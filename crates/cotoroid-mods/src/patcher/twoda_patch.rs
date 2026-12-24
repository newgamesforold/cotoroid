// SPDX-License-Identifier: GPL-3.0-or-later
//
// Semantics ported from PyKotor tslpatcher/mods/twoda.py, LGPL-3.0, commit a17105870.
// PyKotor is Copyright (c) Nick Hugi and th3w1zard1, LGPL-3.0-or-later.

//! `[2DAList]` application (PyKotor `Modifications2DA.patch_resource`).
//!
//! * `data` is the 2DA to patch, already looked up by the engine as
//!   HoloPatcher's `lookup_resource` does.
//! * `mods.modifiers` run in order with the patcher memory. A modifier that
//!   fails with a *warning-class* error (PyKotor's `WarningError`: a row that
//!   is not found by label, a missing exclusive column, a `LabelIndex` target
//!   without a `label` column, ...) logs a warning and the next modifier
//!   runs. Any other failure (PyKotor's bare `KeyError`, `IndexError`,
//!   `ValueError`: a missing column, a row index past the end, an undefined
//!   token, a non-integer `StrRef#` store) logs an error and stops this file;
//!   the changes made so far are kept, as in PyKotor, and the engine's
//!   strictness decides whether the mod applies.
//! * The KotOR I row caps (`placeables.2da` 256, `upcrystals.2da` 256,
//!   `upgrade.2da` 32, by `!SaveAs`) are enforced after the modifiers; over
//!   the cap the whole file is refused.
//!
//! Deliberate differences from PyKotor, all of them more lenient or safer:
//!
//! * Column names match ASCII case-insensitively (as `TwoDa::column_index`
//!   and the game's own lookups do); PyKotor is case-sensitive.
//! * A negative `RowIndex` is out of range; PyKotor's Python list indexing
//!   would wrap it around to count from the end.
//! * A cell set to the empty string or `****` is an empty cell (`None`).
//! * A `StrRef#` store must fit a `u32` talk table index.
//!
//! With duplicate row labels or exclusive-column matches the *last* row wins,
//! as PyKotor's label dictionary and its non-breaking search loops do.

use cotoroid_formats::twoda::{EMPTY_CELL, TwoDa, TwoDaRow};

use super::PatchError;
use super::log::{ListKind, PatchLog};
use super::memory::{Memory2daValue, PatcherMemory};
use super::model::{RowTarget, RowTargetKind, RowTargetValue, RowValue, TwoDaModifier, TwoDaMods};

/// KotOR I's hard row caps (`Modifications2DA.hardcapped_row_limits`).
const ROW_CAPS: [(&str, usize); 3] = [
    ("placeables.2da", 256),
    ("upcrystals.2da", 256),
    ("upgrade.2da", 32),
];

/// How a modifier failed.
#[derive(Debug)]
enum Fail {
    /// PyKotor `WarningError`: logged, the next modifier runs.
    Warn(String),
    /// Anything else: logged as an error, the file's modifiers stop.
    Crit(String),
}

impl From<PatchError> for Fail {
    fn from(e: PatchError) -> Self {
        Self::Crit(e.to_string())
    }
}

type Res<T> = Result<T, Fail>;

/// Applies one `[2DAList]` file's modifiers to `data`.
///
/// # Errors
///
/// A file that is not a readable 2DA, a table over the KotOR I row cap for
/// its `!SaveAs` name, or one that cannot be written back. Failures of single
/// modifiers are logged, not returned.
pub fn apply_2da(
    mods: &TwoDaMods,
    data: &[u8],
    memory: &mut PatcherMemory,
    log: &mut PatchLog,
) -> Result<Vec<u8>, PatchError> {
    let saveas = mods.target.saveas.as_str();
    let mut twoda = TwoDa::parse(data).map_err(|e| PatchError::Parse {
        what: saveas.to_owned(),
        message: e.to_string(),
    })?;
    apply_modifiers(mods, &mut twoda, memory, log);

    let lower = saveas.to_ascii_lowercase();
    if let Some((_, cap)) = ROW_CAPS.iter().find(|(n, _)| *n == lower) {
        let rows = twoda.row_count();
        if rows > *cap {
            return Err(PatchError::Apply(format!(
                "{saveas} has a max row count of {cap}. Adding more will break the game. \
                 This mod attempted to add {} rows and has not been applied.",
                rows - cap
            )));
        }
    }
    twoda.to_binary().map_err(|e| PatchError::Write {
        what: saveas.to_owned(),
        message: e.to_string(),
    })
}

/// Runs the modifiers over an already parsed table (`Modifications2DA.apply`).
pub fn apply_modifiers(
    mods: &TwoDaMods,
    twoda: &mut TwoDa,
    memory: &mut PatcherMemory,
    log: &mut PatchLog,
) {
    let saveas = Some(mods.target.saveas.as_str());
    let mut done = 0usize;
    for m in &mods.modifiers {
        match apply_one(m, twoda, memory) {
            Ok(()) => done += 1,
            Err(Fail::Warn(msg)) => {
                log.warning(
                    ListKind::TwoDa,
                    saveas,
                    format!("[{}] {msg}", identifier(m)),
                );
            }
            Err(Fail::Crit(msg)) => {
                log.error(
                    ListKind::TwoDa,
                    saveas,
                    format!(
                        "[{}] {msg} (the remaining modifiers of this file were not run)",
                        identifier(m)
                    ),
                );
                break;
            }
        }
    }
    log.note(
        ListKind::TwoDa,
        saveas,
        format!("{done} of {} modifier(s) applied", mods.modifiers.len()),
    );
}

fn identifier(m: &TwoDaModifier) -> &str {
    match m {
        TwoDaModifier::ChangeRow { identifier, .. }
        | TwoDaModifier::AddRow { identifier, .. }
        | TwoDaModifier::CopyRow { identifier, .. }
        | TwoDaModifier::AddColumn { identifier, .. } => identifier,
    }
}

fn apply_one(m: &TwoDaModifier, twoda: &mut TwoDa, memory: &mut PatcherMemory) -> Res<()> {
    match m {
        TwoDaModifier::ChangeRow {
            target,
            cells,
            store_2da,
            store_tlk,
            ..
        } => {
            let row = search(target, twoda, memory)?.ok_or_else(|| {
                Fail::Warn(format!(
                    "The source row was not found during the search: ({:?}, {})",
                    target.kind,
                    target_text(&target.value)
                ))
            })?;
            update_cells(cells, twoda, memory, row)?;
            run_stores(store_2da, store_tlk, twoda, memory, row)
        }
        TwoDaModifier::AddRow {
            exclusive_column,
            row_label,
            cells,
            store_2da,
            store_tlk,
            ..
        } => {
            let existing = match exclusive_column.as_deref().filter(|c| !c.is_empty()) {
                Some(col) => exclusive_row(col, cells, twoda, memory)?,
                None => None,
            };
            let row = if let Some(row) = existing {
                row
            } else {
                let label = row_label
                    .clone()
                    .unwrap_or_else(|| twoda.row_count().to_string());
                push_blank_row(twoda, label)
            };
            update_cells(cells, twoda, memory, row)?;
            run_stores(store_2da, store_tlk, twoda, memory, row)
        }
        TwoDaModifier::CopyRow {
            target,
            exclusive_column,
            row_label,
            cells,
            store_2da,
            store_tlk,
            ..
        } => {
            let label = row_label
                .clone()
                .unwrap_or_else(|| twoda.row_count().to_string());
            let source = search(target, twoda, memory)?.ok_or_else(|| {
                Fail::Warn(format!(
                    "Source row cannot be None. row_label was '{label}'"
                ))
            })?;
            let existing = match exclusive_column.as_deref().filter(|c| !c.is_empty()) {
                Some(col) => exclusive_row(col, cells, twoda, memory)?,
                None => None,
            };
            let copy = twoda.rows[source].cells.clone();
            let row = if let Some(row) = existing {
                // The row already exists: it takes every cell of the source
                // first, then the listed cells on top.
                twoda.rows[row].cells = copy;
                row
            } else {
                twoda.rows.push(TwoDaRow { label, cells: copy });
                twoda.rows.len() - 1
            };
            update_cells(cells, twoda, memory, row)?;
            run_stores(store_2da, store_tlk, twoda, memory, row)
        }
        TwoDaModifier::AddColumn {
            header,
            default,
            index_insert,
            label_insert,
            store_2da,
            ..
        } => add_column(
            header,
            default,
            index_insert,
            label_insert,
            store_2da,
            twoda,
            memory,
        ),
    }
}

fn add_column(
    header: &str,
    default: &str,
    index_insert: &[(u64, RowValue)],
    label_insert: &[(String, RowValue)],
    store_2da: &[(u32, String)],
    twoda: &mut TwoDa,
    memory: &mut PatcherMemory,
) -> Res<()> {
    if twoda.column_index(header).is_some() {
        return Err(Fail::Crit(format!("The header '{header}' already exists.")));
    }
    twoda.columns.push(header.to_owned());
    let col = twoda.columns.len() - 1;
    for row in &mut twoda.rows {
        row.cells.push(cell_value(default));
    }

    for (index, value) in index_insert {
        let text = eval(value, twoda, memory, None)?;
        let row = usize::try_from(*index)
            .ok()
            .filter(|r| *r < twoda.rows.len())
            .ok_or_else(|| Fail::Crit(format!("Row index {index} not found in the 2DA.")))?;
        twoda.rows[row].cells[col] = cell_value(&text);
    }
    for (label, value) in label_insert {
        let text = eval(value, twoda, memory, None)?;
        let row = find_label(twoda, label)
            .ok_or_else(|| Fail::Warn(format!("Could not find row {label} in {header}")))?;
        twoda.rows[row].cells[col] = cell_value(&text);
    }

    for (token, raw) in store_2da {
        let row = if let Some(n) = raw.strip_prefix('I') {
            let index = py_int(n).ok_or_else(|| {
                Fail::Crit(format!(
                    "invalid literal for int(): '{n}' (2DAMEMORY{token}={raw})"
                ))
            })?;
            usize::try_from(index)
                .ok()
                .filter(|r| *r < twoda.rows.len())
                .ok_or_else(|| Fail::Crit(format!("Row index {index} not found in the 2DA.")))?
        } else if let Some(label) = raw.strip_prefix('L') {
            find_label(twoda, label)
                .ok_or_else(|| Fail::Warn(format!("Could not find row {label} in {header}")))?
        } else {
            return Err(Fail::Warn(format!(
                "store_2da dict has an invalid value at {token}: '{raw}'"
            )));
        };
        let cell = twoda.cell(row, col).unwrap_or("").to_owned();
        memory.memory_2da.insert(*token, Memory2daValue::Text(cell));
    }
    Ok(())
}

// ---- rows, cells, searching ----------------------------------------------

/// The part of Python's `int()` the ini files use.
fn py_int(text: &str) -> Option<i64> {
    text.trim().parse::<i64>().ok()
}

/// A written value: the empty string and `****` are empty cells.
fn cell_value(text: &str) -> Option<String> {
    if text.is_empty() || text == EMPTY_CELL {
        None
    } else {
        Some(text.to_owned())
    }
}

fn push_blank_row(twoda: &mut TwoDa, label: String) -> usize {
    let cells = vec![None; twoda.columns.len()];
    twoda.rows.push(TwoDaRow { label, cells });
    twoda.rows.len() - 1
}

/// The column index, or PyKotor's `KeyError` as a critical failure.
fn column(twoda: &TwoDa, name: &str) -> Res<usize> {
    twoda
        .column_index(name)
        .ok_or_else(|| Fail::Crit(format!("The header '{name}' does not exist.")))
}

fn find_label(twoda: &TwoDa, label: &str) -> Option<usize> {
    twoda.rows.iter().rposition(|r| r.label == label)
}

/// `TwoDA.column_max`: one more than the largest integer in the column
/// (cells that are not integers are skipped); 0 for an empty column.
fn column_max(twoda: &TwoDa, name: &str) -> Res<i64> {
    let col = column(twoda, name)?;
    let max = (0..twoda.rows.len())
        .filter_map(|r| py_int(twoda.cell(r, col).unwrap_or("")))
        .fold(-1, i64::max);
    Ok(max.saturating_add(1))
}

/// `TwoDA.label_max`: one more than the largest integer row label.
fn label_max(twoda: &TwoDa) -> i64 {
    twoda
        .rows
        .iter()
        .filter_map(|r| py_int(&r.label))
        .fold(-1, i64::max)
        .saturating_add(1)
}

fn target_text(value: &RowTargetValue) -> String {
    match value {
        RowTargetValue::Index(i) => i.to_string(),
        RowTargetValue::Text(t) => t.clone(),
        RowTargetValue::Memory2da(t) => format!("2DAMEMORY{t}"),
        RowTargetValue::StrRef(t) => format!("StrRef{t}"),
    }
}

fn memory_text(memory: &PatcherMemory, token: u32) -> Res<String> {
    match memory.get_2da(token)? {
        Memory2daValue::Text(s) => Ok(s.clone()),
        Memory2daValue::FieldPath(p) => Err(Fail::Crit(format!(
            "!FieldPath cannot be used in 2DAList patches, got '{}'",
            p.display()
        ))),
    }
}

/// `Target.search`.
fn search(target: &RowTarget, twoda: &TwoDa, memory: &PatcherMemory) -> Res<Option<usize>> {
    let value = match &target.value {
        RowTargetValue::Index(i) => i.to_string(),
        RowTargetValue::Text(t) => t.clone(),
        RowTargetValue::Memory2da(t) => memory_text(memory, *t)?,
        RowTargetValue::StrRef(t) => memory.get_str(*t)?.to_string(),
    };
    match target.kind {
        RowTargetKind::RowIndex => {
            let index = py_int(&value)
                .ok_or_else(|| Fail::Crit(format!("invalid literal for int(): '{value}'")))?;
            usize::try_from(index)
                .ok()
                .filter(|r| *r < twoda.rows.len())
                .map(Some)
                .ok_or_else(|| Fail::Crit(format!("Row index {index} not found in the 2DA.")))
        }
        RowTargetKind::RowLabel => Ok(find_label(twoda, &value)),
        RowTargetKind::LabelColumn => {
            let Some(col) = twoda.column_index("label") else {
                return Err(Fail::Warn(format!(
                    "'label' could not be found in the twoda's headers: (LabelColumn, {value})"
                )));
            };
            let found = (0..twoda.rows.len())
                .rev()
                .find(|r| twoda.cell(*r, col).unwrap_or("") == value);
            found.map(Some).ok_or_else(|| {
                Fail::Warn(format!(
                    "The value '{value}' could not be found in the twoda's columns"
                ))
            })
        }
    }
}

/// The row an exclusive column points at, if the table already has the value.
fn exclusive_row(
    col: &str,
    cells: &[(String, RowValue)],
    twoda: &TwoDa,
    memory: &PatcherMemory,
) -> Res<Option<usize>> {
    let Some((_, value)) = cells.iter().find(|(c, _)| c.eq_ignore_ascii_case(col)) else {
        return Err(Fail::Warn(format!(
            "Exclusive column {col} does not exists"
        )));
    };
    let wanted = eval(value, twoda, memory, None)?;
    if twoda.rows.is_empty() {
        return Ok(None);
    }
    let ci = column(twoda, col)?;
    Ok((0..twoda.rows.len())
        .rev()
        .find(|r| twoda.cell(*r, ci).unwrap_or("") == wanted))
}

/// `RowValue.value`: the text of a value expression, `row` being the row the
/// modifier writes (`None` where PyKotor passes none).
fn eval(
    value: &RowValue,
    twoda: &TwoDa,
    memory: &PatcherMemory,
    row: Option<usize>,
) -> Res<String> {
    Ok(match value {
        RowValue::Constant(s) => s.clone(),
        RowValue::Memory2da(t) => memory_text(memory, *t)?,
        RowValue::StrRef(t) => memory.get_str(*t)?.to_string(),
        RowValue::High(None) => label_max(twoda).to_string(),
        RowValue::High(Some(c)) => column_max(twoda, c)?.to_string(),
        RowValue::RowIndex => row.map_or_else(String::new, |r| r.to_string()),
        RowValue::RowLabel => row.map_or_else(String::new, |r| twoda.rows[r].label.clone()),
        RowValue::RowCell(c) => match row {
            None => String::new(),
            Some(r) => twoda.cell(r, column(twoda, c)?).unwrap_or("").to_owned(),
        },
    })
}

/// `Modify2DA._unpack` then `TwoDARow.update_values`: every value is worked
/// out first, then the cells are written in order (a missing column fails
/// after the cells before it were written, as in PyKotor).
fn update_cells(
    cells: &[(String, RowValue)],
    twoda: &mut TwoDa,
    memory: &PatcherMemory,
    row: usize,
) -> Res<()> {
    let mut values = Vec::with_capacity(cells.len());
    for (name, value) in cells {
        values.push((name, eval(value, twoda, memory, Some(row))?));
    }
    for (name, text) in values {
        let col = column(twoda, name)?;
        twoda.rows[row].cells[col] = cell_value(&text);
    }
    Ok(())
}

fn run_stores(
    store_2da: &[(u32, RowValue)],
    store_tlk: &[(u32, RowValue)],
    twoda: &TwoDa,
    memory: &mut PatcherMemory,
    row: usize,
) -> Res<()> {
    for (token, value) in store_2da {
        let text = eval(value, twoda, memory, Some(row))?;
        memory.memory_2da.insert(*token, Memory2daValue::Text(text));
    }
    for (token, value) in store_tlk {
        let text = eval(value, twoda, memory, Some(row))?;
        let n = py_int(&text)
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| {
                Fail::Crit(format!(
                    "StrRef{token} cannot hold '{text}' (not a talk table index)"
                ))
            })?;
        memory.memory_str.insert(*token, n);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::patcher::model::PatchTarget;

    fn table() -> TwoDa {
        let mut t = TwoDa::new(vec!["label".into(), "name".into(), "id".into()]);
        t.push_row(vec![
            Some("alpha".into()),
            Some("10".into()),
            Some("5".into()),
        ]);
        t.push_row(vec![Some("beta".into()), None, Some("7".into())]);
        t
    }

    fn mods(m: Vec<TwoDaModifier>) -> TwoDaMods {
        TwoDaMods {
            target: PatchTarget::new("t.2da", false, "Override"),
            modifiers: m,
        }
    }

    fn c(s: &str) -> RowValue {
        RowValue::Constant(s.into())
    }

    #[test]
    fn helpers_follow_pykotor() {
        let t = table();
        assert_eq!(column_max(&t, "id").unwrap(), 8);
        assert_eq!(column_max(&t, "label").unwrap(), 0);
        assert_eq!(label_max(&t), 2);
        assert_eq!(py_int(" 12 "), Some(12));
        assert_eq!(cell_value("****"), None);
        assert_eq!(cell_value("x"), Some("x".into()));
    }

    #[test]
    fn negative_row_index_is_out_of_range() {
        let t = table();
        let target = RowTarget {
            kind: RowTargetKind::RowIndex,
            value: RowTargetValue::Index(-1),
        };
        assert!(matches!(
            search(&target, &t, &PatcherMemory::default()),
            Err(Fail::Crit(_))
        ));
    }

    #[test]
    fn warning_continues_and_critical_stops() {
        let mut t = table();
        let miss = TwoDaModifier::ChangeRow {
            identifier: "miss".into(),
            target: RowTarget {
                kind: RowTargetKind::RowLabel,
                value: RowTargetValue::Text("nope".into()),
            },
            cells: vec![],
            store_2da: vec![],
            store_tlk: vec![],
        };
        let bad_col = TwoDaModifier::ChangeRow {
            identifier: "badcol".into(),
            target: RowTarget {
                kind: RowTargetKind::RowIndex,
                value: RowTargetValue::Index(0),
            },
            cells: vec![("nothere".into(), c("1"))],
            store_2da: vec![],
            store_tlk: vec![],
        };
        let after = TwoDaModifier::AddRow {
            identifier: "after".into(),
            exclusive_column: None,
            row_label: None,
            cells: vec![],
            store_2da: vec![],
            store_tlk: vec![],
        };
        let m = mods(vec![miss, after.clone(), bad_col, after]);
        let mut log = PatchLog::default();
        apply_modifiers(&m, &mut t, &mut PatcherMemory::default(), &mut log);
        assert_eq!(log.warnings(), 1);
        assert_eq!(log.errors(), 1);
        // The row added before the critical failure stays; the one after never ran.
        assert_eq!(t.row_count(), 3);
    }
}
