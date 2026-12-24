// SPDX-License-Identifier: GPL-3.0-or-later

//! LYT area layouts (text).
//!
//! A layout places the room models of an area in world space and lists the
//! door hooks. The grammar, the points where the reference engines differ and
//! the decisions taken here are in `specs/formats/lyt-vis.md`:
//!
//! ```text
//! #MAXLAYOUT ASCII
//! filedependancy <name>.max
//! beginlayout
//!    roomcount N            then N lines: <model> <x> <y> <z>
//!    trackcount N           then N lines: <name> <x> <y> <z>
//!    obstaclecount N        then N lines: <name> <x> <y> <z>
//!    doorhookcount N        then N lines: <room> <name> <u> <x> <y> <z> <qx> <qy> <qz> <qw>
//! donelayout
//! ```
//!
//! The reader is count driven, tolerant of line endings, indentation and
//! blank lines, and never panics. Things that are odd but harmless are
//! returned as [`LytNote`]s next to the model.

use crate::text;
use crate::textfmt::{self, Line, SplitError};

/// Largest number of entries one section may declare.
pub const MAX_SECTION_ENTRIES: u32 = 65_535;

/// Errors from reading or writing a layout.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum LytError {
    /// The input is larger than the reader accepts.
    #[error("LYT: input of {0} bytes is too large")]
    TooLarge(usize),
    /// A line is longer than the reader accepts.
    #[error("LYT: line {0} is too long")]
    LineTooLong(usize),
    /// A count directive appeared before `beginlayout`.
    #[error("LYT: line {line}: `{directive}` outside beginlayout/donelayout")]
    OutsideLayout {
        /// 1-based line number.
        line: usize,
        /// The directive.
        directive: &'static str,
    },
    /// A count is missing or is not a decimal number.
    #[error("LYT: line {line}: `{directive}` needs a decimal count")]
    BadCount {
        /// 1-based line number.
        line: usize,
        /// The directive.
        directive: &'static str,
    },
    /// A count is larger than [`MAX_SECTION_ENTRIES`] or than the number of
    /// lines left.
    #[error("LYT: line {line}: `{directive}` declares {count} entries, more than can be read")]
    CountTooLarge {
        /// 1-based line number.
        line: usize,
        /// The directive.
        directive: &'static str,
        /// The declared count.
        count: u32,
    },
    /// The file ends, or another directive starts, before a section has its
    /// declared number of lines.
    #[error("LYT: line {line}: section `{directive}` declared {expected} lines but has {got}")]
    ShortSection {
        /// 1-based line number where the section ran out.
        line: usize,
        /// The directive.
        directive: &'static str,
        /// Declared count.
        expected: u32,
        /// Lines found.
        got: u32,
    },
    /// A data line has the wrong number of tokens.
    #[error("LYT: line {line}: expected {expected} tokens, found {found}")]
    BadTokenCount {
        /// 1-based line number.
        line: usize,
        /// Tokens required.
        expected: usize,
        /// Tokens found.
        found: usize,
    },
    /// A token is not a decimal float.
    #[error("LYT: line {line}: token {token} is not a finite decimal number")]
    BadNumber {
        /// 1-based line number.
        line: usize,
        /// 1-based token position.
        token: usize,
    },
    /// A model cannot be written (writer).
    #[error("LYT: cannot write: {0}")]
    Unwritable(&'static str),
}

/// What an oddity was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum LytNoteKind {
    /// The input starts with a UTF-8 byte-order mark.
    Bom,
    /// A line break was a lone `\r`.
    LoneCarriageReturn,
    /// The last line has no line break.
    NoFinalNewline,
    /// A line contains a byte >= 0x80.
    NonAscii,
    /// A line starting with `#` after the preamble.
    LateComment,
    /// `filedependancy` without a value.
    MissingFileDependency,
    /// A second `beginlayout`.
    DuplicateBeginLayout,
    /// A directive the reader does not know (the line is skipped).
    UnknownDirective,
    /// `artplaceablecount` / `walkmeshRooms` (other games): skipped by count.
    ForeignSection,
    /// A section directive that appears more than once (entries are appended).
    DuplicateSection,
    /// A blank line inside a counted block.
    BlankLineInBlock,
    /// A name longer than 16 bytes.
    LongName,
    /// A name that is the `****` placeholder.
    PlaceholderName,
    /// Non-blank content after `donelayout`.
    TrailingContent,
    /// No `donelayout`.
    MissingDoneLayout,
    /// No `beginlayout`.
    MissingBeginLayout,
}

impl LytNoteKind {
    /// A stable short code for counting.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::Bom => "bom",
            Self::LoneCarriageReturn => "lone-cr",
            Self::NoFinalNewline => "no-final-newline",
            Self::NonAscii => "non-ascii",
            Self::LateComment => "late-comment",
            Self::MissingFileDependency => "missing-filedependancy-value",
            Self::DuplicateBeginLayout => "duplicate-beginlayout",
            Self::UnknownDirective => "unknown-directive",
            Self::ForeignSection => "foreign-section",
            Self::DuplicateSection => "duplicate-section",
            Self::BlankLineInBlock => "blank-line-in-block",
            Self::LongName => "name-over-16-bytes",
            Self::PlaceholderName => "placeholder-name",
            Self::TrailingContent => "trailing-content",
            Self::MissingDoneLayout => "missing-donelayout",
            Self::MissingBeginLayout => "missing-beginlayout",
        }
    }
}

/// One oddity, with the line it was found on (0 for whole-file notes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LytNote {
    /// 1-based line number, 0 if not tied to a line.
    pub line: usize,
    /// What it was.
    pub kind: LytNoteKind,
}

/// A room: its model resref text and its position.
#[derive(Debug, Clone, PartialEq)]
pub struct LytRoom {
    /// Model name as written (decoded Windows-1252).
    pub name: String,
    /// Position `x y z` as stored.
    pub position: [f32; 3],
}

/// A track or an obstacle (same shape as a room).
pub type LytObject = LytRoom;

/// A door hook.
#[derive(Debug, Clone, PartialEq)]
pub struct LytDoorHook {
    /// The room the hook belongs to.
    pub room: String,
    /// The hook (door) name.
    pub name: String,
    /// The third column; writers emit `0`. Kept as stored.
    pub unknown: f32,
    /// Position `x y z`.
    pub position: [f32; 3],
    /// Orientation quaternion `x y z w` as stored.
    pub orientation: [f32; 4],
}

impl LytRoom {
    /// The name lowercased (ASCII fold), the key used for lookups.
    #[must_use]
    pub fn key(&self) -> String {
        text::ascii_lowercase(&self.name)
    }

    /// True for the `****` placeholder name.
    #[must_use]
    pub fn is_placeholder(&self) -> bool {
        self.name == "****"
    }
}

/// A parsed layout.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Lyt {
    /// `#` lines before `beginlayout`, verbatim without the line break.
    pub preamble: Vec<String>,
    /// The value of `filedependancy`, if present.
    pub file_dependency: Option<String>,
    /// Rooms in file order. The index is the room index used by walkmesh
    /// transitions.
    pub rooms: Vec<LytRoom>,
    /// Tracks.
    pub tracks: Vec<LytObject>,
    /// Obstacles.
    pub obstacles: Vec<LytObject>,
    /// Door hooks.
    pub door_hooks: Vec<LytDoorHook>,
}

/// Line ending used by [`Lyt::to_bytes`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineEnding {
    /// `\n`
    #[default]
    Lf,
    /// `\r\n`
    CrLf,
}

impl LineEnding {
    fn as_str(self) -> &'static str {
        match self {
            Self::Lf => "\n",
            Self::CrLf => "\r\n",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Rooms,
    Tracks,
    Obstacles,
    DoorHooks,
}

impl Section {
    fn directive(self) -> &'static str {
        match self {
            Self::Rooms => "roomcount",
            Self::Tracks => "trackcount",
            Self::Obstacles => "obstaclecount",
            Self::DoorHooks => "doorhookcount",
        }
    }

    fn from_token(t: &[u8]) -> Option<Self> {
        Some(match t {
            b"roomcount" => Self::Rooms,
            b"trackcount" => Self::Tracks,
            b"obstaclecount" => Self::Obstacles,
            b"doorhookcount" => Self::DoorHooks,
            _ => return None,
        })
    }

    fn token_count(self) -> usize {
        match self {
            Self::Rooms | Self::Tracks | Self::Obstacles => 4,
            Self::DoorHooks => 10,
        }
    }
}

/// A name the writer can emit and the reader reads back unchanged: not empty,
/// no whitespace or control characters, and not one of the directive words
/// (which would end a block early).
fn check_name(n: &str) -> Result<(), LytError> {
    if n.is_empty()
        || n.chars().any(|c| c.is_whitespace() || c.is_control())
        || is_directive_word(n.as_bytes())
    {
        return Err(LytError::Unwritable(
            "empty name, name with whitespace or name that is a directive word",
        ));
    }
    Ok(())
}

fn is_directive_word(t: &[u8]) -> bool {
    Section::from_token(t).is_some() || t == b"donelayout" || t == b"beginlayout"
}

struct Parser<'a> {
    lines: Vec<Line<'a>>,
    next: usize,
    notes: Vec<LytNote>,
    lyt: Lyt,
}

impl Parser<'_> {
    fn note(&mut self, line: usize, kind: LytNoteKind) {
        self.notes.push(LytNote { line, kind });
    }

    fn name(&mut self, line: usize, token: &[u8]) -> String {
        if token.len() > 16 {
            self.note(line, LytNoteKind::LongName);
        }
        if token == b"****" {
            self.note(line, LytNoteKind::PlaceholderName);
        }
        if token.iter().any(|&b| b >= 0x80) {
            self.note(line, LytNoteKind::NonAscii);
        }
        text::decode(token)
    }

    fn float(line: usize, tokens: &[&[u8]], at: usize) -> Result<f32, LytError> {
        tokens
            .get(at)
            .and_then(|t| textfmt::parse_f32(t))
            .ok_or(LytError::BadNumber {
                line,
                token: at + 1,
            })
    }

    /// Read one section's data lines after its count line.
    fn read_section(
        &mut self,
        section: Section,
        count: u32,
        count_line: usize,
    ) -> Result<(), LytError> {
        let mut got = 0u32;
        while got < count {
            let Some(&l) = self.lines.get(self.next) else {
                return Err(LytError::ShortSection {
                    line: count_line,
                    directive: section.directive(),
                    expected: count,
                    got,
                });
            };
            self.next += 1;
            if textfmt::is_blank(l.bytes) {
                self.note(l.number, LytNoteKind::BlankLineInBlock);
                continue;
            }
            let toks = textfmt::tokens(l.bytes);
            if toks.first().is_some_and(|t| is_directive_word(t)) {
                return Err(LytError::ShortSection {
                    line: l.number,
                    directive: section.directive(),
                    expected: count,
                    got,
                });
            }
            if toks.len() != section.token_count() {
                return Err(LytError::BadTokenCount {
                    line: l.number,
                    expected: section.token_count(),
                    found: toks.len(),
                });
            }
            let n = l.number;
            match section {
                Section::Rooms | Section::Tracks | Section::Obstacles => {
                    let item = LytRoom {
                        name: self.name(n, toks[0]),
                        position: [
                            Self::float(n, &toks, 1)?,
                            Self::float(n, &toks, 2)?,
                            Self::float(n, &toks, 3)?,
                        ],
                    };
                    match section {
                        Section::Rooms => self.lyt.rooms.push(item),
                        Section::Tracks => self.lyt.tracks.push(item),
                        _ => self.lyt.obstacles.push(item),
                    }
                }
                Section::DoorHooks => {
                    let hook = LytDoorHook {
                        room: self.name(n, toks[0]),
                        name: self.name(n, toks[1]),
                        unknown: Self::float(n, &toks, 2)?,
                        position: [
                            Self::float(n, &toks, 3)?,
                            Self::float(n, &toks, 4)?,
                            Self::float(n, &toks, 5)?,
                        ],
                        orientation: [
                            Self::float(n, &toks, 6)?,
                            Self::float(n, &toks, 7)?,
                            Self::float(n, &toks, 8)?,
                            Self::float(n, &toks, 9)?,
                        ],
                    };
                    self.lyt.door_hooks.push(hook);
                }
            }
            got += 1;
        }
        Ok(())
    }

    /// Skip `count` lines of a section of another game.
    fn skip_foreign(&mut self, count: u32) {
        let mut got = 0;
        while got < count {
            let Some(&l) = self.lines.get(self.next) else {
                return;
            };
            if textfmt::tokens(l.bytes)
                .first()
                .is_some_and(|t| is_directive_word(t))
            {
                return;
            }
            self.next += 1;
            if !textfmt::is_blank(l.bytes) {
                got += 1;
            }
        }
    }
}

impl Lyt {
    /// Parse a layout. Returns the model and the oddities found.
    ///
    /// # Errors
    ///
    /// A [`LytError`] for structural problems: oversize input or line, a
    /// count directive outside `beginlayout`, a bad or oversize count, a
    /// section shorter than declared, a data line with the wrong number of
    /// tokens or a token that is not a decimal number. Never panics.
    pub fn parse(data: &[u8]) -> Result<(Self, Vec<LytNote>), LytError> {
        let split = textfmt::split_lines(data).map_err(|e| match e {
            SplitError::TooLarge(n) => LytError::TooLarge(n),
            SplitError::LineTooLong(n) => LytError::LineTooLong(n),
        })?;
        let mut p = Parser {
            lines: split.lines,
            next: 0,
            notes: Vec::new(),
            lyt: Lyt::default(),
        };
        if split.bom {
            p.note(0, LytNoteKind::Bom);
        }
        for _ in 0..split.lone_cr {
            p.note(0, LytNoteKind::LoneCarriageReturn);
        }
        if split.no_final_newline {
            p.note(0, LytNoteKind::NoFinalNewline);
        }
        let mut in_layout = false;
        let mut seen_begin = false;
        let mut done = false;
        let mut seen = [false; 4];
        while let Some(&l) = p.lines.get(p.next) {
            p.next += 1;
            if textfmt::is_blank(l.bytes) {
                continue;
            }
            if l.bytes.iter().any(|&b| b >= 0x80) {
                p.note(l.number, LytNoteKind::NonAscii);
            }
            let toks = textfmt::tokens(l.bytes);
            let word = toks.first().copied().unwrap_or_default();
            if word.starts_with(b"#") {
                if seen_begin {
                    p.note(l.number, LytNoteKind::LateComment);
                } else {
                    let line = text::decode(l.bytes);
                    p.lyt.preamble.push(line.trim_end().to_owned());
                }
                continue;
            }
            match word {
                b"filedependancy" => {
                    if let Some(v) = toks.get(1) {
                        p.lyt.file_dependency = Some(text::decode(v));
                    } else {
                        p.note(l.number, LytNoteKind::MissingFileDependency);
                    }
                }
                b"beginlayout" => {
                    if seen_begin {
                        p.note(l.number, LytNoteKind::DuplicateBeginLayout);
                    }
                    seen_begin = true;
                    in_layout = true;
                }
                b"donelayout" => {
                    done = true;
                    break;
                }
                b"artplaceablecount" | b"walkmeshRooms" => {
                    p.note(l.number, LytNoteKind::ForeignSection);
                    if let Some(n) = toks.get(1).and_then(|t| textfmt::parse_u32(t)) {
                        p.skip_foreign(n.min(MAX_SECTION_ENTRIES));
                    }
                }
                _ => {
                    let Some(section) = Section::from_token(word) else {
                        p.note(l.number, LytNoteKind::UnknownDirective);
                        continue;
                    };
                    if !in_layout {
                        return Err(LytError::OutsideLayout {
                            line: l.number,
                            directive: section.directive(),
                        });
                    }
                    let count = toks.get(1).and_then(|t| textfmt::parse_u32(t)).ok_or(
                        LytError::BadCount {
                            line: l.number,
                            directive: section.directive(),
                        },
                    )?;
                    let remaining = p.lines.len() - p.next;
                    if count > MAX_SECTION_ENTRIES
                        || usize::try_from(count).map_or(true, |c| c > remaining)
                    {
                        return Err(LytError::CountTooLarge {
                            line: l.number,
                            directive: section.directive(),
                            count,
                        });
                    }
                    let slot = match section {
                        Section::Rooms => 0,
                        Section::Tracks => 1,
                        Section::Obstacles => 2,
                        Section::DoorHooks => 3,
                    };
                    if seen[slot] {
                        p.note(l.number, LytNoteKind::DuplicateSection);
                    }
                    seen[slot] = true;
                    p.read_section(section, count, l.number)?;
                }
            }
        }
        if !seen_begin {
            p.note(0, LytNoteKind::MissingBeginLayout);
        }
        if done {
            let trailing = p.lines[p.next..]
                .iter()
                .find(|l| !textfmt::is_blank(l.bytes))
                .map(|l| l.number);
            if let Some(line) = trailing {
                p.note(line, LytNoteKind::TrailingContent);
            }
        } else {
            p.note(0, LytNoteKind::MissingDoneLayout);
        }
        Ok((p.lyt, p.notes))
    }

    /// Room index by (ASCII case-insensitive) name; the first match.
    #[must_use]
    pub fn room_index(&self, name: &str) -> Option<usize> {
        self.rooms
            .iter()
            .position(|r| r.name.eq_ignore_ascii_case(name))
    }

    /// Serialise in the canonical shape: preamble, `filedependancy`,
    /// `beginlayout`, the four sections (always all four, three-space counts,
    /// six-space data), `donelayout`.
    ///
    /// `parse(write(m)) == m` holds for every writable model; the output is
    /// not byte-identical to arbitrary input (whitespace, number spelling).
    ///
    /// # Errors
    ///
    /// [`LytError::Unwritable`] for an empty name, a name with whitespace or
    /// a non-Windows-1252 character, a preamble line that does not start with
    /// `#` or contains a line break, a non-finite number, or a section above
    /// [`MAX_SECTION_ENTRIES`].
    pub fn to_bytes(&self, eol: LineEnding) -> Result<Vec<u8>, LytError> {
        fn finite(v: &[f32]) -> Result<(), LytError> {
            if v.iter().all(|x| x.is_finite()) {
                Ok(())
            } else {
                Err(LytError::Unwritable("non-finite number"))
            }
        }
        for len in [
            self.rooms.len(),
            self.tracks.len(),
            self.obstacles.len(),
            self.door_hooks.len(),
        ] {
            if len > MAX_SECTION_ENTRIES as usize {
                return Err(LytError::Unwritable("section too large"));
            }
        }
        let nl = eol.as_str();
        let mut s = String::new();
        for line in &self.preamble {
            if !line.starts_with('#') || line.contains(['\n', '\r']) {
                return Err(LytError::Unwritable(
                    "preamble line must be a one-line comment",
                ));
            }
            s.push_str(line);
            s.push_str(nl);
        }
        if let Some(dep) = &self.file_dependency {
            check_name(dep)?;
            s.push_str("filedependancy ");
            s.push_str(dep);
            s.push_str(nl);
        }
        s.push_str("beginlayout");
        s.push_str(nl);
        let section = |s: &mut String, word: &str, n: usize| {
            s.push_str("   ");
            s.push_str(word);
            s.push(' ');
            s.push_str(&n.to_string());
            s.push_str(nl);
        };
        section(&mut s, "roomcount", self.rooms.len());
        for r in &self.rooms {
            Self::write_object(&mut s, r, nl)?;
        }
        section(&mut s, "trackcount", self.tracks.len());
        for r in &self.tracks {
            Self::write_object(&mut s, r, nl)?;
        }
        section(&mut s, "obstaclecount", self.obstacles.len());
        for r in &self.obstacles {
            Self::write_object(&mut s, r, nl)?;
        }
        section(&mut s, "doorhookcount", self.door_hooks.len());
        for h in &self.door_hooks {
            check_name(&h.room)?;
            check_name(&h.name)?;
            finite(&[h.unknown])?;
            finite(&h.position)?;
            finite(&h.orientation)?;
            s.push_str("      ");
            s.push_str(&h.room);
            s.push(' ');
            s.push_str(&h.name);
            for v in std::iter::once(&h.unknown)
                .chain(&h.position)
                .chain(&h.orientation)
            {
                s.push(' ');
                s.push_str(&v.to_string());
            }
            s.push_str(nl);
        }
        s.push_str("donelayout");
        s.push_str(nl);
        text::encode(&s).map_err(|_| LytError::Unwritable("character outside Windows-1252"))
    }

    fn write_object(s: &mut String, r: &LytRoom, nl: &str) -> Result<(), LytError> {
        check_name(&r.name)?;
        if !r.position.iter().all(|x| x.is_finite()) {
            return Err(LytError::Unwritable("non-finite number"));
        }
        s.push_str("      ");
        s.push_str(&r.name);
        for v in &r.position {
            s.push(' ');
            s.push_str(&v.to_string());
        }
        s.push_str(nl);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const SAMPLE: &str = "\
#MAXLAYOUT ASCII
filedependancy area01.max
beginlayout
   roomcount 2
      Room_A 0.0 0.0 0.0
      room_b 10.5 -3 1e1
   trackcount 1
      trk 1 2 3
   obstaclecount 0
   doorhookcount 1
      Room_A door_0 0 5 6 7 0 0 0.707 0.707
donelayout
";

    fn kinds(notes: &[LytNote]) -> Vec<LytNoteKind> {
        notes.iter().map(|n| n.kind).collect()
    }

    #[test]
    fn parses_the_documented_shape() {
        let (lyt, notes) = Lyt::parse(SAMPLE.as_bytes()).unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(lyt.preamble, ["#MAXLAYOUT ASCII"]);
        assert_eq!(lyt.file_dependency.as_deref(), Some("area01.max"));
        assert_eq!(lyt.rooms.len(), 2);
        assert_eq!(lyt.rooms[1].position, [10.5, -3.0, 10.0]);
        assert_eq!(lyt.rooms[0].key(), "room_a");
        assert_eq!(lyt.room_index("ROOM_B"), Some(1));
        assert_eq!(lyt.tracks.len(), 1);
        assert!(lyt.obstacles.is_empty());
        let h = &lyt.door_hooks[0];
        assert_eq!((h.room.as_str(), h.name.as_str()), ("Room_A", "door_0"));
        assert_eq!(h.position, [5.0, 6.0, 7.0]);
        assert_eq!(h.orientation, [0.0, 0.0, 0.707, 0.707]);
    }

    #[test]
    fn tolerates_crlf_tabs_blank_lines_and_missing_newline() {
        let text = SAMPLE
            .replace('\n', "\r\n")
            .replace("   roomcount", "\troomcount")
            .replace("donelayout\r\n", "\r\n\r\ndonelayout");
        let (lyt, notes) = Lyt::parse(text.as_bytes()).unwrap();
        assert_eq!(lyt.rooms.len(), 2);
        assert_eq!(kinds(&notes), [LytNoteKind::NoFinalNewline]);
        let (lyt2, _) = Lyt::parse(SAMPLE.as_bytes()).unwrap();
        assert_eq!(lyt, lyt2);
    }

    #[test]
    fn reports_notes_without_failing() {
        let text = "beginlayout\n roomcount 1\n\n  ****  0 0 0\n  extra_unknown 4\n artplaceablecount 1\n  foo 1 2 3\n doorhookcount 0\n";
        let (lyt, notes) = Lyt::parse(text.as_bytes()).unwrap();
        let k = kinds(&notes);
        assert_eq!(lyt.rooms.len(), 1);
        assert!(lyt.rooms[0].is_placeholder());
        assert!(k.contains(&LytNoteKind::BlankLineInBlock));
        assert!(k.contains(&LytNoteKind::PlaceholderName));
        assert!(k.contains(&LytNoteKind::UnknownDirective));
        assert!(k.contains(&LytNoteKind::ForeignSection));
        assert!(k.contains(&LytNoteKind::MissingDoneLayout));
        assert!(!k.contains(&LytNoteKind::MissingBeginLayout));
        // The foreign block's line was skipped, not read as a room.
        assert!(lyt.door_hooks.is_empty());
        assert!(matches!(
            Lyt::parse(b"roomcount 0"),
            Err(LytError::OutsideLayout { .. })
        ));
    }

    #[test]
    fn content_after_donelayout_and_missing_markers() {
        let (_, notes) = Lyt::parse(b"beginlayout\ndonelayout\nstuff\n").unwrap();
        assert_eq!(kinds(&notes), [LytNoteKind::TrailingContent]);
        let (_, notes) = Lyt::parse(b"").unwrap();
        assert_eq!(
            kinds(&notes),
            [
                LytNoteKind::MissingBeginLayout,
                LytNoteKind::MissingDoneLayout
            ]
        );
    }

    #[test]
    fn structural_errors() {
        let p = |s: &str| Lyt::parse(s.as_bytes()).unwrap_err();
        assert!(matches!(
            p("beginlayout\nroomcount x\n"),
            LytError::BadCount { .. }
        ));
        assert!(matches!(
            p("beginlayout\nroomcount\n"),
            LytError::BadCount { .. }
        ));
        assert!(matches!(
            p("beginlayout\nroomcount -1\n"),
            LytError::BadCount { .. }
        ));
        assert!(matches!(
            p("beginlayout\nroomcount 3\na 1 2 3\n"),
            LytError::CountTooLarge { .. }
        ));
        assert!(matches!(
            p("beginlayout\nroomcount 65536\n"),
            LytError::CountTooLarge { .. }
        ));
        assert!(matches!(
            p("beginlayout\nroomcount 2\na 1 2 3\ndonelayout\n"),
            LytError::ShortSection { got: 1, .. }
        ));
        assert!(matches!(
            p("beginlayout\nroomcount 1\na 1 2\n"),
            LytError::BadTokenCount {
                expected: 4,
                found: 3,
                ..
            }
        ));
        assert!(matches!(
            p("beginlayout\nroomcount 1\na 1 2 nan\n"),
            LytError::BadNumber { token: 4, .. }
        ));
        assert!(matches!(
            p("beginlayout\ndoorhookcount 1\na b 0 1 2 3 4 5 6\n"),
            LytError::BadTokenCount { expected: 10, .. }
        ));
        assert!(matches!(
            Lyt::parse(&vec![b'a'; 5000]).unwrap_err(),
            LytError::LineTooLong(1)
        ));
    }

    #[test]
    fn writer_round_trips_and_validates() {
        let (lyt, _) = Lyt::parse(SAMPLE.as_bytes()).unwrap();
        for eol in [LineEnding::Lf, LineEnding::CrLf] {
            let bytes = lyt.to_bytes(eol).unwrap();
            let (back, notes) = Lyt::parse(&bytes).unwrap();
            assert_eq!(back, lyt);
            assert!(notes.is_empty());
        }
        let canonical = "\
#MAXLAYOUT ASCII
filedependancy area01.max
beginlayout
   roomcount 2
      Room_A 0 0 0
      room_b 10.5 -3 10
   trackcount 1
      trk 1 2 3
   obstaclecount 0
   doorhookcount 1
      Room_A door_0 0 5 6 7 0 0 0.707 0.707
donelayout
";
        assert_eq!(lyt.to_bytes(LineEnding::Lf).unwrap(), canonical.as_bytes());
        let mut bad = lyt.clone();
        bad.rooms[0].name = "has space".into();
        assert!(bad.to_bytes(LineEnding::Lf).is_err());
        let mut bad = lyt.clone();
        bad.rooms[0].name = "donelayout".into();
        assert!(bad.to_bytes(LineEnding::Lf).is_err());
        let mut bad = lyt.clone();
        bad.rooms[0].position[0] = f32::NAN;
        assert!(bad.to_bytes(LineEnding::Lf).is_err());
        let mut bad = lyt;
        bad.preamble.push("no hash".into());
        assert!(bad.to_bytes(LineEnding::Lf).is_err());
    }

    fn arb_name() -> impl Strategy<Value = String> {
        "[A-Za-z0-9_*]{1,16}"
    }

    fn arb_f32() -> impl Strategy<Value = f32> {
        prop_oneof![
            -1000.0f32..1000.0f32,
            any::<f32>().prop_filter("finite", |v| v.is_finite()),
        ]
    }

    fn arb_room() -> impl Strategy<Value = LytRoom> {
        (arb_name(), [arb_f32(), arb_f32(), arb_f32()])
            .prop_map(|(name, position)| LytRoom { name, position })
    }

    proptest! {
        #[test]
        fn parse_never_panics(data in proptest::collection::vec(any::<u8>(), 0..400)) {
            let _ = Lyt::parse(&data);
        }

        #[test]
        fn parse_never_panics_on_structured_noise(
            words in proptest::collection::vec(
                prop_oneof![
                    Just("beginlayout".to_owned()),
                    Just("donelayout".to_owned()),
                    Just("roomcount 2".to_owned()),
                    Just("doorhookcount 1".to_owned()),
                    Just("a 1 2 3".to_owned()),
                    Just("a b 0 1 2 3 4 5 6 7".to_owned()),
                    Just("".to_owned()),
                    "[ -~]{0,30}",
                ],
                0..30,
            )
        ) {
            let _ = Lyt::parse(words.join("\n").as_bytes());
        }

        #[test]
        fn write_parse_round_trip(
            rooms in proptest::collection::vec(arb_room(), 0..6),
            tracks in proptest::collection::vec(arb_room(), 0..3),
            hooks in proptest::collection::vec(
                (arb_name(), arb_name(), arb_f32(), [arb_f32(), arb_f32(), arb_f32()], [arb_f32(), arb_f32(), arb_f32(), arb_f32()]),
                0..3,
            ),
            dep in proptest::option::of(arb_name()),
            crlf in any::<bool>(),
        ) {
            let lyt = Lyt {
                preamble: vec!["#MAXLAYOUT ASCII".to_owned()],
                file_dependency: dep,
                rooms,
                tracks,
                obstacles: Vec::new(),
                door_hooks: hooks
                    .into_iter()
                    .map(|(room, name, unknown, position, orientation)| LytDoorHook { room, name, unknown, position, orientation })
                    .collect(),
            };
            let eol = if crlf { LineEnding::CrLf } else { LineEnding::Lf };
            let bytes = lyt.to_bytes(eol).unwrap();
            let (back, _) = Lyt::parse(&bytes).unwrap();
            prop_assert_eq!(back, lyt);
        }
    }
}
