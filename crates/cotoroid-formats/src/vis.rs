// SPDX-License-Identifier: GPL-3.0-or-later

//! VIS room visibility lists (text).
//!
//! ```text
//! room_a 2
//!   room_b
//!   room_c
//! room_b 1
//!   room_a
//! ```
//!
//! A non-indented line opens a block for one room; the indented lines under
//! it name the rooms drawn while standing in it. Indentation, not the token
//! count, tells headers from children; the count on the header is advisory
//! (the lines win). See `specs/formats/lyt-vis.md` for the references and the
//! decisions taken here.

use crate::lyt::LineEnding;
use crate::text;
use crate::textfmt::{self, SplitError};

/// Most blocks, and most children per block.
pub const MAX_ENTRIES: usize = 65_535;

/// Errors from reading or writing a visibility list.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum VisError {
    /// The input is larger than the reader accepts.
    #[error("VIS: input of {0} bytes is too large")]
    TooLarge(usize),
    /// A line is longer than the reader accepts.
    #[error("VIS: line {0} is too long")]
    LineTooLong(usize),
    /// A header line has more than two tokens, or a count that is not a
    /// decimal number.
    #[error("VIS: line {0}: malformed header")]
    MalformedHeader(usize),
    /// A child line does not have exactly one token.
    #[error("VIS: line {0}: malformed child line")]
    MalformedChild(usize),
    /// A child line comes before any header.
    #[error("VIS: line {0}: child line before the first header")]
    ChildBeforeHeader(usize),
    /// More blocks, or more children in one block, than [`MAX_ENTRIES`].
    #[error("VIS: line {0}: too many entries")]
    TooManyEntries(usize),
    /// A model cannot be written (writer).
    #[error("VIS: cannot write: {0}")]
    Unwritable(&'static str),
}

/// What an oddity was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum VisNoteKind {
    /// The input starts with a UTF-8 byte-order mark.
    Bom,
    /// A line break was a lone `\r`.
    LoneCarriageReturn,
    /// The last line has no line break.
    NoFinalNewline,
    /// A line contains a byte >= 0x80.
    NonAscii,
    /// A header without a count (taken as 0).
    MissingCount,
    /// The declared count differs from the number of child lines.
    CountMismatch,
    /// A room that already has a block (both are kept; the last one wins).
    DuplicateHeader,
    /// A block with no children.
    EmptyBlock,
    /// A child that is the same room as its header.
    SelfReference,
    /// An indented line of the form `name count`, taken as a header.
    IndentedHeader,
    /// The Jade Empire `[Adjacent]` marker; parsing stopped there.
    AdjacentMarker,
}

impl VisNoteKind {
    /// A stable short code for counting.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::Bom => "bom",
            Self::LoneCarriageReturn => "lone-cr",
            Self::NoFinalNewline => "no-final-newline",
            Self::NonAscii => "non-ascii",
            Self::MissingCount => "missing-count",
            Self::CountMismatch => "count-mismatch",
            Self::DuplicateHeader => "duplicate-header",
            Self::EmptyBlock => "empty-block",
            Self::SelfReference => "self-reference",
            Self::IndentedHeader => "indented-header",
            Self::AdjacentMarker => "adjacent-marker",
        }
    }
}

/// One oddity, with the line it was found on (0 for whole-file notes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisNote {
    /// 1-based line number, 0 if not tied to a line.
    pub line: usize,
    /// What it was.
    pub kind: VisNoteKind,
}

/// One room and the rooms visible from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisBlock {
    /// The room, as written.
    pub room: String,
    /// The visible rooms, in file order, as written.
    pub visible: Vec<String>,
}

/// A parsed visibility list.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Vis {
    /// Blocks in file order, duplicates and empty blocks included.
    pub blocks: Vec<VisBlock>,
}

impl Vis {
    /// The rooms visible from `room` (ASCII case-insensitive). When the room
    /// has several blocks the last one wins. `None` means the room has no
    /// block at all, which differs from `Some(&[])` (a block without
    /// children).
    #[must_use]
    pub fn visible_from(&self, room: &str) -> Option<&[String]> {
        self.blocks
            .iter()
            .rev()
            .find(|b| b.room.eq_ignore_ascii_case(room))
            .map(|b| b.visible.as_slice())
    }

    /// Parse a visibility list. Returns the model and the oddities found.
    ///
    /// # Errors
    ///
    /// A [`VisError`] for oversize input or lines, a header with more than
    /// two tokens or a non-decimal count, a child line with other than one
    /// token, a child before any header, or too many entries. Never panics.
    pub fn parse(data: &[u8]) -> Result<(Self, Vec<VisNote>), VisError> {
        let split = textfmt::split_lines(data).map_err(|e| match e {
            SplitError::TooLarge(n) => VisError::TooLarge(n),
            SplitError::LineTooLong(n) => VisError::LineTooLong(n),
        })?;
        let mut notes = Vec::new();
        let mut note = |line: usize, kind: VisNoteKind| notes.push(VisNote { line, kind });
        if split.bom {
            note(0, VisNoteKind::Bom);
        }
        for _ in 0..split.lone_cr {
            note(0, VisNoteKind::LoneCarriageReturn);
        }
        if split.no_final_newline {
            note(0, VisNoteKind::NoFinalNewline);
        }

        let mut blocks: Vec<VisBlock> = Vec::new();
        // Header line and declared count of the open block.
        let mut open: Option<(usize, Option<u32>)> = None;
        let close = |blocks: &[VisBlock],
                     open: &mut Option<(usize, Option<u32>)>,
                     note: &mut dyn FnMut(usize, VisNoteKind)| {
            if let (Some((line, declared)), Some(b)) = (open.take(), blocks.last()) {
                if b.visible.is_empty() {
                    note(line, VisNoteKind::EmptyBlock);
                }
                if let Some(d) = declared
                    && usize::try_from(d) != Ok(b.visible.len())
                {
                    note(line, VisNoteKind::CountMismatch);
                }
            }
        };

        for l in &split.lines {
            if textfmt::is_blank(l.bytes) {
                continue;
            }
            if l.bytes.iter().any(|&b| b >= 0x80) {
                note(l.number, VisNoteKind::NonAscii);
            }
            let toks = textfmt::tokens(l.bytes);
            // Indentation decides, except that an indented line of exactly
            // `name count` is a header (the xoreos and reone fallback; one
            // K1CP file has such a line).
            let mut indented = textfmt::is_space(l.bytes.first().copied().unwrap_or(b'x'));
            if indented
                && matches!(toks.as_slice(), [_, count] if textfmt::parse_u32(count).is_some())
            {
                indented = false;
                note(l.number, VisNoteKind::IndentedHeader);
            }
            if indented {
                let Some(open_block) = blocks.last_mut().filter(|_| open.is_some()) else {
                    return Err(VisError::ChildBeforeHeader(l.number));
                };
                let [child] = toks.as_slice() else {
                    return Err(VisError::MalformedChild(l.number));
                };
                if open_block.visible.len() >= MAX_ENTRIES {
                    return Err(VisError::TooManyEntries(l.number));
                }
                let child = text::decode(child);
                if child.eq_ignore_ascii_case(&open_block.room) {
                    note(l.number, VisNoteKind::SelfReference);
                }
                open_block.visible.push(child);
            } else {
                close(&blocks, &mut open, &mut note);
                if toks.as_slice() == [b"[Adjacent]".as_slice()] {
                    note(l.number, VisNoteKind::AdjacentMarker);
                    break;
                }
                let (room, declared) = match toks.as_slice() {
                    [room] => {
                        note(l.number, VisNoteKind::MissingCount);
                        (*room, Some(0))
                    }
                    [room, count] => (
                        *room,
                        Some(textfmt::parse_u32(count).ok_or(VisError::MalformedHeader(l.number))?),
                    ),
                    _ => return Err(VisError::MalformedHeader(l.number)),
                };
                if blocks.len() >= MAX_ENTRIES {
                    return Err(VisError::TooManyEntries(l.number));
                }
                let room = text::decode(room);
                if blocks.iter().any(|b| b.room.eq_ignore_ascii_case(&room)) {
                    note(l.number, VisNoteKind::DuplicateHeader);
                }
                blocks.push(VisBlock {
                    room,
                    visible: Vec::new(),
                });
                open = Some((l.number, declared));
            }
        }
        close(&blocks, &mut open, &mut note);
        Ok((Self { blocks }, notes))
    }

    /// Serialise: `room count` then `  child` per child, in stored order.
    ///
    /// `parse(write(m)) == m` holds for every writable model.
    ///
    /// # Errors
    ///
    /// [`VisError::Unwritable`] for an empty name, a name with whitespace or
    /// a non-Windows-1252 character, a name starting with `[`, or a model
    /// above [`MAX_ENTRIES`].
    pub fn to_bytes(&self, eol: LineEnding) -> Result<Vec<u8>, VisError> {
        fn check(n: &str) -> Result<(), VisError> {
            // A name that starts with the bytes of a UTF-8 byte-order mark
            // would be swallowed by the reader when it opens the file.
            if n.is_empty()
                || n.starts_with('[')
                || n.starts_with("\u{ef}\u{bb}\u{bf}")
                || n.chars().any(|c| c.is_whitespace() || c.is_control())
            {
                return Err(VisError::Unwritable("bad room name"));
            }
            Ok(())
        }
        if self.blocks.len() > MAX_ENTRIES {
            return Err(VisError::Unwritable("too many blocks"));
        }
        let nl = match eol {
            LineEnding::Lf => "\n",
            LineEnding::CrLf => "\r\n",
        };
        let mut s = String::new();
        for b in &self.blocks {
            check(&b.room)?;
            if b.visible.len() > MAX_ENTRIES {
                return Err(VisError::Unwritable("too many children"));
            }
            s.push_str(&b.room);
            s.push(' ');
            s.push_str(&b.visible.len().to_string());
            s.push_str(nl);
            for v in &b.visible {
                check(v)?;
                s.push_str("  ");
                s.push_str(v);
                s.push_str(nl);
            }
        }
        text::encode(&s).map_err(|_| VisError::Unwritable("character outside Windows-1252"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const SAMPLE: &str = "Room01 3\n  Room02\n  room03  \n  Room01\nRoom02 0\nroom03 1\n  Room01\n";

    fn kinds(notes: &[VisNote]) -> Vec<VisNoteKind> {
        notes.iter().map(|n| n.kind).collect()
    }

    #[test]
    fn parses_blocks_and_children() {
        let (vis, notes) = Vis::parse(SAMPLE.as_bytes()).unwrap();
        assert_eq!(
            kinds(&notes),
            [VisNoteKind::SelfReference, VisNoteKind::EmptyBlock]
        );
        assert_eq!(vis.blocks.len(), 3);
        assert_eq!(vis.blocks[0].visible, ["Room02", "room03", "Room01"]);
        assert_eq!(vis.visible_from("ROOM01").unwrap().len(), 3);
        assert_eq!(vis.visible_from("room02"), Some(&[][..]));
        assert_eq!(vis.visible_from("nope"), None);
    }

    #[test]
    fn counts_are_advisory_and_oddities_are_noted() {
        let text = "a 5\n  b\n\n  c\nb\nc 0\n  a\n";
        let (vis, notes) = Vis::parse(text.as_bytes()).unwrap();
        assert_eq!(
            kinds(&notes),
            [
                VisNoteKind::CountMismatch,
                VisNoteKind::MissingCount,
                VisNoteKind::EmptyBlock,
                VisNoteKind::CountMismatch,
            ]
        );
        assert_eq!(vis.blocks[0].visible, ["b", "c"]);
        assert_eq!(vis.blocks[1].room, "b");
    }

    #[test]
    fn duplicates_keep_both_and_last_wins() {
        let (vis, notes) = Vis::parse(b"a 1\n  b\nA 1\n  c\n").unwrap();
        assert_eq!(kinds(&notes), [VisNoteKind::DuplicateHeader]);
        assert_eq!(vis.blocks.len(), 2);
        assert_eq!(vis.visible_from("a").unwrap(), ["c"]);
    }

    #[test]
    fn adjacent_marker_stops_parsing() {
        let (vis, notes) = Vis::parse(b"a 1\n  b\n[Adjacent]\nzzz 9 9 9\n").unwrap();
        assert_eq!(vis.blocks.len(), 1);
        assert_eq!(kinds(&notes), [VisNoteKind::AdjacentMarker]);
    }

    #[test]
    fn tolerates_crlf_tabs_and_bom() {
        let mut bytes = b"\xEF\xBB\xBF".to_vec();
        bytes.extend_from_slice(b"a\t1\r\n\tb\r\n");
        let (vis, notes) = Vis::parse(&bytes).unwrap();
        assert_eq!(kinds(&notes), [VisNoteKind::Bom]);
        assert_eq!(vis.visible_from("a").unwrap(), ["b"]);
    }

    #[test]
    fn an_indented_name_and_count_is_a_header() {
        let (vis, notes) = Vis::parse(
            b"a 1
  b
  c 0
",
        )
        .unwrap();
        assert_eq!(
            kinds(&notes),
            [VisNoteKind::IndentedHeader, VisNoteKind::EmptyBlock]
        );
        assert_eq!(vis.blocks.len(), 2);
        assert_eq!(vis.visible_from("a").unwrap(), ["b"]);
        assert_eq!(vis.visible_from("c"), Some(&[][..]));
    }

    #[test]
    fn structural_errors() {
        let p = |s: &str| Vis::parse(s.as_bytes()).unwrap_err();
        assert_eq!(p("  a\n"), VisError::ChildBeforeHeader(1));
        assert_eq!(p("a 1 2\n"), VisError::MalformedHeader(1));
        assert_eq!(p("a x\n"), VisError::MalformedHeader(1));
        assert_eq!(p("a -1\n"), VisError::MalformedHeader(1));
        assert_eq!(p("a 1\n  b c\n"), VisError::MalformedChild(2));
        assert_eq!(p("a 1\n  \n  b\n  b c\n"), VisError::MalformedChild(4));
        assert!(matches!(
            Vis::parse(&vec![b'a'; 5000]),
            Err(VisError::LineTooLong(1))
        ));
    }

    #[test]
    fn a_name_that_looks_like_a_byte_order_mark_is_not_writable() {
        // Found by the fuzzer: the bytes EF BB BF are a BOM wherever they
        // start the file, so a first room whose name begins with them reads
        // fine (after the real BOM) but cannot be written back.
        let (vis, _) = Vis::parse(b"\xEF\xBB\xBF\xEF\xBB\xBF 1\n  b\n").unwrap();
        assert_eq!(vis.blocks.len(), 1);
        assert!(vis.to_bytes(LineEnding::Lf).is_err());
    }

    #[test]
    fn writer_round_trips_and_validates() {
        let (vis, _) = Vis::parse(SAMPLE.as_bytes()).unwrap();
        for eol in [LineEnding::Lf, LineEnding::CrLf] {
            let bytes = vis.to_bytes(eol).unwrap();
            let (back, _) = Vis::parse(&bytes).unwrap();
            assert_eq!(back, vis);
        }
        let bytes = vis.to_bytes(LineEnding::Lf).unwrap();
        assert!(bytes.starts_with(b"Room01 3\n  Room02\n  room03\n"));
        let bad = Vis {
            blocks: vec![VisBlock {
                room: "a b".into(),
                visible: vec![],
            }],
        };
        assert!(bad.to_bytes(LineEnding::Lf).is_err());
        let bad = Vis {
            blocks: vec![VisBlock {
                room: "[Adjacent]".into(),
                visible: vec![],
            }],
        };
        assert!(bad.to_bytes(LineEnding::Lf).is_err());
    }

    proptest! {
        #[test]
        fn parse_never_panics(data in proptest::collection::vec(any::<u8>(), 0..400)) {
            let _ = Vis::parse(&data);
        }

        #[test]
        fn parse_never_panics_on_structured_noise(
            lines in proptest::collection::vec(
                prop_oneof![
                    Just("a 2".to_owned()),
                    Just("  b".to_owned()),
                    Just("  b c".to_owned()),
                    Just("[Adjacent]".to_owned()),
                    Just("".to_owned()),
                    "[ -~]{0,20}",
                ],
                0..30,
            )
        ) {
            let _ = Vis::parse(lines.join("\n").as_bytes());
        }

        #[test]
        fn write_parse_round_trip(
            blocks in proptest::collection::vec(
                ("[A-Za-z0-9_]{1,16}", proptest::collection::vec("[A-Za-z0-9_]{1,16}", 0..5)),
                0..6,
            ),
            crlf in any::<bool>(),
        ) {
            let vis = Vis {
                blocks: blocks.into_iter().map(|(room, visible)| VisBlock { room, visible }).collect(),
            };
            let eol = if crlf { LineEnding::CrLf } else { LineEnding::Lf };
            let (back, _) = Vis::parse(&vis.to_bytes(eol).unwrap()).unwrap();
            prop_assert_eq!(back, vis);
        }
    }
}
