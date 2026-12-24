// SPDX-License-Identifier: GPL-3.0-or-later

//! [`OriginalSave::open`]: one original save folder, read as untrusted input.
//!
//! Policy (`specs/saves.md` section 8.1, ADR-0008):
//!
//! * The folder is read non-recursively. At most
//!   [`MAX_FOLDER_ENTRIES`] entries are examined, regular files only are
//!   opened (a symlink, directory or special file that carries a save file's
//!   name is a [`SaveError::NotRegularFile`] for that file), and file names
//!   are matched ASCII case-insensitively against the six known names. Other
//!   files are listed and never opened.
//! * Sizes come from metadata and are checked **before** anything is read;
//!   the read itself is bounded by the same limit.
//! * [`open`](OriginalSave::open) returns what it found. Only conditions that
//!   make the whole folder untrustworthy (not a directory, too many entries,
//!   total size over the limit, an unreadable listing) are an `Err`. A file
//!   that is missing is [`Part::Absent`] and makes the save
//!   [`Completeness::Partial`]; a file that is present but fails to parse is
//!   [`Part::Failed`] with the error. Classification decides what that means.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::error::{FileKind, SaveError, Warning};
use crate::globals::GlobalVars;
use crate::info::SaveInfo;
use crate::limits::{MAX_FOLDER_ENTRIES, MAX_SAVE_TOTAL_BYTES};
use crate::party::PartyTable;
use crate::pifo::PlayerTemplate;
use crate::savegame::SaveGame;

/// What was found for one file of the folder.
#[derive(Debug, Clone, PartialEq)]
pub enum Part<T> {
    /// The file is not in the folder.
    Absent,
    /// The file was read and parsed.
    Loaded(T),
    /// The file is present but could not be read or parsed.
    Failed(SaveError),
}

impl<T> Part<T> {
    /// The loaded value.
    #[must_use]
    pub fn loaded(&self) -> Option<&T> {
        match self {
            Self::Loaded(v) => Some(v),
            _ => None,
        }
    }

    /// The error, if the file failed.
    #[must_use]
    pub fn error(&self) -> Option<&SaveError> {
        match self {
            Self::Failed(e) => Some(e),
            _ => None,
        }
    }

    /// Whether the file is not in the folder.
    #[must_use]
    pub fn is_absent(&self) -> bool {
        matches!(self, Self::Absent)
    }

    /// Whether the file was found (loaded or failed).
    #[must_use]
    pub fn is_present(&self) -> bool {
        !self.is_absent()
    }

    fn from_result(r: Result<T, SaveError>) -> Self {
        match r {
            Ok(v) => Self::Loaded(v),
            Err(e) => Self::Failed(e),
        }
    }
}

/// `Screen.tga`: presence and size only (decoding is a frontend concern).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenInfo {
    /// File size in bytes.
    pub size: u64,
}

/// Whether the folder has all four required files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Completeness {
    /// `savenfo.res`, `GLOBALVARS.res`, `PARTYTABLE.res` and `SAVEGAME.sav`
    /// are all present.
    Complete,
    /// Some are missing (the owner has such a folder: `savenfo.res` and
    /// `Screen.tga` only).
    Partial {
        /// The missing required files.
        missing: Vec<FileKind>,
    },
}

/// What kind of slot a folder name denotes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SlotKind {
    /// `QUICKSAVE`.
    Quick,
    /// `AUTOSAVE`.
    Auto,
    /// `Game<n>`.
    Game(u32),
}

/// A parsed folder name such as `000039 - Game38`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotName {
    /// The leading number.
    pub number: u32,
    /// The slot kind.
    pub kind: SlotKind,
}

impl SlotName {
    /// Parse `^\d+ - (QUICKSAVE|AUTOSAVE|Game\d+)$`; `None` for any other
    /// name (other names are not an error: the folder is still a save).
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        let (num, rest) = name.split_once(" - ")?;
        if num.is_empty() || !num.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let number = num.parse().ok()?;
        let kind = match rest {
            "QUICKSAVE" => SlotKind::Quick,
            "AUTOSAVE" => SlotKind::Auto,
            other => {
                let n = other.strip_prefix("Game")?;
                if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                SlotKind::Game(n.parse().ok()?)
            }
        };
        Some(Self { number, kind })
    }
}

/// The kind of a directory entry, without following symlinks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    /// A regular file.
    File,
    /// A directory.
    Dir,
    /// A symbolic link (or, on Windows, another reparse point).
    Symlink,
    /// Anything else.
    Other,
}

/// One entry of the folder listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderEntry {
    /// The name as spelled on disk (lossy if not valid Unicode).
    pub name: String,
    /// What it is.
    pub kind: EntryKind,
    /// Size in bytes (0 for non-files).
    pub size: u64,
}

/// A known save file found in the folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundFile {
    /// Which file.
    pub kind: FileKind,
    /// Its name as spelled on disk.
    pub name: String,
    /// Its size.
    pub size: u64,
}

/// List a folder (at most [`MAX_FOLDER_ENTRIES`] entries), sorted by name.
///
/// # Errors
///
/// [`SaveError::NotADirectory`], [`SaveError::TooManyEntries`] or
/// [`SaveError::Io`].
pub fn list_folder(dir: &Path) -> Result<Vec<FolderEntry>, SaveError> {
    let meta = fs::metadata(dir).map_err(|e| SaveError::io("save folder", &e))?;
    if !meta.is_dir() {
        return Err(SaveError::NotADirectory);
    }
    let mut out = Vec::new();
    let rd = fs::read_dir(dir).map_err(|e| SaveError::io("save folder listing", &e))?;
    for entry in rd {
        let entry = entry.map_err(|e| SaveError::io("save folder listing", &e))?;
        if out.len() >= MAX_FOLDER_ENTRIES {
            return Err(SaveError::TooManyEntries {
                max: MAX_FOLDER_ENTRIES,
            });
        }
        let ft = entry
            .file_type()
            .map_err(|e| SaveError::io("save folder listing", &e))?;
        let kind = if ft.is_symlink() {
            EntryKind::Symlink
        } else if ft.is_dir() {
            EntryKind::Dir
        } else if ft.is_file() {
            EntryKind::File
        } else {
            EntryKind::Other
        };
        let size = if kind == EntryKind::File {
            entry
                .metadata()
                .map_err(|e| SaveError::io("save folder listing", &e))?
                .len()
        } else {
            0
        };
        out.push(FolderEntry {
            name: entry.file_name().to_string_lossy().into_owned(),
            kind,
            size,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// Read `path` fully, refusing more than `max` bytes. The size is checked
/// from metadata first and the read is capped, because the file can change
/// between the two.
pub(crate) fn read_bounded(path: &Path, file: FileKind) -> Result<Vec<u8>, SaveError> {
    let max = file.max_bytes();
    let f = File::open(path).map_err(|e| SaveError::io(file.canonical_name(), &e))?;
    let size = f
        .metadata()
        .map_err(|e| SaveError::io(file.canonical_name(), &e))?
        .len();
    if size > max {
        return Err(SaveError::FileTooLarge { file, size, max });
    }
    let mut buf = Vec::with_capacity(usize::try_from(size).unwrap_or(0));
    f.take(max + 1)
        .read_to_end(&mut buf)
        .map_err(|e| SaveError::io(file.canonical_name(), &e))?;
    if buf.len() as u64 > max {
        return Err(SaveError::FileTooLarge {
            file,
            size: buf.len() as u64,
            max,
        });
    }
    Ok(buf)
}

/// Group a listing into the known files, reporting duplicates and entries
/// that are not regular files. Pure; the case-insensitive duplicate path
/// cannot be reached on a case-insensitive file system, so tests drive this
/// directly.
pub(crate) fn assign_files(
    entries: &[FolderEntry],
) -> Vec<(FileKind, Result<FoundFile, SaveError>)> {
    let mut out = Vec::new();
    for kind in FileKind::ALL {
        let matches: Vec<&FolderEntry> = entries
            .iter()
            .filter(|e| FileKind::from_file_name(&e.name) == Some(kind))
            .collect();
        let result = match matches.as_slice() {
            [] => continue,
            [one] if one.kind == EntryKind::File => Ok(FoundFile {
                kind,
                name: one.name.clone(),
                size: one.size,
            }),
            [_] => Err(SaveError::NotRegularFile { file: kind }),
            _ => Err(SaveError::DuplicateFile { file: kind }),
        };
        out.push((kind, result));
    }
    out
}

/// An original KotOR I save folder.
#[derive(Debug, Clone, PartialEq)]
pub struct OriginalSave {
    /// The folder.
    pub path: PathBuf,
    /// The folder's own name.
    pub folder_name: String,
    /// The folder name parsed as a slot, when it follows the game's pattern.
    pub slot: Option<SlotName>,
    /// Whether the four required files are present.
    pub completeness: Completeness,
    /// `savenfo.res`.
    pub info: Part<SaveInfo>,
    /// `GLOBALVARS.res`.
    pub globals: Part<GlobalVars>,
    /// `PARTYTABLE.res`.
    pub party: Part<PartyTable>,
    /// `SAVEGAME.sav`.
    pub savegame: Part<SaveGame>,
    /// `Screen.tga` (presence and size).
    pub screen: Part<ScreenInfo>,
    /// `pifo.ifo` (autosaves).
    pub pifo: Part<PlayerTemplate>,
    /// The known files that were found (with the spelling on disk).
    pub files: Vec<FoundFile>,
    /// Sum of the sizes of all regular files in the folder.
    pub total_bytes: u64,
    /// Regular files that are not one of the six known ones (never opened).
    pub extra_files: Vec<FolderEntry>,
    /// Sub-directories, symlinks and special entries (never entered).
    pub other_entries: Vec<FolderEntry>,
}

impl OriginalSave {
    /// Open the save folder `dir`.
    ///
    /// # Errors
    ///
    /// [`SaveError::NotADirectory`], [`SaveError::TooManyEntries`],
    /// [`SaveError::TotalTooLarge`] or [`SaveError::Io`] for the folder as a
    /// whole. Problems with single files are kept in their [`Part`].
    pub fn open(dir: &Path) -> Result<Self, SaveError> {
        let entries = list_folder(dir)?;
        Self::from_listing(dir, entries)
    }

    pub(crate) fn from_listing(dir: &Path, entries: Vec<FolderEntry>) -> Result<Self, SaveError> {
        let total: u64 = entries
            .iter()
            .filter(|e| e.kind == EntryKind::File)
            .map(|e| e.size)
            .sum();
        if total > MAX_SAVE_TOTAL_BYTES {
            return Err(SaveError::TotalTooLarge {
                size: total,
                max: MAX_SAVE_TOTAL_BYTES,
            });
        }
        let assigned = assign_files(&entries);
        let mut save = Self {
            path: dir.to_path_buf(),
            folder_name: dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            slot: None,
            completeness: Completeness::Complete,
            info: Part::Absent,
            globals: Part::Absent,
            party: Part::Absent,
            savegame: Part::Absent,
            screen: Part::Absent,
            pifo: Part::Absent,
            files: Vec::new(),
            total_bytes: total,
            extra_files: Vec::new(),
            other_entries: Vec::new(),
        };
        save.slot = SlotName::parse(&save.folder_name);
        for e in &entries {
            let known = FileKind::from_file_name(&e.name).is_some();
            match e.kind {
                EntryKind::File if !known => save.extra_files.push(e.clone()),
                EntryKind::File => {}
                _ => save.other_entries.push(e.clone()),
            }
        }

        for (kind, result) in assigned {
            let found = match result {
                Ok(f) => f,
                Err(e) => {
                    save.set_failed(kind, e);
                    continue;
                }
            };
            let path = dir.join(&found.name);
            if found.size > kind.max_bytes() {
                save.set_failed(
                    kind,
                    SaveError::FileTooLarge {
                        file: kind,
                        size: found.size,
                        max: kind.max_bytes(),
                    },
                );
                save.files.push(found);
                continue;
            }
            match kind {
                FileKind::SaveNfo => {
                    save.info = Part::from_result(
                        read_bounded(&path, kind).and_then(|b| SaveInfo::parse(&b)),
                    );
                }
                FileKind::GlobalVars => {
                    save.globals = Part::from_result(
                        read_bounded(&path, kind).and_then(|b| GlobalVars::parse(&b)),
                    );
                }
                FileKind::PartyTable => {
                    save.party = Part::from_result(
                        read_bounded(&path, kind).and_then(|b| PartyTable::parse(&b)),
                    );
                }
                FileKind::Pifo => {
                    save.pifo = Part::from_result(
                        read_bounded(&path, kind).and_then(|b| PlayerTemplate::parse(&b)),
                    );
                }
                FileKind::SaveGame => {
                    save.savegame = Part::from_result(SaveGame::open(&path));
                }
                FileKind::Screen => {
                    save.screen = Part::Loaded(ScreenInfo { size: found.size });
                }
            }
            save.files.push(found);
        }

        let missing: Vec<FileKind> = FileKind::REQUIRED
            .into_iter()
            .filter(|k| save.is_absent(*k))
            .collect();
        save.completeness = if missing.is_empty() {
            Completeness::Complete
        } else {
            Completeness::Partial { missing }
        };
        Ok(save)
    }

    fn set_failed(&mut self, kind: FileKind, e: SaveError) {
        match kind {
            FileKind::SaveNfo => self.info = Part::Failed(e),
            FileKind::GlobalVars => self.globals = Part::Failed(e),
            FileKind::PartyTable => self.party = Part::Failed(e),
            FileKind::SaveGame => self.savegame = Part::Failed(e),
            FileKind::Screen => self.screen = Part::Failed(e),
            FileKind::Pifo => self.pifo = Part::Failed(e),
        }
    }

    /// Whether the file `kind` is absent.
    #[must_use]
    pub fn is_absent(&self, kind: FileKind) -> bool {
        match kind {
            FileKind::SaveNfo => self.info.is_absent(),
            FileKind::GlobalVars => self.globals.is_absent(),
            FileKind::PartyTable => self.party.is_absent(),
            FileKind::SaveGame => self.savegame.is_absent(),
            FileKind::Screen => self.screen.is_absent(),
            FileKind::Pifo => self.pifo.is_absent(),
        }
    }

    /// The error of the file `kind`, if it failed.
    #[must_use]
    pub fn error_of(&self, kind: FileKind) -> Option<&SaveError> {
        match kind {
            FileKind::SaveNfo => self.info.error(),
            FileKind::GlobalVars => self.globals.error(),
            FileKind::PartyTable => self.party.error(),
            FileKind::SaveGame => self.savegame.error(),
            FileKind::Screen => self.screen.error(),
            FileKind::Pifo => self.pifo.error(),
        }
    }

    /// Every file that failed, in [`FileKind::ALL`] order.
    #[must_use]
    pub fn failures(&self) -> Vec<(FileKind, &SaveError)> {
        FileKind::ALL
            .into_iter()
            .filter_map(|k| self.error_of(k).map(|e| (k, e)))
            .collect()
    }

    /// Whether the folder is complete and every present file loaded.
    #[must_use]
    pub fn is_fully_loaded(&self) -> bool {
        self.completeness == Completeness::Complete && self.failures().is_empty()
    }

    /// The size of a known file found in the folder.
    #[must_use]
    pub fn file_size(&self, kind: FileKind) -> Option<u64> {
        self.files.iter().find(|f| f.kind == kind).map(|f| f.size)
    }

    /// All warnings of the typed views, in a fixed order.
    #[must_use]
    pub fn warnings(&self) -> Vec<Warning> {
        let mut out = Vec::new();
        if let Some(i) = self.info.loaded() {
            out.extend(i.warnings.iter().cloned());
        }
        if let Some(g) = self.globals.loaded() {
            out.extend(g.warnings.iter().cloned());
        }
        if let Some(p) = self.party.loaded() {
            out.extend(p.warnings.iter().cloned());
        }
        if let Some(s) = self.savegame.loaded() {
            out.extend(s.tables().warnings.iter().cloned());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, size: u64) -> FolderEntry {
        FolderEntry {
            name: name.into(),
            kind: EntryKind::File,
            size,
        }
    }

    #[test]
    fn slot_names() {
        assert_eq!(
            SlotName::parse("000039 - Game38"),
            Some(SlotName {
                number: 39,
                kind: SlotKind::Game(38)
            })
        );
        assert_eq!(
            SlotName::parse("000000 - QUICKSAVE").map(|s| s.kind),
            Some(SlotKind::Quick)
        );
        assert_eq!(
            SlotName::parse("000001 - AUTOSAVE").map(|s| s.kind),
            Some(SlotKind::Auto)
        );
        for bad in [
            "Game1",
            "000001 - ",
            "x - Game1",
            "000001 - Game",
            "000001 - Gamex",
            "000001 - autosave",
            "",
            "99999999999999999999 - Game1",
        ] {
            assert_eq!(SlotName::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn assign_matches_case_insensitively_and_flags_duplicates() {
        let entries = vec![
            file("SAVENFO.RES", 1),
            file("globalvars.res", 2),
            file("Screen.TGA", 3),
            file("notes.txt", 4),
        ];
        let a = assign_files(&entries);
        let kinds: Vec<FileKind> = a.iter().map(|(k, _)| *k).collect();
        assert_eq!(
            kinds,
            vec![FileKind::SaveNfo, FileKind::GlobalVars, FileKind::Screen]
        );
        assert!(a.iter().all(|(_, r)| r.is_ok()));

        let dup = vec![file("savenfo.res", 1), file("SAVENFO.res", 1)];
        let a = assign_files(&dup);
        assert_eq!(
            a[0].1,
            Err(SaveError::DuplicateFile {
                file: FileKind::SaveNfo
            })
        );

        let sym = vec![FolderEntry {
            name: "SAVEGAME.sav".into(),
            kind: EntryKind::Symlink,
            size: 0,
        }];
        assert_eq!(
            assign_files(&sym)[0].1,
            Err(SaveError::NotRegularFile {
                file: FileKind::SaveGame
            })
        );
    }

    #[test]
    fn total_size_limit_is_on_the_sum() {
        let dir = Path::new("x");
        let ok = vec![file("a.bin", MAX_SAVE_TOTAL_BYTES)];
        assert!(OriginalSave::from_listing(dir, ok).is_ok());
        let over = vec![file("a.bin", MAX_SAVE_TOTAL_BYTES), file("b.bin", 1)];
        assert!(matches!(
            OriginalSave::from_listing(dir, over),
            Err(SaveError::TotalTooLarge { .. })
        ));
    }

    #[test]
    fn oversized_known_file_fails_without_being_read() {
        let dir = Path::new("does-not-exist");
        let entries = vec![file("savenfo.res", FileKind::SaveNfo.max_bytes() + 1)];
        let s = OriginalSave::from_listing(dir, entries).unwrap();
        assert!(matches!(
            s.info,
            Part::Failed(SaveError::FileTooLarge { .. })
        ));
        assert!(matches!(s.completeness, Completeness::Partial { .. }));
    }

    #[test]
    fn read_bounded_enforces_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("savenfo.res");
        std::fs::write(&p, vec![0u8; 16]).unwrap();
        assert_eq!(read_bounded(&p, FileKind::SaveNfo).unwrap().len(), 16);
        assert!(matches!(
            read_bounded(&dir.path().join("missing"), FileKind::SaveNfo),
            Err(SaveError::Io { .. })
        ));
    }
}
