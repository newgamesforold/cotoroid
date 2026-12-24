// SPDX-License-Identifier: GPL-3.0-or-later

//! Which modules are kept when the player leaves them (`modulesave.2da`,
//! ADR-0023 amendment 13).
//!
//! * `includeinsave`: `0` means the module is never kept. Leaving it drops
//!   its state, pending delayed work included, and the next visit loads it
//!   fresh A module the table does not list is kept.
//! * `savegroup` names the group a kept module belongs to.
//! * `deletesavegrouponenter` on a module's row names a group: entering
//!   that module drops every kept module of the group.
//!
//! Content, read again on a load and a restore, never saved. Without the
//! table every module is kept and nothing is dropped on entry.

use std::collections::BTreeMap;

use cotoroid_formats::twoda::TwoDa;

/// One row of the table.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Row {
    kept: bool,
    group: Option<String>,
    deletes: Option<String>,
}

/// `modulesave.2da`, by lowercase module name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModuleSaveTable {
    rows: BTreeMap<String, Row>,
}

impl ModuleSaveTable {
    /// Reads the table. A row without a module name is skipped; a blank or
    /// unreadable `includeinsave` counts as kept.
    #[must_use]
    pub fn from_twoda(table: &TwoDa) -> Self {
        let text = |row: usize, column: &str| {
            table
                .cell_by_name(row, column)
                .map(str::trim)
                .filter(|c| !c.is_empty() && *c != "****")
                .map(str::to_ascii_lowercase)
        };
        let rows = (0..table.row_count())
            .filter_map(|row| {
                let name = text(row, "modulename")?;
                let kept = text(row, "includeinsave").is_none_or(|v| v != "0");
                Some((
                    name,
                    Row {
                        kept,
                        group: text(row, "savegroup"),
                        deletes: text(row, "deletesavegrouponenter"),
                    },
                ))
            })
            .collect();
        Self { rows }
    }

    /// Whether `module` is kept when the player leaves it.
    #[must_use]
    pub fn kept(&self, module: &str) -> bool {
        self.rows.get(module).is_none_or(|r| r.kept)
    }

    /// The save group of `module`, if it has one.
    #[must_use]
    pub fn group(&self, module: &str) -> Option<&str> {
        self.rows.get(module)?.group.as_deref()
    }

    /// The save group entering `module` drops, if any.
    #[must_use]
    pub fn deletes_on_enter(&self, module: &str) -> Option<&str> {
        self.rows.get(module)?.deletes.as_deref()
    }

    /// Whether entering `entered` drops the kept state of `module`: its save
    /// group is the one `entered` names.
    #[must_use]
    pub fn entry_drops(&self, entered: &str, module: &str) -> bool {
        self.deletes_on_enter(entered)
            .is_some_and(|g| self.group(module) == Some(g))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> ModuleSaveTable {
        let mut t = TwoDa::new(
            [
                "modulename",
                "includeinsave",
                "savegroup",
                "deletesavegrouponenter",
            ]
            .map(String::from)
            .to_vec(),
        );
        let cell = |s: &str| Some(s.to_owned());
        t.push_row(vec![cell("Syn_Game"), cell("0"), None, None]);
        t.push_row(vec![cell("syn_a"), cell("1"), cell("3"), None]);
        t.push_row(vec![cell("syn_b"), cell("1"), cell("****"), cell("3")]);
        t.push_row(vec![None, cell("0"), None, None]);
        ModuleSaveTable::from_twoda(&t)
    }

    #[test]
    fn a_module_is_kept_unless_its_row_says_zero() {
        let t = table();
        assert!(!t.kept("syn_game"));
        assert!(t.kept("syn_a"));
        assert!(t.kept("syn_unlisted"));
    }

    #[test]
    fn entering_drops_the_group_its_row_names() {
        let t = table();
        assert_eq!(t.group("syn_a"), Some("3"));
        assert_eq!(t.group("syn_b"), None);
        assert!(t.entry_drops("syn_b", "syn_a"));
        assert!(!t.entry_drops("syn_a", "syn_b"));
        assert!(!t.entry_drops("syn_b", "syn_b"));
    }
}
