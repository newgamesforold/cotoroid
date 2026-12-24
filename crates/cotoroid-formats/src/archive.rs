// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared plumbing of the archive readers: [`KEY`](crate::key),
//! [`BIF`](crate::bif), [`ERF`](crate::erf) and [`RIM`](crate::rim).
//!
//! Every archive reader works the same way:
//!
//! 1. **Parse the index only.** The header and the tables are read from a
//!    byte slice or from any `Read + Seek` (a file, a `Cursor`); resource data
//!    is never loaded while indexing.
//! 2. **Validate before allocating.** Entry counts are checked against
//!    [`MAX_ENTRIES`] and against the input length (`offset + count * entry
//!    size <= len`, computed in `u64`) before any `Vec` is sized from them, so
//!    a hostile header cannot make the reader allocate more than the input is
//!    long. Every resource extent (`offset + size`) is checked against the
//!    input length when the index is built.
//! 3. **Fetch single resources on demand** by `offset + size`, from a slice or
//!    from a `Read + Seek`, without touching the rest of the file.
//!
//! The error type is shared: [`ArchiveError`].

use std::borrow::Cow;
use std::io::{Read, Seek, SeekFrom};

/// Most entries any archive table may declare. KEY resource ids address a
/// resource inside a BIF with 20 bits, so no real archive comes close.
pub const MAX_ENTRIES: usize = 1 << 20;

/// Errors from reading or writing an archive.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ArchiveError {
    /// The input is shorter than the fixed header.
    #[error("{format}: input too short for the header ({len} bytes)")]
    TooShort {
        /// Format name (`KEY`, `BIF`, `ERF`, `RIM`).
        format: &'static str,
        /// Input length in bytes.
        len: u64,
    },
    /// The 4-byte signature is not one this format uses.
    #[error("{format}: bad signature {found:?}")]
    BadSignature {
        /// Format name.
        format: &'static str,
        /// The first four bytes of the input.
        found: [u8; 4],
    },
    /// The 4-byte version tag is not supported.
    #[error("{format}: unsupported version {found:?}")]
    UnsupportedVersion {
        /// Format name.
        format: &'static str,
        /// Bytes 4..8 of the input.
        found: [u8; 4],
    },
    /// A table or region extends beyond the end of the input.
    #[error(
        "{format}: {what} (offset {offset}, length {len}) extends beyond the end of the input ({input_len} bytes)"
    )]
    OutOfRange {
        /// Format name.
        format: &'static str,
        /// Which table or region.
        what: &'static str,
        /// Declared offset.
        offset: u64,
        /// Declared length in bytes.
        len: u64,
        /// Input length in bytes.
        input_len: u64,
    },
    /// A table declares more entries than the reader accepts.
    #[error("{format}: {what} declares {count} entries; the limit is {max}")]
    TooManyEntries {
        /// Format name.
        format: &'static str,
        /// Which table.
        what: &'static str,
        /// Declared count.
        count: u64,
        /// The limit.
        max: u64,
    },
    /// A resource's data extent lies outside the input.
    #[error(
        "{format}: entry {index} (offset {offset}, size {size}) extends beyond the end of the input ({input_len} bytes)"
    )]
    EntryOutOfRange {
        /// Format name.
        format: &'static str,
        /// Entry index in table order.
        index: u32,
        /// Declared data offset.
        offset: u32,
        /// Declared data size.
        size: u32,
        /// Input length in bytes.
        input_len: u64,
    },
    /// The file is internally inconsistent in some other way.
    #[error("{format}: malformed: {reason}")]
    Malformed {
        /// Format name.
        format: &'static str,
        /// What is wrong.
        reason: &'static str,
    },
    /// An entry index passed to a reader is not smaller than the entry count.
    #[error("entry {index} requested but the archive has {count} entries")]
    NoSuchEntry {
        /// Requested index.
        index: usize,
        /// Number of entries.
        count: usize,
    },
    /// The underlying reader failed (including a premature end of file).
    #[error("I/O error: {message}")]
    Io {
        /// Error kind.
        kind: std::io::ErrorKind,
        /// Error text.
        message: String,
    },
    /// The model does not fit the format's 32-bit fields (writer).
    #[error("{format}: model too large: {what}")]
    TooLarge {
        /// Format name.
        format: &'static str,
        /// Which quantity overflowed.
        what: &'static str,
    },
    /// A string cannot be written (writer).
    #[error("{what} cannot be written: {reason}")]
    Unwritable {
        /// Which string.
        what: &'static str,
        /// Why.
        reason: &'static str,
    },
}

impl From<std::io::Error> for ArchiveError {
    fn from(e: std::io::Error) -> Self {
        Self::Io {
            kind: e.kind(),
            message: e.to_string(),
        }
    }
}

/// Where table bytes come from: a slice (borrowed, no copy) or a seekable
/// reader (only the requested range is read).
pub(crate) trait Source {
    /// Total length of the input.
    fn len(&self) -> u64;

    /// `len` bytes at `offset`. A zero-length request always succeeds.
    fn region(
        &mut self,
        format: &'static str,
        what: &'static str,
        offset: u64,
        len: u64,
    ) -> Result<Cow<'_, [u8]>, ArchiveError>;
}

fn check_region(
    format: &'static str,
    what: &'static str,
    offset: u64,
    len: u64,
    input_len: u64,
) -> Result<(), ArchiveError> {
    if len == 0 {
        return Ok(());
    }
    match offset.checked_add(len) {
        Some(end) if end <= input_len => Ok(()),
        _ => Err(ArchiveError::OutOfRange {
            format,
            what,
            offset,
            len,
            input_len,
        }),
    }
}

pub(crate) struct SliceSource<'a>(pub(crate) &'a [u8]);

impl Source for SliceSource<'_> {
    fn len(&self) -> u64 {
        u64::try_from(self.0.len()).unwrap_or(u64::MAX)
    }

    fn region(
        &mut self,
        format: &'static str,
        what: &'static str,
        offset: u64,
        len: u64,
    ) -> Result<Cow<'_, [u8]>, ArchiveError> {
        check_region(format, what, offset, len, self.len())?;
        if len == 0 {
            return Ok(Cow::Borrowed(&[]));
        }
        // In range: both fit in usize because they are <= the slice length.
        let start = usize::try_from(offset).unwrap_or(usize::MAX);
        let size = usize::try_from(len).unwrap_or(usize::MAX);
        self.0
            .get(start..)
            .and_then(|s| s.get(..size))
            .map(Cow::Borrowed)
            .ok_or(ArchiveError::OutOfRange {
                format,
                what,
                offset,
                len,
                input_len: self.len(),
            })
    }
}

pub(crate) struct StreamSource<'r, R> {
    reader: &'r mut R,
    len: u64,
}

impl<'r, R: Read + Seek> StreamSource<'r, R> {
    pub(crate) fn new(reader: &'r mut R) -> Result<Self, ArchiveError> {
        let len = reader.seek(SeekFrom::End(0))?;
        Ok(Self { reader, len })
    }
}

impl<R: Read + Seek> Source for StreamSource<'_, R> {
    fn len(&self) -> u64 {
        self.len
    }

    fn region(
        &mut self,
        format: &'static str,
        what: &'static str,
        offset: u64,
        len: u64,
    ) -> Result<Cow<'_, [u8]>, ArchiveError> {
        check_region(format, what, offset, len, self.len)?;
        if len == 0 {
            return Ok(Cow::Borrowed(&[]));
        }
        // `len` is at most the input length, which a real reader has.
        let buf = read_at(self.reader, offset, len)?;
        Ok(Cow::Owned(buf))
    }
}

/// Read exactly `len` bytes at `offset`. Allocation grows with the bytes
/// actually read, so a lying `len` on a short input cannot over-allocate.
pub(crate) fn read_at<R: Read + Seek>(
    reader: &mut R,
    offset: u64,
    len: u64,
) -> Result<Vec<u8>, ArchiveError> {
    reader.seek(SeekFrom::Start(offset))?;
    let mut buf = Vec::new();
    let got = reader.by_ref().take(len).read_to_end(&mut buf)?;
    if u64::try_from(got).ok() != Some(len) {
        return Err(ArchiveError::Io {
            kind: std::io::ErrorKind::UnexpectedEof,
            message: "unexpected end of input".to_string(),
        });
    }
    Ok(buf)
}

/// Check a table's declared count and extent before allocating anything.
pub(crate) fn check_table(
    format: &'static str,
    what: &'static str,
    count: u32,
    entry_size: u64,
    offset: u32,
    input_len: u64,
    max: usize,
) -> Result<usize, ArchiveError> {
    let n = usize::try_from(count).unwrap_or(usize::MAX);
    if n > max {
        return Err(ArchiveError::TooManyEntries {
            format,
            what,
            count: u64::from(count),
            max: u64::try_from(max).unwrap_or(u64::MAX),
        });
    }
    check_region(
        format,
        what,
        u64::from(offset),
        u64::from(count) * entry_size,
        input_len,
    )?;
    Ok(n)
}

/// Check that a resource extent lies inside the input.
pub(crate) fn check_extent(
    format: &'static str,
    index: usize,
    offset: u32,
    size: u32,
    input_len: u64,
) -> Result<(), ArchiveError> {
    if u64::from(offset) + u64::from(size) > input_len {
        return Err(ArchiveError::EntryOutOfRange {
            format,
            index: u32::try_from(index).unwrap_or(u32::MAX),
            offset,
            size,
            input_len,
        });
    }
    Ok(())
}

/// Borrow a resource's bytes out of the whole archive file.
pub(crate) fn slice_extent<'a>(
    format: &'static str,
    index: usize,
    data: &'a [u8],
    offset: u32,
    size: u32,
) -> Result<&'a [u8], ArchiveError> {
    let input_len = u64::try_from(data.len()).unwrap_or(u64::MAX);
    check_extent(format, index, offset, size, input_len)?;
    let start = usize::try_from(offset).unwrap_or(usize::MAX);
    let len = usize::try_from(size).unwrap_or(usize::MAX);
    data.get(start..)
        .and_then(|s| s.get(..len))
        .ok_or(ArchiveError::EntryOutOfRange {
            format,
            index: u32::try_from(index).unwrap_or(u32::MAX),
            offset,
            size,
            input_len,
        })
}

/// Read a resource's bytes from a seekable reader.
pub(crate) fn read_extent<R: Read + Seek>(
    reader: &mut R,
    offset: u32,
    size: u32,
) -> Result<Vec<u8>, ArchiveError> {
    read_at(reader, u64::from(offset), u64::from(size))
}

/// Little-endian `u32` at `at`. The caller has checked the bounds.
pub(crate) fn le32(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4)
        .and_then(|s| <[u8; 4]>::try_from(s).ok())
        .map_or(0, u32::from_le_bytes)
}

/// Little-endian `u16` at `at`. The caller has checked the bounds.
pub(crate) fn le16(b: &[u8], at: usize) -> u16 {
    b.get(at..at + 2)
        .and_then(|s| <[u8; 2]>::try_from(s).ok())
        .map_or(0, u16::from_le_bytes)
}

/// `usize` -> `u32` for writers.
pub(crate) fn to_u32(
    value: usize,
    format: &'static str,
    what: &'static str,
) -> Result<u32, ArchiveError> {
    u32::try_from(value).map_err(|_| ArchiveError::TooLarge { format, what })
}

/// Check signature (first four bytes, one of `signatures`) and version (next
/// four). Returns the signature.
pub(crate) fn check_magic(
    format: &'static str,
    data: &[u8],
    signatures: &[&[u8; 4]],
    version: &[u8; 4],
) -> Result<[u8; 4], ArchiveError> {
    let mut sig = [0u8; 4];
    sig.copy_from_slice(data.get(..4).unwrap_or(&[0; 4]));
    let mut ver = [0u8; 4];
    ver.copy_from_slice(data.get(4..8).unwrap_or(&[0; 4]));
    if !signatures.iter().any(|s| **s == sig) {
        return Err(ArchiveError::BadSignature { format, found: sig });
    }
    if &ver != version {
        return Err(ArchiveError::UnsupportedVersion { format, found: ver });
    }
    Ok(sig)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn slice_and_stream_regions_agree() {
        let data: Vec<u8> = (0..32).collect();
        let mut s = SliceSource(&data);
        assert_eq!(&*s.region("T", "x", 4, 3).unwrap(), &[4, 5, 6]);
        let mut c = Cursor::new(data.clone());
        let mut st = StreamSource::new(&mut c).unwrap();
        assert_eq!(st.len(), 32);
        assert_eq!(&*st.region("T", "x", 4, 3).unwrap(), &[4, 5, 6]);
        assert!(st.region("T", "x", 30, 3).is_err());
        assert!(st.region("T", "x", u64::MAX, 2).is_err());
        // Zero-length requests are always fine.
        assert!(st.region("T", "x", 1000, 0).unwrap().is_empty());
    }

    #[test]
    fn check_table_bounds_before_allocation() {
        assert!(check_table("T", "t", 3, 8, 4, 28, 10).is_ok());
        assert!(matches!(
            check_table("T", "t", 3, 8, 5, 28, 10),
            Err(ArchiveError::OutOfRange { .. })
        ));
        assert!(matches!(
            check_table("T", "t", 11, 8, 0, 1 << 40, 10),
            Err(ArchiveError::TooManyEntries { .. })
        ));
        // u32::MAX * 24 does not overflow u64.
        assert!(check_table("T", "t", u32::MAX, 24, u32::MAX, 1 << 32, usize::MAX).is_err());
    }

    #[test]
    fn extents() {
        let data = [0u8, 1, 2, 3, 4];
        assert_eq!(slice_extent("T", 0, &data, 1, 3).unwrap(), &[1, 2, 3]);
        assert!(slice_extent("T", 0, &data, 3, 3).is_err());
        assert!(slice_extent("T", 0, &data, u32::MAX, u32::MAX).is_err());
        let mut c = Cursor::new(data.to_vec());
        assert_eq!(read_extent(&mut c, 2, 2).unwrap(), vec![2, 3]);
        assert!(matches!(
            read_extent(&mut c, 4, 5),
            Err(ArchiveError::Io { .. })
        ));
    }
}
