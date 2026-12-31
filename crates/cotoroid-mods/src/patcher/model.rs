// SPDX-License-Identifier: GPL-3.0-or-later
//
// Semantics ported from PyKotor tslpatcher/mods/template.py, mods/install.py,
// mods/tlk.py, mods/ssf.py, mods/twoda.py, mods/gff.py, mods/ncs.py and
// config.py, LGPL-3.0, commit a17105870.
// PyKotor is Copyright (c) Nick Hugi and th3w1zard1, LGPL-3.0-or-later.

//! The typed model of one `changes.ini`: what [`super::reader`] produces and
//! what the apply engine and the 2DA/GFF patchers consume.
//!
//! Every list keeps the file order; nothing is keyed by a hash map.

use serde::Serialize;

/// How a capsule patch reacts when the same file exists in Override
/// (`!OverrideType`). HoloPatcher's default is [`OverrideType::Warn`];
/// TSLPatcher's was `ignore`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OverrideType {
    /// Do not look.
    Ignore,
    /// Report the shadowing Override file.
    Warn,
    /// Rename the Override file to `old_<name>` (and report it).
    Rename,
    /// Any other value: PyKotor does nothing for it; kept for the report.
    Other(String),
}

impl OverrideType {
    /// Parses a (lowercased, trimmed) `!OverrideType` value.
    #[must_use]
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "" | "ignore" => Self::Ignore,
            "warn" => Self::Warn,
            "rename" => Self::Rename,
            other => Self::Other(other.to_owned()),
        }
    }
}

/// The file-level fields every patch list shares (`PatcherModifications`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PatchTarget {
    /// The file read from the mod (`!SourceFile`; defaults to the listed name).
    pub sourcefile: String,
    /// Folder of the source file relative to the ini's folder (`!SourceFolder`, `.` by default).
    pub sourcefolder: String,
    /// The name written (`!SaveAs` / `!Filename`; defaults to `sourcefile`).
    pub saveas: String,
    /// Read from the mod even when the destination has the file
    /// (`Replace#=` or `!ReplaceFile=1`).
    pub replace_file: bool,
    /// The game-folder destination (`!Destination`): a folder such as
    /// `Override`, `.` for the game root, or a capsule such as `Modules\x.mod`.
    pub destination: String,
    /// `!OverrideType`.
    pub override_type: OverrideType,
    /// `[InstallList]` and `[CompileList]` only: skip when the file exists
    /// and the entry is not a replacement.
    pub skip_if_not_replace: bool,
}

impl PatchTarget {
    /// A target with PyKotor's defaults.
    #[must_use]
    pub fn new(sourcefile: &str, replace: bool, destination: &str) -> Self {
        Self {
            sourcefile: sourcefile.to_owned(),
            sourcefolder: ".".to_owned(),
            saveas: sourcefile.to_owned(),
            replace_file: replace,
            destination: destination.to_owned(),
            override_type: OverrideType::Warn,
            skip_if_not_replace: false,
        }
    }
}

/// One `Required`/`Required#` key of `[Settings]`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct Requirement {
    /// Override files that must all exist.
    pub files: Vec<String>,
    /// What to tell the player when one is missing: the `RequiredMsg` of the
    /// same number, when there is one with text.
    pub message: Option<String>,
}

/// `[Settings]`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct Settings {
    /// `WindowCaption`.
    pub window_caption: String,
    /// `ConfirmMessage`.
    pub confirm_message: String,
    /// `LookupGameNumber` (1 = KotOR, 2 = KotOR II), when given.
    pub game_number: Option<u8>,
    /// `LookupGameFolder` = 1: the game number picks the registry entry, so it matters.
    pub lookup_game_folder: bool,
    /// `Required`/`Required#` with their messages, in the order listed.
    pub required: Vec<Requirement>,
    /// `SaveProcessedScripts`.
    pub save_processed_scripts: i64,
    /// `LogLevel`.
    pub log_level: i64,
    /// `IgnoreExtensions` (HoloPatcher).
    pub ignore_file_extensions: bool,
}

/// One `[InstallList]` file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InstallFile {
    /// Source, destination and flags.
    pub target: PatchTarget,
}

/// One `[TLKList]` modifier (`ModifyTLK`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TlkModifier {
    /// For an append: the `StrRef#` token that receives the new index. For a
    /// replacement: the `dialog.tlk` index replaced.
    pub token_id: u32,
    /// The index read from the source talk table.
    pub mod_index: u32,
    /// Replace an existing entry instead of appending.
    pub is_replacement: bool,
    /// The source talk table, relative to the ini's folder (`None` when the
    /// text and sound are given inline).
    pub source_tlk: Option<String>,
    /// Inline text (`N\Text=`); empty means "take it from the source table".
    pub text: String,
    /// Inline sound resref (`N\Sound=`); empty likewise.
    pub sound: String,
}

/// `[TLKList]` (`ModificationsTLK`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TlkMods {
    /// Source (`append.tlk`), destination (`.`) and save name (`dialog.tlk`).
    pub target: PatchTarget,
    /// `!SourceFileF` (`appendf.tlk`), used for `dialogf.tlk`.
    pub sourcefile_f: String,
    /// Modifiers in file order.
    pub modifiers: Vec<TlkModifier>,
}

/// A value that may be a memory token (`TokenUsage`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum TokenValue {
    /// A literal.
    Literal(i64),
    /// `2DAMEMORY#`.
    Memory2da(u32),
    /// `StrRef#`.
    StrRef(u32),
}

/// One `[SSFList]` assignment (`ModifySSF`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SsfModifier {
    /// The slot index (0..28) of `cotoroid_formats::ssf::SLOT_NAMES`.
    pub slot: usize,
    /// The ini name of the slot (`Battlecry 1`, ...).
    pub name: String,
    /// The StrRef stored.
    pub value: TokenValue,
}

/// One `[SSFList]` file (`ModificationsSSF`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SsfMods {
    /// Source, destination and flags.
    pub target: PatchTarget,
    /// Assignments in file order.
    pub modifiers: Vec<SsfModifier>,
}

/// How a 2DA row is found (`TargetType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RowTargetKind {
    /// `RowIndex`.
    RowIndex,
    /// `RowLabel`.
    RowLabel,
    /// `LabelIndex`: the value of the `label` column.
    LabelColumn,
}

/// The value of a row target (`Target.value`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum RowTargetValue {
    /// A row index (only with [`RowTargetKind::RowIndex`]).
    Index(i64),
    /// A label or `label` column value.
    Text(String),
    /// `2DAMEMORY#`.
    Memory2da(u32),
    /// `StrRef#`.
    StrRef(u32),
}

/// A 2DA row target (`Target`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RowTarget {
    /// How the row is found.
    pub kind: RowTargetKind,
    /// What is looked for.
    pub value: RowTargetValue,
}

/// A cell value expression (`RowValue*`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum RowValue {
    /// A literal (`****` has already become the empty string where PyKotor
    /// does that).
    Constant(String),
    /// `2DAMEMORY#`.
    Memory2da(u32),
    /// `StrRef#`.
    StrRef(u32),
    /// `high()`: one more than the column's maximum (`Some(column)`) or the
    /// row-label maximum (`None`). PyKotor's `RowValueHigh`.
    High(Option<String>),
    /// `RowIndex`: the index of the row being written.
    RowIndex,
    /// `RowLabel`: the label of the row being written.
    RowLabel,
    /// The value of the named column of the row being written (used by
    /// `2DAMEMORY#=<column>` and `StrRef#=<column>` stores).
    RowCell(String),
}

/// One 2DA modifier (`Modify2DA` subclasses), with its ini section name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum TwoDaModifier {
    /// `ChangeRow`.
    ChangeRow {
        /// The ini section.
        identifier: String,
        /// The row changed.
        target: RowTarget,
        /// `column=value` pairs in file order.
        cells: Vec<(String, RowValue)>,
        /// `2DAMEMORY#=...` stores.
        store_2da: Vec<(u32, RowValue)>,
        /// `StrRef#=...` stores (PyKotor recognises only the lowercase `strref` key).
        store_tlk: Vec<(u32, RowValue)>,
    },
    /// `AddRow`.
    AddRow {
        /// The ini section.
        identifier: String,
        /// `ExclusiveColumn`.
        exclusive_column: Option<String>,
        /// `RowLabel` / `NewRowLabel`, verbatim.
        row_label: Option<String>,
        /// Cells.
        cells: Vec<(String, RowValue)>,
        /// 2DA stores.
        store_2da: Vec<(u32, RowValue)>,
        /// TLK stores.
        store_tlk: Vec<(u32, RowValue)>,
    },
    /// `CopyRow`.
    CopyRow {
        /// The ini section.
        identifier: String,
        /// The row copied.
        target: RowTarget,
        /// `ExclusiveColumn`.
        exclusive_column: Option<String>,
        /// `RowLabel` / `NewRowLabel`, verbatim.
        row_label: Option<String>,
        /// Cells overriding the copy.
        cells: Vec<(String, RowValue)>,
        /// 2DA stores.
        store_2da: Vec<(u32, RowValue)>,
        /// TLK stores.
        store_tlk: Vec<(u32, RowValue)>,
    },
    /// `AddColumn`.
    AddColumn {
        /// The ini section.
        identifier: String,
        /// `ColumnLabel`.
        header: String,
        /// `DefaultValue` (`****` became empty).
        default: String,
        /// `I#=value`: by row index.
        index_insert: Vec<(u64, RowValue)>,
        /// `L<label>=value`: by row label.
        label_insert: Vec<(String, RowValue)>,
        /// `2DAMEMORY#=I#` / `L<label>`: raw text, as PyKotor keeps it.
        store_2da: Vec<(u32, String)>,
    },
}

/// One `[2DAList]` file (`Modifications2DA`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TwoDaMods {
    /// Source, destination and flags.
    pub target: PatchTarget,
    /// Modifiers in file order.
    pub modifiers: Vec<TwoDaModifier>,
}

/// A GFF field type as `FieldType=` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GffFieldType {
    /// `Byte` (u8).
    Byte,
    /// `Char` (i8).
    Char,
    /// `Word` (u16).
    Word,
    /// `Short` (i16).
    Short,
    /// `DWORD` (u32).
    Dword,
    /// `Int` (i32).
    Int,
    /// `Int64`.
    Int64,
    /// `Float` (f32).
    Float,
    /// `Double`.
    Double,
    /// `ExoString`.
    ExoString,
    /// `ResRef`.
    ResRef,
    /// `ExoLocString`.
    ExoLocString,
    /// `Position` (vector of 3).
    Position,
    /// `Orientation` (vector of 4).
    Orientation,
    /// `Struct`.
    Struct,
    /// `List`.
    List,
    /// `Binary` (HoloPatcher only).
    Binary,
}

impl GffFieldType {
    /// Parses a `FieldType=` name (case-insensitive).
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name.trim().to_ascii_lowercase().as_str() {
            "binary" => Self::Binary,
            "byte" => Self::Byte,
            "char" => Self::Char,
            "word" => Self::Word,
            "short" => Self::Short,
            "dword" => Self::Dword,
            "int" => Self::Int,
            "int64" => Self::Int64,
            "float" => Self::Float,
            "double" => Self::Double,
            "exostring" => Self::ExoString,
            "resref" => Self::ResRef,
            "exolocstring" => Self::ExoLocString,
            "position" => Self::Position,
            "orientation" => Self::Orientation,
            "struct" => Self::Struct,
            "list" => Self::List,
            _ => return None,
        })
    }
}

/// A GFF field path: components split on `\` or `/`, empty and `.` parts
/// dropped (PyKotor's `PureWindowsPath`). [`GffPath::INDEX_IN_LIST`] marks
/// the slot of a struct added to a list.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(transparent)]
pub struct GffPath(pub Vec<String>);

impl GffPath {
    /// PyKotor's placeholder component for "the index the new struct got".
    pub const INDEX_IN_LIST: &'static str = ">>##INDEXINLIST##<<";

    /// Parses a path.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        Self(
            text.split(['\\', '/'])
                .map(str::trim)
                .filter(|c| !c.is_empty() && *c != ".")
                .map(str::to_owned)
                .collect(),
        )
    }

    /// The last component (`""` for the root).
    #[must_use]
    pub fn name(&self) -> &str {
        self.0.last().map_or("", String::as_str)
    }

    /// This path with `part` appended (an empty `part` adds nothing).
    #[must_use]
    pub fn join(&self, part: &str) -> Self {
        let mut out = self.clone();
        out.0.extend(Self::parse(part).0);
        out
    }

    /// The path as `a\b\c`.
    #[must_use]
    pub fn display(&self) -> String {
        self.0.join("\\")
    }
}

/// A localized-string change (`LocalizedStringDelta`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LocStringDelta {
    /// New StrRef, when set.
    pub stringref: Option<Box<FieldValue>>,
    /// `(substring id = language * 2 + gender, text)` pairs in file order.
    pub substrings: Vec<(u32, String)>,
}

/// A constant GFF value.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum GffConstant {
    /// An integer of any width.
    Int(i64),
    /// A float of any width.
    Float(f64),
    /// An `ExoString` (with `<#LF#>`/`<#CR#>` already turned into newlines).
    String(String),
    /// A resref (at most 16 characters).
    ResRef(String),
    /// A `Position`.
    Vector3([f64; 3]),
    /// An `Orientation`.
    Vector4([f64; 4]),
    /// `Binary` bytes.
    Binary(Vec<u8>),
    /// A localized-string change.
    LocString(LocStringDelta),
    /// An empty list (`FieldType=List`).
    EmptyList,
    /// An empty struct with this struct id (`FieldType=Struct`, `TypeId=`).
    Struct(u32),
    /// A field path (used where PyKotor stores a path as a value).
    Path(GffPath),
}

/// A GFF value expression (`FieldValue*`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum FieldValue {
    /// A constant.
    Constant(GffConstant),
    /// `2DAMEMORY#`.
    Memory2da(u32),
    /// `StrRef#`.
    StrRef(u32),
    /// `TypeId=ListIndex`: the struct id is the index in the list.
    ListIndex,
}

/// One GFF modifier (`ModifyGFF` subclasses).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum GffModifier {
    /// `path=value`: change an existing field (`ModifyFieldGFF`).
    ModifyField {
        /// The ini section.
        identifier: String,
        /// The field path.
        path: GffPath,
        /// The new value.
        value: FieldValue,
    },
    /// `AddField#=section` with a label (`AddFieldGFF`).
    AddField {
        /// The ini section.
        identifier: String,
        /// `Label`.
        label: String,
        /// `FieldType`.
        field_type: GffFieldType,
        /// `Value` (or the struct/list/locstring built from the section).
        value: FieldValue,
        /// Where the field is added (`Path`, else the parent's path).
        path: GffPath,
        /// Nested modifiers: memory stores first, then nested `AddField`s.
        modifiers: Vec<GffModifier>,
    },
    /// `AddField#=section` of a struct without a label: a struct appended to
    /// the list at `path` (`AddStructToListGFF`).
    AddStructToList {
        /// The ini section.
        identifier: String,
        /// The struct (or `ListIndex`).
        value: FieldValue,
        /// The list's path (ending in [`GffPath::INDEX_IN_LIST`]).
        path: GffPath,
        /// `2DAMEMORY#=ListIndex`: the token that receives the new index.
        index_to_token: Option<u32>,
        /// Nested modifiers.
        modifiers: Vec<GffModifier>,
    },
    /// `2DAMEMORY#=!FieldPath` or `2DAMEMORY#=2DAMEMORY#` (`Memory2DAModifierGFF`).
    Memory2da {
        /// The ini section.
        identifier: String,
        /// The field path.
        path: GffPath,
        /// The token written.
        dst_token: u32,
        /// The token read (`None` for `!FieldPath`).
        src_token: Option<u32>,
    },
}

/// One `[GFFList]` file (`ModificationsGFF`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GffMods {
    /// Source, destination and flags.
    pub target: PatchTarget,
    /// Modifiers in file order.
    pub modifiers: Vec<GffModifier>,
}

/// One `[CompileList]` script (phase M5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CompileEntry {
    /// Source, destination and flags.
    pub target: PatchTarget,
}

/// One `[HACKList]` file (phase M5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HackEntry {
    /// Source, destination and flags.
    pub target: PatchTarget,
    /// The byte edits, in file order.
    pub edits: Vec<HackEdit>,
}

/// How a [`HackEdit`] writes its value (`NCSTokenType`). NCS is big-endian.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HackKind {
    /// One unsigned byte.
    Uint8,
    /// Unsigned 16-bit.
    Uint16,
    /// Unsigned 32-bit.
    Uint32,
    /// 16-bit unsigned `StrRef#`.
    StrRef16,
    /// 32-bit signed `StrRef#` (a `CONSTI` operand).
    StrRef32,
    /// 16-bit unsigned `2DAMEMORY#`.
    Memory2da16,
    /// 32-bit signed `2DAMEMORY#` (a `CONSTI` operand).
    Memory2da32,
}

/// One `offset=value` line of a `[HACKList]` file section (`ModifyNCS`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HackEdit {
    /// Byte offset in the NCS file.
    pub offset: u32,
    /// Width and signedness of the write.
    pub kind: HackKind,
    /// A literal, or the token whose value is written.
    pub value: TokenValue,
}

/// A parsed `changes.ini` (`PatcherConfig`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PatcherConfig {
    /// `[Settings]`.
    pub settings: Settings,
    /// `[InstallList]` files in order.
    pub install_list: Vec<InstallFile>,
    /// `[TLKList]`, when it has modifiers.
    pub tlk: Option<TlkMods>,
    /// `[2DAList]` files.
    pub twoda: Vec<TwoDaMods>,
    /// `[GFFList]` files.
    pub gff: Vec<GffMods>,
    /// `[CompileList]` scripts.
    pub compile: Vec<CompileEntry>,
    /// `[HACKList]` files.
    pub hack: Vec<HackEntry>,
    /// `[SSFList]` files.
    pub ssf: Vec<SsfMods>,
    /// Notes from reading (missing optional sections, orphaned sections).
    pub notes: Vec<String>,
    /// Unknown keys and other oddities that do not stop the install.
    pub warnings: Vec<String>,
    /// Errors: a namespace with any is not applied.
    pub errors: Vec<String>,
}

impl PatcherConfig {
    /// Patch operations listed (files, TLK modifiers and list entries).
    #[must_use]
    pub fn operation_count(&self) -> usize {
        self.install_list.len()
            + self.tlk.as_ref().map_or(0, |t| t.modifiers.len())
            + self.twoda.len()
            + self.gff.len()
            + self.compile.len()
            + self.hack.len()
            + self.ssf.len()
    }
}
