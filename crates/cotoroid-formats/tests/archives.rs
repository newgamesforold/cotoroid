// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Hand-assembled KEY, BIF, ERF and RIM files. The builders below lay the
//! bytes out from the format description with explicit offsets and share no
//! code with the crate's writers.

use std::io::Cursor;

use cotoroid_formats::archive::ArchiveError;
use cotoroid_formats::bif::{Bif, BifIndex};
use cotoroid_formats::erf::{Erf, ErfIndex, ErfKind};
use cotoroid_formats::key::{KeyEntry, KeyFile};
use cotoroid_formats::resref::ResRef16;
use cotoroid_formats::rim::{Rim, RimIndex};

fn u32le(v: u32) -> [u8; 4] {
    v.to_le_bytes()
}

fn u16le(v: u16) -> [u8; 2] {
    v.to_le_bytes()
}

/// A 16-byte NUL-padded slot, verbatim (no case folding).
fn slot(name: &[u8]) -> [u8; 16] {
    let mut s = [0u8; 16];
    s[..name.len()].copy_from_slice(name);
    s
}

fn rr(name: &str) -> ResRef16 {
    ResRef16::new(name).unwrap()
}

// ---- KEY -------------------------------------------------------------------

/// Two BIFs, four keys: an uppercase name, a duplicate, a 16-byte name and a
/// key pointing at a BIF that does not exist.
fn key_bytes() -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(b"KEY V1  ");
    b.extend_from_slice(&u32le(2)); // BIF count
    b.extend_from_slice(&u32le(4)); // key count
    b.extend_from_slice(&u32le(64)); // file table offset
    b.extend_from_slice(&u32le(110)); // key table offset
    b.extend_from_slice(&u32le(103)); // build year
    b.extend_from_slice(&u32le(250)); // build day
    b.extend_from_slice(&[0xEE; 32]); // reserved: any content
    assert_eq!(b.len(), 64);
    // File table: size, name offset, name length (with NUL), drives.
    b.extend_from_slice(&u32le(1000));
    b.extend_from_slice(&u32le(88));
    b.extend_from_slice(&u16le(11));
    b.extend_from_slice(&u16le(1));
    b.extend_from_slice(&u32le(2000));
    b.extend_from_slice(&u32le(99));
    b.extend_from_slice(&u16le(11));
    b.extend_from_slice(&u16le(0));
    assert_eq!(b.len(), 88);
    b.extend_from_slice(b"data\\a.bif\0");
    b.extend_from_slice(b"data\\b.bif\0");
    assert_eq!(b.len(), 110);
    for (name, ty, id) in [
        (&b"N_DarthBandon"[..], 2027u16, 0x0000_0000u32),
        (b"dup", 2017, 0x0000_0001),
        (b"DUP", 2017, 0x0010_0002), // same name after folding, other BIF
        (b"ABCDEFGHIJKLMNOP", 3, 0x0010_0003),
    ] {
        b.extend_from_slice(&slot(name));
        b.extend_from_slice(&u16le(ty));
        b.extend_from_slice(&u32le(id));
    }
    b.extend_from_slice(&slot(b"ghost"));
    b.extend_from_slice(&u16le(2017));
    b.extend_from_slice(&u32le(0x0050_0000));
    // The header said four keys; fix it to five.
    b[12..16].copy_from_slice(&u32le(5));
    b
}

#[test]
fn key_hand_built() {
    let k = KeyFile::parse(&key_bytes()).unwrap();
    assert_eq!((k.build_year, k.build_day), (103, 250));
    assert_eq!(k.bifs.len(), 2);
    assert_eq!(k.bifs[0].name, "data\\a.bif");
    assert_eq!(k.bifs[0].file_size, 1000);
    assert_eq!(k.bifs[0].drives, 1);
    assert_eq!(k.bifs[1].normalized_name(), "data/b.bif");
    assert_eq!(k.resources.len(), 5);
    // Uppercase names are lowercased at load.
    assert_eq!(k.resources[0].resref.as_bytes(), b"n_darthbandon");
    assert_eq!(k.resources[0].res_type, 2027);
    // Duplicates are preserved in file order and fold together.
    assert_eq!(k.resources[1].resref, k.resources[2].resref);
    assert_eq!(k.find_all(rr("Dup"), 2017).collect::<Vec<_>>(), vec![1, 2]);
    assert_eq!(k.resources[2].bif_index(), 1);
    assert_eq!(k.resources[2].resource_index(), 2);
    // A name of exactly 16 bytes has no terminator.
    assert_eq!(k.resources[3].resref.as_bytes(), b"abcdefghijklmnop");
    // A dangling BIF index is kept, not rejected.
    assert_eq!(k.resources[4].bif_index(), 5);
    assert_eq!(k.dangling_entries(), 1);
}

#[test]
fn key_writer_matches_hand_layout_for_the_modelled_fields() {
    let k = KeyFile::parse(&key_bytes()).unwrap();
    let again = KeyFile::parse(&k.to_bytes().unwrap()).unwrap();
    assert_eq!(k, again);
}

#[test]
fn key_empty() {
    let mut b = Vec::new();
    b.extend_from_slice(b"KEY V1  ");
    b.extend_from_slice(&[0; 8]);
    b.extend_from_slice(&u32le(64));
    b.extend_from_slice(&u32le(64));
    b.extend_from_slice(&[0; 40]);
    let k = KeyFile::parse(&b).unwrap();
    assert!(k.bifs.is_empty() && k.resources.is_empty());
}

#[test]
fn key_rejects_malformed() {
    let good = key_bytes();
    assert!(matches!(
        KeyFile::parse(&good[..63]),
        Err(ArchiveError::TooShort { .. })
    ));
    let mut b = good.clone();
    b[0] = b'k';
    assert!(matches!(
        KeyFile::parse(&b),
        Err(ArchiveError::BadSignature { .. })
    ));
    let mut b = good.clone();
    b[4..8].copy_from_slice(b"V1.1");
    assert!(matches!(
        KeyFile::parse(&b),
        Err(ArchiveError::UnsupportedVersion { .. })
    ));
    // Key table runs past the end.
    assert!(matches!(
        KeyFile::parse(&good[..good.len() - 1]),
        Err(ArchiveError::OutOfRange { .. })
    ));
    // BIF name points outside the file.
    let mut b = good.clone();
    b[64 + 4..64 + 8].copy_from_slice(&u32le(100_000));
    assert!(matches!(
        KeyFile::parse(&b),
        Err(ArchiveError::OutOfRange { .. })
    ));
    // Absurd counts.
    let mut b = good.clone();
    b[8..12].copy_from_slice(&u32le(0x10000));
    assert!(matches!(
        KeyFile::parse(&b),
        Err(ArchiveError::TooManyEntries { .. })
    ));
    let mut b = good;
    b[12..16].copy_from_slice(&u32le(u32::MAX));
    assert!(matches!(
        KeyFile::parse(&b),
        Err(ArchiveError::TooManyEntries { .. })
    ));
}

#[test]
fn key_every_truncation_is_an_error_not_a_panic() {
    let good = key_bytes();
    for n in 0..good.len() {
        assert!(KeyFile::parse(&good[..n]).is_err(), "prefix of {n} bytes");
    }
}

// ---- BIF -------------------------------------------------------------------

/// Three resources; row 1 is empty; data follows the table directly.
fn bif_bytes() -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(b"BIFFV1  ");
    b.extend_from_slice(&u32le(3));
    b.extend_from_slice(&u32le(0));
    b.extend_from_slice(&u32le(20));
    // Rows: id, offset, size, type. Data starts at 20 + 48 = 68.
    for (id, off, size, ty) in [
        (0u32, 68u32, 5u32, 2017u32),
        (1, 73, 0, 3),
        (2, 73, 4, 2027),
    ] {
        b.extend_from_slice(&u32le(id));
        b.extend_from_slice(&u32le(off));
        b.extend_from_slice(&u32le(size));
        b.extend_from_slice(&u32le(ty));
    }
    assert_eq!(b.len(), 68);
    b.extend_from_slice(b"hello");
    b.extend_from_slice(b"GFF!");
    b
}

#[test]
fn bif_hand_built_slice_and_stream() {
    let bytes = bif_bytes();
    let idx = BifIndex::parse(&bytes).unwrap();
    assert_eq!(idx.len(), 3);
    assert_eq!(idx.entries[2].type_id(), Some(2027));
    assert_eq!(idx.resource_slice(&bytes, 0).unwrap(), b"hello");
    assert_eq!(idx.resource_slice(&bytes, 1).unwrap(), b"");
    assert_eq!(idx.resource_slice(&bytes, 2).unwrap(), b"GFF!");

    let mut cur = Cursor::new(bytes);
    assert_eq!(BifIndex::parse_from(&mut cur).unwrap(), idx);
    assert_eq!(idx.read_resource(&mut cur, 2).unwrap(), b"GFF!");
    assert_eq!(Bif::parse(cur.get_ref()).unwrap().resources.len(), 3);
}

#[test]
fn bif_type_wider_than_16_bits_has_no_type_id() {
    let mut bytes = bif_bytes();
    bytes[20 + 12..20 + 16].copy_from_slice(&u32le(0x0001_0000 | 7));
    let idx = BifIndex::parse(&bytes).unwrap();
    assert_eq!(idx.entries[0].res_type, 0x0001_0007);
    assert_eq!(idx.entries[0].type_id(), None);
}

#[test]
fn bif_rejects_out_of_range_entry_and_truncation() {
    let good = bif_bytes();
    for n in 0..good.len() {
        // Every strict prefix cuts the table or the last extent... except
        // those that keep every extent in range; the data is the table's
        // tail, so only the final byte-exact length parses.
        assert!(BifIndex::parse(&good[..n]).is_err(), "prefix of {n} bytes");
    }
    let mut b = good;
    // Row 2 now claims 5 bytes at 73: ends at 78 > 72.
    b[20 + 2 * 16 + 8..20 + 2 * 16 + 12].copy_from_slice(&u32le(5));
    assert!(matches!(
        BifIndex::parse(&b),
        Err(ArchiveError::EntryOutOfRange { index: 2, .. })
    ));
}

#[test]
fn bif_empty() {
    let mut b = Vec::new();
    b.extend_from_slice(b"BIFFV1  ");
    b.extend_from_slice(&u32le(0));
    b.extend_from_slice(&u32le(0));
    b.extend_from_slice(&u32le(20));
    assert!(BifIndex::parse(&b).unwrap().is_empty());
}

// ---- ERF -------------------------------------------------------------------

/// A `MOD ` with a one-language description, three entries (two with the same
/// name after folding), explicit key ids that are *not* the entry index.
fn erf_bytes() -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(b"MOD V1.0");
    b.extend_from_slice(&u32le(1)); // language count
    b.extend_from_slice(&u32le(8 + 5)); // description size
    b.extend_from_slice(&u32le(3)); // entry count
    b.extend_from_slice(&u32le(160)); // description offset
    b.extend_from_slice(&u32le(173)); // key list offset
    b.extend_from_slice(&u32le(173 + 72)); // resource list offset
    b.extend_from_slice(&u32le(99)); // build year
    b.extend_from_slice(&u32le(7)); // build day
    b.extend_from_slice(&u32le(0xFFFF_FFFF)); // description strref
    b.extend_from_slice(&[0xAA; 116]);
    assert_eq!(b.len(), 160);
    b.extend_from_slice(&u32le(0)); // language id
    b.extend_from_slice(&u32le(5));
    b.extend_from_slice(b"Hello");
    assert_eq!(b.len(), 173);
    for (name, id, ty, unused) in [
        (&b"Area01"[..], 42u32, 2012u16, 0xBEEFu16),
        (b"area01", 7, 2012, 0),
        (b"ABCDEFGHIJKLMNOP", 0, 2017, 0),
    ] {
        b.extend_from_slice(&slot(name));
        b.extend_from_slice(&u32le(id));
        b.extend_from_slice(&u16le(ty));
        b.extend_from_slice(&u16le(unused));
    }
    assert_eq!(b.len(), 173 + 72);
    // Resource list; data starts at 173 + 72 + 24 = 269.
    for (off, size) in [(269u32, 3u32), (272, 0), (272, 2)] {
        b.extend_from_slice(&u32le(off));
        b.extend_from_slice(&u32le(size));
    }
    assert_eq!(b.len(), 269);
    b.extend_from_slice(b"abc");
    b.extend_from_slice(b"xy");
    b
}

#[test]
fn erf_hand_built() {
    let bytes = erf_bytes();
    let idx = ErfIndex::parse(&bytes).unwrap();
    assert_eq!(idx.header.kind, ErfKind::Mod);
    assert_eq!((idx.header.build_year, idx.header.build_day), (99, 7));
    assert_eq!(idx.header.description_strref, u32::MAX);
    assert_eq!(idx.header.descriptions.len(), 1);
    assert_eq!(idx.header.descriptions[0].text, "Hello");
    assert_eq!(idx.len(), 3);
    assert_eq!(idx.entries[0].resref.as_bytes(), b"area01");
    assert_eq!(idx.entries[0].key_id, 42);
    assert_eq!(idx.entries[2].resref.as_bytes(), b"abcdefghijklmnop");
    assert_eq!(
        idx.find_all(rr("AREA01"), 2012).collect::<Vec<_>>(),
        vec![0, 1]
    );
    assert_eq!(idx.resource_slice(&bytes, 0).unwrap(), b"abc");
    assert_eq!(idx.resource_slice(&bytes, 1).unwrap(), b"");
    assert_eq!(idx.resource_slice(&bytes, 2).unwrap(), b"xy");

    let mut cur = Cursor::new(bytes.clone());
    assert_eq!(ErfIndex::parse_from(&mut cur).unwrap(), idx);
    assert_eq!(idx.read_resource(&mut cur, 2).unwrap(), b"xy");

    // The owned model round-trips through the writer.
    let m = Erf::parse(&bytes).unwrap();
    assert_eq!(Erf::parse(&m.to_bytes().unwrap()).unwrap(), m);
}

#[test]
fn erf_writer_reproduces_a_canonical_original_exactly() {
    // Zero reserved bytes, ids = indices, unused = 0, description at 160:
    // what the writer produces, so the bytes must match.
    let mut b = Vec::new();
    b.extend_from_slice(b"ERF V1.0");
    b.extend_from_slice(&u32le(0));
    b.extend_from_slice(&u32le(0));
    b.extend_from_slice(&u32le(2));
    b.extend_from_slice(&u32le(160));
    b.extend_from_slice(&u32le(160));
    b.extend_from_slice(&u32le(160 + 48));
    b.extend_from_slice(&u32le(0));
    b.extend_from_slice(&u32le(0));
    b.extend_from_slice(&u32le(0xFFFF_FFFF));
    b.extend_from_slice(&[0; 116]);
    for (i, (name, ty)) in [(&b"one"[..], 2017u16), (b"two", 3)]
        .into_iter()
        .enumerate()
    {
        b.extend_from_slice(&slot(name));
        b.extend_from_slice(&u32le(i as u32));
        b.extend_from_slice(&u16le(ty));
        b.extend_from_slice(&u16le(0));
    }
    b.extend_from_slice(&u32le(160 + 48 + 16));
    b.extend_from_slice(&u32le(2));
    b.extend_from_slice(&u32le(160 + 48 + 16 + 2));
    b.extend_from_slice(&u32le(1));
    b.extend_from_slice(b"AB");
    b.extend_from_slice(b"C");
    let m = Erf::parse(&b).unwrap();
    assert_eq!(m.header.kind, ErfKind::Erf);
    assert_eq!(m.resources.len(), 2);
    assert_eq!(m.to_bytes().unwrap(), b);
}

#[test]
fn erf_empty_archive() {
    let mut b = Vec::new();
    b.extend_from_slice(b"SAV V1.0");
    b.extend_from_slice(&[0; 12]);
    b.extend_from_slice(&u32le(160));
    b.extend_from_slice(&u32le(160));
    b.extend_from_slice(&u32le(160));
    b.extend_from_slice(&[0; 12 + 116]);
    assert_eq!(b.len(), 160);
    let idx = ErfIndex::parse(&b).unwrap();
    assert!(idx.is_empty());
    assert_eq!(idx.header.kind, ErfKind::Sav);
}

#[test]
fn erf_rejects_malformed() {
    let good = erf_bytes();
    for n in 0..good.len() {
        // Cutting data bytes makes the last extent run past the end; cutting
        // earlier cuts a table. (Entry 1 is empty and entry 2 is last.)
        assert!(ErfIndex::parse(&good[..n]).is_err(), "prefix of {n} bytes");
    }
    // Resource list offset past the end.
    let mut b = good.clone();
    b[28..32].copy_from_slice(&u32le(100_000));
    assert!(matches!(
        ErfIndex::parse(&b),
        Err(ArchiveError::OutOfRange { .. })
    ));
    // An extent starting beyond the file.
    let mut b = good.clone();
    let res = 173 + 72;
    b[res + 8..res + 12].copy_from_slice(&u32le(10_000));
    assert!(matches!(
        ErfIndex::parse(&b),
        Err(ArchiveError::EntryOutOfRange { index: 1, .. })
    ));
    // Description string longer than the description region.
    let mut b = good;
    b[160 + 4..160 + 8].copy_from_slice(&u32le(6));
    assert!(matches!(
        ErfIndex::parse(&b),
        Err(ArchiveError::Malformed { .. })
    ));
}

// ---- RIM -------------------------------------------------------------------

/// Three entries: two with the same folded name, one a different type.
fn rim_bytes() -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(b"RIM V1.0");
    b.extend_from_slice(&u32le(0xDEAD_BEEF)); // reserved: ignored
    b.extend_from_slice(&u32le(3));
    b.extend_from_slice(&u32le(120));
    b.extend_from_slice(&[0x55; 100]);
    assert_eq!(b.len(), 120);
    // Data starts at 120 + 96 = 216.
    for (name, ty, id, off, size) in [
        (&b"Room"[..], 3000u32, 0u32, 216u32, 4u32),
        (b"room", 3000, 1, 220, 3),
        (b"ABCDEFGHIJKLMNOP", 2017, 2, 223, 0),
    ] {
        b.extend_from_slice(&slot(name));
        b.extend_from_slice(&u32le(ty));
        b.extend_from_slice(&u32le(id));
        b.extend_from_slice(&u32le(off));
        b.extend_from_slice(&u32le(size));
    }
    assert_eq!(b.len(), 216);
    b.extend_from_slice(b"WXYZ");
    b.extend_from_slice(b"abc");
    b
}

#[test]
fn rim_hand_built() {
    let bytes = rim_bytes();
    let idx = RimIndex::parse(&bytes).unwrap();
    assert_eq!(idx.len(), 3);
    assert_eq!(idx.entries[0].resref.as_bytes(), b"room");
    assert_eq!(idx.entries[0].res_type, 3000);
    assert_eq!(idx.entries[2].resref.as_bytes(), b"abcdefghijklmnop");
    assert_eq!(
        idx.find_all(rr("Room"), 3000).collect::<Vec<_>>(),
        vec![0, 1]
    );
    assert_eq!(idx.resource_slice(&bytes, 0).unwrap(), b"WXYZ");
    assert_eq!(idx.resource_slice(&bytes, 1).unwrap(), b"abc");
    assert_eq!(idx.resource_slice(&bytes, 2).unwrap(), b"");
    let mut cur = Cursor::new(bytes);
    assert_eq!(RimIndex::parse_from(&mut cur).unwrap(), idx);
    assert_eq!(idx.read_resource(&mut cur, 1).unwrap(), b"abc");
}

#[test]
fn rim_rejects_malformed() {
    let good = rim_bytes();
    for n in 0..good.len() {
        // Entry 2 is empty at offset 223 == len - 0; the last data byte ends
        // the file, so every strict prefix cuts an extent or the table.
        assert!(RimIndex::parse(&good[..n]).is_err(), "prefix of {n} bytes");
    }
    // Table offset beyond the file.
    let mut b = good.clone();
    b[16..20].copy_from_slice(&u32le(1 << 30));
    assert!(matches!(
        RimIndex::parse(&b),
        Err(ArchiveError::OutOfRange { .. })
    ));
    // Overlapping entries are accepted by the index.
    let mut b = good;
    b[120 + 32 + 24..120 + 32 + 28].copy_from_slice(&u32le(216));
    b[120 + 32 + 28..120 + 32 + 32].copy_from_slice(&u32le(7));
    let idx = RimIndex::parse(&b).unwrap();
    assert_eq!(idx.resource_slice(&b, 1).unwrap(), b"WXYZabc");
}

#[test]
fn rim_writer_reproduces_a_canonical_original_exactly() {
    let m = Rim::parse(&rim_bytes()).unwrap();
    // The hand-built file has junk reserved bytes, so it is not canonical...
    assert_ne!(m.to_bytes().unwrap(), rim_bytes());
    // ...but zeroing them makes it so,
    let mut canon = rim_bytes();
    canon[8..12].copy_from_slice(&u32le(0));
    canon[20..120].fill(0);
    // ...and so does the lowercase the reader applied.
    for i in 0..3 {
        canon[120 + i * 32..120 + i * 32 + 16].make_ascii_lowercase();
    }
    assert_eq!(m.to_bytes().unwrap(), canon);
}

// ---- Cross-format -----------------------------------------------------------

#[test]
fn key_ids_address_bif_rows() {
    // A KEY entry's resource index selects the BIF row of the same type.
    let bif = bif_bytes();
    let idx = BifIndex::parse(&bif).unwrap();
    let entry = KeyEntry {
        resref: rr("gffthing"),
        res_type: 2027,
        resource_id: KeyEntry::make_id(0, 2),
    };
    let row = idx
        .get(usize::try_from(entry.resource_index()).unwrap())
        .unwrap();
    assert_eq!(row.type_id(), Some(entry.res_type));
    assert_eq!(idx.resource_slice(&bif, 2).unwrap(), b"GFF!");
}
