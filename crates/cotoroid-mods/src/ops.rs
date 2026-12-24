// SPDX-License-Identifier: GPL-3.0-or-later

//! Edits of the mod list: naming a mod, moving, enabling, choosing options.
//!
//! These are pure functions over [`ModList`]; callers save the list.

use crate::detect::ModOption;
use crate::list::ModList;
use crate::reconcile::needs_choice;

/// Errors of list edits.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OpError {
    /// No mod matches the name.
    #[error("no mod named or starting with {0:?}")]
    NotFound(String),
    /// A prefix matches several mods.
    #[error("{query:?} is ambiguous: {candidates:?}")]
    Ambiguous {
        /// What was typed.
        query: String,
        /// The mods it could mean.
        candidates: Vec<String>,
    },
    /// Moving a mod relative to itself.
    #[error("cannot move a mod relative to itself")]
    MoveToSelf,
    /// Enabling a mod that still needs a choice.
    #[error("{0:?} needs a choice before it can be enabled; use `mods option`")]
    NeedsChoice(String),
    /// Enabling a mod whose file is gone.
    #[error("{0:?} is missing from the mods folder")]
    Missing(String),
    /// An option id the mod does not offer.
    #[error("{mod_name:?} does not offer option {id:?}; it offers {offered:?}")]
    UnknownOption {
        /// The mod.
        mod_name: String,
        /// The bad id.
        id: String,
        /// What it offers.
        offered: Vec<String>,
    },
    /// Two options of one exclusive group, or none of a group.
    #[error("exactly one option of the exclusive group {group:?} must be chosen")]
    ExclusiveGroup {
        /// The group id.
        group: String,
    },
    /// The mod's options are not known (it is missing or was refused).
    #[error("{0:?} offers no options right now")]
    NoOptionsKnown(String),
}

/// Where to put a mod relative to another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement<'a> {
    /// Directly before the named mod.
    Before(&'a str),
    /// Directly after the named mod.
    After(&'a str),
    /// At the top of the list.
    First,
    /// At the bottom of the list.
    Last,
}

/// Resolves a mod by exact name, else by unique case-insensitive prefix.
/// Returns its index.
///
/// # Errors
///
/// [`OpError::NotFound`] or [`OpError::Ambiguous`].
pub fn resolve_name(list: &ModList, query: &str) -> Result<usize, OpError> {
    if let Some(i) = list.mods.iter().position(|m| m.name == query) {
        return Ok(i);
    }
    let q = query.to_lowercase();
    let hits: Vec<usize> = (0..list.mods.len())
        .filter(|&i| list.mods[i].name.to_lowercase().starts_with(&q))
        .collect();
    match hits.as_slice() {
        [] => Err(OpError::NotFound(query.to_owned())),
        [one] => Ok(*one),
        many => Err(OpError::Ambiguous {
            query: query.to_owned(),
            candidates: many.iter().map(|&i| list.mods[i].name.clone()).collect(),
        }),
    }
}

/// Moves `name` before or after `target`, or to the top or bottom of the list.
///
/// # Errors
///
/// Unknown or ambiguous names; moving a mod to itself.
pub fn move_mod(list: &mut ModList, name: &str, placement: Placement<'_>) -> Result<(), OpError> {
    let from = resolve_name(list, name)?;
    let (target, offset) = match placement {
        Placement::Before(t) => (resolve_name(list, t)?, 0),
        Placement::After(t) => (resolve_name(list, t)?, 1),
        Placement::First => {
            let entry = list.mods.remove(from);
            list.mods.insert(0, entry);
            return Ok(());
        }
        Placement::Last => {
            let entry = list.mods.remove(from);
            list.mods.push(entry);
            return Ok(());
        }
    };
    if from == target {
        return Err(OpError::MoveToSelf);
    }
    let entry = list.mods.remove(from);
    let target = if from < target { target - 1 } else { target };
    list.mods.insert(target + offset, entry);
    Ok(())
}

/// Enables or disables a mod. `offered` is what the mod offers now (`None`
/// when unknown, e.g. the mod is missing). Enabling needs the mod to be
/// present and to have no pending choice.
///
/// # Errors
///
/// Name errors, [`OpError::Missing`], [`OpError::NeedsChoice`].
pub fn set_enabled(
    list: &mut ModList,
    name: &str,
    enabled: bool,
    offered: Option<&[ModOption]>,
) -> Result<(), OpError> {
    let i = resolve_name(list, name)?;
    if enabled {
        let entry = &list.mods[i];
        if entry.missing {
            return Err(OpError::Missing(entry.name.clone()));
        }
        if offered.is_some_and(|o| needs_choice(o, &entry.options)) {
            return Err(OpError::NeedsChoice(entry.name.clone()));
        }
    }
    list.mods[i].enabled = enabled;
    Ok(())
}

/// Sets the chosen options of a mod. Ids must be offered; each exclusive
/// group needs exactly one; the result is stored in the mod's offered order
/// (namespaces stay in namespace order).
///
/// # Errors
///
/// Name errors and the option errors of [`OpError`].
pub fn set_options(
    list: &mut ModList,
    name: &str,
    ids: &[String],
    offered: Option<&[ModOption]>,
) -> Result<(), OpError> {
    let i = resolve_name(list, name)?;
    let mod_name = list.mods[i].name.clone();
    let offered = offered.ok_or_else(|| OpError::NoOptionsKnown(mod_name.clone()))?;
    for id in ids {
        if !offered.iter().any(|o| &o.id == id) {
            return Err(OpError::UnknownOption {
                mod_name,
                id: id.clone(),
                offered: offered.iter().map(|o| o.id.clone()).collect(),
            });
        }
    }
    let chosen: Vec<String> = offered
        .iter()
        .filter(|o| ids.contains(&o.id))
        .map(|o| o.id.clone())
        .collect();
    let mut groups: Vec<&String> = offered
        .iter()
        .filter_map(|o| o.exclusive_group.as_ref())
        .collect();
    groups.sort();
    groups.dedup();
    for group in groups {
        let n = offered
            .iter()
            .filter(|o| o.exclusive_group.as_ref() == Some(group) && chosen.contains(&o.id))
            .count();
        if n != 1 {
            return Err(OpError::ExclusiveGroup {
                group: group.clone(),
            });
        }
    }
    list.mods[i].options = chosen;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::list::ModEntry;

    fn list(names: &[&str]) -> ModList {
        ModList {
            version: 1,
            mods_root: None,
            mods: names
                .iter()
                .map(|n| ModEntry {
                    name: (*n).into(),
                    sha256: String::new(),
                    size: 0,
                    mtime: 0,
                    enabled: true,
                    options: Vec::new(),
                    missing: false,
                    strict_shadowing: false,
                })
                .collect(),
        }
    }

    fn names(l: &ModList) -> Vec<&str> {
        l.mods.iter().map(|m| m.name.as_str()).collect()
    }

    fn opt(id: &str, group: Option<&str>) -> ModOption {
        ModOption {
            id: id.into(),
            label: id.into(),
            description: String::new(),
            default_on: false,
            exclusive_group: group.map(str::to_owned),
        }
    }

    #[test]
    fn names_resolve_exactly_then_by_unique_prefix() {
        let l = list(&["001 a.zip", "002 b.zip", "0020 c.zip", "Other.zip"]);
        assert_eq!(resolve_name(&l, "002 b.zip").unwrap(), 1);
        assert_eq!(resolve_name(&l, "001").unwrap(), 0);
        assert_eq!(resolve_name(&l, "other").unwrap(), 3);
        assert!(matches!(
            resolve_name(&l, "002"),
            Err(OpError::Ambiguous { .. })
        ));
        assert!(matches!(resolve_name(&l, "9"), Err(OpError::NotFound(_))));
        // An exact name wins over being a prefix of a longer one.
        let l = list(&["a", "ab"]);
        assert_eq!(resolve_name(&l, "a").unwrap(), 0);
    }

    #[test]
    fn move_before_and_after_in_both_directions() {
        let mut l = list(&["a", "b", "c", "d"]);
        move_mod(&mut l, "a", Placement::After("c")).unwrap();
        assert_eq!(names(&l), ["b", "c", "a", "d"]);
        move_mod(&mut l, "d", Placement::Before("b")).unwrap();
        assert_eq!(names(&l), ["d", "b", "c", "a"]);
        move_mod(&mut l, "d", Placement::Before("a")).unwrap();
        assert_eq!(names(&l), ["b", "c", "d", "a"]);
        move_mod(&mut l, "a", Placement::Before("b")).unwrap();
        assert_eq!(names(&l), ["a", "b", "c", "d"]);
        assert_eq!(
            move_mod(&mut l, "a", Placement::After("a")),
            Err(OpError::MoveToSelf)
        );
    }

    #[test]
    fn move_first_and_last() {
        let mut l = list(&["a", "b", "c"]);
        move_mod(&mut l, "c", Placement::First).unwrap();
        assert_eq!(names(&l), ["c", "a", "b"]);
        move_mod(&mut l, "c", Placement::Last).unwrap();
        assert_eq!(names(&l), ["a", "b", "c"]);
        move_mod(&mut l, "a", Placement::First).unwrap();
        move_mod(&mut l, "c", Placement::Last).unwrap();
        assert_eq!(names(&l), ["a", "b", "c"]);
        assert!(matches!(
            move_mod(&mut l, "x", Placement::First),
            Err(OpError::NotFound(_))
        ));
    }

    #[test]
    fn enable_and_disable() {
        let mut l = list(&["a"]);
        set_enabled(&mut l, "a", false, None).unwrap();
        assert!(!l.mods[0].enabled);
        let offered = [opt("x", Some("g")), opt("y", Some("g"))];
        assert!(matches!(
            set_enabled(&mut l, "a", true, Some(&offered)),
            Err(OpError::NeedsChoice(_))
        ));
        l.mods[0].options = vec!["y".into()];
        set_enabled(&mut l, "a", true, Some(&offered)).unwrap();
        assert!(l.mods[0].enabled);
        l.mods[0].missing = true;
        assert!(matches!(
            set_enabled(&mut l, "a", true, None),
            Err(OpError::Missing(_))
        ));
        set_enabled(&mut l, "a", false, None).unwrap();
    }

    #[test]
    fn options_are_validated_and_ordered() {
        let mut l = list(&["a"]);
        let offered = [
            opt("n1", None),
            opt("n2", None),
            opt("r1", Some("g")),
            opt("r2", Some("g")),
        ];
        set_options(
            &mut l,
            "a",
            &["r2".into(), "n2".into(), "n1".into()],
            Some(&offered),
        )
        .unwrap();
        assert_eq!(l.mods[0].options, ["n1", "n2", "r2"]);
        assert!(matches!(
            set_options(&mut l, "a", &["n1".into()], Some(&offered)),
            Err(OpError::ExclusiveGroup { .. })
        ));
        assert!(matches!(
            set_options(&mut l, "a", &["r1".into(), "r2".into()], Some(&offered)),
            Err(OpError::ExclusiveGroup { .. })
        ));
        assert!(matches!(
            set_options(&mut l, "a", &["zz".into(), "r1".into()], Some(&offered)),
            Err(OpError::UnknownOption { .. })
        ));
        assert!(matches!(
            set_options(&mut l, "a", &[], None),
            Err(OpError::NoOptionsKnown(_))
        ));
        // A failed edit leaves the list untouched.
        assert_eq!(l.mods[0].options, ["n1", "n2", "r2"]);
        // No exclusive groups: an empty choice is fine.
        set_options(&mut l, "a", &[], Some(&offered[..2])).unwrap();
        assert!(l.mods[0].options.is_empty());
    }
}
