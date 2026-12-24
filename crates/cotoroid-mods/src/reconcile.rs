// SPDX-License-Identifier: GPL-3.0-or-later

//! Reconciling a scan with the mod list (design: "Refresh").
//!
//! [`reconcile`] is a pure, deterministic function: the same list and scan
//! always give the same new list and change report.
//!
//! | Folder change | Result |
//! |---|---|
//! | New entry | inserted at its name-order position among neighbours already in the list; enabled with default options, or disabled when a choice is required (or the mod is refused) |
//! | Entry gone | kept, flagged `missing` |
//! | Same name, new bytes | options still offered are kept, vanished ones reported |
//! | Same bytes, new name | renamed in place, position and options kept |
//! | Nothing | nothing (size and mtime are refreshed) |
//!
//! A missing mod that reappears clears the flag and is back in its old place.

use serde::Serialize;

use crate::detect::ModOption;
use crate::list::{ModEntry, ModList};
use crate::scan::default_order;

/// What the scan and detection saw for one mod.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservedMod {
    /// File or folder name.
    pub name: String,
    /// SHA-256.
    pub sha256: String,
    /// Bytes.
    pub size: u64,
    /// Modified time in ms since the Unix epoch.
    pub mtime: u64,
    /// The options the mod offers now.
    pub options: Vec<ModOption>,
    /// Detection refused the mod (unknown kind or unreadable archive); a new
    /// refused mod is added disabled.
    pub refused: bool,
}

/// One difference found by a rescan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "change", rename_all = "snake_case")]
pub enum Change {
    /// A new entry was added to the list.
    New {
        /// Its name.
        name: String,
        /// A choice is required before it can be enabled.
        needs_choice: bool,
        /// Detection refused it.
        refused: bool,
    },
    /// Same name, new bytes.
    Updated {
        /// Its name.
        name: String,
        /// Previously chosen options the new version no longer offers.
        dropped_options: Vec<String>,
    },
    /// Same bytes, read differently by this version of Cotoroid: stored
    /// choices it no longer offers were dropped.
    Reread {
        /// Its name.
        name: String,
        /// The dropped choices.
        dropped_options: Vec<String>,
    },
    /// Same bytes under a new name.
    Renamed {
        /// The old name.
        from: String,
        /// The new name.
        to: String,
    },
    /// The entry is gone from the folder.
    Missing {
        /// Its name.
        name: String,
    },
    /// A missing entry is back.
    Restored {
        /// Its name.
        name: String,
    },
}

/// The new list and what changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reconciled {
    /// The reconciled list.
    pub list: ModList,
    /// Changes, in list order (new entries last, in name order).
    pub changes: Vec<Change>,
}

/// True when an exclusive group has no chosen option.
#[must_use]
pub fn needs_choice(offered: &[ModOption], chosen: &[String]) -> bool {
    offered.iter().any(|o| {
        o.exclusive_group.as_ref().is_some_and(|g| {
            !offered
                .iter()
                .any(|p| p.exclusive_group.as_ref() == Some(g) && chosen.contains(&p.id))
        })
    })
}

/// The options that are on for a new mod.
#[must_use]
pub fn default_options(offered: &[ModOption]) -> Vec<String> {
    offered
        .iter()
        .filter(|o| o.default_on)
        .map(|o| o.id.clone())
        .collect()
}

/// Reconciles `observed` (any order; sorted here by the default order) with `list`.
#[must_use]
pub fn reconcile(list: &ModList, observed: &[ObservedMod]) -> Reconciled {
    let mut obs: Vec<&ObservedMod> = observed.iter().collect();
    obs.sort_by(|a, b| default_order(&a.name, &b.name));

    let mut matched: Vec<Option<usize>> = vec![None; list.mods.len()];
    let mut claimed = vec![false; obs.len()];
    let mut renamed = vec![false; list.mods.len()];
    for (i, entry) in list.mods.iter().enumerate() {
        if let Some(j) = obs.iter().position(|o| o.name == entry.name) {
            matched[i] = Some(j);
            claimed[j] = true;
        }
    }
    for (i, entry) in list.mods.iter().enumerate() {
        if matched[i].is_some() {
            continue;
        }
        if let Some(j) = (0..obs.len()).find(|&j| !claimed[j] && obs[j].sha256 == entry.sha256) {
            matched[i] = Some(j);
            claimed[j] = true;
            renamed[i] = true;
        }
    }

    let mut changes = Vec::new();
    let mut mods: Vec<ModEntry> = Vec::with_capacity(list.mods.len() + obs.len());
    for (i, entry) in list.mods.iter().enumerate() {
        let mut next = entry.clone();
        match matched[i] {
            None => {
                if !entry.missing {
                    changes.push(Change::Missing {
                        name: entry.name.clone(),
                    });
                }
                next.missing = true;
            }
            Some(j) => {
                let o = obs[j];
                if renamed[i] {
                    changes.push(Change::Renamed {
                        from: entry.name.clone(),
                        to: o.name.clone(),
                    });
                    next.name = o.name.clone();
                } else if o.sha256 == entry.sha256 {
                    if entry.missing {
                        changes.push(Change::Restored {
                            name: entry.name.clone(),
                        });
                    }
                    // Same bytes, but a newer Cotoroid reads the mod
                    // differently: choices it no longer offers are dropped
                    // and reported, never kept silently.
                    if !o.options.is_empty() {
                        let dropped: Vec<String> = entry
                            .options
                            .iter()
                            .filter(|id| !o.options.iter().any(|p| &p.id == *id))
                            .cloned()
                            .collect();
                        if !dropped.is_empty() {
                            next.options.retain(|id| !dropped.contains(id));
                            changes.push(Change::Reread {
                                name: entry.name.clone(),
                                dropped_options: dropped,
                            });
                        }
                    }
                } else {
                    let (kept, dropped): (Vec<String>, Vec<String>) = {
                        let kept: Vec<String> = o
                            .options
                            .iter()
                            .filter(|p| entry.options.contains(&p.id))
                            .map(|p| p.id.clone())
                            .collect();
                        let dropped = entry
                            .options
                            .iter()
                            .filter(|id| !kept.contains(id))
                            .cloned()
                            .collect();
                        (kept, dropped)
                    };
                    next.options = kept;
                    next.sha256.clone_from(&o.sha256);
                    changes.push(Change::Updated {
                        name: entry.name.clone(),
                        dropped_options: dropped,
                    });
                }
                next.size = o.size;
                next.mtime = o.mtime;
                next.missing = false;
            }
        }
        mods.push(next);
    }

    for j in 0..obs.len() {
        if claimed[j] {
            continue;
        }
        let o = obs[j];
        let options = default_options(&o.options);
        let choice = needs_choice(&o.options, &options);
        let entry = ModEntry {
            name: o.name.clone(),
            sha256: o.sha256.clone(),
            size: o.size,
            mtime: o.mtime,
            enabled: !choice && !o.refused,
            options,
            missing: false,
            strict_shadowing: false,
        };
        let present = |k: usize, mods: &[ModEntry]| mods.iter().position(|m| m.name == obs[k].name);
        let at = (0..j)
            .rev()
            .find_map(|k| present(k, &mods))
            .map(|p| p + 1)
            .or_else(|| ((j + 1)..obs.len()).find_map(|k| present(k, &mods)))
            .unwrap_or(mods.len());
        mods.insert(at, entry);
        changes.push(Change::New {
            name: o.name.clone(),
            needs_choice: choice,
            refused: o.refused,
        });
    }

    Reconciled {
        list: ModList {
            version: list.version,
            mods_root: list.mods_root.clone(),
            mods,
        },
        changes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opt(id: &str, default_on: bool, group: Option<&str>) -> ModOption {
        ModOption {
            id: id.into(),
            label: id.into(),
            description: String::new(),
            default_on,
            exclusive_group: group.map(str::to_owned),
        }
    }

    fn obs(name: &str, sha: &str) -> ObservedMod {
        ObservedMod {
            name: name.into(),
            sha256: sha.into(),
            size: 1,
            mtime: 2,
            options: Vec::new(),
            refused: false,
        }
    }

    fn entry(name: &str, sha: &str) -> ModEntry {
        ModEntry {
            name: name.into(),
            sha256: sha.into(),
            size: 1,
            mtime: 2,
            enabled: true,
            options: Vec::new(),
            missing: false,
            strict_shadowing: false,
        }
    }

    fn list(entries: Vec<ModEntry>) -> ModList {
        ModList {
            version: 1,
            mods_root: None,
            mods: entries,
        }
    }

    fn names(l: &ModList) -> Vec<&str> {
        l.mods.iter().map(|m| m.name.as_str()).collect()
    }

    #[test]
    fn unchanged_refreshes_size_and_mtime_only() {
        let l = list(vec![entry("a", "1")]);
        let mut o = obs("a", "1");
        o.size = 9;
        o.mtime = 99;
        let r = reconcile(&l, &[o]);
        assert!(r.changes.is_empty());
        assert_eq!((r.list.mods[0].size, r.list.mods[0].mtime), (9, 99));
    }

    #[test]
    fn new_mod_is_enabled_with_default_options() {
        let mut o = obs("a", "1");
        o.options = vec![opt("x", true, None), opt("y", false, None)];
        let r = reconcile(&ModList::default(), &[o]);
        assert_eq!(r.list.mods[0].options, ["x"]);
        assert!(r.list.mods[0].enabled);
        assert_eq!(
            r.changes,
            [Change::New {
                name: "a".into(),
                needs_choice: false,
                refused: false
            }]
        );
    }

    #[test]
    fn new_mod_with_an_exclusive_group_waits_for_a_choice() {
        let mut o = obs("a", "1");
        o.options = vec![opt("p", false, Some("p")), opt("q", false, Some("p"))];
        let r = reconcile(&ModList::default(), &[o]);
        assert!(!r.list.mods[0].enabled);
        assert!(matches!(
            r.changes[0],
            Change::New {
                needs_choice: true,
                ..
            }
        ));
    }

    #[test]
    fn new_refused_mod_is_disabled() {
        let mut o = obs("a", "1");
        o.refused = true;
        let r = reconcile(&ModList::default(), &[o]);
        assert!(!r.list.mods[0].enabled);
    }

    #[test]
    fn new_mod_goes_between_its_neighbours() {
        let l = list(vec![entry("a", "1"), entry("c", "3")]);
        let r = reconcile(&l, &[obs("a", "1"), obs("b", "2"), obs("c", "3")]);
        assert_eq!(names(&r.list), ["a", "b", "c"]);
    }

    #[test]
    fn new_mod_follows_a_custom_order_by_its_name_neighbour() {
        // The owner moved c before a; b sorts after a, so it goes right after a.
        let l = list(vec![entry("c", "3"), entry("a", "1")]);
        let r = reconcile(&l, &[obs("a", "1"), obs("b", "2"), obs("c", "3")]);
        assert_eq!(names(&r.list), ["c", "a", "b"]);
    }

    #[test]
    fn new_mod_before_everything_and_after_everything() {
        let l = list(vec![entry("b", "2")]);
        let r = reconcile(&l, &[obs("a", "1"), obs("b", "2"), obs("c", "3")]);
        assert_eq!(names(&r.list), ["a", "b", "c"]);
    }

    #[test]
    fn two_adjacent_new_mods_keep_name_order() {
        let l = list(vec![entry("a", "1"), entry("d", "4")]);
        let r = reconcile(
            &l,
            &[obs("a", "1"), obs("b", "2"), obs("c", "3"), obs("d", "4")],
        );
        assert_eq!(names(&r.list), ["a", "b", "c", "d"]);
        assert_eq!(r.changes.len(), 2);
    }

    #[test]
    fn missing_mod_is_kept_and_flagged_once() {
        let l = list(vec![entry("a", "1"), entry("b", "2")]);
        let r = reconcile(&l, &[obs("b", "2")]);
        assert_eq!(names(&r.list), ["a", "b"]);
        assert!(r.list.mods[0].missing);
        assert_eq!(r.changes, [Change::Missing { name: "a".into() }]);
        let again = reconcile(&r.list, &[obs("b", "2")]);
        assert!(again.changes.is_empty());
        assert_eq!(again.list, r.list);
    }

    #[test]
    fn a_reappearing_mod_clears_missing_and_keeps_its_place_and_options() {
        let mut a = entry("a", "1");
        a.missing = true;
        a.options = vec!["x".into()];
        a.enabled = false;
        let l = list(vec![entry("z", "9"), a]);
        let r = reconcile(&l, &[obs("a", "1"), obs("z", "9")]);
        assert_eq!(names(&r.list), ["z", "a"]);
        assert!(!r.list.mods[1].missing);
        assert_eq!(r.list.mods[1].options, ["x"]);
        assert!(!r.list.mods[1].enabled);
        assert_eq!(r.changes, [Change::Restored { name: "a".into() }]);
    }

    #[test]
    fn updated_keeps_offered_options_and_reports_dropped_ones() {
        let mut e = entry("a", "1");
        e.options = vec!["keep".into(), "gone".into()];
        let mut o = obs("a", "2");
        o.options = vec![opt("keep", true, None), opt("new", true, None)];
        let r = reconcile(&list(vec![e]), &[o]);
        assert_eq!(r.list.mods[0].options, ["keep"]);
        assert_eq!(r.list.mods[0].sha256, "2");
        assert_eq!(
            r.changes,
            [Change::Updated {
                name: "a".into(),
                dropped_options: vec!["gone".into()]
            }]
        );
    }

    #[test]
    fn same_bytes_read_differently_drops_and_reports_stale_choices() {
        let mut e = entry("a", "1");
        e.options = vec!["V/FOR OVERRIDE".into(), "keep".into()];
        let mut o = obs("a", "1");
        o.options = vec![opt("V", false, Some("V")), opt("keep", true, None)];
        let r = reconcile(&list(vec![e]), &[o]);
        assert_eq!(r.list.mods[0].options, ["keep"]);
        assert_eq!(
            r.changes,
            [Change::Reread {
                name: "a".into(),
                dropped_options: vec!["V/FOR OVERRIDE".into()]
            }]
        );
    }

    #[test]
    fn same_bytes_without_offered_options_keeps_choices_quietly() {
        // A refused or option-less read keeps what the user chose.
        let mut e = entry("a", "1");
        e.options = vec!["x".into()];
        let r = reconcile(&list(vec![e]), &[obs("a", "1")]);
        assert_eq!(r.list.mods[0].options, ["x"]);
        assert!(r.changes.is_empty());
    }

    #[test]
    fn renamed_keeps_position_options_and_enabled_state() {
        let mut e = entry("old", "1");
        e.options = vec!["x".into()];
        e.enabled = false;
        let l = list(vec![entry("p", "0"), e, entry("q", "5")]);
        let r = reconcile(&l, &[obs("p", "0"), obs("q", "5"), obs("zzz new", "1")]);
        assert_eq!(names(&r.list), ["p", "zzz new", "q"]);
        assert_eq!(r.list.mods[1].options, ["x"]);
        assert!(!r.list.mods[1].enabled);
        assert_eq!(
            r.changes,
            [Change::Renamed {
                from: "old".into(),
                to: "zzz new".into()
            }]
        );
    }

    #[test]
    fn rename_and_update_in_one_scan_is_a_missing_plus_a_new_mod() {
        // New name and new bytes cannot be told from a different mod.
        let l = list(vec![entry("old", "1")]);
        let r = reconcile(&l, &[obs("new", "2")]);
        assert_eq!(names(&r.list), ["old", "new"]);
        assert!(r.list.mods[0].missing);
        assert_eq!(r.changes.len(), 2);
    }

    #[test]
    fn rename_of_one_and_update_of_another_in_one_scan() {
        let l = list(vec![entry("a", "1"), entry("b", "2")]);
        let r = reconcile(&l, &[obs("a", "1x"), obs("c", "2")]);
        assert_eq!(names(&r.list), ["a", "c"]);
        assert_eq!(r.list.mods[0].sha256, "1x");
        assert!(matches!(r.changes[0], Change::Updated { .. }));
        assert!(matches!(r.changes[1], Change::Renamed { .. }));
    }

    #[test]
    fn two_mods_with_the_same_bytes_rename_one_to_one() {
        let l = list(vec![entry("a", "s"), entry("b", "s")]);
        let r = reconcile(&l, &[obs("c", "s"), obs("d", "s")]);
        assert_eq!(names(&r.list), ["c", "d"]);
        assert_eq!(r.changes.len(), 2);
    }

    #[test]
    fn all_missing_when_the_folder_is_empty() {
        let l = list(vec![entry("a", "1"), entry("b", "2")]);
        let r = reconcile(&l, &[]);
        assert!(r.list.mods.iter().all(|m| m.missing));
        assert_eq!(r.changes.len(), 2);
    }

    #[test]
    fn empty_list_and_empty_folder() {
        let r = reconcile(&ModList::default(), &[]);
        assert!(r.list.mods.is_empty() && r.changes.is_empty());
    }

    #[test]
    fn first_scan_adds_everything_in_default_order() {
        let r = reconcile(
            &ModList::default(),
            &[obs("B", "2"), obs("a", "1"), obs("C", "3")],
        );
        assert_eq!(names(&r.list), ["a", "B", "C"]);
    }

    #[test]
    fn needs_choice_requires_one_per_exclusive_group() {
        let offered = vec![
            opt("a", false, Some("g")),
            opt("b", false, Some("g")),
            opt("c", true, None),
        ];
        assert!(needs_choice(&offered, &["c".into()]));
        assert!(!needs_choice(&offered, &["b".into()]));
        assert!(!needs_choice(&[], &[]));
    }
}
