// SPDX-License-Identifier: GPL-3.0-or-later

//! The mouths of the games' voices, worked out before Cotoroid is packaged (ADR-0071 amendment 2).
//!
//! `lipdemo bake` (`tooling/lip-tracks/demo`) makes the file from the voices of both games. It has the curves of the
//! mouth for each voice, or its pauses if it does not say its text, and is asked by what the voice's own file holds.
//! No sound, word or name is in it.
//!
//! - `CTMOUTH1`, then as little-endian `u32` the [`METHOD`], the count of voices and the count of blocks;
//! - the key of every voice (`u64`, rising) and the end of every block (`u32`, from the first);
//! - the blocks: [`BLOCK`] voices each, by zlib. A block has `u16` moments and `u16` pauses for each voice, then the
//!   pauses (`u32` from and to, in ms), then for each part of the mouth in turn the moments of all its voices: steps of
//!   [`STEPS`] from one moment to the next, a byte each.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use super::movement::Movement;
use super::{Heard, Said, Speech, head};
use crate::lip_style::Span;

/// The name of the file.
pub const FILE: &str = "mouths.bin";
/// Rises when the curves of a voice come out otherwise than before: a file of another method is not used.
pub const METHOD: u32 = 1;

const MAGIC: &[u8; 8] = b"CTMOUTH1";
const HEAD: usize = 20;
const BLOCK: usize = 64;
const PARTS: usize = 7;
/// Too little to be seen: mm, and a share for the last.
const STEPS: [f32; PARTS] = [0.35, 0.3, 0.5, 0.35, 0.8, 0.8, 0.1];
/// More than any file has.
const MOST: usize = 1 << 20;
const MOST_IN_BLOCK: u64 = 1 << 25;

/// What is known of a voice: seven curves, 60 moments a second, or without them its pauses.
pub type Row = (Vec<[f32; PARTS]>, Vec<Span>);

/// An open file of mouths. Only what is asked for is read.
#[derive(Debug)]
pub struct Mouths {
    file: Mutex<File>,
    keys: Vec<u64>,
    ends: Vec<u32>,
}

/// The key of a voice from the SHA-256 of its file, in hex.
#[must_use]
pub fn key(sha256: &str) -> Option<u64> {
    u64::from_str_radix(sha256.get(..16)?, 16).ok()
}

fn numbers<const SIZE: usize>(bytes: &[u8]) -> impl Iterator<Item = [u8; SIZE]> + '_ {
    bytes.as_chunks().0.iter().copied()
}

fn broken(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_owned())
}

impl Mouths {
    /// The file that came with the program, or else one in a folder above this asset cache, such as that of all caches.
    /// A broken one is as none.
    #[must_use]
    pub fn find(cache: &Path) -> Option<Self> {
        let program = std::env::current_exe().ok();
        let beside = program.as_deref().and_then(Path::parent);
        let mut folders = beside.into_iter().chain(cache.ancestors().skip(1).take(4));
        folders.find_map(|folder| Self::open(&folder.join(FILE)).ok())
    }

    /// # Errors
    ///
    /// If there is no such file, or it is not one of this [`METHOD`].
    pub fn open(file: &Path) -> io::Result<Self> {
        let mut file = File::open(file)?;
        let mut head = [0; HEAD];
        file.read_exact(&mut head)?;
        let mut parts = numbers(&head[8..]).map(u32::from_le_bytes);
        let mut part = || parts.next().unwrap_or_default() as usize;
        let (method, count, blocks) = (part(), part(), part());
        if &head[..8] != MAGIC || method != METHOD as usize {
            return Err(broken("no file of mouths, or of another method"));
        }
        if count > MOST || blocks != count.div_ceil(BLOCK) {
            return Err(broken("its size is wrong"));
        }
        let mut index = vec![0; 8 * count + 4 * blocks];
        file.read_exact(&mut index)?;
        let (keys, ends) = index.split_at(8 * count);
        let keys: Vec<u64> = numbers(keys).map(u64::from_le_bytes).collect();
        let ends: Vec<u32> = numbers(ends).map(u32::from_le_bytes).collect();
        if !keys.is_sorted() || !ends.is_sorted() {
            return Err(broken("its index is not in order"));
        }
        Ok(Self {
            file: Mutex::new(file),
            keys,
            ends,
        })
    }

    /// How many voices are known.
    #[must_use]
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    #[must_use]
    pub fn knows(&self, key: u64) -> bool {
        self.keys.binary_search(&key).is_ok()
    }

    /// What is known of a voice.
    #[must_use]
    pub fn row(&self, key: u64) -> Option<Row> {
        let at = self.keys.binary_search(&key).ok()?;
        let block = self.block(at / BLOCK).ok()?;
        let count = (self.keys.len() - at / BLOCK * BLOCK).min(BLOCK);
        read(&block, count, at % BLOCK)
    }

    fn block(&self, at: usize) -> io::Result<Vec<u8>> {
        let before = at.checked_sub(1).map_or(0, |before| self.ends[before]);
        let blocks = HEAD + 8 * self.keys.len() + 4 * self.ends.len();
        let mut packed = Vec::new();
        {
            let mut file = self.file.lock().unwrap_or_else(PoisonError::into_inner);
            file.seek(SeekFrom::Start(blocks as u64 + u64::from(before)))?;
            let size = u64::from(self.ends[at] - before);
            (&mut *file).take(size).read_to_end(&mut packed)?;
        }
        let mut bytes = Vec::new();
        flate2::read::ZlibDecoder::new(&packed[..])
            .take(MOST_IN_BLOCK)
            .read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    /// How a voice is said by these models, as `speech::listen` finds it. `None` when it is not known, or when it says
    /// its text and none of them has a mouth for it: then it has to be listened to.
    #[must_use]
    pub fn heard(&self, key: u64, models: &[Option<PathBuf>]) -> Option<Heard> {
        let (rows, pauses) = self.row(key)?;
        if rows.is_empty() {
            return Some(Heard { said: None, pauses });
        }
        let heads: Vec<_> = models.iter().map(|file| head(file.as_deref()?)).collect();
        heads.iter().any(Option::is_some).then(|| Heard {
            said: Some(Said {
                speech: Speech(Movement::from_rows(&rows)),
                heads,
            }),
            pauses: Vec::new(),
        })
    }
}

/// One voice of a block of `count`.
fn read(block: &[u8], count: usize, own: usize) -> Option<Row> {
    let (sizes, rest) = block.split_at_checked(4 * count)?;
    let mut sizes = numbers(sizes).map(|size: [u8; 4]| {
        let [a, b, c, d] = size;
        let size = |a, b| usize::from(u16::from_le_bytes([a, b]));
        (size(a, b), size(c, d))
    });
    let (mut moments, mut pauses) = ((0, 0, 0), (0, 0, 0));
    for (at, (moment, pause)) in sizes.by_ref().enumerate() {
        for (sum, size) in [(&mut moments, moment), (&mut pauses, pause)] {
            if at < own {
                sum.0 += size;
            } else if at == own {
                sum.1 = size;
            }
            sum.2 += size;
        }
    }
    let (all, curves) = rest.split_at_checked(8 * pauses.2)?;
    let pauses = numbers(all.get(8 * pauses.0..8 * (pauses.0 + pauses.1))?)
        .map(|span: [u8; 8]| {
            let [a, b, c, d, e, f, g, h] = span;
            let time = |ms| u32::from_le_bytes(ms) as f32 / 1000.0;
            (time([a, b, c, d]), time([e, f, g, h]))
        })
        .collect();
    let mut rows = vec![[0.0; PARTS]; moments.1];
    for (part, step) in STEPS.into_iter().enumerate() {
        let start = part * moments.2 + moments.0;
        let curve = curves.get(start..start + moments.1)?;
        let mut now = 0_i8;
        for (row, change) in rows.iter_mut().zip(curve) {
            now = now.wrapping_add_unsigned(*change);
            row[part] = f32::from(now) * step;
        }
    }
    Some((rows, pauses))
}

/// The bytes of a file of these voices, for `tooling/lip-tracks`.
///
/// # Errors
///
/// If a voice or the whole is too long.
#[doc(hidden)]
pub fn write(voices: &BTreeMap<u64, Row>) -> io::Result<Vec<u8>> {
    let size = |size: usize| u16::try_from(size).map_err(|_| broken("a voice is too long"));
    let count = |count: usize| u32::try_from(count).map_err(|_| broken("too much"));
    let rows: Vec<&Row> = voices.values().collect();
    let (mut ends, mut blocks) = (Vec::new(), Vec::new());
    for own in rows.chunks(BLOCK) {
        let mut block = Vec::new();
        for (curves, pauses) in own {
            block.extend(size(curves.len())?.to_le_bytes());
            block.extend(size(pauses.len())?.to_le_bytes());
        }
        for (from, to) in own.iter().flat_map(|(_, pauses)| pauses) {
            for time in [from, to] {
                block.extend(((time * 1000.0).round() as u32).to_le_bytes());
            }
        }
        for (part, step) in STEPS.into_iter().enumerate() {
            for (curves, _) in own {
                let mut before = 0_i8;
                for moment in curves {
                    let now = (moment[part] / step).round().clamp(-128.0, 127.0) as i8;
                    block.push(now.wrapping_sub(before).cast_unsigned());
                    before = now;
                }
            }
        }
        let mut packed = flate2::write::ZlibEncoder::new(&mut blocks, flate2::Compression::best());
        packed.write_all(&block)?;
        packed.finish()?;
        ends.push(count(blocks.len())?);
    }
    let mut bytes = MAGIC.to_vec();
    for number in [METHOD, count(voices.len())?, count(ends.len())?] {
        bytes.extend(number.to_le_bytes());
    }
    bytes.extend(voices.keys().flat_map(|key| key.to_le_bytes()));
    bytes.extend(ends.iter().flat_map(|end| end.to_le_bytes()));
    bytes.extend(blocks);
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn voices() -> BTreeMap<u64, Row> {
        (0..150_u16)
            .map(|voice| {
                let row = |at: u16| {
                    let turn = f32::from(at) * 0.1 + f32::from(voice);
                    let mut row = [turn.sin(); PARTS];
                    row[1] = 6.0 * turn.cos();
                    row[2] = -12.0 * turn.sin().abs();
                    row
                };
                let own = if voice % 7 == 0 {
                    (Vec::new(), vec![(0.25, 1.5), (f32::from(voice), 200.0)])
                } else {
                    ((0..voice * 3).map(row).collect(), Vec::new())
                };
                (u64::from(voice) << 40 | 5, own)
            })
            .collect()
    }

    fn opened(bytes: &[u8]) -> (tempfile::TempDir, io::Result<Mouths>) {
        let folder = tempfile::tempdir().expect("a folder");
        let file = folder.path().join(FILE);
        std::fs::write(&file, bytes).expect("a file");
        let own = Mouths::open(&file);
        (folder, own)
    }

    #[test]
    fn every_voice_is_read_as_it_was_but_for_what_cannot_be_seen() {
        let voices = voices();
        let bytes = write(&voices).expect("bytes");
        let (_folder, own) = opened(&bytes);
        let own = own.expect("a file of mouths");
        assert_eq!(own.len(), voices.len());
        for (key, (rows, pauses)) in &voices {
            let (read, rests) = own.row(*key).expect("a voice");
            assert_eq!((read.len(), &rests), (rows.len(), pauses));
            for (one, two) in read.iter().zip(rows) {
                for part in 0..PARTS {
                    assert!((one[part] - two[part]).abs() <= 0.51 * STEPS[part]);
                }
            }
        }
        assert!(own.row(6).is_none() && !own.knows(6) && own.knows(5));
        assert!(
            own.heard(1 << 40 | 5, &[None]).is_none(),
            "nobody to say it"
        );
        assert_eq!(own.heard(5, &[]).expect("known").pauses.len(), 2);
    }

    #[test]
    fn a_file_of_another_method_is_not_used() {
        let mut bytes = write(&voices()).expect("bytes");
        bytes[8] += 1;
        assert!(opened(&bytes).1.is_err());
        assert!(opened(b"CTMOUTH1").1.is_err());
    }

    #[test]
    fn a_voice_is_known_by_the_start_of_its_digest() {
        assert_eq!(key("00000000000000ff11"), Some(255));
        assert_eq!(key("ff"), None);
        assert_eq!(key("zz000000000000ff11"), None);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]
        #[test]
        fn a_broken_file_never_panics(at in 0_usize..4000, value: u8, cut in 0_usize..6000) {
            let mut bytes = write(&voices()).expect("bytes");
            let at = at % bytes.len();
            bytes[at] = value;
            bytes.truncate(bytes.len().saturating_sub(cut));
            if let (_folder, Ok(own)) = opened(&bytes) {
                for key in own.keys.clone() {
                    _ = own.row(key);
                }
            }
        }

        #[test]
        fn a_broken_block_never_panics(block in prop::collection::vec(any::<u8>(), 0..600), own in 0_usize..64) {
            _ = read(&block, 64, own);
        }
    }
}
