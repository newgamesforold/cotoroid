// SPDX-License-Identifier: GPL-3.0-or-later

//! TLK V3.0 talk tables (`dialog.tlk`).
//!
//! A talk table maps a StrRef (an index) to a text string and, optionally, a
//! voice-over resref. The byte layout and the points where the reference
//! engines differ are in `specs/formats/tlk.md`.
//!
//! Two readers share one validation core:
//!
//! * [`TlkIndex`] is the **lazy** reader for the big `dialog.tlk`. It reads
//!   only the 20-byte header and the 40-byte-per-entry table, validates both
//!   (and the extent of every entry that claims text) against the input
//!   length, and then decodes one string at a time on demand, from a slice
//!   ([`TlkIndex::parse`]) or from any `Read + Seek` ([`TlkIndex::read`]).
//! * [`Tlk`] is the full model for small files and synthetic fixtures: it
//!   owns every string's bytes, and can be written back.
//!
//! # Round trip
//!
//! [`Tlk::to_bytes`] always emits the **canonical** layout: string block
//! right after the table, strings contiguous in entry order, no tail. A
//! non-empty text's offset is the running sum of the lengths before it. An
//! empty text's offset is 0 or the running sum, whichever [`EmptyOffsets`]
//! convention the model carries: the unpatched game's `dialog.tlk` uses 0,
//! the K1CP one the running sum, and [`Tlk::parse`] remembers which. A file
//! is byte-identical after `parse` + `to_bytes` exactly when
//! [`TlkReport::canonical`] is true (and then every entry's flags, resref
//! bytes, variances and sound length survive verbatim). Other files re-read
//! to an equal model (`parse(write(m)) == m`, up to the convention hint when
//! no empty text distinguishes the two) but are not byte-identical.
//!
//! Text is raw bytes in the code page of the header's language id. The
//! English-family languages (ids 0 to 4) are Windows-1252, decoded with
//! [`crate::text`]. Other code pages are not decoded: see
//! [`TlkError::UnsupportedCodePage`]; the bytes are still available.

use std::io::{Read, Seek, SeekFrom};

use crate::le::Reader;
use crate::resref::ResRef16;
use crate::text;

/// Size of the header.
pub const HEADER_LEN: usize = 20;
/// Size of one entry-table row.
pub const ENTRY_LEN: usize = 40;
/// Most entries accepted (the xoreos StrRef mask `0x00FFFFFF` addresses
/// 2^24 entries).
pub const MAX_ENTRIES: u32 = 1 << 24;
/// Longest single text accepted, in bytes.
pub const MAX_TEXT_LEN: u32 = 1 << 20;
/// A StrRef meaning "no string".
pub const STRREF_NONE: u32 = u32::MAX;

/// Entry flag: the text is present.
pub const FLAG_TEXT: u32 = 0x1;
/// Entry flag: the voice-over resref is present.
pub const FLAG_SOUND: u32 = 0x2;
/// Entry flag: the sound length is present.
pub const FLAG_SOUND_LENGTH: u32 = 0x4;
/// All flag bits the format defines.
pub const KNOWN_FLAGS: u32 = FLAG_TEXT | FLAG_SOUND | FLAG_SOUND_LENGTH;

/// Fixed part of the memory budget of [`Tlk::parse`].
const BUDGET_BASE: usize = 1 << 20;
/// Per-input-byte part of the budget of [`Tlk::parse`]. Entries may share
/// bytes, so the decoded size can exceed the input size.
const BUDGET_PER_INPUT_BYTE: usize = 64;

/// Errors from reading or writing a talk table.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum TlkError {
    /// The input is shorter than the 20-byte header.
    #[error("TLK: input too short for the header ({len} bytes)")]
    TooShort {
        /// Input length in bytes.
        len: u64,
    },
    /// The signature is not `TLK `.
    #[error("TLK: bad signature {found:?}")]
    BadSignature {
        /// The first four bytes.
        found: [u8; 4],
    },
    /// The version is not `V3.0`.
    #[error("TLK: unsupported version {found:?}")]
    UnsupportedVersion {
        /// Bytes 4..8.
        found: [u8; 4],
    },
    /// More entries than [`MAX_ENTRIES`].
    #[error("TLK: {count} entries declared; the limit is {MAX_ENTRIES}")]
    TooManyEntries {
        /// Declared count.
        count: u32,
    },
    /// The entry table extends beyond the input.
    #[error(
        "TLK: entry table ({count} entries) extends beyond the end of the input ({input_len} bytes)"
    )]
    TableOutOfRange {
        /// Declared count.
        count: u32,
        /// Input length in bytes.
        input_len: u64,
    },
    /// The string block starts inside the entry table.
    #[error(
        "TLK: string block offset {string_offset} lies inside the entry table (ends at {table_end})"
    )]
    StringBlockOverlapsTable {
        /// The header's string-entries offset.
        string_offset: u32,
        /// First byte after the entry table.
        table_end: u64,
    },
    /// The string block starts beyond the input.
    #[error(
        "TLK: string block offset {string_offset} is beyond the end of the input ({input_len} bytes)"
    )]
    StringBlockOutOfRange {
        /// The header's string-entries offset.
        string_offset: u32,
        /// Input length in bytes.
        input_len: u64,
    },
    /// An entry that claims text points outside the input.
    #[error(
        "TLK: entry {index} (offset {offset}, length {length}) extends beyond the end of the input ({input_len} bytes)"
    )]
    EntryOutOfRange {
        /// Entry (StrRef) index.
        index: u32,
        /// Offset relative to the string block.
        offset: u32,
        /// Length in bytes.
        length: u32,
        /// Input length in bytes.
        input_len: u64,
    },
    /// An entry's text is longer than [`MAX_TEXT_LEN`].
    #[error("TLK: entry {index} text length {length} exceeds the limit {MAX_TEXT_LEN}")]
    EntryTooLong {
        /// Entry (StrRef) index.
        index: u32,
        /// Length in bytes.
        length: u32,
    },
    /// The decoded content would exceed the memory budget for this input.
    #[error("TLK: decoded content exceeds the memory budget for this input")]
    BudgetExceeded,
    /// The language's text is not Windows-1252 and no decoder is built in.
    #[error("TLK: language id {language} uses code page {code_page}, which is not decoded")]
    UnsupportedCodePage {
        /// Header language id.
        language: u32,
        /// Name of the code page.
        code_page: &'static str,
    },
    /// The underlying reader failed (including a premature end of file).
    #[error("TLK: I/O error: {message}")]
    Io {
        /// The error text.
        message: String,
    },
    /// A model cannot be written (writer).
    #[error("TLK: cannot write: {0}")]
    Unwritable(&'static str),
}

impl From<std::io::Error> for TlkError {
    fn from(e: std::io::Error) -> Self {
        Self::Io {
            message: e.to_string(),
        }
    }
}

/// A language id known to the engines (xoreos `kotor.cpp` declarations).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum TlkLanguage {
    /// 0
    English,
    /// 1
    French,
    /// 2
    German,
    /// 3
    Italian,
    /// 4
    Spanish,
    /// 5
    Polish,
    /// 128
    Korean,
    /// 129
    ChineseTraditional,
    /// 130
    ChineseSimplified,
    /// 131
    Japanese,
}

/// The single-byte or multi-byte code page a language's text uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum CodePage {
    /// Windows-1252 (Western European).
    Windows1252,
    /// Windows-1250 (Central European).
    Windows1250,
    /// Code page 949 (Korean).
    Cp949,
    /// Code page 950 (Traditional Chinese).
    Cp950,
    /// Code page 936 (Simplified Chinese).
    Cp936,
    /// Code page 932 (Japanese).
    Cp932,
}

impl CodePage {
    /// A short name such as `windows-1252`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Windows1252 => "windows-1252",
            Self::Windows1250 => "windows-1250",
            Self::Cp949 => "cp949",
            Self::Cp950 => "cp950",
            Self::Cp936 => "cp936",
            Self::Cp932 => "cp932",
        }
    }
}

impl TlkLanguage {
    /// The language for a header id, if the engines know it.
    #[must_use]
    pub fn from_id(id: u32) -> Option<Self> {
        Some(match id {
            0 => Self::English,
            1 => Self::French,
            2 => Self::German,
            3 => Self::Italian,
            4 => Self::Spanish,
            5 => Self::Polish,
            128 => Self::Korean,
            129 => Self::ChineseTraditional,
            130 => Self::ChineseSimplified,
            131 => Self::Japanese,
            _ => return None,
        })
    }

    /// The id as stored in the header.
    #[must_use]
    pub fn id(self) -> u32 {
        match self {
            Self::English => 0,
            Self::French => 1,
            Self::German => 2,
            Self::Italian => 3,
            Self::Spanish => 4,
            Self::Polish => 5,
            Self::Korean => 128,
            Self::ChineseTraditional => 129,
            Self::ChineseSimplified => 130,
            Self::Japanese => 131,
        }
    }

    /// The code page of the language's text.
    #[must_use]
    pub fn code_page(self) -> CodePage {
        match self {
            Self::English | Self::French | Self::German | Self::Italian | Self::Spanish => {
                CodePage::Windows1252
            }
            Self::Polish => CodePage::Windows1250,
            Self::Korean => CodePage::Cp949,
            Self::ChineseTraditional => CodePage::Cp950,
            Self::ChineseSimplified => CodePage::Cp936,
            Self::Japanese => CodePage::Cp932,
        }
    }

    /// English name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::French => "French",
            Self::German => "German",
            Self::Italian => "Italian",
            Self::Spanish => "Spanish",
            Self::Polish => "Polish",
            Self::Korean => "Korean",
            Self::ChineseTraditional => "Chinese (Traditional)",
            Self::ChineseSimplified => "Chinese (Simplified)",
            Self::Japanese => "Japanese",
        }
    }
}

/// Decode `bytes` for a header language id.
///
/// Ids 0 to 4 are Windows-1252. An id the engines do not know is decoded as
/// Windows-1252 as well (the bytes are preserved exactly either way).
///
/// # Errors
///
/// [`TlkError::UnsupportedCodePage`] for the languages whose code page is
/// not built in (Polish and the CJK languages).
pub fn decode_text(language: u32, bytes: &[u8]) -> Result<String, TlkError> {
    match TlkLanguage::from_id(language).map(TlkLanguage::code_page) {
        None | Some(CodePage::Windows1252) => Ok(text::decode(bytes)),
        Some(other) => Err(TlkError::UnsupportedCodePage {
            language,
            code_page: other.name(),
        }),
    }
}

/// One row of the entry table, with every field as stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TlkEntry {
    /// Flag bits ([`FLAG_TEXT`], [`FLAG_SOUND`], [`FLAG_SOUND_LENGTH`]; other
    /// bits are kept).
    pub flags: u32,
    /// The 16 resref bytes as stored (NUL padded, case as stored).
    pub sound_resref: [u8; 16],
    /// Volume variance (unused by the engines).
    pub volume_variance: u32,
    /// Pitch variance (unused by the engines).
    pub pitch_variance: u32,
    /// Text offset relative to the start of the string block.
    pub offset: u32,
    /// Text length in bytes.
    pub length: u32,
    /// Sound length: the bit pattern of an `f32` of seconds.
    pub sound_length_bits: u32,
}

impl TlkEntry {
    /// Text bit set.
    #[must_use]
    pub fn has_text(&self) -> bool {
        self.flags & FLAG_TEXT != 0
    }

    /// Sound bit set.
    #[must_use]
    pub fn has_sound(&self) -> bool {
        self.flags & FLAG_SOUND != 0
    }

    /// Sound-length bit set.
    #[must_use]
    pub fn has_sound_length(&self) -> bool {
        self.flags & FLAG_SOUND_LENGTH != 0
    }

    /// The voice-over resref, lowercased. `None` if the sound bit is clear
    /// or the name is empty.
    #[must_use]
    pub fn sound(&self) -> Option<ResRef16> {
        if !self.has_sound() {
            return None;
        }
        let r = ResRef16::from_raw(&self.sound_resref);
        (!r.is_empty()).then_some(r)
    }

    /// The sound length in seconds, if the sound-length bit is set.
    #[must_use]
    pub fn sound_length(&self) -> Option<f32> {
        self.has_sound_length()
            .then(|| f32::from_bits(self.sound_length_bits))
    }

    fn read(r: &mut Reader<'_>) -> Option<Self> {
        Some(Self {
            flags: r.u32()?,
            sound_resref: r.array::<16>()?,
            volume_variance: r.u32()?,
            pitch_variance: r.u32()?,
            offset: r.u32()?,
            length: r.u32()?,
            sound_length_bits: r.u32()?,
        })
    }

    fn write(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.flags.to_le_bytes());
        out.extend_from_slice(&self.sound_resref);
        out.extend_from_slice(&self.volume_variance.to_le_bytes());
        out.extend_from_slice(&self.pitch_variance.to_le_bytes());
        out.extend_from_slice(&self.offset.to_le_bytes());
        out.extend_from_slice(&self.length.to_le_bytes());
        out.extend_from_slice(&self.sound_length_bits.to_le_bytes());
    }
}

/// The offset stored for an entry whose text is empty. The two original
/// tools disagree, so the model remembers which one a file used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EmptyOffsets {
    /// Offset 0 (the shipped `dialog.tlk` of the unpatched game).
    #[default]
    Zero,
    /// The running offset, as for a non-empty text (the K1CP `dialog.tlk`).
    Running,
}

/// Counts of the oddities found while validating a table. None of them is an
/// error; they feed `formats scan` and `specs/formats/tlk.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TlkReport {
    /// Layout is canonical: `S == 20 + 40*N`, every non-empty text starts at
    /// the running sum of the lengths before it, the empty texts all follow
    /// one [`EmptyOffsets`] convention, and the file ends at
    /// `S + sum(lengths)`.
    pub canonical: bool,
    /// The convention the empty texts follow (`Zero` when they disagree or
    /// there are none).
    pub empty_offsets: EmptyOffsets,
    /// The header language id is not one the engines declare.
    pub unknown_language: bool,
    /// Entries with flag bits above bit 2.
    pub unknown_flag_bits: usize,
    /// Entries with the text bit clear but a non-zero offset or length.
    pub text_clear_with_extent: usize,
    /// Entries with the text bit set and length 0.
    pub empty_text: usize,
    /// Entries with the sound bit clear but non-zero resref bytes.
    pub sound_clear_with_resref: usize,
    /// Entries with the sound-length bit clear but a non-zero value.
    pub sound_length_clear_with_value: usize,
    /// Entries with a NaN or negative sound length (whatever the flag).
    pub bad_sound_length: usize,
    /// Entries whose resref has non-zero bytes after its first NUL.
    pub resref_junk_after_nul: usize,
    /// Entries (text bit set) whose extent starts before the end of the
    /// previous entry's extent.
    pub out_of_order_extents: usize,
    /// Entries (text bit set) whose extent starts after the end of the
    /// previous entry's extent (a gap).
    pub gap_extents: usize,
    /// Bytes after the end of the last extent (non-canonical tail), when the
    /// extents are in order.
    pub trailing_bytes: u64,
    /// `string_offset - (20 + 40*N)`: bytes between the table and the string
    /// block.
    pub table_gap: u64,
}

fn parse_header(header: &[u8; HEADER_LEN]) -> Result<(u32, u32, u32), TlkError> {
    let sig = [header[0], header[1], header[2], header[3]];
    if &sig != b"TLK " {
        return Err(TlkError::BadSignature { found: sig });
    }
    let ver = [header[4], header[5], header[6], header[7]];
    if &ver != b"V3.0" {
        return Err(TlkError::UnsupportedVersion { found: ver });
    }
    let word = |at: usize| {
        u32::from_le_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]])
    };
    Ok((word(8), word(12), word(16)))
}

/// Validated header and entry table of a TLK. Holds no string bytes.
#[derive(Debug, Clone, PartialEq)]
pub struct TlkIndex {
    language: u32,
    string_offset: u32,
    input_len: u64,
    entries: Vec<TlkEntry>,
    report: TlkReport,
}

impl TlkIndex {
    /// Read and validate the header and the table from a byte slice (usually
    /// the whole file; only its first `20 + 40*N` bytes are read, the rest of
    /// the slice contributes its length to the range checks).
    ///
    /// # Errors
    ///
    /// A [`TlkError`] for a malformed header or table, or an entry whose
    /// text extent lies outside the slice. Never panics.
    pub fn parse(data: &[u8]) -> Result<Self, TlkError> {
        let input_len = data.len() as u64;
        let header: [u8; HEADER_LEN] = data
            .get(..HEADER_LEN)
            .and_then(|h| h.try_into().ok())
            .ok_or(TlkError::TooShort { len: input_len })?;
        let (language, count, string_offset) = parse_header(&header)?;
        let table_len = Self::check_table(count, string_offset, input_len)?;
        let table = data
            .get(HEADER_LEN..HEADER_LEN + table_len)
            .ok_or(TlkError::TableOutOfRange { count, input_len })?;
        Self::from_parts(language, count, string_offset, table, input_len)
    }

    /// Read and validate the header and the table from a seekable reader,
    /// without reading any string.
    ///
    /// # Errors
    ///
    /// As [`TlkIndex::parse`], plus [`TlkError::Io`].
    pub fn read<R: Read + Seek>(reader: &mut R) -> Result<Self, TlkError> {
        let input_len = reader.seek(SeekFrom::End(0))?;
        reader.seek(SeekFrom::Start(0))?;
        if input_len < HEADER_LEN as u64 {
            return Err(TlkError::TooShort { len: input_len });
        }
        let mut header = [0u8; HEADER_LEN];
        reader.read_exact(&mut header)?;
        let (language, count, string_offset) = parse_header(&header)?;
        let table_len = Self::check_table(count, string_offset, input_len)?;
        let mut table = vec![0u8; table_len];
        reader.read_exact(&mut table)?;
        Self::from_parts(language, count, string_offset, &table, input_len)
    }

    /// Range checks that come before the table is read or allocated. Returns
    /// the table length in bytes.
    fn check_table(count: u32, string_offset: u32, input_len: u64) -> Result<usize, TlkError> {
        if count > MAX_ENTRIES {
            return Err(TlkError::TooManyEntries { count });
        }
        let table_len = u64::from(count) * ENTRY_LEN as u64;
        let table_end = HEADER_LEN as u64 + table_len;
        if table_end > input_len {
            return Err(TlkError::TableOutOfRange { count, input_len });
        }
        if u64::from(string_offset) < table_end {
            return Err(TlkError::StringBlockOverlapsTable {
                string_offset,
                table_end,
            });
        }
        if u64::from(string_offset) > input_len {
            return Err(TlkError::StringBlockOutOfRange {
                string_offset,
                input_len,
            });
        }
        usize::try_from(table_len).map_err(|_| TlkError::TableOutOfRange { count, input_len })
    }

    fn from_parts(
        language: u32,
        count: u32,
        string_offset: u32,
        table: &[u8],
        input_len: u64,
    ) -> Result<Self, TlkError> {
        let mut r = Reader::at(table, 0);
        let mut entries = Vec::with_capacity(table.len() / ENTRY_LEN);
        let truncated = TlkError::TableOutOfRange { count, input_len };
        for _ in 0..count {
            entries.push(TlkEntry::read(&mut r).ok_or_else(|| truncated.clone())?);
        }

        let table_end = HEADER_LEN as u64 + u64::from(count) * ENTRY_LEN as u64;
        let base = u64::from(string_offset);
        let mut report = TlkReport {
            unknown_language: TlkLanguage::from_id(language).is_none(),
            table_gap: base - table_end,
            ..TlkReport::default()
        };
        // Canonical bookkeeping follows what the full model keeps: the text of
        // the entries whose text bit is set. `running` is the offset the
        // writer would give the next non-empty text.
        let mut running: u64 = 0;
        let mut lossless = true;
        let mut nonempty_in_order = true;
        let mut empty_zero = true;
        let mut empty_running = true;
        // End of the previous text-bearing extent, for order and gap counts.
        let mut prev_end: u64 = 0;
        for (index, e) in entries.iter().enumerate() {
            let index = u32::try_from(index).unwrap_or(u32::MAX);
            if e.flags & !KNOWN_FLAGS != 0 {
                report.unknown_flag_bits += 1;
            }
            if e.has_text() {
                if e.length > MAX_TEXT_LEN {
                    return Err(TlkError::EntryTooLong {
                        index,
                        length: e.length,
                    });
                }
                if e.length == 0 {
                    report.empty_text += 1;
                } else {
                    let end = base + u64::from(e.offset) + u64::from(e.length);
                    if end > input_len {
                        return Err(TlkError::EntryOutOfRange {
                            index,
                            offset: e.offset,
                            length: e.length,
                            input_len,
                        });
                    }
                    let start = u64::from(e.offset);
                    if start < prev_end {
                        report.out_of_order_extents += 1;
                    } else if start > prev_end {
                        report.gap_extents += 1;
                    }
                    prev_end = prev_end.max(start + u64::from(e.length));
                }
            } else if e.length != 0 || (e.offset != 0 && u64::from(e.offset) != running) {
                report.text_clear_with_extent += 1;
            }
            // A text-clear entry with a non-zero length hides bytes the model
            // drops, so a file with one cannot round trip byte for byte.
            let kept_len = if e.has_text() { e.length } else { 0 };
            if e.length != 0 && !e.has_text() {
                lossless = false;
            }
            if kept_len == 0 {
                empty_zero &= e.offset == 0;
                empty_running &= u64::from(e.offset) == running;
            } else if u64::from(e.offset) != running {
                nonempty_in_order = false;
            }
            running += u64::from(kept_len);
            if !e.has_sound() && e.sound_resref.iter().any(|&b| b != 0) {
                report.sound_clear_with_resref += 1;
            }
            if !e.has_sound_length() && e.sound_length_bits != 0 {
                report.sound_length_clear_with_value += 1;
            }
            let secs = f32::from_bits(e.sound_length_bits);
            if secs.is_nan() || secs < 0.0 {
                report.bad_sound_length += 1;
            }
            if let Some(nul) = e.sound_resref.iter().position(|&b| b == 0)
                && e.sound_resref[nul..].iter().any(|&b| b != 0)
            {
                report.resref_junk_after_nul += 1;
            }
        }
        report.trailing_bytes = input_len.saturating_sub(base + prev_end);
        report.canonical = base == table_end
            && lossless
            && nonempty_in_order
            && (empty_zero || empty_running)
            && base + running == input_len;
        // `Running` only when the file really uses it (and then at least one
        // empty text sits at a non-zero running offset, so the writer's output
        // reads back as `Running` too).
        report.empty_offsets = if !empty_zero && empty_running {
            EmptyOffsets::Running
        } else {
            EmptyOffsets::Zero
        };
        Ok(Self {
            language,
            string_offset,
            input_len,
            entries,
            report,
        })
    }

    /// The header's language id.
    #[must_use]
    pub fn language_id(&self) -> u32 {
        self.language
    }

    /// The header's language, if the engines know the id.
    #[must_use]
    pub fn language(&self) -> Option<TlkLanguage> {
        TlkLanguage::from_id(self.language)
    }

    /// The header's string-entries offset (start of the string block).
    #[must_use]
    pub fn string_offset(&self) -> u32 {
        self.string_offset
    }

    /// Length of the input the index was validated against.
    #[must_use]
    pub fn input_len(&self) -> u64 {
        self.input_len
    }

    /// Number of entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True if there are no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// All entries in StrRef order.
    #[must_use]
    pub fn entries(&self) -> &[TlkEntry] {
        &self.entries
    }

    /// What the validation found.
    #[must_use]
    pub fn report(&self) -> &TlkReport {
        &self.report
    }

    /// The entry for a StrRef. `None` for [`STRREF_NONE`] and for any StrRef
    /// `>= len()`.
    #[must_use]
    pub fn entry(&self, strref: u32) -> Option<&TlkEntry> {
        self.entries.get(usize::try_from(strref).ok()?)
    }

    /// The raw text bytes of a StrRef from the file contents `data`, or
    /// `None` if the StrRef is out of range, the entry's text bit is clear,
    /// or `data` is shorter than the file the index was built from.
    #[must_use]
    pub fn text_bytes<'a>(&self, data: &'a [u8], strref: u32) -> Option<&'a [u8]> {
        let e = self.entry(strref)?;
        if !e.has_text() {
            return None;
        }
        if e.length == 0 {
            // Present but empty: the offset is never followed (and is not
            // validated by the reader).
            return Some(&[]);
        }
        let start = usize::try_from(u64::from(self.string_offset) + u64::from(e.offset)).ok()?;
        let end = start.checked_add(usize::try_from(e.length).ok()?)?;
        data.get(start..end)
    }

    /// The decoded text of a StrRef from the file contents `data`.
    ///
    /// # Errors
    ///
    /// [`TlkError::UnsupportedCodePage`] for languages without a built-in
    /// decoder.
    pub fn text(&self, data: &[u8], strref: u32) -> Result<Option<String>, TlkError> {
        match self.text_bytes(data, strref) {
            Some(bytes) => decode_text(self.language, bytes).map(Some),
            None => Ok(None),
        }
    }

    /// Read the raw text bytes of one StrRef from a seekable reader holding
    /// the file the index was built from. `Ok(None)` as for
    /// [`TlkIndex::text_bytes`].
    ///
    /// # Errors
    ///
    /// [`TlkError::Io`] on a failed seek or read.
    pub fn read_text_bytes<R: Read + Seek>(
        &self,
        reader: &mut R,
        strref: u32,
    ) -> Result<Option<Vec<u8>>, TlkError> {
        let Some(e) = self.entry(strref) else {
            return Ok(None);
        };
        if !e.has_text() {
            return Ok(None);
        }
        if e.length == 0 {
            return Ok(Some(Vec::new()));
        }
        let start = u64::from(self.string_offset) + u64::from(e.offset);
        let Some(len) = usize::try_from(e.length)
            .ok()
            .filter(|&l| l <= MAX_TEXT_LEN as usize)
        else {
            return Ok(None);
        };
        reader.seek(SeekFrom::Start(start))?;
        let mut buf = vec![0u8; len];
        reader.read_exact(&mut buf)?;
        Ok(Some(buf))
    }

    /// Read and decode one StrRef from a seekable reader.
    ///
    /// # Errors
    ///
    /// [`TlkError::Io`] or [`TlkError::UnsupportedCodePage`].
    pub fn read_text<R: Read + Seek>(
        &self,
        reader: &mut R,
        strref: u32,
    ) -> Result<Option<String>, TlkError> {
        match self.read_text_bytes(reader, strref)? {
            Some(bytes) => decode_text(self.language, &bytes).map(Some),
            None => Ok(None),
        }
    }
}

/// One entry of a full [`Tlk`] model: the table fields (except the extent,
/// which the writer derives) and the owned text bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TlkRecord {
    /// Flag bits, verbatim. The writer never derives them from the content.
    pub flags: u32,
    /// The 16 resref bytes as stored.
    pub sound_resref: [u8; 16],
    /// Volume variance.
    pub volume_variance: u32,
    /// Pitch variance.
    pub pitch_variance: u32,
    /// Sound length as `f32` bits.
    pub sound_length_bits: u32,
    /// The raw text bytes (empty when the text bit is clear).
    pub text: Vec<u8>,
}

impl TlkRecord {
    /// An entry with text and no sound: flags `FLAG_TEXT`.
    ///
    /// # Errors
    ///
    /// [`TlkError::Unwritable`] if the text has a character with no
    /// Windows-1252 byte.
    pub fn with_text(text: &str) -> Result<Self, TlkError> {
        let bytes = text::encode(text)
            .map_err(|_| TlkError::Unwritable("text has a character outside Windows-1252"))?;
        Ok(Self {
            flags: FLAG_TEXT,
            sound_resref: [0; 16],
            volume_variance: 0,
            pitch_variance: 0,
            sound_length_bits: 0,
            text: bytes,
        })
    }

    /// Add a voice-over resref (sets the sound flag).
    #[must_use]
    pub fn with_sound(mut self, resref: ResRef16) -> Self {
        self.flags |= FLAG_SOUND;
        self.sound_resref = resref.to_raw();
        self
    }

    /// Add a sound length in seconds (sets the sound-length flag).
    #[must_use]
    pub fn with_sound_length(mut self, seconds: f32) -> Self {
        self.flags |= FLAG_SOUND_LENGTH;
        self.sound_length_bits = seconds.to_bits();
        self
    }

    /// The text decoded for `language`.
    ///
    /// # Errors
    ///
    /// As [`decode_text`].
    pub fn decode(&self, language: u32) -> Result<String, TlkError> {
        decode_text(language, &self.text)
    }
}

/// A fully materialised talk table.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Tlk {
    /// Header language id.
    pub language: u32,
    /// Entries in StrRef order.
    pub entries: Vec<TlkRecord>,
    /// Which offset the writer gives to empty texts.
    pub empty_offsets: EmptyOffsets,
}

impl Tlk {
    /// An empty table for a language id.
    #[must_use]
    pub fn new(language: u32) -> Self {
        Self {
            language,
            entries: Vec::new(),
            empty_offsets: EmptyOffsets::default(),
        }
    }

    /// Append an entry and return its StrRef.
    pub fn push(&mut self, record: TlkRecord) -> u32 {
        let strref = u32::try_from(self.entries.len()).unwrap_or(u32::MAX);
        self.entries.push(record);
        strref
    }

    /// The entry for a StrRef; `None` when out of range.
    #[must_use]
    pub fn get(&self, strref: u32) -> Option<&TlkRecord> {
        self.entries.get(usize::try_from(strref).ok()?)
    }

    /// Parse a whole file, copying every text out of the input.
    ///
    /// # Errors
    ///
    /// Any [`TlkError`] of [`TlkIndex::parse`], or
    /// [`TlkError::BudgetExceeded`] if overlapping extents would make the
    /// copy much larger than the input.
    pub fn parse(data: &[u8]) -> Result<Self, TlkError> {
        let index = TlkIndex::parse(data)?;
        let budget = data
            .len()
            .saturating_mul(BUDGET_PER_INPUT_BYTE)
            .saturating_add(BUDGET_BASE);
        let mut spent = 0usize;
        let mut entries = Vec::with_capacity(index.len());
        for (i, e) in index.entries().iter().enumerate() {
            let strref = u32::try_from(i).unwrap_or(u32::MAX);
            let text = index.text_bytes(data, strref).unwrap_or_default();
            spent = spent.saturating_add(text.len());
            if spent > budget {
                return Err(TlkError::BudgetExceeded);
            }
            entries.push(TlkRecord {
                flags: e.flags,
                sound_resref: e.sound_resref,
                volume_variance: e.volume_variance,
                pitch_variance: e.pitch_variance,
                sound_length_bits: e.sound_length_bits,
                text: text.to_vec(),
            });
        }
        Ok(Self {
            language: index.language_id(),
            entries,
            empty_offsets: index.report().empty_offsets,
        })
    }

    /// Serialise in the canonical layout (see the module documentation).
    ///
    /// # Errors
    ///
    /// [`TlkError::Unwritable`] if there are more than [`MAX_ENTRIES`]
    /// entries, a text is longer than [`MAX_TEXT_LEN`], or the file would
    /// not fit 32-bit offsets.
    pub fn to_bytes(&self) -> Result<Vec<u8>, TlkError> {
        let count = u32::try_from(self.entries.len())
            .ok()
            .filter(|&c| c <= MAX_ENTRIES)
            .ok_or(TlkError::Unwritable("too many entries"))?;
        let table_end = HEADER_LEN + ENTRY_LEN * self.entries.len();
        let string_offset = u32::try_from(table_end)
            .map_err(|_| TlkError::Unwritable("table does not fit 32-bit offsets"))?;
        let mut out = Vec::new();
        out.extend_from_slice(b"TLK V3.0");
        out.extend_from_slice(&self.language.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&string_offset.to_le_bytes());
        let mut running: u32 = 0;
        for r in &self.entries {
            let length = u32::try_from(r.text.len())
                .ok()
                .filter(|&l| l <= MAX_TEXT_LEN)
                .ok_or(TlkError::Unwritable("text longer than the limit"))?;
            TlkEntry {
                flags: r.flags,
                sound_resref: r.sound_resref,
                volume_variance: r.volume_variance,
                pitch_variance: r.pitch_variance,
                offset: match self.empty_offsets {
                    EmptyOffsets::Zero if length == 0 => 0,
                    _ => running,
                },
                length,
                sound_length_bits: r.sound_length_bits,
            }
            .write(&mut out);
            running = running
                .checked_add(length)
                .ok_or(TlkError::Unwritable("string block exceeds 4 GiB"))?;
        }
        if u64::from(string_offset) + u64::from(running) > u64::from(u32::MAX) {
            return Err(TlkError::Unwritable("file exceeds 4 GiB"));
        }
        for r in &self.entries {
            out.extend_from_slice(&r.text);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::io::Cursor;

    fn sample() -> Tlk {
        let mut t = Tlk::new(0);
        t.push(TlkRecord::with_text("Hello").unwrap());
        t.push(
            TlkRecord::with_text("")
                .unwrap()
                .with_sound(ResRef16::new("VO_One").unwrap())
                .with_sound_length(1.5),
        );
        t.push(TlkRecord::with_text("caf\u{e9} \u{2019}x\u{2019}").unwrap());
        t.push(TlkRecord {
            flags: 0,
            sound_resref: [0; 16],
            volume_variance: 0,
            pitch_variance: 0,
            sound_length_bits: 0,
            text: Vec::new(),
        });
        t
    }

    #[test]
    fn both_empty_offset_conventions_round_trip_byte_exactly() {
        // One empty entry after a non-empty one: the conventions differ.
        let mut t = Tlk::new(0);
        t.push(TlkRecord::with_text("abc").unwrap());
        t.push(TlkRecord::with_text("").unwrap());
        t.push(TlkRecord::with_text("de").unwrap());
        for style in [EmptyOffsets::Zero, EmptyOffsets::Running] {
            t.empty_offsets = style;
            let bytes = t.to_bytes().unwrap();
            let idx = TlkIndex::parse(&bytes).unwrap();
            assert!(idx.report().canonical);
            assert_eq!(idx.report().empty_offsets, style);
            assert_eq!(idx.report().text_clear_with_extent, 0);
            let back = Tlk::parse(&bytes).unwrap();
            assert_eq!(back, t);
            assert_eq!(back.to_bytes().unwrap(), bytes);
            let empty_entry = 20 + 40 + 28;
            let off = u32::from_le_bytes(bytes[empty_entry..empty_entry + 4].try_into().unwrap());
            assert_eq!(off, if style == EmptyOffsets::Zero { 0 } else { 3 });
        }
    }

    #[test]
    fn canonical_round_trip_is_byte_identical() {
        let t = sample();
        let bytes = t.to_bytes().unwrap();
        assert_eq!(bytes.len(), HEADER_LEN + 4 * ENTRY_LEN + 5 + 8);
        let again = Tlk::parse(&bytes).unwrap();
        assert_eq!(again, t);
        assert_eq!(again.to_bytes().unwrap(), bytes);
        let idx = TlkIndex::parse(&bytes).unwrap();
        assert!(idx.report().canonical);
        assert_eq!(idx.len(), 4);
        assert_eq!(idx.language(), Some(TlkLanguage::English));
    }

    #[test]
    fn lazy_lookup_from_slice_and_reader() {
        let bytes = sample().to_bytes().unwrap();
        let idx = TlkIndex::parse(&bytes).unwrap();
        assert_eq!(idx.text(&bytes, 0).unwrap().as_deref(), Some("Hello"));
        assert_eq!(
            idx.text(&bytes, 2).unwrap().as_deref(),
            Some("caf\u{e9} \u{2019}x\u{2019}")
        );
        // Text bit clear and out of range both give None.
        assert_eq!(idx.text(&bytes, 3).unwrap(), None);
        assert_eq!(idx.text(&bytes, 4).unwrap(), None);
        assert_eq!(idx.text(&bytes, STRREF_NONE).unwrap(), None);
        assert!(idx.entry(STRREF_NONE).is_none());

        let mut cur = Cursor::new(bytes.clone());
        let lazy = TlkIndex::read(&mut cur).unwrap();
        assert_eq!(lazy, idx);
        assert_eq!(
            lazy.read_text(&mut cur, 0).unwrap().as_deref(),
            Some("Hello")
        );
        assert_eq!(lazy.read_text(&mut cur, 99).unwrap(), None);
        assert_eq!(
            lazy.entry(1).unwrap().sound().unwrap(),
            ResRef16::new("vo_one").unwrap()
        );
        assert_eq!(lazy.entry(1).unwrap().sound_length(), Some(1.5));
        assert_eq!(lazy.entry(0).unwrap().sound(), None);
    }

    #[test]
    fn rejects_malformed_headers() {
        assert_eq!(
            TlkIndex::parse(b"TLK V3.0"),
            Err(TlkError::TooShort { len: 8 })
        );
        let mut b = sample().to_bytes().unwrap();
        b[0] = b'X';
        assert!(matches!(
            TlkIndex::parse(&b),
            Err(TlkError::BadSignature { .. })
        ));
        let mut b = sample().to_bytes().unwrap();
        b[4..8].copy_from_slice(b"V4.0");
        assert!(matches!(
            TlkIndex::parse(&b),
            Err(TlkError::UnsupportedVersion { .. })
        ));
        // Count larger than the input.
        let mut b = sample().to_bytes().unwrap();
        b[12..16].copy_from_slice(&1000u32.to_le_bytes());
        assert!(matches!(
            TlkIndex::parse(&b),
            Err(TlkError::TableOutOfRange { .. })
        ));
        let mut b = sample().to_bytes().unwrap();
        b[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(matches!(
            TlkIndex::parse(&b),
            Err(TlkError::TooManyEntries { .. })
        ));
        // String block inside the table / past the end.
        let mut b = sample().to_bytes().unwrap();
        b[16..20].copy_from_slice(&21u32.to_le_bytes());
        assert!(matches!(
            TlkIndex::parse(&b),
            Err(TlkError::StringBlockOverlapsTable { .. })
        ));
        let mut b = sample().to_bytes().unwrap();
        b[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(matches!(
            TlkIndex::parse(&b),
            Err(TlkError::StringBlockOutOfRange { .. })
        ));
    }

    #[test]
    fn hidden_extents_of_text_clear_entries_do_not_confuse_the_convention() {
        // Found by the fuzzer: entry 0 has no text bit but a non-zero length,
        // so the running sum seen by a later empty entry included bytes the
        // model drops. Its offset must not make the file look "Running".
        let mut t = Tlk::new(0);
        t.push(TlkRecord::with_text("").unwrap());
        t.push(TlkRecord::with_text("").unwrap());
        let mut b = t.to_bytes().unwrap();
        let e0 = HEADER_LEN;
        b[e0..e0 + 4].copy_from_slice(&0u32.to_le_bytes()); // flags 0
        b[e0 + 32..e0 + 36].copy_from_slice(&5u32.to_le_bytes()); // length 5
        let e1 = HEADER_LEN + ENTRY_LEN;
        b[e1 + 28..e1 + 32].copy_from_slice(&5u32.to_le_bytes()); // offset 5
        b.extend_from_slice(b"hello");
        let idx = TlkIndex::parse(&b).unwrap();
        assert!(!idx.report().canonical);
        assert_eq!(idx.report().empty_offsets, EmptyOffsets::Zero);
        let model = Tlk::parse(&b).unwrap();
        let again = Tlk::parse(&model.to_bytes().unwrap()).unwrap();
        assert_eq!(model, again);
    }

    #[test]
    fn a_file_that_follows_neither_convention_is_reported_as_zero_style() {
        // Found by the fuzzer: an empty entry at an offset that is neither 0
        // nor the running offset. It is not canonical, and the model must
        // settle on the convention that reads back the same.
        let mut t = Tlk::new(0);
        t.push(TlkRecord::with_text("").unwrap());
        t.push(TlkRecord::with_text("").unwrap());
        let mut b = t.to_bytes().unwrap();
        let e0 = HEADER_LEN;
        b[e0 + 28..e0 + 32].copy_from_slice(&7u32.to_le_bytes());
        let idx = TlkIndex::parse(&b).unwrap();
        assert!(!idx.report().canonical);
        assert_eq!(idx.report().empty_offsets, EmptyOffsets::Zero);
        let model = Tlk::parse(&b).unwrap();
        let again = Tlk::parse(&model.to_bytes().unwrap()).unwrap();
        assert_eq!(model, again);
    }

    #[test]
    fn an_empty_text_never_follows_its_offset() {
        // Found by the fuzzer: text bit set, length 0, offset far past the end.
        let mut b = sample().to_bytes().unwrap();
        let e1 = HEADER_LEN + ENTRY_LEN;
        b[e1 + 28..e1 + 32].copy_from_slice(&0x7FFF_FFF0u32.to_le_bytes());
        let idx = TlkIndex::parse(&b).unwrap();
        assert_eq!(idx.text_bytes(&b, 1), Some(&[][..]));
        let mut cur = Cursor::new(b.clone());
        assert_eq!(idx.read_text_bytes(&mut cur, 1).unwrap(), Some(Vec::new()));
        assert_eq!(idx.text(&b, 1).unwrap().as_deref(), Some(""));
        assert_eq!(Tlk::parse(&b).unwrap().entries[1].text, Vec::<u8>::new());
    }

    #[test]
    fn rejects_entry_extents_outside_the_input() {
        let mut b = sample().to_bytes().unwrap();
        // Entry 0's length field is at 20 + 32.
        b[52..56].copy_from_slice(&1000u32.to_le_bytes());
        assert!(matches!(
            TlkIndex::parse(&b),
            Err(TlkError::EntryOutOfRange { index: 0, .. })
        ));
        b[52..56].copy_from_slice(&(MAX_TEXT_LEN + 1).to_le_bytes());
        assert!(matches!(
            TlkIndex::parse(&b),
            Err(TlkError::EntryTooLong { index: 0, .. })
        ));
        // A text-clear entry may carry garbage extents without an error.
        let mut b = sample().to_bytes().unwrap();
        let e3 = HEADER_LEN + 3 * ENTRY_LEN;
        b[e3 + 28..e3 + 32].copy_from_slice(&0xFFFF_FF00u32.to_le_bytes());
        b[e3 + 32..e3 + 36].copy_from_slice(&0xFFFF_FF00u32.to_le_bytes());
        let idx = TlkIndex::parse(&b).unwrap();
        assert_eq!(idx.report().text_clear_with_extent, 1);
        assert!(!idx.report().canonical);
        assert_eq!(idx.text(&b, 3).unwrap(), None);
    }

    #[test]
    fn report_counts_oddities() {
        let mut b = sample().to_bytes().unwrap();
        let e0 = HEADER_LEN;
        b[e0..e0 + 4].copy_from_slice(&0x81u32.to_le_bytes()); // text + unknown bit
        b.extend_from_slice(b"tail");
        let idx = TlkIndex::parse(&b).unwrap();
        let r = idx.report();
        assert_eq!(r.unknown_flag_bits, 1);
        assert_eq!(r.trailing_bytes, 4);
        assert!(!r.canonical);
        assert_eq!(r.empty_text, 1);
        assert!(!r.unknown_language);

        let mut b = sample().to_bytes().unwrap();
        b[8..12].copy_from_slice(&77u32.to_le_bytes());
        assert!(TlkIndex::parse(&b).unwrap().report().unknown_language);
    }

    #[test]
    fn language_table_and_decoding() {
        for id in [0, 1, 2, 3, 4, 5, 128, 129, 130, 131] {
            assert_eq!(TlkLanguage::from_id(id).unwrap().id(), id);
        }
        assert_eq!(TlkLanguage::from_id(6), None);
        assert_eq!(decode_text(0, &[0x92]).unwrap(), "\u{2019}");
        assert_eq!(decode_text(77, b"x").unwrap(), "x");
        assert!(matches!(
            decode_text(131, b"x"),
            Err(TlkError::UnsupportedCodePage { language: 131, .. })
        ));
        assert!(matches!(
            decode_text(5, b"x"),
            Err(TlkError::UnsupportedCodePage { .. })
        ));
    }

    #[test]
    fn writer_limits_and_unencodable_text() {
        assert!(TlkRecord::with_text("\u{4e2d}").is_err());
        let mut t = Tlk::new(0);
        t.push(TlkRecord {
            flags: FLAG_TEXT,
            sound_resref: [0; 16],
            volume_variance: 0,
            pitch_variance: 0,
            sound_length_bits: 0,
            text: vec![b'a'; MAX_TEXT_LEN as usize + 1],
        });
        assert!(matches!(t.to_bytes(), Err(TlkError::Unwritable(_))));
    }

    #[test]
    fn overlapping_extents_hit_the_budget() {
        // 1000 entries all pointing at the same 1 MiB-limit-sized text.
        let n = 200u32;
        let text_len = 100_000u32;
        let table_end = HEADER_LEN + ENTRY_LEN * n as usize;
        let mut b = Vec::new();
        b.extend_from_slice(b"TLK V3.0");
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(&n.to_le_bytes());
        b.extend_from_slice(&u32::try_from(table_end).unwrap().to_le_bytes());
        for _ in 0..n {
            b.extend_from_slice(&FLAG_TEXT.to_le_bytes());
            b.extend_from_slice(&[0; 16]);
            b.extend_from_slice(&[0; 8]);
            b.extend_from_slice(&0u32.to_le_bytes());
            b.extend_from_slice(&text_len.to_le_bytes());
            b.extend_from_slice(&0u32.to_le_bytes());
        }
        b.extend(std::iter::repeat_n(b'a', text_len as usize));
        // 200 * 100_000 = 20 MB of copies from a 108 KB input: over budget.
        assert_eq!(Tlk::parse(&b), Err(TlkError::BudgetExceeded));
        // The lazy reader has no such problem.
        let idx = TlkIndex::parse(&b).unwrap();
        assert_eq!(
            idx.report().out_of_order_extents,
            usize::try_from(n - 1).unwrap()
        );
        assert_eq!(idx.text_bytes(&b, 7).unwrap().len(), text_len as usize);
    }

    fn arb_record() -> impl Strategy<Value = TlkRecord> {
        (
            0u32..8,
            any::<[u8; 16]>(),
            any::<u32>(),
            any::<u32>(),
            any::<u32>(),
            proptest::collection::vec(any::<u8>(), 0..40),
        )
            .prop_map(|(flags, sound_resref, v, p, sl, text)| TlkRecord {
                flags,
                sound_resref,
                volume_variance: v,
                pitch_variance: p,
                sound_length_bits: sl,
                // The writer derives the extent, so a clear text bit means no text.
                text: if flags & FLAG_TEXT != 0 {
                    text
                } else {
                    Vec::new()
                },
            })
    }

    proptest! {
        #[test]
        fn parse_never_panics(data in proptest::collection::vec(any::<u8>(), 0..600)) {
            let _ = TlkIndex::parse(&data);
            let _ = Tlk::parse(&data);
            let mut cur = Cursor::new(data);
            let _ = TlkIndex::read(&mut cur);
        }

        #[test]
        fn mutated_valid_files_never_panic(
            records in proptest::collection::vec(arb_record(), 0..8),
            language in any::<u32>(),
            running_style in any::<bool>(),
            flips in proptest::collection::vec((any::<usize>(), any::<u8>()), 0..6),
        ) {
            let empty_offsets = if running_style { EmptyOffsets::Running } else { EmptyOffsets::Zero };
            let t = Tlk { language, entries: records, empty_offsets };
            let mut bytes = t.to_bytes().unwrap();
            if !bytes.is_empty() {
                for (at, v) in flips {
                    let len = bytes.len();
                    bytes[at % len] = v;
                }
            }
            if let Ok(idx) = TlkIndex::parse(&bytes) {
                for i in 0..idx.len().min(16) {
                    let _ = idx.text(&bytes, u32::try_from(i).unwrap());
                }
            }
            let _ = Tlk::parse(&bytes);
        }

        #[test]
        fn write_parse_round_trip(
            records in proptest::collection::vec(arb_record(), 0..12),
            language in any::<u32>(),
            running_style in any::<bool>(),
        ) {
            let empty_offsets = if running_style { EmptyOffsets::Running } else { EmptyOffsets::Zero };
            let t = Tlk { language, entries: records, empty_offsets };
            let bytes = t.to_bytes().unwrap();
            let back = Tlk::parse(&bytes).unwrap();
            // The convention is recovered whenever the file can tell the two
            // apart; otherwise only the entries are compared.
            prop_assert_eq!(&back.entries, &t.entries);
            prop_assert_eq!(back.language, t.language);
            prop_assert_eq!(back.to_bytes().unwrap(), bytes.clone());
            prop_assert!(TlkIndex::parse(&bytes).unwrap().report().canonical);
        }
    }
}
