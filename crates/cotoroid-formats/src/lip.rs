// SPDX-License-Identifier: GPL-3.0-or-later

//! LIP V1.0 lip-sync files.
//!
//! A LIP file belongs to one voice-over line: a length in seconds and a list
//! of keyframes, each a time (seconds, `f32`) and a mouth shape (one byte,
//! 0 to 15 in KotOR). The byte layout and the reference-engine differences
//! are in `specs/formats/wav.md` (part 2).
//!
//! The reader keeps everything as stored: floats as bit patterns (so a NaN
//! round trips), unknown shapes and out-of-order times as data, and any bytes
//! after the last keyframe. [`Lip::validate`] lists what looks wrong; none of
//! it is an error. [`Lip::to_bytes`] writes the layout back, and
//! `parse` followed by `to_bytes` is byte-identical for every file that
//! parses.

/// Size of the header: signature, version, length, keyframe count.
pub const HEADER_LEN: usize = 16;
/// Size of one keyframe: `f32` time and one shape byte.
pub const KEYFRAME_LEN: usize = 5;
/// Number of mouth shapes the games define (shapes `0..16`).
pub const SHAPE_COUNT: u8 = 16;

/// Errors from reading or writing a LIP file.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum LipError {
    /// The input is empty (0 bytes). Shipped games (KotOR II) carry empty LIP
    /// files; they mean "no lip track", unlike a truncated header. Use
    /// [`Lip::parse_optional`] to get that reading.
    #[error("LIP: empty file (0 bytes)")]
    Empty,
    /// The input is shorter than the 16-byte header.
    #[error("LIP: input too short for the header ({len} bytes)")]
    TooShort {
        /// Input length in bytes.
        len: u64,
    },
    /// The signature is not `LIP `.
    #[error("LIP: bad signature {found:?}")]
    BadSignature {
        /// The first four bytes.
        found: [u8; 4],
    },
    /// The version is not `V1.0`.
    #[error("LIP: unsupported version {found:?}")]
    UnsupportedVersion {
        /// Bytes 4..8.
        found: [u8; 4],
    },
    /// The keyframe table extends beyond the input.
    #[error("LIP: {count} keyframes extend beyond the end of the input ({input_len} bytes)")]
    KeyframesOutOfRange {
        /// Declared count.
        count: u32,
        /// Input length in bytes.
        input_len: u64,
    },
    /// A model cannot be written.
    #[error("LIP: cannot write: {0}")]
    Unwritable(&'static str),
}

/// One keyframe.
#[derive(Debug, Clone, Copy)]
pub struct LipKeyframe {
    /// Time in seconds from the start of the line.
    pub time: f32,
    /// Mouth shape as stored (0 to 15 are defined).
    pub shape: u8,
}

// Equality by bit pattern, so a model with a NaN time equals its own copy.
impl PartialEq for LipKeyframe {
    fn eq(&self, other: &Self) -> bool {
        self.time.to_bits() == other.time.to_bits() && self.shape == other.shape
    }
}

impl Eq for LipKeyframe {}

impl LipKeyframe {
    /// Construct a keyframe from time and shape.
    #[must_use]
    pub const fn new(time: f32, shape: u8) -> Self {
        Self { time, shape }
    }
}

impl From<(f32, u8)> for LipKeyframe {
    fn from((time, shape): (f32, u8)) -> Self {
        Self { time, shape }
    }
}

/// Something odd about a LIP file. None of these is an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum LipIssue {
    /// The length is NaN, infinite or negative.
    BadLength,
    /// No keyframes.
    NoKeyframes,
    /// Keyframe `index` has a shape of 16 or more.
    UnknownShape {
        /// Keyframe index.
        index: u32,
        /// The stored shape byte.
        shape: u8,
    },
    /// Keyframe `index` has a NaN, infinite or negative time.
    BadTime {
        /// Keyframe index.
        index: u32,
    },
    /// Keyframe `index` is earlier than keyframe `index - 1`.
    OutOfOrder {
        /// Keyframe index.
        index: u32,
    },
    /// Keyframe `index` is later than the length.
    PastLength {
        /// Keyframe index.
        index: u32,
    },
    /// Bytes after the last keyframe.
    TrailingBytes(u64),
}

impl LipIssue {
    /// A short kebab-case name for scan notes.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::BadLength => "bad-length",
            Self::NoKeyframes => "no-keyframes",
            Self::UnknownShape { .. } => "unknown-shape",
            Self::BadTime { .. } => "bad-time",
            Self::OutOfOrder { .. } => "out-of-order",
            Self::PastLength { .. } => "past-length",
            Self::TrailingBytes(_) => "trailing-bytes",
        }
    }
}

/// Lower bound (inclusive) of `last_time / length` for admission.
pub const ADMIT_LAST_MIN: f32 = 0.999_99;
/// Upper bound (exclusive) of `last_time / length` for admission.
pub const ADMIT_LAST_MAX: f32 = 1.000_01;

/// Why a LIP is not admitted: it gets no mouth.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum LipRejection {
    /// The length is NaN, infinite, zero or negative.
    #[error("length is not a positive finite number")]
    BadLength,
    /// No keyframes.
    #[error("no keyframes")]
    NoKeyframes,
    /// Keyframe `index` has a NaN or infinite time.
    #[error("keyframe {index} has a non-finite time")]
    NonFiniteTime {
        /// Keyframe index.
        index: u32,
    },
    /// `first_time / length` is not exactly zero.
    #[error("first keyframe does not start at zero")]
    FirstNotAtStart,
    /// `last_time / length` is outside the admitted window around one.
    #[error("last keyframe is not at the end of the length")]
    LastNotAtEnd,
}

impl LipRejection {
    /// A short kebab-case name for tallies.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::BadLength => "bad-length",
            Self::NoKeyframes => "no-keyframes",
            Self::NonFiniteTime { .. } => "non-finite-time",
            Self::FirstNotAtStart => "first-not-at-start",
            Self::LastNotAtEnd => "last-not-at-end",
        }
    }
}

/// A LIP that passed [`Lip::admit`]: times with the last snapped to the
/// length, raw shape bytes (16 and above kept), and the length.
#[derive(Debug, Clone, PartialEq)]
pub struct AdmittedLip {
    /// The header length in seconds (`> 0`, finite).
    pub length: f32,
    /// Key times in file order; the last equals `length` exactly.
    pub times: Vec<f32>,
    /// Shape bytes as stored, same order.
    pub shapes: Vec<u8>,
}

/// A parsed LIP file.
#[derive(Debug, Clone, Default)]
pub struct Lip {
    /// Length of the line in seconds, as stored.
    pub length: f32,
    /// Keyframes in file order.
    pub keyframes: Vec<LipKeyframe>,
    /// Bytes after the last keyframe, kept for the round trip.
    pub trailing: Vec<u8>,
}

impl PartialEq for Lip {
    fn eq(&self, other: &Self) -> bool {
        self.length.to_bits() == other.length.to_bits()
            && self.keyframes == other.keyframes
            && self.trailing == other.trailing
    }
}

impl Eq for Lip {}

impl Lip {
    /// Parse a LIP file.
    ///
    /// # Errors
    ///
    /// A [`LipError`] for a short input, a wrong signature or version, or a
    /// keyframe table that does not fit the input. Never panics.
    pub fn parse(data: &[u8]) -> Result<Self, LipError> {
        let input_len = data.len() as u64;
        if data.is_empty() {
            return Err(LipError::Empty);
        }
        let header = data
            .get(..HEADER_LEN)
            .ok_or(LipError::TooShort { len: input_len })?;
        let sig = [header[0], header[1], header[2], header[3]];
        if &sig != b"LIP " {
            return Err(LipError::BadSignature { found: sig });
        }
        let ver = [header[4], header[5], header[6], header[7]];
        if &ver != b"V1.0" {
            return Err(LipError::UnsupportedVersion { found: ver });
        }
        let length = f32::from_le_bytes([header[8], header[9], header[10], header[11]]);
        let count = u32::from_le_bytes([header[12], header[13], header[14], header[15]]);
        let table_len = u64::from(count) * KEYFRAME_LEN as u64;
        let end = HEADER_LEN as u64 + table_len;
        if end > input_len {
            return Err(LipError::KeyframesOutOfRange { count, input_len });
        }
        // `end <= input_len`, so the conversions below cannot fail.
        let end =
            usize::try_from(end).map_err(|_| LipError::KeyframesOutOfRange { count, input_len })?;
        let table = &data[HEADER_LEN..end];
        let keyframes = table
            .as_chunks::<KEYFRAME_LEN>()
            .0
            .iter()
            .map(|c| LipKeyframe {
                time: f32::from_le_bytes([c[0], c[1], c[2], c[3]]),
                shape: c[4],
            })
            .collect();
        Ok(Self {
            length,
            keyframes,
            trailing: data[end..].to_vec(),
        })
    }

    /// Parse a LIP file, reading a zero-byte file as "no lip track".
    ///
    /// Returns `Ok(None)` for an empty input; every other input behaves as
    /// [`Lip::parse`] (a header cut short, 1 to 15 bytes, is still an error).
    ///
    /// # Errors
    ///
    /// As [`Lip::parse`], except that an empty input is not an error.
    pub fn parse_optional(data: &[u8]) -> Result<Option<Self>, LipError> {
        match Self::parse(data) {
            Ok(lip) => Ok(Some(lip)),
            Err(LipError::Empty) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Serialise: header, keyframes in order, then the trailing bytes.
    ///
    /// # Errors
    ///
    /// [`LipError::Unwritable`] if there are more keyframes than a `u32`
    /// counts.
    pub fn to_bytes(&self) -> Result<Vec<u8>, LipError> {
        let count = u32::try_from(self.keyframes.len())
            .map_err(|_| LipError::Unwritable("too many keyframes"))?;
        let mut out = Vec::with_capacity(
            HEADER_LEN + self.keyframes.len() * KEYFRAME_LEN + self.trailing.len(),
        );
        out.extend_from_slice(b"LIP V1.0");
        out.extend_from_slice(&self.length.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        for k in &self.keyframes {
            out.extend_from_slice(&k.time.to_le_bytes());
            out.push(k.shape);
        }
        out.extend_from_slice(&self.trailing);
        Ok(out)
    }

    /// What looks wrong, in file order. Empty for a clean file.
    #[must_use]
    pub fn validate(&self) -> Vec<LipIssue> {
        let mut out = Vec::new();
        let ok_time = |t: f32| t.is_finite() && t >= 0.0;
        if !ok_time(self.length) {
            out.push(LipIssue::BadLength);
        }
        if self.keyframes.is_empty() {
            out.push(LipIssue::NoKeyframes);
        }
        let mut prev: Option<f32> = None;
        for (i, k) in self.keyframes.iter().enumerate() {
            let index = u32::try_from(i).unwrap_or(u32::MAX);
            if k.shape >= SHAPE_COUNT {
                out.push(LipIssue::UnknownShape {
                    index,
                    shape: k.shape,
                });
            }
            if ok_time(k.time) {
                if prev.is_some_and(|p| k.time < p) {
                    out.push(LipIssue::OutOfOrder { index });
                }
                if ok_time(self.length) && k.time > self.length {
                    out.push(LipIssue::PastLength { index });
                }
                prev = Some(k.time);
            } else {
                out.push(LipIssue::BadTime { index });
            }
        }
        if !self.trailing.is_empty() {
            out.push(LipIssue::TrailingBytes(self.trailing.len() as u64));
        }
        out
    }

    /// Admission check of the original game.
    ///
    /// A LIP is admitted when the length is positive and finite, there is at
    /// least one key, every time is finite, `first_time / length == 0` and
    /// `last_time / length` (in `f32`) is in
    /// `[ADMIT_LAST_MIN, ADMIT_LAST_MAX)`. The last time is then snapped to
    /// the length. Shapes of 16 and above, out-of-order interior times and
    /// interior times past the length are not rejected.
    ///
    /// # Errors
    ///
    /// The first [`LipRejection`] that applies.
    pub fn admit(&self) -> Result<AdmittedLip, LipRejection> {
        let d = self.length;
        if !(d.is_finite() && d > 0.0) {
            return Err(LipRejection::BadLength);
        }
        let (Some(first), Some(last)) = (self.keyframes.first(), self.keyframes.last()) else {
            return Err(LipRejection::NoKeyframes);
        };
        if let Some(i) = self.keyframes.iter().position(|k| !k.time.is_finite()) {
            return Err(LipRejection::NonFiniteTime {
                index: u32::try_from(i).unwrap_or(u32::MAX),
            });
        }
        if first.time / d != 0.0 {
            return Err(LipRejection::FirstNotAtStart);
        }
        let r = last.time / d;
        if !(ADMIT_LAST_MIN..ADMIT_LAST_MAX).contains(&r) {
            return Err(LipRejection::LastNotAtEnd);
        }
        let mut times: Vec<f32> = self.keyframes.iter().map(|k| k.time).collect();
        if let Some(t) = times.last_mut() {
            *t = d;
        }
        Ok(AdmittedLip {
            length: d,
            times,
            shapes: self.keyframes.iter().map(|k| k.shape).collect(),
        })
    }

    /// Keyframes per mouth shape; shapes of 16 or more are counted in
    /// the last element.
    #[must_use]
    pub fn shape_histogram(&self) -> [u32; SHAPE_COUNT as usize + 1] {
        let mut h = [0u32; SHAPE_COUNT as usize + 1];
        for k in &self.keyframes {
            let slot = usize::from(k.shape.min(SHAPE_COUNT));
            h[slot] = h[slot].saturating_add(1);
        }
        h
    }

    /// The length in whole milliseconds, rounded to nearest with ties up, if
    /// the stored length is finite and not negative (and below `u64::MAX`
    /// milliseconds).
    #[must_use]
    pub fn length_ms(&self) -> Option<u64> {
        let ms = f64::from(self.length) * 1000.0 + 0.5;
        // `f64` of a finite `f32` times 1000 is exact enough here; the cast
        // is guarded by the range check.
        (self.length.is_finite() && self.length >= 0.0 && ms < 1.8e19).then(|| ms.floor() as u64)
    }

    /// Sample the mouth shape and blend at time `t` (seconds).
    #[must_use]
    pub fn sample(&self, t: f32) -> Option<crate::lip_sampler::LipSample> {
        crate::lip_sampler::sample_lip(&self.keyframes, t)
    }
}

pub use crate::lip_sampler::{LipSample, sample_lip, sample_lip_raw, sample_lip_slices};

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn build(length: f32, frames: &[(f32, u8)], tail: &[u8]) -> Vec<u8> {
        let mut v = b"LIP V1.0".to_vec();
        v.extend_from_slice(&length.to_le_bytes());
        v.extend_from_slice(&u32::try_from(frames.len()).unwrap().to_le_bytes());
        for (t, s) in frames {
            v.extend_from_slice(&t.to_le_bytes());
            v.push(*s);
        }
        v.extend_from_slice(tail);
        v
    }

    #[test]
    fn round_trip_is_byte_identical() {
        let bytes = build(1.5, &[(0.0, 0), (0.25, 6), (1.0, 15)], &[]);
        assert_eq!(bytes.len(), HEADER_LEN + 3 * KEYFRAME_LEN);
        let lip = Lip::parse(&bytes).unwrap();
        assert_eq!(lip.length, 1.5);
        assert_eq!(lip.keyframes.len(), 3);
        assert_eq!(
            lip.keyframes[1],
            LipKeyframe {
                time: 0.25,
                shape: 6
            }
        );
        assert!(lip.validate().is_empty());
        assert_eq!(lip.to_bytes().unwrap(), bytes);
        assert_eq!(lip.length_ms(), Some(1500));
        let h = lip.shape_histogram();
        assert_eq!((h[0], h[6], h[15], h[16]), (1, 1, 1, 0));
    }

    #[test]
    fn empty_file_and_trailing_bytes() {
        let bytes = build(0.0, &[], &[]);
        let lip = Lip::parse(&bytes).unwrap();
        assert_eq!(lip.validate(), vec![LipIssue::NoKeyframes]);
        assert_eq!(lip.to_bytes().unwrap(), bytes);
        let bytes = build(1.0, &[(0.5, 3)], &[9, 9, 9]);
        let lip = Lip::parse(&bytes).unwrap();
        assert_eq!(lip.trailing, vec![9, 9, 9]);
        assert_eq!(lip.validate(), vec![LipIssue::TrailingBytes(3)]);
        assert_eq!(lip.to_bytes().unwrap(), bytes);
    }

    #[test]
    fn oddities_are_data_not_errors() {
        let bytes = build(
            1.0,
            &[(0.5, 3), (0.25, 20), (f32::NAN, 1), (2.0, 255), (-1.0, 0)],
            &[],
        );
        let lip = Lip::parse(&bytes).unwrap();
        assert_eq!(
            lip.validate(),
            vec![
                LipIssue::UnknownShape {
                    index: 1,
                    shape: 20
                },
                LipIssue::OutOfOrder { index: 1 },
                LipIssue::BadTime { index: 2 },
                LipIssue::UnknownShape {
                    index: 3,
                    shape: 255
                },
                LipIssue::PastLength { index: 3 },
                LipIssue::BadTime { index: 4 },
            ]
        );
        assert_eq!(lip.shape_histogram()[16], 2);
        // A NaN survives the round trip and compares equal to itself.
        assert_eq!(lip.to_bytes().unwrap(), bytes);
        assert_eq!(Lip::parse(&lip.to_bytes().unwrap()).unwrap(), lip);
        let bad_len = Lip::parse(&build(f32::NAN, &[], &[])).unwrap();
        assert!(bad_len.validate().contains(&LipIssue::BadLength));
        assert_eq!(bad_len.length_ms(), None);
        assert_eq!(
            Lip::parse(&build(-1.0, &[], &[])).unwrap().length_ms(),
            None
        );
    }

    #[test]
    fn an_empty_file_is_no_lip_track_but_a_cut_header_is_an_error() {
        assert_eq!(Lip::parse(b""), Err(LipError::Empty));
        assert_eq!(Lip::parse_optional(b""), Ok(None));
        for len in 1..HEADER_LEN {
            let cut = &build(1.0, &[], &[])[..len];
            assert_eq!(
                Lip::parse_optional(cut),
                Err(LipError::TooShort { len: len as u64 }),
                "prefix {len}"
            );
        }
        let bytes = build(1.0, &[(0.0, 1), (1.0, 2)], &[]);
        assert_eq!(
            Lip::parse_optional(&bytes).unwrap(),
            Some(Lip::parse(&bytes).unwrap())
        );
    }

    #[test]
    fn rejects_malformed_headers() {
        assert_eq!(Lip::parse(b"LIP V1.0"), Err(LipError::TooShort { len: 8 }));
        let good = build(1.0, &[(0.0, 0)], &[]);
        let mut b = good.clone();
        b[0] = b'X';
        assert!(matches!(Lip::parse(&b), Err(LipError::BadSignature { .. })));
        let mut b = good.clone();
        b[4..8].copy_from_slice(b"V2.0");
        assert!(matches!(
            Lip::parse(&b),
            Err(LipError::UnsupportedVersion { .. })
        ));
        let mut b = good.clone();
        b[12..16].copy_from_slice(&2u32.to_le_bytes());
        assert!(matches!(
            Lip::parse(&b),
            Err(LipError::KeyframesOutOfRange { count: 2, .. })
        ));
        let mut b = good;
        b[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(matches!(
            Lip::parse(&b),
            Err(LipError::KeyframesOutOfRange { .. })
        ));
    }

    fn lip_of(length: f32, frames: &[(f32, u8)]) -> Lip {
        Lip::parse(&build(length, frames, &[])).unwrap()
    }

    #[test]
    fn admit_window_constants_match_the_research_values() {
        assert_eq!(f64::from(ADMIT_LAST_MIN), 0.999_989_986_419_677_7);
        assert_eq!(f64::from(ADMIT_LAST_MAX), 1.000_010_013_580_322_3);
    }

    #[test]
    fn admit_accepts_and_snaps_last_time() {
        let lip = lip_of(1.0, &[(0.0, 0), (0.5, 7), (1.0, 15)]);
        let a = lip.admit().unwrap();
        assert_eq!(a.length, 1.0);
        assert_eq!(a.times, vec![0.0, 0.5, 1.0]);
        assert_eq!(a.shapes, vec![0, 7, 15]);
        // Last time slightly off but inside the window is snapped.
        let lip = lip_of(2.0, &[(0.0, 1), (1.999_99, 2)]);
        assert_eq!(lip.admit().unwrap().times, vec![0.0, 2.0]);
        let lip = lip_of(2.0, &[(0.0, 1), (2.000_01, 2)]);
        assert_eq!(lip.admit().unwrap().times[1], 2.0);
        // A single key at zero is not at the end.
        assert_eq!(
            lip_of(1.0, &[(0.0, 1)]).admit(),
            Err(LipRejection::LastNotAtEnd)
        );
    }

    #[test]
    fn admit_rejects_late_first_key_and_bad_end() {
        assert_eq!(
            lip_of(1.0, &[(0.25, 1), (1.0, 2)]).admit(),
            Err(LipRejection::FirstNotAtStart)
        );
        assert_eq!(
            lip_of(1.0, &[(0.0, 1), (0.9, 2)]).admit(),
            Err(LipRejection::LastNotAtEnd)
        );
        assert_eq!(
            lip_of(1.0, &[(0.0, 1), (1.1, 2)]).admit(),
            Err(LipRejection::LastNotAtEnd)
        );
        assert_eq!(
            lip_of(1.0, &[(0.0, 1), (0.999_995, 2)])
                .admit()
                .map(|a| a.times[1]),
            Ok(1.0)
        );
    }

    #[test]
    fn admit_defensive_guards() {
        assert_eq!(lip_of(1.0, &[]).admit(), Err(LipRejection::NoKeyframes));
        assert_eq!(
            lip_of(0.0, &[(0.0, 1)]).admit(),
            Err(LipRejection::BadLength)
        );
        assert_eq!(
            lip_of(-1.0, &[(0.0, 1)]).admit(),
            Err(LipRejection::BadLength)
        );
        assert_eq!(
            lip_of(f32::NAN, &[(0.0, 1)]).admit(),
            Err(LipRejection::BadLength)
        );
        assert_eq!(
            lip_of(f32::INFINITY, &[(0.0, 1)]).admit(),
            Err(LipRejection::BadLength)
        );
        assert_eq!(
            lip_of(1.0, &[(0.0, 1), (f32::NAN, 2), (1.0, 3)]).admit(),
            Err(LipRejection::NonFiniteTime { index: 1 })
        );
        assert_eq!(
            lip_of(1.0, &[(0.0, 1), (f32::INFINITY, 2)]).admit(),
            Err(LipRejection::NonFiniteTime { index: 1 })
        );
    }

    #[test]
    fn admit_does_not_reject_other_oddities() {
        // Shape 16+, out-of-order interior times, interior times past D,
        // and trailing bytes are all accepted and kept raw.
        let bytes = build(
            1.0,
            &[(0.0, 255), (0.8, 16), (0.3, 3), (5.0, 4), (1.0, 15)],
            &[1, 2],
        );
        let a = Lip::parse(&bytes).unwrap().admit().unwrap();
        assert_eq!(a.shapes, vec![255, 16, 3, 4, 15]);
        assert_eq!(a.times, vec![0.0, 0.8, 0.3, 5.0, 1.0]);
    }

    #[test]
    fn truncation_at_every_length_never_panics() {
        let bytes = build(2.0, &[(0.0, 0), (0.5, 4), (1.0, 8)], &[1, 2]);
        for n in 0..bytes.len() {
            let r = Lip::parse(&bytes[..n]);
            if n < HEADER_LEN + 3 * KEYFRAME_LEN {
                assert!(r.is_err(), "length {n}");
            } else {
                let lip = r.unwrap();
                assert_eq!(lip.to_bytes().unwrap(), &bytes[..n]);
            }
        }
    }

    fn arb_lip() -> impl Strategy<Value = Lip> {
        (
            any::<u32>(),
            proptest::collection::vec((any::<u32>(), any::<u8>()), 0..20),
            proptest::collection::vec(any::<u8>(), 0..8),
        )
            .prop_map(|(len, frames, trailing)| Lip {
                length: f32::from_bits(len),
                keyframes: frames
                    .into_iter()
                    .map(|(t, shape)| LipKeyframe {
                        time: f32::from_bits(t),
                        shape,
                    })
                    .collect(),
                trailing,
            })
    }

    proptest! {
        #[test]
        fn parse_never_panics(data in proptest::collection::vec(any::<u8>(), 0..400)) {
            if let Ok(lip) = Lip::parse(&data) {
                let _ = lip.validate();
                if let Ok(a) = lip.admit() {
                    prop_assert_eq!(a.times.len(), a.shapes.len());
                    prop_assert_eq!(a.times.last().copied(), Some(a.length));
                }
                let _ = lip.length_ms();
                prop_assert_eq!(lip.to_bytes().unwrap(), data);
            }
        }

        #[test]
        fn write_parse_round_trip(lip in arb_lip()) {
            let bytes = lip.to_bytes().unwrap();
            let back = Lip::parse(&bytes).unwrap();
            prop_assert_eq!(&back, &lip);
            prop_assert_eq!(back.to_bytes().unwrap(), bytes);
        }

        #[test]
        fn mutated_valid_files_never_panic(
            lip in arb_lip(),
            flips in proptest::collection::vec((any::<usize>(), any::<u8>()), 0..6),
        ) {
            let mut bytes = lip.to_bytes().unwrap();
            for (at, v) in flips {
                let len = bytes.len();
                bytes[at % len] = v;
            }
            if let Ok(parsed) = Lip::parse(&bytes) {
                let _ = parsed.validate();
                let _ = parsed.admit();
                prop_assert_eq!(parsed.to_bytes().unwrap(), bytes);
            }
        }
    }
}
