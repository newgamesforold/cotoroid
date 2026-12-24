// SPDX-License-Identifier: GPL-3.0-or-later

//! Error types of the save reader. Every error has a short stable
//! [`code`](SaveError::code) for `quarantine/<id>/reason.txt` records and the
//! index, and a message that names the file and the quantity but never carries
//! file content.

use std::fmt;
use std::io::ErrorKind;

use cotoroid_formats::gff::GffError;

/// A file of a save folder that the reader knows about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FileKind {
    /// `savenfo.res`: summary (GFF `NFO `).
    SaveNfo,
    /// `GLOBALVARS.res`: global variables (GFF `GVT `).
    GlobalVars,
    /// `PARTYTABLE.res`: party table (GFF `PT  `).
    PartyTable,
    /// `SAVEGAME.sav`: module and creature state (ERF `MOD `).
    SaveGame,
    /// `Screen.tga`: thumbnail (presence and size only).
    Screen,
    /// `pifo.ifo`: player template of an autosave (GFF `IFO `).
    Pifo,
}

impl FileKind {
    /// Every kind, in a fixed order.
    pub const ALL: [FileKind; 6] = [
        Self::SaveNfo,
        Self::GlobalVars,
        Self::PartyTable,
        Self::SaveGame,
        Self::Screen,
        Self::Pifo,
    ];

    /// The files without which a folder is only a partial save.
    pub const REQUIRED: [FileKind; 4] = [
        Self::SaveNfo,
        Self::GlobalVars,
        Self::PartyTable,
        Self::SaveGame,
    ];

    /// The canonical on-disk spelling (as the game writes it).
    #[must_use]
    pub const fn canonical_name(self) -> &'static str {
        match self {
            Self::SaveNfo => "savenfo.res",
            Self::GlobalVars => "GLOBALVARS.res",
            Self::PartyTable => "PARTYTABLE.res",
            Self::SaveGame => "SAVEGAME.sav",
            Self::Screen => "Screen.tga",
            Self::Pifo => "pifo.ifo",
        }
    }

    /// Matches a directory entry name, ASCII case-insensitively.
    #[must_use]
    pub fn from_file_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|k| k.canonical_name().eq_ignore_ascii_case(name))
    }

    /// Whether a folder needs this file to be a complete save.
    #[must_use]
    pub const fn is_required(self) -> bool {
        matches!(
            self,
            Self::SaveNfo | Self::GlobalVars | Self::PartyTable | Self::SaveGame
        )
    }

    /// The size limit of the file in bytes.
    #[must_use]
    pub const fn max_bytes(self) -> u64 {
        use crate::limits::{
            MAX_GLOBALVARS_BYTES, MAX_PARTYTABLE_BYTES, MAX_PIFO_BYTES, MAX_SAVEGAME_BYTES,
            MAX_SAVENFO_BYTES, MAX_SCREEN_BYTES,
        };
        match self {
            Self::SaveNfo => MAX_SAVENFO_BYTES,
            Self::GlobalVars => MAX_GLOBALVARS_BYTES,
            Self::PartyTable => MAX_PARTYTABLE_BYTES,
            Self::SaveGame => MAX_SAVEGAME_BYTES,
            Self::Screen => MAX_SCREEN_BYTES,
            Self::Pifo => MAX_PIFO_BYTES,
        }
    }

    /// A short lowercase tag for reports (`savenfo`, `globalvars`, ...).
    #[must_use]
    pub const fn tag(self) -> &'static str {
        match self {
            Self::SaveNfo => "savenfo",
            Self::GlobalVars => "globalvars",
            Self::PartyTable => "partytable",
            Self::SaveGame => "savegame",
            Self::Screen => "screen",
            Self::Pifo => "pifo",
        }
    }
}

impl fmt::Display for FileKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.canonical_name())
    }
}

/// Errors from the ERF container of `SAVEGAME.sav` and its nested archives.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ContainerError {
    /// Shorter than the 160-byte header.
    #[error("archive is {len} bytes, shorter than the 160-byte header")]
    TooShort {
        /// Input length.
        len: u64,
    },
    /// The signature is not `ERF `, `MOD `, `SAV ` or `HAK `.
    #[error("bad archive signature {found:?}")]
    BadSignature {
        /// Bytes 0..4.
        found: [u8; 4],
    },
    /// The version is not `V1.0`.
    #[error("unsupported archive version {found:?}")]
    UnsupportedVersion {
        /// Bytes 4..8.
        found: [u8; 4],
    },
    /// A feature the save reader does not accept (localized strings).
    #[error("unsupported archive feature: {what}")]
    Unsupported {
        /// Which feature.
        what: &'static str,
    },
    /// More entries than the level allows.
    #[error("archive declares {count} entries; the limit is {max}")]
    TooManyEntries {
        /// Declared count.
        count: u64,
        /// The limit.
        max: usize,
    },
    /// A table lies outside the input or inside the header.
    #[error("{what} (offset {offset}, length {len}) lies outside the {file_len}-byte archive")]
    TableOutOfRange {
        /// Which table.
        what: &'static str,
        /// Declared offset.
        offset: u64,
        /// Table length.
        len: u64,
        /// Archive length.
        file_len: u64,
    },
    /// The key table and the resource table overlap.
    #[error("key table and resource table overlap")]
    TablesOverlap,
    /// An entry's data lies outside the input.
    #[error(
        "entry {index} (offset {offset}, size {size}) lies outside the {file_len}-byte archive"
    )]
    EntryOutOfRange {
        /// Entry index.
        index: usize,
        /// Declared offset.
        offset: u32,
        /// Declared size.
        size: u32,
        /// Archive length.
        file_len: u64,
    },
    /// An entry is larger than the per-resource limit.
    #[error("entry {index} is {size} bytes; the limit is {max}")]
    EntryTooLarge {
        /// Entry index.
        index: usize,
        /// Declared size.
        size: u32,
        /// The limit.
        max: u64,
    },
    /// The entry sizes add up to more than the archive (overlapping extents).
    #[error("entry sizes sum to more than the {file_len}-byte archive")]
    ResourceSumTooLarge {
        /// Archive length.
        file_len: u64,
    },
    /// A nested archive would be deeper than the limit.
    #[error("archive nesting deeper than {max} levels")]
    NestingTooDeep {
        /// The limit.
        max: usize,
    },
    /// The entry is not a `sav` (type 2057) entry.
    #[error("entry {index} has type {res_type}, not a nested archive")]
    NotAnArchive {
        /// Entry index.
        index: usize,
        /// Its type id.
        res_type: u16,
    },
    /// Entry index out of range.
    #[error("entry {index} requested but the archive has {count} entries")]
    NoSuchEntry {
        /// Requested index.
        index: usize,
        /// Entry count.
        count: usize,
    },
    /// The model cannot be written (too large for 32-bit fields).
    #[error("archive too large to write: {what}")]
    TooLarge {
        /// Which quantity.
        what: &'static str,
    },
    /// Reading failed.
    #[error("I/O error: {kind:?}: {message}")]
    Io {
        /// Error kind.
        kind: ErrorKind,
        /// Error text.
        message: String,
    },
}

impl From<std::io::Error> for ContainerError {
    fn from(e: std::io::Error) -> Self {
        Self::Io {
            kind: e.kind(),
            message: e.to_string(),
        }
    }
}

impl ContainerError {
    /// A stable short code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::TooShort { .. } => "erf-too-short",
            Self::BadSignature { .. } => "erf-bad-signature",
            Self::UnsupportedVersion { .. } => "erf-unsupported-version",
            Self::Unsupported { .. } => "erf-unsupported",
            Self::TooManyEntries { .. } => "erf-too-many-entries",
            Self::TableOutOfRange { .. } => "erf-table-out-of-range",
            Self::TablesOverlap => "erf-tables-overlap",
            Self::EntryOutOfRange { .. } => "erf-entry-out-of-range",
            Self::EntryTooLarge { .. } => "erf-entry-too-large",
            Self::ResourceSumTooLarge { .. } => "erf-sum-too-large",
            Self::NestingTooDeep { .. } => "erf-nesting-too-deep",
            Self::NotAnArchive { .. } => "erf-not-an-archive",
            Self::NoSuchEntry { .. } => "erf-no-such-entry",
            Self::TooLarge { .. } => "erf-too-large",
            Self::Io { .. } => "erf-io",
        }
    }
}

/// Errors from opening a save folder or one of its files.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum SaveError {
    /// The path is not a directory.
    #[error("not a directory")]
    NotADirectory,
    /// More directory entries than [`crate::limits::MAX_FOLDER_ENTRIES`].
    #[error("folder has more than {max} entries")]
    TooManyEntries {
        /// The limit.
        max: usize,
    },
    /// The files add up to more than [`crate::limits::MAX_SAVE_TOTAL_BYTES`].
    #[error("folder totals {size} bytes; the limit is {max}")]
    TotalTooLarge {
        /// Sum of the file sizes.
        size: u64,
        /// The limit.
        max: u64,
    },
    /// A file is larger than its limit.
    #[error("{file} is {size} bytes; the limit is {max}")]
    FileTooLarge {
        /// Which file.
        file: FileKind,
        /// Size found.
        size: u64,
        /// The limit.
        max: u64,
    },
    /// The entry is a symlink, directory or special file, not a regular file.
    #[error("{file} is not a regular file")]
    NotRegularFile {
        /// Which file.
        file: FileKind,
    },
    /// Two entries match the same file name case-insensitively.
    #[error("{file} appears more than once (case-insensitive match)")]
    DuplicateFile {
        /// Which file.
        file: FileKind,
    },
    /// Reading a file or the folder failed.
    #[error("cannot read {what}: {kind:?}: {message}")]
    Io {
        /// What was being read.
        what: String,
        /// Error kind.
        kind: ErrorKind,
        /// Error text.
        message: String,
    },
    /// The GFF is malformed.
    #[error("{file}: {source}")]
    Gff {
        /// Which file.
        file: FileKind,
        /// The GFF error.
        source: GffError,
    },
    /// The GFF file type tag is not the expected one.
    #[error("{file}: unexpected GFF type tag {found:?}")]
    WrongFileType {
        /// Which file.
        file: FileKind,
        /// The tag found.
        found: [u8; 4],
    },
    /// A required field is absent.
    #[error("{file}: missing field `{label}`")]
    MissingField {
        /// Which file.
        file: FileKind,
        /// The label.
        label: &'static str,
    },
    /// A field has an unexpected type.
    #[error("{file}: field `{label}` has an unexpected type")]
    WrongFieldType {
        /// Which file.
        file: FileKind,
        /// The label.
        label: &'static str,
    },
    /// A list or table is longer than its limit.
    #[error("{file}: {what} has {count} entries; the limit is {max}")]
    TooMany {
        /// Which file.
        file: FileKind,
        /// Which list.
        what: &'static str,
        /// Entries found.
        count: usize,
        /// The limit.
        max: usize,
    },
    /// The content is inconsistent in some other way.
    #[error("{file}: {reason}")]
    Inconsistent {
        /// Which file.
        file: FileKind,
        /// What is wrong (fixed text, never file content).
        reason: &'static str,
    },
    /// The ERF container is malformed.
    #[error("{file}: {source}")]
    Container {
        /// The archive's file.
        file: FileKind,
        /// The container error.
        source: ContainerError,
    },
}

impl SaveError {
    /// A stable short code (`file-too-large`, `erf-bad-signature`, ...).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotADirectory => "not-a-directory",
            Self::TooManyEntries { .. } => "too-many-entries",
            Self::TotalTooLarge { .. } => "total-too-large",
            Self::FileTooLarge { .. } => "file-too-large",
            Self::NotRegularFile { .. } => "not-a-regular-file",
            Self::DuplicateFile { .. } => "duplicate-file",
            Self::Io { .. } => "io",
            Self::Gff { .. } => "gff-malformed",
            Self::WrongFileType { .. } => "gff-wrong-type",
            Self::MissingField { .. } => "missing-field",
            Self::WrongFieldType { .. } => "wrong-field-type",
            Self::TooMany { .. } => "list-too-long",
            Self::Inconsistent { .. } => "inconsistent",
            Self::Container { source, .. } => source.code(),
        }
    }

    /// The file the error is about, when it is about one.
    #[must_use]
    pub fn file(&self) -> Option<FileKind> {
        match self {
            Self::FileTooLarge { file, .. }
            | Self::NotRegularFile { file }
            | Self::DuplicateFile { file }
            | Self::Gff { file, .. }
            | Self::WrongFileType { file, .. }
            | Self::MissingField { file, .. }
            | Self::WrongFieldType { file, .. }
            | Self::TooMany { file, .. }
            | Self::Inconsistent { file, .. }
            | Self::Container { file, .. } => Some(*file),
            _ => None,
        }
    }

    pub(crate) fn io(what: impl Into<String>, e: &std::io::Error) -> Self {
        Self::Io {
            what: what.into(),
            kind: e.kind(),
            message: e.to_string(),
        }
    }
}

/// A non-fatal observation made while reading a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning {
    /// Stable short code.
    pub code: &'static str,
    /// Detail (fixed text and counts, never file content).
    pub detail: String,
}

impl Warning {
    pub(crate) fn new(code: &'static str, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: detail.into(),
        }
    }
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.detail)
    }
}
