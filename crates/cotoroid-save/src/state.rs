// SPDX-License-Identifier: GPL-3.0-or-later

//! [`SaveImage`]: everything a world start from an original save needs, read
//! from an opened [`OriginalSave`] into memory (ADR-0021).
//!
//! The core builds a world from a `SaveImage` and never touches the folder:
//! all reading, size checking and parsing happens here, under the limits of
//! ADR-0008. The image holds:
//!
//! * the folder's content hash ([`crate::digest`]; the same for a renamed or
//!   moved copy, because it covers lower-cased file names, sizes and bytes,
//!   never the folder's own name or path);
//! * `savenfo.res`, `GLOBALVARS.res` and `PARTYTABLE.res` as their typed
//!   views (each may be absent or failed: that is counted by the loader, not
//!   an error here);
//! * the nested module archive named by `LASTMODULE`, when the save has one:
//!   its `Module.ifo`, its `are` and its `git`, parsed as GFF but otherwise
//!   uninterpreted ([`SavedModuleState`]);
//! * the player's class list from that IFO ([`PlayerSummary`]) and, for an
//!   autosave, the creature struct of `pifo.ifo`;
//! * counts of the rest of `SAVEGAME.sav` (companions, inventory, factions,
//!   other visited modules) for the load report.
//!
//! Only what makes a start impossible is an error ([`SaveImageError`]): no
//! `savenfo.res`, no `SAVEGAME.sav`, or a `LASTMODULE` archive that is
//! malformed or has no `git`.

use std::fmt;

use cotoroid_formats::gff::{Gff, Struct};

use crate::container::{ErfArchive, TYPE_ARE, TYPE_FAC, TYPE_GIT, TYPE_IFO, TYPE_SAV, TYPE_UTC};
use crate::digest::digest_folder;
use crate::error::{FileKind, SaveError};
use crate::folder::{OriginalSave, Part, read_bounded};
use crate::globals::GlobalVars;
use crate::info::SaveInfo;
use crate::items::SavedItemList;
use crate::module::{PlayerSummary, player_from_ifo};
use crate::party::PartyTable;
use crate::savegame::ContainerSummary;

/// Why a save cannot become a world start.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SaveImageError {
    /// A file the start needs is not in the folder (`savenfo.res`,
    /// `SAVEGAME.sav`).
    Missing {
        /// The file.
        file: FileKind,
    },
    /// A file the start needs is present but did not load.
    Unreadable {
        /// The file.
        file: FileKind,
        /// The reader's error.
        error: SaveError,
    },
    /// The nested module archive named by `LASTMODULE` is malformed, or one
    /// of its GFFs is.
    ModuleStateUnreadable {
        /// The reader's error.
        error: SaveError,
    },
    /// The nested module archive has no `git` entry.
    ModuleStateIncomplete {
        /// What is missing (fixed text).
        missing: &'static str,
    },
    /// The folder could not be hashed.
    Digest {
        /// The reader's error.
        error: SaveError,
    },
}

impl SaveImageError {
    /// A stable short code for reports (`missing:savegame`, ...).
    #[must_use]
    pub fn code(&self) -> String {
        match self {
            Self::Missing { file } => format!("missing:{}", file.tag()),
            Self::Unreadable { file, error } => {
                format!("unreadable:{}:{}", file.tag(), error.code())
            }
            Self::ModuleStateUnreadable { error } => {
                format!("module-state-unreadable:{}", error.code())
            }
            Self::ModuleStateIncomplete { missing } => format!("module-state-incomplete:{missing}"),
            Self::Digest { error } => format!("digest:{}", error.code()),
        }
    }
}

impl fmt::Display for SaveImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing { file } => write!(f, "{file} is not in the save folder"),
            Self::Unreadable { file, error } => write!(f, "{file} did not load: {error}"),
            Self::ModuleStateUnreadable { error } => {
                write!(f, "the saved module state did not load: {error}")
            }
            Self::ModuleStateIncomplete { missing } => {
                write!(f, "the saved module state has no {missing}")
            }
            Self::Digest { error } => write!(f, "the save folder could not be hashed: {error}"),
        }
    }
}

impl std::error::Error for SaveImageError {}

/// The nested module archive of `LASTMODULE`, parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedModuleState {
    /// The area: the lower-cased name of the `git` entry.
    pub area: String,
    /// `Module.ifo` (type `ifo`, name `Module`), when present.
    pub ifo: Option<Gff>,
    /// The first `are` entry, when present and parseable.
    pub are: Option<Gff>,
    /// Whether an `are` entry was present but did not parse.
    pub are_unreadable: bool,
    /// Whether the `are` entry's name differs from the `git` entry's.
    pub are_name_differs: bool,
    /// The first `git` entry.
    pub git: Gff,
    /// Entries of the archive.
    pub entries: usize,
    /// Entries that are none of the three above (or repeat one of them).
    pub other_entries: usize,
}

/// One recruited companion's creature (`AVAILNPCn.utc` of `SAVEGAME.sav`):
/// the full creature struct, as the game saved it (ADR-0027 decision 5).
#[derive(Debug, Clone, PartialEq)]
pub struct SavedCompanion {
    /// The `n` of `AVAILNPCn`: the party table slot (for a puppet creature,
    /// the `n` of `AVAILPUPn`: the puppet slot).
    pub slot: u8,
    /// The creature's root struct.
    pub creature: Struct,
}

/// Everything a world start needs from one save folder, in memory.
#[derive(Debug, Clone, PartialEq)]
pub struct SaveImage {
    /// SHA-256 over the folder's files (lower-cased name, size, bytes),
    /// independent of the folder's name and location.
    pub content_hash: String,
    /// `savenfo.res`.
    pub info: SaveInfo,
    /// `GLOBALVARS.res` (may be absent or failed).
    pub globals: Part<GlobalVars>,
    /// `PARTYTABLE.res` (may be absent or failed).
    pub party: Part<PartyTable>,
    /// The `LASTMODULE` archive; `None` when `SAVEGAME.sav` has none (the
    /// owner's autosave).
    pub module_state: Option<SavedModuleState>,
    /// Length of `Mod_PlayerList` of the saved module IFO.
    pub module_players: usize,
    /// The player's class list from the saved module IFO.
    pub player_summary: Option<PlayerSummary>,
    /// The first `Mod_PlayerList` struct of `pifo.ifo` (autosaves).
    pub pifo_player: Option<Struct>,
    /// The class list of `pifo.ifo`'s player.
    pub pifo_summary: Option<PlayerSummary>,
    /// Whether `pifo.ifo` is present but did not load.
    pub pifo_unreadable: bool,
    /// What the entry names of `SAVEGAME.sav` say.
    pub container: ContainerSummary,
    /// Items in `INVENTORY.res`, when it is present and readable.
    pub inventory_items: Option<usize>,
    /// The items of `INVENTORY.res` as typed structs (ADR-0025 amendment 1);
    /// `None` when the file is absent or unreadable.
    pub inventory: Option<SavedItemList>,
    /// Entries of `FactionList` in `REPUTE.fac`, when present and readable.
    pub repute_factions: Option<usize>,
    /// The `AVAILNPCn.utc` creatures that read (at most
    /// [`MAX_COMPANION_ENTRIES`]), by slot.
    pub companions: Vec<SavedCompanion>,
    /// `AVAILNPCn` entries that were present and did not read.
    pub companions_unreadable: usize,
    /// KotOR II: the `AVAILPUPn.utc` creatures that read (at most
    /// [`MAX_COMPANION_ENTRIES`]); `slot` is the puppet slot `n`.
    pub puppet_creatures: Vec<SavedCompanion>,
    /// `AVAILPUPn` entries that were present and did not read.
    pub puppet_creatures_unreadable: usize,
}

/// The most entries of one kind (`AVAILNPCn`, `AVAILPUPn`) read from a
/// `SAVEGAME.sav` (KotOR I writes nine companions, KotOR II twelve and three
/// puppets).
pub const MAX_COMPANION_ENTRIES: usize = 32;

fn required<T: Clone>(part: &Part<T>, file: FileKind) -> Result<T, SaveImageError> {
    match part {
        Part::Absent => Err(SaveImageError::Missing { file }),
        Part::Failed(error) => Err(SaveImageError::Unreadable {
            file,
            error: error.clone(),
        }),
        Part::Loaded(v) => Ok(v.clone()),
    }
}

fn module_err(error: SaveError) -> SaveImageError {
    SaveImageError::ModuleStateUnreadable { error }
}

fn gff_of(data: &[u8]) -> Result<Gff, SaveError> {
    Gff::parse(data).map_err(|source| SaveError::Gff {
        file: FileKind::SaveGame,
        source,
    })
}

/// Parses a nested module archive's bytes (level 2) into its parts.
///
/// # Errors
///
/// [`SaveImageError::ModuleStateUnreadable`] for a malformed archive, IFO or
/// GIT; [`SaveImageError::ModuleStateIncomplete`] when there is no `git`.
pub fn read_module_state(bytes: &[u8]) -> Result<SavedModuleState, SaveImageError> {
    let archive = ErfArchive::from_bytes(bytes, 2).map_err(|source| {
        module_err(SaveError::Container {
            file: FileKind::SaveGame,
            source,
        })
    })?;
    let ifo_at = archive.find("Module", TYPE_IFO);
    let git_at = archive.entries.iter().position(|e| e.res_type == TYPE_GIT);
    let are_at = archive.entries.iter().position(|e| e.res_type == TYPE_ARE);
    let Some(git_at) = git_at else {
        return Err(SaveImageError::ModuleStateIncomplete { missing: "git" });
    };
    let git_entry = &archive.entries[git_at];
    let git = gff_of(&git_entry.data).map_err(module_err)?;
    let ifo = match ifo_at {
        Some(i) => Some(gff_of(&archive.entries[i].data).map_err(module_err)?),
        None => None,
    };
    let (are, are_unreadable, are_name_differs) = match are_at {
        Some(i) => {
            let e = &archive.entries[i];
            let differs = e.name() != git_entry.name();
            match gff_of(&e.data) {
                Ok(g) => (Some(g), false, differs),
                Err(_) => (None, true, differs),
            }
        }
        None => (None, false, false),
    };
    let known = 1 + usize::from(ifo_at.is_some()) + usize::from(are_at.is_some());
    Ok(SavedModuleState {
        area: git_entry.name(),
        ifo,
        are,
        are_unreadable,
        are_name_differs,
        git,
        entries: archive.entries.len(),
        other_entries: archive.entries.len().saturating_sub(known),
    })
}

impl SaveImage {
    /// Read the image of an opened save folder.
    ///
    /// # Errors
    ///
    /// [`SaveImageError`] when `savenfo.res` or `SAVEGAME.sav` is missing or
    /// unreadable, the `LASTMODULE` archive is malformed or has no `git`, or
    /// the folder cannot be hashed. Everything else that is missing or
    /// malformed is kept in the image for the loader to count.
    pub fn read(save: &OriginalSave) -> Result<Self, SaveImageError> {
        let info = required(&save.info, FileKind::SaveNfo)?;
        let savegame = match &save.savegame {
            Part::Absent => {
                return Err(SaveImageError::Missing {
                    file: FileKind::SaveGame,
                });
            }
            Part::Failed(error) => {
                return Err(SaveImageError::Unreadable {
                    file: FileKind::SaveGame,
                    error: error.clone(),
                });
            }
            Part::Loaded(sg) => sg,
        };
        let content_hash = digest_folder(save)
            .map_err(|error| SaveImageError::Digest { error })?
            .content_hash;

        let module_state = match savegame.find(&info.last_module, TYPE_SAV) {
            None => None,
            Some(i) => {
                let bytes = savegame.read_entry(i).map_err(module_err)?;
                Some(read_module_state(&bytes)?)
            }
        };
        let (module_players, player_summary) = module_state
            .as_ref()
            .and_then(|m| m.ifo.as_ref())
            .map_or((0, None), player_from_ifo);

        let (pifo_player, pifo_summary, pifo_unreadable) = read_pifo(save);

        let inventory_items = savegame
            .inventory_base_items()
            .ok()
            .flatten()
            .map(|v| v.len());
        let inventory = savegame.inventory_items().ok().flatten();
        let repute_factions = savegame.find("repute", TYPE_FAC).and_then(|i| {
            let bytes = savegame.read_entry(i).ok()?;
            let gff = Gff::parse(&bytes).ok()?;
            Some(gff.root.get_list("FactionList").map_or(0, <[Struct]>::len))
        });

        let mut companions = Vec::new();
        let mut companions_unreadable = 0;
        for slot in savegame
            .summary()
            .avail_npc_slots
            .iter()
            .take(MAX_COMPANION_ENTRIES)
        {
            let read = savegame
                .find(&format!("availnpc{slot}"), TYPE_UTC)
                .and_then(|i| savegame.read_entry(i).ok())
                .and_then(|bytes| Gff::parse(&bytes).ok());
            match read {
                Some(g) => companions.push(SavedCompanion {
                    slot: *slot,
                    creature: g.root,
                }),
                None => companions_unreadable += 1,
            }
        }

        // KotOR II's puppet slots, read the same way.
        let mut puppet_creatures = Vec::new();
        let mut puppet_creatures_unreadable = 0;
        for slot in savegame
            .summary()
            .avail_pup_slots
            .iter()
            .take(MAX_COMPANION_ENTRIES)
        {
            let read = savegame
                .find(&format!("availpup{slot}"), TYPE_UTC)
                .and_then(|i| savegame.read_entry(i).ok())
                .and_then(|bytes| Gff::parse(&bytes).ok());
            match read {
                Some(g) => puppet_creatures.push(SavedCompanion {
                    slot: *slot,
                    creature: g.root,
                }),
                None => puppet_creatures_unreadable += 1,
            }
        }

        Ok(Self {
            content_hash,
            info,
            globals: save.globals.clone(),
            party: save.party.clone(),
            module_state,
            module_players,
            player_summary,
            pifo_player,
            pifo_summary,
            pifo_unreadable,
            container: savegame.summary(),
            inventory_items,
            inventory,
            repute_factions,
            companions,
            companions_unreadable,
            puppet_creatures,
            puppet_creatures_unreadable,
        })
    }
}

/// The first `Mod_PlayerList` struct of `pifo.ifo`, its class list, and
/// whether the file was present but unreadable.
fn read_pifo(save: &OriginalSave) -> (Option<Struct>, Option<PlayerSummary>, bool) {
    match &save.pifo {
        Part::Absent => (None, None, false),
        Part::Failed(_) => (None, None, true),
        Part::Loaded(template) => {
            let Some(found) = save.files.iter().find(|f| f.kind == FileKind::Pifo) else {
                return (None, template.player.clone(), true);
            };
            let parsed = read_bounded(&save.path.join(&found.name), FileKind::Pifo)
                .ok()
                .and_then(|b| Gff::parse(&b).ok());
            let player = parsed.as_ref().and_then(|g| {
                g.root
                    .get_list("Mod_PlayerList")
                    .and_then(|l| l.first().cloned())
            });
            let unreadable = player.is_none() && template.player_count > 0;
            (player, template.player.clone(), unreadable)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synthetic::SyntheticSave;
    use crate::synthetic_state::SyntheticModuleState;

    #[test]
    fn a_synthetic_save_with_module_state_reads_into_an_image() {
        let dir = tempfile::tempdir().unwrap();
        let save = SyntheticSave::new("syn_mod");
        let state = SyntheticModuleState::minimal("syn_area", &[(3, 2)]);
        let path = state.write_save(&save, dir.path()).unwrap();
        let opened = OriginalSave::open(&path).unwrap();
        let image = SaveImage::read(&opened).unwrap();
        assert_eq!(image.info.last_module, "syn_mod");
        let m = image.module_state.as_ref().unwrap();
        assert_eq!(m.area, "syn_area");
        assert!(m.ifo.is_some() && m.are.is_some());
        assert_eq!(m.other_entries, 0);
        assert_eq!(image.module_players, 1);
        assert_eq!(image.player_summary.as_ref().unwrap().total_level(), 2);
        assert_eq!(image.container.avail_npc_slots, vec![0, 1]);
        assert_eq!(image.inventory_items, Some(2));
        assert_eq!(image.repute_factions, Some(0));
        assert_eq!(image.content_hash.len(), 64);
    }

    #[test]
    fn a_renamed_copy_has_the_same_content_hash() {
        let dir = tempfile::tempdir().unwrap();
        let save = SyntheticSave::new("syn_mod");
        let state = SyntheticModuleState::minimal("syn_area", &[(3, 2)]);
        let a = state.write_save(&save, dir.path()).unwrap();
        let mut renamed = save.clone();
        renamed.folder_name = "000099 - Game98".into();
        let b = state
            .write_save(&renamed, &dir.path().join("elsewhere"))
            .unwrap();
        let ia = SaveImage::read(&OriginalSave::open(&a).unwrap()).unwrap();
        let ib = SaveImage::read(&OriginalSave::open(&b).unwrap()).unwrap();
        assert_eq!(ia.content_hash, ib.content_hash);
    }

    #[test]
    fn missing_files_and_broken_module_state_are_typed_errors() {
        let dir = tempfile::tempdir().unwrap();
        let save = SyntheticSave::new("syn_mod");
        let path = save.write_to(dir.path()).unwrap();
        // The plain synthetic module archive carries dummy `are`/`git` bytes.
        let opened = OriginalSave::open(&path).unwrap();
        let err = SaveImage::read(&opened).unwrap_err();
        assert!(err.code().starts_with("module-state-unreadable:"), "{err}");

        std::fs::remove_file(path.join("SAVEGAME.sav")).unwrap();
        let opened = OriginalSave::open(&path).unwrap();
        assert_eq!(
            SaveImage::read(&opened).unwrap_err().code(),
            "missing:savegame"
        );

        let mut archive = ErfArchive::new(cotoroid_formats::erf::ErfKind::Mod, 1, 1);
        archive.entries.extend(crate::container::ErfEntry::new(
            "Module",
            TYPE_IFO,
            Gff::new(cotoroid_formats::gff::FileType(*b"IFO "))
                .to_bytes()
                .unwrap(),
        ));
        let bytes = archive.to_bytes().unwrap();
        assert_eq!(
            read_module_state(&bytes).unwrap_err().code(),
            "module-state-incomplete:git"
        );
    }
}
