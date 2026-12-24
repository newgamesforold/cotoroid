// SPDX-License-Identifier: GPL-3.0-or-later

//! Hand-built saved module state for tests (AGENTS.md rule 1: invented
//! names and numbers only). A [`SyntheticModuleState`] is the nested module
//! archive of a save with a real `Module.ifo` (carrying the player in
//! `Mod_PlayerList`), an `are` and a `git`, so a world can be started from
//! it. [`SyntheticModuleState::write_save`] writes a [`SyntheticSave`] whose
//! `LASTMODULE` archive is this state.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use cotoroid_formats::erf::ErfKind;
use cotoroid_formats::gff::{FileType, Gff, ResRef, Struct, Value};

use crate::container::{ErfArchive, ErfEntry, TYPE_ARE, TYPE_GIT, TYPE_IFO, TYPE_SAV};
use crate::synthetic::SyntheticSave;

/// A saved module archive: `Module.ifo`, `<area>.are`, `<area>.git`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntheticModuleState {
    /// The area name (the `are` and `git` entries).
    pub area: String,
    /// `Module.ifo`; `None` leaves it out.
    pub ifo: Option<Gff>,
    /// The `are`.
    pub are: Gff,
    /// The `git`.
    pub git: Gff,
}

/// A player creature struct as a save's `Mod_PlayerList` holds it: a class
/// list, a position and a facing direction.
#[must_use]
pub fn player_struct(classes: &[(i32, i16)], position: [f32; 3], direction: [f32; 2]) -> Struct {
    let mut p = Struct::new(0);
    p.push("Tag", Value::ExoString(String::new()));
    p.push("IsPC", Value::Byte(1));
    p.push("Gender", Value::Byte(1));
    p.push("Race", Value::Byte(6));
    p.push("Appearance_Type", Value::Word(0));
    p.push("CurrentHitPoints", Value::Short(9));
    p.push("MaxHitPoints", Value::Short(12));
    p.push(
        "ClassList",
        Value::List(
            classes
                .iter()
                .map(|&(c, l)| {
                    let mut s = Struct::new(2);
                    s.push("Class", Value::Int(c));
                    s.push("ClassLevel", Value::Short(l));
                    s
                })
                .collect(),
        ),
    );
    p.push("XPosition", Value::Float(position[0]));
    p.push("YPosition", Value::Float(position[1]));
    p.push("ZPosition", Value::Float(position[2]));
    p.push("XOrientation", Value::Float(direction[0]));
    p.push("YOrientation", Value::Float(direction[1]));
    p.push("ZOrientation", Value::Float(0.0));
    p
}

/// A saved module IFO with `players` in `Mod_PlayerList` and `area` in the
/// area list.
#[must_use]
pub fn module_ifo(area: &str, players: Vec<Struct>) -> Gff {
    let mut ifo = Gff::new(FileType(*b"IFO "));
    ifo.root.push("Mod_IsSaveGame", Value::Byte(1));
    ifo.root
        .push("Mod_Entry_Area", Value::ResRef(ResRef::new(area)));
    let mut a = Struct::new(6);
    a.push("Area_Name", Value::ResRef(ResRef::new(area)));
    ifo.root.push("Mod_Area_list", Value::List(vec![a]));
    ifo.root.push("Mod_Tokens", Value::List(Vec::new()));
    ifo.root.push("EventQueue", Value::List(Vec::new()));
    ifo.root.push("Mod_PlayerList", Value::List(players));
    ifo
}

impl SyntheticModuleState {
    /// A state with one player of these classes at the origin, an empty
    /// `are` and an empty `git`.
    #[must_use]
    pub fn minimal(area: &str, classes: &[(i32, i16)]) -> Self {
        Self {
            area: area.to_owned(),
            ifo: Some(module_ifo(
                area,
                vec![player_struct(classes, [0.0; 3], [0.0, 1.0])],
            )),
            are: Gff::new(FileType(*b"ARE ")),
            git: Gff::new(FileType(*b"GIT ")),
        }
    }

    /// The nested archive bytes.
    #[must_use]
    pub fn archive_bytes(&self) -> Vec<u8> {
        let mut a = ErfArchive::new(ErfKind::Mod, 125, 200);
        let bytes = |g: &Gff| g.to_bytes().unwrap_or_default();
        if let Some(ifo) = &self.ifo {
            a.entries
                .extend(ErfEntry::new("Module", TYPE_IFO, bytes(ifo)));
        }
        a.entries
            .extend(ErfEntry::new(&self.area, TYPE_ARE, bytes(&self.are)));
        a.entries
            .extend(ErfEntry::new(&self.area, TYPE_GIT, bytes(&self.git)));
        a.to_bytes().unwrap_or_default()
    }

    /// Writes `save` below `parent` with this state as its `LASTMODULE`
    /// archive (replacing the synthetic one, or added when the save lists
    /// no module of that name) and returns the folder.
    ///
    /// # Errors
    ///
    /// Any I/O error.
    pub fn write_save(&self, save: &SyntheticSave, parent: &Path) -> io::Result<PathBuf> {
        let dir = save.write_to(parent)?;
        let mut archive = save.savegame_archive();
        let state = self.archive_bytes();
        match archive
            .entries
            .iter_mut()
            .find(|e| e.res_type == TYPE_SAV && e.name() == save.info.last_module)
        {
            Some(e) => e.data = state,
            None => archive
                .entries
                .extend(ErfEntry::new(&save.info.last_module, TYPE_SAV, state)),
        }
        let bytes = archive
            .to_bytes()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        fs::write(dir.join("SAVEGAME.sav"), bytes)?;
        Ok(dir)
    }
}
