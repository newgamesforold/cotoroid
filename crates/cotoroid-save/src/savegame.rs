// SPDX-License-Identifier: GPL-3.0-or-later

//! `SAVEGAME.sav`: the outer ERF (signature `MOD `, version `V1.0`).
//!
//! The file can be 18 MiB and more, so [`SaveGame`] reads only the header and
//! the two tables when it is opened and fetches single entries (or, for the
//! round trip, the whole archive) on demand. Nested module archives
//! (`<module>.sav`, type 2057) are opened lazily and only one level deep per
//! call; see [`crate::limits::MAX_ERF_DEPTH`].
//!
//! Entry names are matched ASCII case-insensitively (the real files spell
//! `AVAILNPC0`, `INVENTORY`, `PC`, `REPUTE` in upper case). KotOR II adds
//! `AVAILPUP0` to `AVAILPUP2` (the creatures of the puppet
//! slots), read like `AVAILNPCn`.

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};

use cotoroid_formats::gff::Gff;

use crate::container::{
    EntryInfo, ErfArchive, ErfLimits, ErfTables, TYPE_FAC, TYPE_RES, TYPE_SAV, TYPE_UTC,
};
use crate::error::{ContainerError, FileKind, SaveError};
use crate::limits::MAX_SAVEGAME_BYTES;
use crate::module::ModuleSummary;

const FILE: FileKind = FileKind::SaveGame;

fn container_err(source: ContainerError) -> SaveError {
    SaveError::Container { file: FILE, source }
}

/// What the entry names of `SAVEGAME.sav` say, without reading any data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerSummary {
    /// All entries.
    pub entries: usize,
    /// Entries of type `sav` (one per visited module).
    pub modules: usize,
    /// Whether `INVENTORY.res` is present.
    pub has_inventory: bool,
    /// Whether `REPUTE.fac` is present.
    pub has_repute: bool,
    /// The `n` of each `AVAILNPCn.utc` entry present, ascending.
    pub avail_npc_slots: Vec<u8>,
    /// The `n` of each `AVAILPUPn.utc` entry present, ascending (KotOR II
    /// puppets; KotOR I has none).
    pub avail_pup_slots: Vec<u8>,
    /// Whether `PC.utc` is present.
    pub has_pc: bool,
    /// Entries that are none of the above.
    pub other: usize,
    /// Build year as stored.
    pub build_year: u32,
    /// Build day as stored.
    pub build_day: u32,
    /// Whether the file is laid out exactly as the canonical writer lays it
    /// out (so a rewrite is byte-identical).
    pub canonical_layout: bool,
}

/// An opened `SAVEGAME.sav`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveGame {
    path: PathBuf,
    tables: ErfTables,
}

impl SaveGame {
    /// Open the file and read its header and tables.
    ///
    /// # Errors
    ///
    /// [`SaveError::FileTooLarge`], [`SaveError::Io`] or a
    /// [`SaveError::Container`] for anything malformed or over a limit.
    pub fn open(path: &Path) -> Result<Self, SaveError> {
        let file = File::open(path).map_err(|e| SaveError::io(FILE.canonical_name(), &e))?;
        let len = file
            .metadata()
            .map_err(|e| SaveError::io(FILE.canonical_name(), &e))?
            .len();
        if len > MAX_SAVEGAME_BYTES {
            return Err(SaveError::FileTooLarge {
                file: FILE,
                size: len,
                max: MAX_SAVEGAME_BYTES,
            });
        }
        let mut reader = BufReader::new(file);
        let tables =
            ErfTables::read(&mut reader, ErfLimits::for_depth(1)).map_err(container_err)?;
        Ok(Self {
            path: path.to_path_buf(),
            tables,
        })
    }

    /// The path the archive was opened from.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Header and tables.
    #[must_use]
    pub fn tables(&self) -> &ErfTables {
        &self.tables
    }

    /// The entries in table order.
    #[must_use]
    pub fn entries(&self) -> &[EntryInfo] {
        &self.tables.entries
    }

    /// Index of the first entry called `name` of type `res_type`.
    #[must_use]
    pub fn find(&self, name: &str, res_type: u16) -> Option<usize> {
        self.tables.find(name, res_type)
    }

    /// The `sav` entries: `(entry index, lowercased module name)`.
    #[must_use]
    pub fn module_entries(&self) -> Vec<(usize, String)> {
        self.tables
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.res_type == TYPE_SAV)
            .map(|(i, e)| (i, e.name()))
            .collect()
    }

    /// Read one entry's bytes.
    ///
    /// # Errors
    ///
    /// [`SaveError::Container`] for a bad index, [`SaveError::Io`] if the file
    /// changed since it was opened.
    pub fn read_entry(&self, index: usize) -> Result<Vec<u8>, SaveError> {
        let mut reader = BufReader::new(
            File::open(&self.path).map_err(|e| SaveError::io(FILE.canonical_name(), &e))?,
        );
        self.tables
            .read_entry(&mut reader, index)
            .map_err(container_err)
    }

    /// Summarise the entry names.
    #[must_use]
    pub fn summary(&self) -> ContainerSummary {
        let mut s = ContainerSummary {
            entries: self.tables.entries.len(),
            modules: 0,
            has_inventory: false,
            has_repute: false,
            avail_npc_slots: Vec::new(),
            avail_pup_slots: Vec::new(),
            has_pc: false,
            other: 0,
            build_year: self.tables.header.build_year,
            build_day: self.tables.header.build_day,
            canonical_layout: self.tables.canonical(),
        };
        for e in &self.tables.entries {
            let name = e.name();
            if e.res_type == TYPE_SAV {
                s.modules += 1;
            } else if e.res_type == TYPE_RES && name == "inventory" {
                s.has_inventory = true;
            } else if e.res_type == TYPE_FAC && name == "repute" {
                s.has_repute = true;
            } else if e.res_type == TYPE_UTC && name == "pc" {
                s.has_pc = true;
            } else if let Some(n) = e
                .res_type
                .eq(&TYPE_UTC)
                .then(|| name.strip_prefix("availnpc"))
                .flatten()
                .and_then(|d| d.parse::<u8>().ok())
            {
                s.avail_npc_slots.push(n);
            } else if let Some(n) = e
                .res_type
                .eq(&TYPE_UTC)
                .then(|| name.strip_prefix("availpup"))
                .flatten()
                .and_then(|d| d.parse::<u8>().ok())
            {
                s.avail_pup_slots.push(n);
            } else {
                s.other += 1;
            }
        }
        s.avail_npc_slots.sort_unstable();
        s.avail_npc_slots.dedup();
        s.avail_pup_slots.sort_unstable();
        s.avail_pup_slots.dedup();
        s
    }

    /// Open the nested module archive at entry `index` and summarise it
    /// (entry list and the player in the module IFO). The `Module` IFO is the
    /// only GFF parsed.
    ///
    /// # Errors
    ///
    /// [`SaveError`] if the entry is not a `sav`, or the nested archive or its
    /// IFO is malformed.
    pub fn module_summary(&self, index: usize) -> Result<ModuleSummary, SaveError> {
        let info =
            self.tables
                .entries
                .get(index)
                .ok_or(container_err(ContainerError::NoSuchEntry {
                    index,
                    count: self.tables.entries.len(),
                }))?;
        if info.res_type != TYPE_SAV {
            return Err(container_err(ContainerError::NotAnArchive {
                index,
                res_type: info.res_type,
            }));
        }
        let bytes = self.read_entry(index)?;
        ModuleSummary::from_bytes(&bytes, 2)
    }

    /// The `LASTMODULE` entry's summary, when the archive has one.
    ///
    /// # Errors
    ///
    /// As [`SaveGame::module_summary`]; `Ok(None)` when no `sav` entry has the
    /// name (the owner's autosave is like that).
    pub fn module_summary_by_name(&self, name: &str) -> Result<Option<ModuleSummary>, SaveError> {
        match self.find(name, TYPE_SAV) {
            Some(i) => self.module_summary(i).map(Some),
            None => Ok(None),
        }
    }

    /// Read the whole archive into memory (for the round trip). Bounded by
    /// the file size limit.
    ///
    /// # Errors
    ///
    /// [`SaveError`] if the file cannot be read or changed since it was opened.
    pub fn read_archive(&self) -> Result<ErfArchive, SaveError> {
        let mut entries = Vec::with_capacity(self.tables.entries.len());
        let mut reader = BufReader::new(
            File::open(&self.path).map_err(|e| SaveError::io(FILE.canonical_name(), &e))?,
        );
        for (i, e) in self.tables.entries.iter().enumerate() {
            entries.push(crate::container::ErfEntry {
                raw_name: e.raw_name,
                res_type: e.res_type,
                data: self
                    .tables
                    .read_entry(&mut reader, i)
                    .map_err(container_err)?,
            });
        }
        Ok(ErfArchive {
            header: self.tables.header,
            entries,
            depth: 1,
        })
    }

    /// The `BaseItem` of every item in `INVENTORY.res`, in list order (a row
    /// of `baseitems.2da`), when the file is present. Items in a save are
    /// complete item structs without a template resref, so the base item is
    /// the reference that can be checked against the content.
    ///
    /// # Errors
    ///
    /// [`SaveError`] if `INVENTORY.res` cannot be read or is not a GFF.
    pub fn inventory_base_items(&self) -> Result<Option<Vec<i32>>, SaveError> {
        let Some(i) = self.find("inventory", TYPE_RES) else {
            return Ok(None);
        };
        let bytes = self.read_entry(i)?;
        let gff = Gff::parse(&bytes).map_err(|source| SaveError::Gff { file: FILE, source })?;
        let out = gff
            .root
            .get_list("ItemList")
            .unwrap_or(&[])
            .iter()
            .filter_map(|item| i32::try_from(item.get_integer("BaseItem")?).ok())
            .collect();
        Ok(Some(out))
    }
}
