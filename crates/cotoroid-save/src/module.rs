// SPDX-License-Identifier: GPL-3.0-or-later

//! A nested module archive (`<module>.sav` inside `SAVEGAME.sav`) and the
//! facts the index takes from it.
//!
//! Each nested archive is an ERF with three entries in real saves: `Module`
//! (`ifo`), and an `are` and a `git` that share a name. The module IFO holds
//! `Mod_PlayerList`, whose first member is the player character, and with it
//! the player's class list. Nothing here interprets the GIT (the large part);
//! that is the game-state loader's job in a later session.

use cotoroid_formats::gff::{Gff, Struct};

use crate::container::{ErfLimits, ErfTables, TYPE_ARE, TYPE_GIT, TYPE_IFO};
use crate::error::{FileKind, SaveError};
use crate::limits::MAX_PT_LIST_ENTRIES;

/// One `ClassList` entry of a creature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClassLevel {
    /// `Class`: the row in `classes.2da`.
    pub class: i32,
    /// `ClassLevel`.
    pub level: i16,
}

/// The player character as far as the index needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerSummary {
    /// The class list (one or two entries in real saves).
    pub classes: Vec<ClassLevel>,
}

impl PlayerSummary {
    /// The sum of the class levels.
    #[must_use]
    pub fn total_level(&self) -> i32 {
        self.classes.iter().map(|c| i32::from(c.level)).sum()
    }
}

/// What the reader reports about one nested module archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleSummary {
    /// Entries in the nested archive.
    pub entries: usize,
    /// Whether the archive has a `Module.ifo`.
    pub has_ifo: bool,
    /// Whether the archive has an `are` entry.
    pub has_are: bool,
    /// Whether the archive has a `git` entry.
    pub has_git: bool,
    /// Length of `Mod_PlayerList`.
    pub player_count: usize,
    /// The first member of `Mod_PlayerList`, when it has a class list.
    pub player: Option<PlayerSummary>,
    /// Length of `Mod_Area_list`.
    pub area_count: usize,
}

fn container_err(source: crate::error::ContainerError) -> SaveError {
    SaveError::Container {
        file: FileKind::SaveGame,
        source,
    }
}

fn list_len(s: &Struct, label: &str) -> usize {
    s.get_list(label).map_or(0, <[Struct]>::len)
}

/// `Mod_PlayerList` of an `IFO`: its length and the class list of its first
/// member (the player character).
pub(crate) fn player_from_ifo(gff: &Gff) -> (usize, Option<PlayerSummary>) {
    let players = gff.root.get_list("Mod_PlayerList").unwrap_or(&[]);
    let player = players.first().and_then(|p| {
        let list = p.get_list("ClassList")?;
        let classes = list
            .iter()
            .take(MAX_PT_LIST_ENTRIES)
            .filter_map(|c| {
                Some(ClassLevel {
                    class: i32::try_from(c.get_integer("Class")?).ok()?,
                    level: i16::try_from(c.get_integer("ClassLevel")?).ok()?,
                })
            })
            .collect::<Vec<_>>();
        Some(PlayerSummary { classes })
    });
    (players.len(), player)
}

impl ModuleSummary {
    /// Summarise a nested archive given its bytes.
    ///
    /// # Errors
    ///
    /// [`SaveError`] if the archive (at level `depth`) or its `Module.ifo` is
    /// malformed. A missing `Module.ifo` is not an error (`has_ifo` is false).
    pub fn from_bytes(bytes: &[u8], depth: usize) -> Result<Self, SaveError> {
        if depth > crate::limits::MAX_ERF_DEPTH {
            return Err(container_err(
                crate::error::ContainerError::NestingTooDeep {
                    max: crate::limits::MAX_ERF_DEPTH,
                },
            ));
        }
        let tables =
            ErfTables::from_slice(bytes, ErfLimits::for_depth(depth)).map_err(container_err)?;
        let ifo_index = tables.find("Module", TYPE_IFO);
        let mut summary = Self {
            entries: tables.entries.len(),
            has_ifo: ifo_index.is_some(),
            has_are: tables.entries.iter().any(|e| e.res_type == TYPE_ARE),
            has_git: tables.entries.iter().any(|e| e.res_type == TYPE_GIT),
            player_count: 0,
            player: None,
            area_count: 0,
        };
        if let Some(i) = ifo_index {
            let data = tables.entry_slice(bytes, i).map_err(container_err)?;
            let gff = Gff::parse(data).map_err(|source| SaveError::Gff {
                file: FileKind::SaveGame,
                source,
            })?;
            summary.read_ifo(&gff);
        }
        Ok(summary)
    }

    fn read_ifo(&mut self, gff: &Gff) {
        self.area_count = list_len(&gff.root, "Mod_Area_list");
        let (count, player) = player_from_ifo(gff);
        self.player_count = count;
        self.player = player;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::container::{ErfArchive, ErfEntry, TYPE_SAV};
    use cotoroid_formats::erf::ErfKind;
    use cotoroid_formats::gff::{FileType, Value};

    pub(crate) fn ifo_with_player(classes: &[(i32, i16)]) -> Gff {
        let mut gff = Gff::new(FileType(*b"IFO "));
        let mut player = Struct::new(0);
        player.push(
            "ClassList",
            Value::List(
                classes
                    .iter()
                    .map(|&(c, l)| {
                        let mut s = Struct::new(0);
                        s.push("Class", Value::Int(c));
                        s.push("ClassLevel", Value::Short(l));
                        s
                    })
                    .collect(),
            ),
        );
        gff.root.push("Mod_PlayerList", Value::List(vec![player]));
        gff.root.push(
            "Mod_Area_list",
            Value::List(vec![Struct::new(0), Struct::new(0)]),
        );
        gff
    }

    fn module(ifo: &Gff) -> Vec<u8> {
        let mut a = ErfArchive::new(ErfKind::Mod, 125, 1);
        a.entries
            .push(ErfEntry::new("Module", TYPE_IFO, ifo.to_bytes().unwrap()).unwrap());
        a.entries
            .push(ErfEntry::new("area1", TYPE_ARE, vec![1]).unwrap());
        a.entries
            .push(ErfEntry::new("area1", TYPE_GIT, vec![2]).unwrap());
        a.to_bytes().unwrap()
    }

    #[test]
    fn summarises_player_classes() {
        let bytes = module(&ifo_with_player(&[(0, 3), (2, 2)]));
        let s = ModuleSummary::from_bytes(&bytes, 2).unwrap();
        assert_eq!(s.entries, 3);
        assert!(s.has_ifo && s.has_are && s.has_git);
        assert_eq!(s.player_count, 1);
        assert_eq!(s.area_count, 2);
        let p = s.player.unwrap();
        assert_eq!(p.total_level(), 5);
        assert_eq!(p.classes[1], ClassLevel { class: 2, level: 2 });
    }

    #[test]
    fn missing_ifo_is_not_an_error_but_a_malformed_one_is() {
        let mut a = ErfArchive::new(ErfKind::Mod, 1, 1);
        a.entries
            .push(ErfEntry::new("x", TYPE_ARE, vec![]).unwrap());
        let s = ModuleSummary::from_bytes(&a.to_bytes().unwrap(), 2).unwrap();
        assert!(!s.has_ifo);
        assert!(s.player.is_none());

        let mut a = ErfArchive::new(ErfKind::Mod, 1, 1);
        a.entries
            .push(ErfEntry::new("Module", TYPE_IFO, b"garbage".to_vec()).unwrap());
        assert!(matches!(
            ModuleSummary::from_bytes(&a.to_bytes().unwrap(), 2),
            Err(SaveError::Gff { .. })
        ));
        assert!(matches!(
            ModuleSummary::from_bytes(b"not an erf", 2),
            Err(SaveError::Container { .. })
        ));
        // A nested archive that is itself a deeper level than allowed.
        assert!(matches!(
            ModuleSummary::from_bytes(&a.to_bytes().unwrap(), 4),
            Err(SaveError::Container { .. })
        ));
        let _ = TYPE_SAV;
    }
}
