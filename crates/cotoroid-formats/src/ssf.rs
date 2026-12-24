// SPDX-License-Identifier: GPL-3.0-or-later

//! SSF V1.1 sound sets (KotOR flavour).
//!
//! A sound set maps the creature sound situations (battle cries, selection
//! barks, pain, death...) to StrRefs of `dialog.tlk`, whose entries carry
//! the voice-over resrefs. The KotOR layout is a 12-byte header (`SSF `,
//! `V1.1`, the offset of the table) followed by one `u32` StrRef per slot;
//! `0xFFFFFFFF` means "none". The reference engines disagree on how many
//! slots the table has (28 named ones; the shipped files have 40 or 49, the
//! rest unnamed and almost always none); see `specs/formats/wav.md` (part 3).
//!
//! The reader takes every whole `u32` from the table offset to the end of
//! the file as a slot, and keeps the bytes between the header and the table
//! and any trailing partial word, so `parse` followed by [`Ssf::to_bytes`] is
//! byte-identical for every file that parses.

/// Size of the header: signature, version, table offset.
pub const HEADER_LEN: usize = 12;
/// The table offset of every file the games ship.
pub const STANDARD_TABLE_OFFSET: u32 = 12;
/// A StrRef meaning "no string".
pub const STRREF_NONE: u32 = u32::MAX;
/// Number of named slots in a KotOR sound set.
pub const NAMED_SLOTS: usize = 28;
/// Most slots accepted (bounds the allocation; the input is smaller anyway).
pub const MAX_SLOTS: usize = 1 << 16;

/// Names of the named slots, in table order (the order the references agree
/// on; the names follow reone's `SoundSetEntry` with snake case).
pub const SLOT_NAMES: [&str; NAMED_SLOTS] = [
    "battle_cry_1",
    "battle_cry_2",
    "battle_cry_3",
    "battle_cry_4",
    "battle_cry_5",
    "battle_cry_6",
    "select_1",
    "select_2",
    "select_3",
    "attack_grunt_1",
    "attack_grunt_2",
    "attack_grunt_3",
    "pain_grunt_1",
    "pain_grunt_2",
    "low_health",
    "dead",
    "critical_hit",
    "target_immune",
    "lay_mine",
    "disarm_mine",
    "begin_stealth",
    "begin_search",
    "begin_unlock",
    "unlock_failed",
    "unlock_success",
    "separated_from_party",
    "rejoined_party",
    "poisoned",
];

/// Errors from reading or writing an SSF.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum SsfError {
    /// The input is shorter than the 12-byte header.
    #[error("SSF: input too short for the header ({len} bytes)")]
    TooShort {
        /// Input length in bytes.
        len: u64,
    },
    /// The signature is not `SSF `.
    #[error("SSF: bad signature {found:?}")]
    BadSignature {
        /// The first four bytes.
        found: [u8; 4],
    },
    /// The version is not `V1.1`.
    #[error("SSF: unsupported version {found:?}")]
    UnsupportedVersion {
        /// Bytes 4..8.
        found: [u8; 4],
    },
    /// The table offset points into the header or beyond the input.
    #[error("SSF: table offset {offset} is outside the file ({input_len} bytes)")]
    TableOffsetOutOfRange {
        /// The stored offset.
        offset: u32,
        /// Input length in bytes.
        input_len: u64,
    },
    /// More than [`MAX_SLOTS`] slots.
    #[error("SSF: {count} slots exceed the limit {MAX_SLOTS}")]
    TooManySlots {
        /// Slots in the table.
        count: u64,
    },
    /// A model cannot be written.
    #[error("SSF: cannot write: {0}")]
    Unwritable(&'static str),
}

/// A parsed sound set.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Ssf {
    /// Bytes between the 12-byte header and the table (empty in every real
    /// file: the table offset is 12).
    pub gap: Vec<u8>,
    /// The StrRef of every slot, [`STRREF_NONE`] for none. The first
    /// [`NAMED_SLOTS`] have names ([`SLOT_NAMES`]); any further ones are
    /// kept as extra slots.
    pub slots: Vec<u32>,
    /// Bytes after the last whole slot (fewer than four).
    pub trailing: Vec<u8>,
}

/// Counts of what a sound set holds. None of it is an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SsfReport {
    /// Slots in the table.
    pub slots: usize,
    /// Slots beyond the 28 named ones.
    pub extra_slots: usize,
    /// Named slots missing because the table is shorter than 28.
    pub missing_slots: usize,
    /// Slots whose StrRef is not [`STRREF_NONE`].
    pub set: usize,
    /// Slots set to StrRef 0 (a valid entry, but a common placeholder).
    pub zero: usize,
    /// Extra slots (beyond the named ones) that are not [`STRREF_NONE`].
    pub extra_set: usize,
    /// The table offset as stored (12 plus the gap).
    pub table_offset: u32,
    /// Length of the gap before the table.
    pub gap_len: usize,
    /// Length of the trailing partial word.
    pub trailing_len: usize,
}

impl Ssf {
    /// Parse an SSF.
    ///
    /// # Errors
    ///
    /// An [`SsfError`] for a short input, a wrong signature or version, a
    /// table offset outside the file, or too many slots. Never panics.
    pub fn parse(data: &[u8]) -> Result<Self, SsfError> {
        let input_len = data.len() as u64;
        let header = data
            .get(..HEADER_LEN)
            .ok_or(SsfError::TooShort { len: input_len })?;
        let sig = [header[0], header[1], header[2], header[3]];
        if &sig != b"SSF " {
            return Err(SsfError::BadSignature { found: sig });
        }
        let ver = [header[4], header[5], header[6], header[7]];
        if &ver != b"V1.1" {
            return Err(SsfError::UnsupportedVersion { found: ver });
        }
        let offset = u32::from_le_bytes([header[8], header[9], header[10], header[11]]);
        let start = usize::try_from(offset)
            .ok()
            .filter(|&o| o >= HEADER_LEN && o <= data.len())
            .ok_or(SsfError::TableOffsetOutOfRange { offset, input_len })?;
        let table = &data[start..];
        let words = table.len() / 4;
        if words > MAX_SLOTS {
            return Err(SsfError::TooManySlots {
                count: words as u64,
            });
        }
        let slots = table
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_le_bytes(*c))
            .collect();
        Ok(Self {
            gap: data[HEADER_LEN..start].to_vec(),
            slots,
            trailing: table[words * 4..].to_vec(),
        })
    }

    /// An empty sound set with the 28 named slots set to none.
    #[must_use]
    pub fn new_empty() -> Self {
        Self {
            gap: Vec::new(),
            slots: vec![STRREF_NONE; NAMED_SLOTS],
            trailing: Vec::new(),
        }
    }

    /// Serialise: header, gap, slots, trailing bytes.
    ///
    /// # Errors
    ///
    /// [`SsfError::Unwritable`] if the table offset or the slot count does not
    /// fit.
    pub fn to_bytes(&self) -> Result<Vec<u8>, SsfError> {
        let offset = u32::try_from(HEADER_LEN + self.gap.len())
            .map_err(|_| SsfError::Unwritable("gap too long"))?;
        if self.slots.len() > MAX_SLOTS {
            return Err(SsfError::Unwritable("too many slots"));
        }
        let mut out = Vec::with_capacity(
            HEADER_LEN + self.gap.len() + self.slots.len() * 4 + self.trailing.len(),
        );
        out.extend_from_slice(b"SSF V1.1");
        out.extend_from_slice(&offset.to_le_bytes());
        out.extend_from_slice(&self.gap);
        for s in &self.slots {
            out.extend_from_slice(&s.to_le_bytes());
        }
        out.extend_from_slice(&self.trailing);
        Ok(out)
    }

    /// The name of a slot index (`None` beyond the 28 named slots).
    #[must_use]
    pub fn slot_name(index: usize) -> Option<&'static str> {
        SLOT_NAMES.get(index).copied()
    }

    /// The StrRef of a slot, `None` if the slot does not exist or is
    /// [`STRREF_NONE`].
    #[must_use]
    pub fn strref(&self, slot: usize) -> Option<u32> {
        self.slots.get(slot).copied().filter(|&s| s != STRREF_NONE)
    }

    /// Counts for `formats scan` and the spec.
    #[must_use]
    pub fn report(&self) -> SsfReport {
        let set = self.slots.iter().filter(|&&s| s != STRREF_NONE).count();
        let extra_set = self
            .slots
            .iter()
            .skip(NAMED_SLOTS)
            .filter(|&&s| s != STRREF_NONE)
            .count();
        SsfReport {
            slots: self.slots.len(),
            extra_slots: self.slots.len().saturating_sub(NAMED_SLOTS),
            missing_slots: NAMED_SLOTS.saturating_sub(self.slots.len()),
            set,
            zero: self.slots.iter().filter(|&&s| s == 0).count(),
            extra_set,
            table_offset: u32::try_from(HEADER_LEN + self.gap.len()).unwrap_or(u32::MAX),
            gap_len: self.gap.len(),
            trailing_len: self.trailing.len(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn build(offset: u32, gap: &[u8], slots: &[u32], tail: &[u8]) -> Vec<u8> {
        let mut v = b"SSF V1.1".to_vec();
        v.extend_from_slice(&offset.to_le_bytes());
        v.extend_from_slice(gap);
        for s in slots {
            v.extend_from_slice(&s.to_le_bytes());
        }
        v.extend_from_slice(tail);
        v
    }

    fn sample_slots(n: usize) -> Vec<u32> {
        (0..n)
            .map(|i| {
                if i % 3 == 0 {
                    STRREF_NONE
                } else {
                    u32::try_from(i).unwrap() * 100
                }
            })
            .collect()
    }

    #[test]
    fn names_cover_the_28_slots() {
        assert_eq!(SLOT_NAMES.len(), 28);
        assert_eq!(Ssf::slot_name(0), Some("battle_cry_1"));
        assert_eq!(Ssf::slot_name(27), Some("poisoned"));
        assert_eq!(Ssf::slot_name(28), None);
        let mut sorted = SLOT_NAMES.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), 28, "names are unique");
    }

    #[test]
    fn canonical_round_trip_28_and_40_slots() {
        for n in [NAMED_SLOTS, 40] {
            let slots = sample_slots(n);
            let bytes = build(12, &[], &slots, &[]);
            assert_eq!(bytes.len(), 12 + 4 * n);
            let ssf = Ssf::parse(&bytes).unwrap();
            assert_eq!(ssf.slots, slots);
            assert_eq!(ssf.to_bytes().unwrap(), bytes);
            let r = ssf.report();
            assert_eq!(r.slots, n);
            assert_eq!(r.extra_slots, n - 28);
            assert_eq!(r.missing_slots, 0);
            assert_eq!(r.table_offset, 12);
            assert_eq!(r.set, slots.iter().filter(|&&s| s != STRREF_NONE).count());
        }
    }

    #[test]
    fn accessors() {
        let mut slots = vec![STRREF_NONE; 28];
        slots[3] = 17;
        slots[4] = 0;
        let ssf = Ssf::parse(&build(12, &[], &slots, &[])).unwrap();
        assert_eq!(ssf.strref(3), Some(17));
        assert_eq!(ssf.strref(4), Some(0));
        assert_eq!(ssf.strref(5), None);
        assert_eq!(ssf.strref(99), None);
        assert_eq!(ssf.report().zero, 1);
        assert_eq!(ssf.report().set, 2);
        let empty = Ssf::new_empty();
        assert_eq!(empty.report().set, 0);
        assert_eq!(empty.to_bytes().unwrap().len(), 12 + 28 * 4);
        assert_eq!(Ssf::parse(&empty.to_bytes().unwrap()).unwrap(), empty);
    }

    #[test]
    fn short_tables_gaps_and_trailing_bytes_are_kept() {
        // A table shorter than 28 slots.
        let bytes = build(12, &[], &sample_slots(5), &[]);
        let ssf = Ssf::parse(&bytes).unwrap();
        assert_eq!(ssf.report().missing_slots, 23);
        assert_eq!(ssf.to_bytes().unwrap(), bytes);
        // A table that does not start at 12.
        let bytes = build(16, &[1, 2, 3, 4], &sample_slots(28), &[]);
        let ssf = Ssf::parse(&bytes).unwrap();
        assert_eq!(ssf.gap, vec![1, 2, 3, 4]);
        assert_eq!(ssf.report().table_offset, 16);
        assert_eq!(ssf.to_bytes().unwrap(), bytes);
        // A partial word at the end.
        let bytes = build(12, &[], &sample_slots(28), &[7, 7]);
        let ssf = Ssf::parse(&bytes).unwrap();
        assert_eq!(ssf.trailing, vec![7, 7]);
        assert_eq!(ssf.slots.len(), 28);
        assert_eq!(ssf.to_bytes().unwrap(), bytes);
        // No table at all.
        let ssf = Ssf::parse(&build(12, &[], &[], &[])).unwrap();
        assert!(ssf.slots.is_empty());
    }

    #[test]
    fn rejects_malformed_headers() {
        assert_eq!(Ssf::parse(b"SSF V1.1"), Err(SsfError::TooShort { len: 8 }));
        let good = build(12, &[], &sample_slots(28), &[]);
        let mut b = good.clone();
        b[0] = b'X';
        assert!(matches!(Ssf::parse(&b), Err(SsfError::BadSignature { .. })));
        let mut b = good.clone();
        b[4..8].copy_from_slice(b"V1.0");
        assert!(matches!(
            Ssf::parse(&b),
            Err(SsfError::UnsupportedVersion { .. })
        ));
        for bad in [0u32, 11, 12 + 4 * 28 + 1, u32::MAX] {
            let mut b = good.clone();
            b[8..12].copy_from_slice(&bad.to_le_bytes());
            assert!(
                matches!(Ssf::parse(&b), Err(SsfError::TableOffsetOutOfRange { .. })),
                "offset {bad}"
            );
        }
        // The offset may equal the length (empty table).
        let mut b = good;
        let len = u32::try_from(b.len()).unwrap();
        b[8..12].copy_from_slice(&len.to_le_bytes());
        let ssf = Ssf::parse(&b).unwrap();
        assert!(ssf.slots.is_empty());
        assert_eq!(ssf.gap.len(), 4 * 28);
        assert_eq!(ssf.to_bytes().unwrap(), b);
    }

    #[test]
    fn too_many_slots_is_an_error() {
        let bytes = build(12, &[], &vec![0u32; MAX_SLOTS + 1], &[]);
        assert!(matches!(
            Ssf::parse(&bytes),
            Err(SsfError::TooManySlots { .. })
        ));
        let ssf = Ssf {
            slots: vec![0; MAX_SLOTS + 1],
            ..Ssf::default()
        };
        assert!(matches!(ssf.to_bytes(), Err(SsfError::Unwritable(_))));
    }

    #[test]
    fn truncation_at_every_length_never_panics() {
        let bytes = build(12, &[], &sample_slots(28), &[]);
        for n in 0..bytes.len() {
            let r = Ssf::parse(&bytes[..n]);
            if n < HEADER_LEN {
                assert!(r.is_err());
            } else {
                // A shorter table is still a table.
                assert_eq!(r.unwrap().to_bytes().unwrap(), &bytes[..n]);
            }
        }
    }

    proptest! {
        #[test]
        fn parse_never_panics(data in proptest::collection::vec(any::<u8>(), 0..400)) {
            if let Ok(ssf) = Ssf::parse(&data) {
                let _ = ssf.report();
                prop_assert_eq!(ssf.to_bytes().unwrap(), data);
            }
        }

        #[test]
        fn write_parse_round_trip(
            gap in proptest::collection::vec(any::<u8>(), 0..8),
            slots in proptest::collection::vec(any::<u32>(), 0..64),
            trailing in proptest::collection::vec(any::<u8>(), 0..4),
        ) {
            let ssf = Ssf { gap, slots, trailing };
            let bytes = ssf.to_bytes().unwrap();
            let back = Ssf::parse(&bytes).unwrap();
            prop_assert_eq!(&back, &ssf);
            prop_assert_eq!(back.to_bytes().unwrap(), bytes);
        }

        #[test]
        fn mutated_valid_files_never_panic(
            slots in proptest::collection::vec(any::<u32>(), 0..48),
            flips in proptest::collection::vec((any::<usize>(), any::<u8>()), 0..6),
        ) {
            let mut bytes = Ssf { gap: Vec::new(), slots, trailing: Vec::new() }
                .to_bytes()
                .unwrap();
            for (at, v) in flips {
                let len = bytes.len();
                bytes[at % len] = v;
            }
            if let Ok(parsed) = Ssf::parse(&bytes) {
                let _ = parsed.report();
                prop_assert_eq!(parsed.to_bytes().unwrap(), bytes);
            }
        }
    }
}
