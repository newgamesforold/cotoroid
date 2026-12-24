// SPDX-License-Identifier: GPL-3.0-or-later

//! LTR V1.0 letter-probability tables and the random-name generator.
//!
//! An LTR file drives the character-creation name dice: a Markov chain over
//! letter triples. Layout (little-endian): the 8-byte header `LTR V1.0`, a
//! `u8` letter count (26 for KotOR, 28 in NWN, where `'` and `-` follow
//! `a..z`), then
//!
//! 1. one *set* for single letters,
//! 2. `n` sets for double letters (indexed by the previous letter),
//! 3. `n * n` sets for triple letters (indexed by the previous two letters),
//!
//! where a set is three runs of `n` `f32`: `start`, `mid`, `end`. Every run is
//! a cumulative distribution over the letters: the next letter is the first
//! index whose value exceeds a uniform draw in `[0, 1)`.
//!
//! Written from the public format notes; no reference-engine code is ported.
//! The generator is deterministic: the caller supplies the seed, and a small
//! inline `splitmix64` is the only source of randomness.

use crate::le::Reader;

/// The 8 header bytes.
pub const MAGIC: [u8; 8] = *b"LTR V1.0";
/// Letter count of the KotOR files.
pub const LETTERS_KOTOR: usize = 26;
/// Letter count of the NWN files (adds `'` and `-`).
pub const LETTERS_NWN: usize = 28;
/// Largest value accepted in a table (cumulative values are at most 1.0;
/// a little slack covers float rounding).
pub const MAX_PROBABILITY: f32 = 1.001;
/// Attempts the generator makes before settling for a partial name.
pub const MAX_ATTEMPTS: usize = 32;

/// Errors from reading an LTR.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum LtrError {
    /// The input is shorter than the 9-byte header plus letter count.
    #[error("LTR: input too short for the header ({len} bytes)")]
    TooShort {
        /// Input length in bytes.
        len: u64,
    },
    /// The magic is not `LTR V1.0`.
    #[error("LTR: bad header {found:?}")]
    BadHeader {
        /// The first eight bytes.
        found: [u8; 8],
    },
    /// The letter count is neither 26 nor 28.
    #[error("LTR: unsupported letter count {count}")]
    UnsupportedLetterCount {
        /// The stored count.
        count: u8,
    },
    /// A table ends before its data does.
    #[error("LTR: tables truncated ({len} bytes, {needed} needed)")]
    Truncated {
        /// Input length in bytes.
        len: u64,
        /// Bytes the declared letter count requires.
        needed: u64,
    },
    /// A probability is NaN, infinite, negative or above [`MAX_PROBABILITY`].
    #[error("LTR: invalid probability {value} at byte {offset}")]
    BadProbability {
        /// The offending value.
        value: f32,
        /// Byte offset in the input.
        offset: u64,
    },
}

/// The three cumulative distributions of one context.
#[derive(Debug, Clone, PartialEq)]
pub struct LetterSet {
    /// For the first letter(s) of a name.
    pub start: Vec<f32>,
    /// For letters inside a name.
    pub mid: Vec<f32>,
    /// For the last letter of a name.
    pub end: Vec<f32>,
}

/// A parsed LTR file.
#[derive(Debug, Clone, PartialEq)]
pub struct Ltr {
    letter_count: usize,
    single: LetterSet,
    /// Indexed by the previous letter.
    double: Vec<LetterSet>,
    /// Indexed by `previous2 * letter_count + previous`.
    triple: Vec<LetterSet>,
}

/// Bytes the tables of `n` letters take after the header and count.
fn table_len(n: u64) -> u64 {
    // (1 + n + n*n) sets of 3n floats of 4 bytes.
    (1 + n + n * n) * 3 * n * 4
}

/// Reads one set. `base` is the byte offset of the set in the input (for
/// error reports); the caller has checked that enough bytes remain.
fn read_set(r: &mut Reader<'_>, n: usize, base: usize, len: u64) -> Result<LetterSet, LtrError> {
    let mut run = |idx: usize| -> Result<Vec<f32>, LtrError> {
        let mut v = Vec::with_capacity(n);
        for i in 0..n {
            let offset = base + (idx * n + i) * 4;
            let bytes = r.array::<4>().ok_or(LtrError::Truncated {
                len,
                needed: offset as u64 + 4,
            })?;
            let value = f32::from_le_bytes(bytes);
            if !value.is_finite() || !(0.0..=MAX_PROBABILITY).contains(&value) {
                return Err(LtrError::BadProbability {
                    value,
                    offset: offset as u64,
                });
            }
            v.push(value);
        }
        Ok(v)
    };
    Ok(LetterSet {
        start: run(0)?,
        mid: run(1)?,
        end: run(2)?,
    })
}

impl Ltr {
    /// Parses an LTR V1.0 file. Trailing bytes after the tables are ignored.
    pub fn parse(data: &[u8]) -> Result<Self, LtrError> {
        let len = data.len() as u64;
        if data.len() < 9 {
            return Err(LtrError::TooShort { len });
        }
        let mut found = [0u8; 8];
        found.copy_from_slice(&data[..8]);
        if found != MAGIC {
            return Err(LtrError::BadHeader { found });
        }
        let count = data[8];
        let n = match usize::from(count) {
            LETTERS_KOTOR => LETTERS_KOTOR,
            LETTERS_NWN => LETTERS_NWN,
            _ => return Err(LtrError::UnsupportedLetterCount { count }),
        };
        let needed = 9 + table_len(n as u64);
        if len < needed {
            return Err(LtrError::Truncated { len, needed });
        }
        let mut r = Reader::at(data, 9);
        let set_base = |k: usize| 9 + k * 3 * n * 4;
        let single = read_set(&mut r, n, set_base(0), len)?;
        let mut double = Vec::with_capacity(n);
        for i in 0..n {
            double.push(read_set(&mut r, n, set_base(1 + i), len)?);
        }
        let mut triple = Vec::with_capacity(n * n);
        for i in 0..n * n {
            triple.push(read_set(&mut r, n, set_base(1 + n + i), len)?);
        }
        Ok(Self {
            letter_count: n,
            single,
            double,
            triple,
        })
    }

    /// The file bytes of this table (used by tests and tools).
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&MAGIC);
        out.push(self.letter_count as u8);
        let mut put = |s: &LetterSet| {
            for run in [&s.start, &s.mid, &s.end] {
                for v in run {
                    out.extend_from_slice(&v.to_le_bytes());
                }
            }
        };
        put(&self.single);
        self.double.iter().for_each(&mut put);
        self.triple.iter().for_each(&mut put);
        out
    }

    /// 26 or 28.
    #[must_use]
    pub fn letter_count(&self) -> usize {
        self.letter_count
    }

    /// The single-letter set.
    #[must_use]
    pub fn single(&self) -> &LetterSet {
        &self.single
    }

    /// The set for the letter `prev`, if in range.
    #[must_use]
    pub fn double(&self, prev: usize) -> Option<&LetterSet> {
        self.double.get(prev)
    }

    /// The set for the pair `(prev2, prev)`, if in range.
    #[must_use]
    pub fn triple(&self, prev2: usize, prev: usize) -> Option<&LetterSet> {
        if prev2 >= self.letter_count || prev >= self.letter_count {
            return None;
        }
        self.triple.get(prev2 * self.letter_count + prev)
    }

    /// The character of letter index `i` (`a..z`, then `'` and `-`).
    #[must_use]
    pub fn letter(&self, i: usize) -> Option<char> {
        if i >= self.letter_count {
            return None;
        }
        Some(match i {
            0..=25 => char::from(b'a' + i as u8),
            26 => '\'',
            _ => '-',
        })
    }

    /// A table from the given sets, for tests and synthetic content. Each run
    /// must hold `letter_count` values, `double` that many sets and `triple`
    /// its square, or `None` is returned. Values are not range-checked.
    #[must_use]
    pub fn from_parts(
        letter_count: usize,
        single: LetterSet,
        double: Vec<LetterSet>,
        triple: Vec<LetterSet>,
    ) -> Option<Self> {
        let n = letter_count;
        let ok = |s: &LetterSet| s.start.len() == n && s.mid.len() == n && s.end.len() == n;
        if (n != LETTERS_KOTOR && n != LETTERS_NWN)
            || !ok(&single)
            || double.len() != n
            || triple.len() != n * n
            || !double.iter().all(ok)
            || !triple.iter().all(ok)
        {
            return None;
        }
        Some(Self {
            letter_count: n,
            single,
            double,
            triple,
        })
    }
}

/// `splitmix64`: a tiny seeded generator, fixed so names stay stable.
struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `[0, 1)` with 24 bits of resolution.
    fn unit(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }

    /// Uniform in `lo..=hi` (`lo <= hi`).
    fn range(&mut self, lo: usize, hi: usize) -> usize {
        lo + (self.next_u64() % (hi - lo + 1) as u64) as usize
    }
}

/// The first index whose cumulative value exceeds `p`.
fn pick(run: &[f32], p: f32) -> Option<usize> {
    run.iter().position(|&v| v > p)
}

/// Draws one name attempt of `len` letters. Returns the letters drawn so far
/// and whether the attempt completed.
fn attempt(ltr: &Ltr, rng: &mut Rng, len: usize) -> (Vec<usize>, bool) {
    let mut out: Vec<usize> = Vec::with_capacity(len);
    for k in 0..len {
        let last = k + 1 == len;
        let p = rng.unit();
        let next = match k {
            0 => pick(
                if last {
                    &ltr.single.end
                } else {
                    &ltr.single.start
                },
                p,
            ),
            1 => ltr
                .double(out[0])
                .and_then(|s| pick(if last { &s.end } else { &s.start }, p)),
            _ => ltr.triple(out[k - 2], out[k - 1]).and_then(|s| {
                let run = if last {
                    &s.end
                } else if k == 2 {
                    &s.start
                } else {
                    &s.mid
                };
                pick(run, p)
            }),
        };
        match next {
            Some(i) => out.push(i),
            None => return (out, false),
        }
        if k == 0 && out[0] >= LETTERS_KOTOR {
            // A name does not start with an apostrophe or a hyphen.
            return (Vec::new(), false);
        }
    }
    (out, true)
}

fn render(ltr: &Ltr, letters: &[usize]) -> String {
    let mut s: String = letters.iter().filter_map(|&i| ltr.letter(i)).collect();
    if let Some(first) = s.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    s
}

/// A random name of at most `max_len` characters, capitalised, determined by
/// `seed`. Returns an empty string when `max_len` is 0 or the tables cannot
/// start a name (for example all zeros). Never panics and always terminates
/// after at most [`MAX_ATTEMPTS`] attempts.
///
/// The length is drawn from `min(4, max_len)..=max_len`; the first letter
/// comes from the single-letter start run, the second from the double start
/// run, the third from the triple start run, the middle ones from the triple
/// mid runs and the last from the end run. A dead end retries; when every
/// attempt fails the longest partial name is returned.
#[must_use]
pub fn generate(ltr: &Ltr, seed: u64, max_len: usize) -> String {
    if max_len == 0 {
        return String::new();
    }
    let mut rng = Rng(seed);
    let lo = max_len.min(4);
    let mut best: Vec<usize> = Vec::new();
    for _ in 0..MAX_ATTEMPTS {
        let len = rng.range(lo, max_len);
        let (letters, done) = attempt(ltr, &mut rng, len);
        if done {
            return render(ltr, &letters);
        }
        if letters.len() > best.len() {
            best = letters;
        }
    }
    render(ltr, &best)
}
