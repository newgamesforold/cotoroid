// SPDX-License-Identifier: GPL-3.0-or-later

//! Which sounds a door or a placeable makes when it opens, closes, is used,
//! is destroyed or refuses to open because it is locked. Presentation only:
//! nothing here reaches the core, the protocol or a save.
//!
//! The mapping is read from the profile's tables, no resref is written into
//! the code (the same chain `KotOR.js` follows in `ModuleDoor.ts`):
//!
//! * a door template (UTD) names `GenericType`, a row of `genericdoors.2da`;
//!   a placeable template (UTP) names `Appearance`, a row of
//!   `placeables.2da`;
//! * the row's `soundapptype` is a row of `placeableobjsnds.2da` (`****` for
//!   no sounds);
//! * that row's `opened`, `closed`, `destroyed`, `used` and `locked` columns
//!   are WAV resrefs (`****` for none). The model files carry no such sound
//!   events: the door and container clips have none.

use cotoroid_formats::blueprint::{Blueprint, BlueprintKind};
use cotoroid_formats::gff::Gff;
use cotoroid_formats::twoda::TwoDa;
use cotoroid_resources::{ResRef, ResourceKey, ResourceManager, ResourceType};

/// What one door or placeable may play. Empty strings mean silence.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ObjectSounds {
    /// Played when it opens.
    pub opened: String,
    /// Played when it closes.
    pub closed: String,
    /// Played when it is destroyed.
    pub destroyed: String,
    /// Played when it is used (levers, gongs).
    pub used: String,
    /// Played when a locked one refuses to open.
    pub locked: String,
}

fn cell(table: &TwoDa, row: usize, column: &str) -> Option<String> {
    let v = table.cell_by_name(row, column)?.trim();
    (!v.is_empty() && v != "****").then(|| v.to_ascii_lowercase())
}

fn row_index(table: &TwoDa, row: usize, column: &str) -> Option<usize> {
    table.cell_by_name(row, column)?.trim().parse().ok()
}

/// The sounds of `placeableobjsnds.2da` row `sound_row`.
#[must_use]
pub fn sounds_of_row(sounds: &TwoDa, sound_row: usize) -> ObjectSounds {
    let get = |c: &str| cell(sounds, sound_row, c).unwrap_or_default();
    ObjectSounds {
        opened: get("opened"),
        closed: get("closed"),
        destroyed: get("destroyed"),
        used: get("used"),
        locked: get("locked"),
    }
}

/// The sounds of appearance row `appearance` of `appearances` (the
/// `genericdoors.2da` or `placeables.2da`), through `soundapptype`.
#[must_use]
pub fn resolve_tables(appearances: &TwoDa, appearance: usize, sounds: &TwoDa) -> ObjectSounds {
    row_index(appearances, appearance, "soundapptype")
        .filter(|r| *r < sounds.rows.len())
        .map(|r| sounds_of_row(sounds, r))
        .unwrap_or_default()
}

fn read_2da(manager: &ResourceManager, name: &str) -> Option<TwoDa> {
    let key = ResourceKey::new(ResRef::new(name).ok()?, ResourceType::TwoDa);
    TwoDa::parse(&manager.resolve(&key).ok()??.bytes).ok()
}

/// The sounds of the door (`door == true`) or placeable made from template
/// `template`, read through the resource stack. Silent when anything on the
/// chain is missing (a synthetic module has none of it).
#[must_use]
pub fn resolve(manager: &ResourceManager, door: bool, template: &str) -> ObjectSounds {
    let (kind, ty, table) = if door {
        (BlueprintKind::Utd, ResourceType::Utd, "genericdoors")
    } else {
        (BlueprintKind::Utp, ResourceType::Utp, "placeables")
    };
    let Some(blueprint) = ResRef::new(template)
        .ok()
        .and_then(|r| manager.resolve(&ResourceKey::new(r, ty)).ok().flatten())
        .and_then(|found| Gff::parse(&found.bytes).ok())
        .and_then(|gff| Blueprint::from_gff(&gff, kind).ok())
    else {
        return ObjectSounds::default();
    };
    let (Some(appearance), Some(appearances), Some(sounds)) = (
        blueprint.appearance.and_then(|a| usize::try_from(a).ok()),
        read_2da(manager, table),
        read_2da(manager, "placeableobjsnds"),
    ) else {
        return ObjectSounds::default();
    };
    resolve_tables(&appearances, appearance, &sounds)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_formats::twoda::TwoDaRow;

    fn table(columns: &[&str], rows: &[&[&str]]) -> TwoDa {
        TwoDa {
            columns: columns.iter().map(|c| (*c).to_owned()).collect(),
            rows: rows
                .iter()
                .enumerate()
                .map(|(i, r)| TwoDaRow {
                    label: i.to_string(),
                    cells: r
                        .iter()
                        .map(|c| (*c != "****").then(|| (*c).to_owned()))
                        .collect(),
                })
                .collect(),
        }
    }

    fn sounds() -> TwoDa {
        table(
            &["label", "opened", "closed", "destroyed", "used", "locked"],
            &[
                &["a", "Open_A", "Close_A", "****", "****", "Lock_A"],
                &["b", "****", "****", "Die_B", "Use_B", "****"],
            ],
        )
    }

    #[test]
    fn a_row_gives_lowercase_resrefs_and_empty_for_none() {
        let s = sounds_of_row(&sounds(), 0);
        assert_eq!(s.opened, "open_a");
        assert_eq!(s.closed, "close_a");
        assert_eq!(s.locked, "lock_a");
        assert!(s.destroyed.is_empty() && s.used.is_empty());
        let s = sounds_of_row(&sounds(), 1);
        assert!(s.opened.is_empty() && s.locked.is_empty());
        assert_eq!((s.destroyed.as_str(), s.used.as_str()), ("die_b", "use_b"));
    }

    #[test]
    fn soundapptype_picks_the_row_and_none_or_out_of_range_is_silent() {
        let doors = table(
            &["label", "soundapptype"],
            &[&["x", "1"], &["y", "****"], &["z", "9"], &["w", "0"]],
        );
        assert_eq!(resolve_tables(&doors, 0, &sounds()).used, "use_b");
        assert_eq!(resolve_tables(&doors, 3, &sounds()).opened, "open_a");
        assert_eq!(
            resolve_tables(&doors, 1, &sounds()),
            ObjectSounds::default()
        );
        assert_eq!(
            resolve_tables(&doors, 2, &sounds()),
            ObjectSounds::default()
        );
        assert_eq!(
            resolve_tables(&doors, 7, &sounds()),
            ObjectSounds::default()
        );
    }

    #[test]
    fn a_synthetic_module_is_silent() {
        let manager = cotoroid_core::synthetic::manager().unwrap();
        assert_eq!(resolve(&manager, true, "nosuch"), ObjectSounds::default());
        assert_eq!(resolve(&manager, false, "nosuch"), ObjectSounds::default());
    }
}

#[cfg(test)]
mod stack_tests {
    use super::*;
    use cotoroid_resources::{MemoryProvider, ProviderKind};
    use std::collections::BTreeMap;
    use std::sync::Arc;

    fn twoda(columns: &[&str], rows: &[&[&str]]) -> Vec<u8> {
        let mut t = TwoDa::new(columns.iter().map(|c| (*c).to_owned()).collect());
        for row in rows {
            t.push_row(
                row.iter()
                    .map(|c| (*c != "****").then(|| (*c).to_owned()))
                    .collect(),
            );
        }
        t.to_binary().unwrap()
    }

    /// The synthetic module with sound columns added to its door and
    /// placeable tables (its template `syn_d` is door type 0, `syn_p`
    /// placeable 0 and `syn_p2` placeable 1).
    fn manager() -> ResourceManager {
        let replaced = ["genericdoors.2da", "placeables.2da"];
        let mut provider = MemoryProvider::new("synthetic", ProviderKind::Override);
        for (name, bytes) in cotoroid_core::synthetic::module_files() {
            if !replaced.contains(&name.as_str()) {
                provider.push(ResourceKey::parse(&name).unwrap(), bytes);
            }
        }
        for (name, bytes) in [
            (
                "genericdoors.2da",
                twoda(
                    &["label", "modelname", "soundapptype"],
                    &[&["syn", "syn_md", "1"]],
                ),
            ),
            (
                "placeables.2da",
                twoda(
                    &["label", "modelname", "soundapptype"],
                    &[&["syn", "syn_mp", "0"], &["missing", "syn_nomodel", "****"]],
                ),
            ),
            (
                "placeableobjsnds.2da",
                twoda(
                    &[
                        "label",
                        "armortype",
                        "opened",
                        "closed",
                        "destroyed",
                        "used",
                        "locked",
                    ],
                    &[
                        &[
                            "a",
                            "x",
                            "Box_Open",
                            "Box_Close",
                            "****",
                            "Box_Use",
                            "Box_Lock",
                        ],
                        &["b", "x", "Dr_Open", "Dr_Close", "****", "****", "Dr_Lock"],
                    ],
                ),
            ),
        ] {
            provider.push(ResourceKey::parse(name).unwrap(), bytes);
        }
        let mut layers = BTreeMap::new();
        layers.insert(ProviderKind::Override, vec![Arc::new(provider) as _]);
        ResourceManager::from_layers(layers).unwrap()
    }

    #[test]
    fn a_door_template_reaches_its_sounds_through_genericdoors() {
        let s = resolve(&manager(), true, "syn_d");
        assert_eq!(
            (s.opened.as_str(), s.closed.as_str(), s.locked.as_str()),
            ("dr_open", "dr_close", "dr_lock")
        );
        assert!(s.used.is_empty() && s.destroyed.is_empty());
    }

    #[test]
    fn a_placeable_template_reaches_its_sounds_through_placeables() {
        let s = resolve(&manager(), false, "syn_p");
        assert_eq!(
            (
                s.opened.as_str(),
                s.closed.as_str(),
                s.used.as_str(),
                s.locked.as_str()
            ),
            ("box_open", "box_close", "box_use", "box_lock")
        );
        // Appearance 1 names no sound row: silent.
        assert_eq!(
            resolve(&manager(), false, "syn_p2"),
            ObjectSounds::default()
        );
        // A door template is not a placeable one.
        assert_eq!(resolve(&manager(), false, "syn_d"), ObjectSounds::default());
    }
}
