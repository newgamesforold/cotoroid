<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# KEY V1 and BIFF V1

Implementation: `crates/cotoroid-formats/src/key.rs`, `bif.rs`, shared plumbing in `archive.rs` and `resref.rs`.
Tests: unit tests in those files; `crates/cotoroid-formats/tests/archives.rs` (hand-assembled bytes), `archive_props.rs` (proptest), `t1_archives.rs` (local data).
Fuzz targets: `fuzz/fuzz_targets/key.rs`, `bif.rs`.
CLI: `cotoroid-cli inspect key|bif <file> [--listing]`.

`chitin.key` is the index of the installation's bulk archives. It lists the BIF files (`data/*.bif`) and, for every resource in them, a `(resref, type, resource id)` entry. A BIF stores only offsets, sizes and types; it has no names. A resource is found by: KEY entry -> BIF file and row -> bytes.

## References

Pinned commits are those of `docs/UPSTREAM.md` (all in `<lab>/tools/`, read-only).

| Project | Commit | Files |
|---|---|---|
| xoreos (GPL-3.0) | `6774724d5c05e09ce0d01e00b8b62f956ddcb74b` | `src/aurora/keyfile.cpp` (`KEYFile::load` L50, `readBIFList` L90, `readResList` L119), `src/aurora/biffile.cpp` (`BIFFile::load` L54, `readVarResTable` L84) |
| reone (GPL-3.0) | `9417f636f2d13c7b2f359308525009f286d765c0` | `src/libs/resource/format/keyreader.cpp` (`KeyReader::load`, `loadFiles`, `loadKeys`, `readKeyEntry`), `bifreader.cpp` |
| KotOR.js (GPL-3.0) | `002dfe03b9a59ad2adda6404d9632fc78d5bedff` | `src/resource/KEYObject.ts` (`loadFile` L44), `src/resource/BIFObject.ts` (`readFromDisk` L80) |
| PyKotor (oracle only) | `5b7fb9c63b22906fa6c64b410140aaedab5e5c60` | `Libraries/PyKotor/src/pykotor/extract/chitin.py` (`_get_chitin_data` L142, `read_bif` L65) |

No code was ported: the layouts are re-derived from the field-by-field reads in the files above and checked against a KotOR I install (section "Verification on the reference installs").

## KEY layout

All integers little-endian. Header 64 bytes:

| Offset | Size | Field |
|---|---|---|
| 0 | 4 | `KEY ` |
| 4 | 4 | `V1  ` (two trailing spaces). `V1.1` (Neverwinter Nights 2) is **rejected** |
| 8 | 4 | BIF count |
| 12 | 4 | key (resource) count |
| 16 | 4 | offset of the BIF (file) table |
| 20 | 4 | offset of the key table |
| 24 | 4 | build year (since 1900) |
| 28 | 4 | build day |
| 32 | 32 | reserved (zero in the original files; the writer writes zeros) |

**BIF table entry (12 bytes):** `u32` file size of the BIF; `u32` offset of the name; `u16` name length (counts the NUL terminator in the original files); `u16` "drives" (a bit set of the media that held the file; preserved and never interpreted).

**File names:** at the given offset, `length` bytes, a path relative to the game root with `\` separators (for example `data\<name>.bif`). Everything from the first NUL on is dropped. xoreos replaces `\` by `/` and strips a leading `/`; reone replaces `\`; KotOR.js splits on `\`. `KeyBifEntry::name` keeps the text as stored; `KeyBifEntry::normalized_name()` applies the xoreos normalisation (case is left alone: the resolver matches files case-insensitively).

**Key table entry (22 bytes):** 16-byte resref (NUL padded; exactly 16 characters means no terminator), `u16` type, `u32` resource id. The id is

```
resource_id = (bif_index << 20) | resource_index
```

`bif_index` (12 bits) indexes the BIF table; `resource_index` (20 bits) is the **row** in that BIF's variable resource table. Agreed by xoreos (`KEYFile::readResList`: `id >> 20`, `id & 0xFFFFF`), reone (`readKeyEntry`), KotOR.js (`KEYObject.getBIFIndex`: `>> 20`). PyKotor uses the whole id as a dictionary key.

### Decisions

* **Duplicates are preserved** in file order (`KeyFile::resources`). `KeyFile::find_all(resref, type)` yields every index. Which duplicate wins is a resolver (precedence) decision. The original `chitin.key` has none (below).
* **Dangling BIF indices** (`bif_index >= bifs.len()`) are kept, not rejected; `KeyFile::dangling_entries()` counts them.
* **Limits.** BIF count <= 4096 (the id has 12 bits for it); key count <= 2^20; a BIF file name <= 1024 bytes. Table extents are checked against the input length before anything is allocated.
* **Resrefs** are lowercased with the ASCII fold at load (`ResRef16`); there is no character-set validation.
* The type is kept as a raw `u16`. This crate has no resource-type registry.
* The reader takes `&[u8]`: a `chitin.key` is about 1.4 MB.

### Writer

`KeyFile::to_bytes` writes header, BIF table, name table (each name NUL-terminated, the length counting the NUL), key table. Reserved bytes are zero. `KeyFile::parse(&m.to_bytes()?) == m` is guaranteed (property test). T1: rewriting both reference `chitin.key` files from their parsed model reproduced them **byte for byte**.

## BIF layout

Header 20 bytes:

| Offset | Size | Field |
|---|---|---|
| 0 | 4 | `BIFF` |
| 4 | 4 | `V1  ` |
| 8 | 4 | variable resource count |
| 12 | 4 | fixed resource count: **must be 0** |
| 16 | 4 | offset of the variable resource table (20 in practice) |

**Variable resource table, 16 bytes per row:** `u32` id, `u32` offset (from the start of the file), `u32` size, `u32` type. The type is 32 bits here and 16 bits in a KEY; `BifEntry::res_type` keeps the 32-bit value and `BifEntry::type_id()` returns `Some(u16)` when it fits.

**Row id.** In the original BIFs every row's id equals the KEY resource id of the entry that points at it, that is `(bif_index << 20) | row` (T1: 25,836 of 25,836 rows, both installs). xoreos and reone ignore the field; PyKotor's `Chitin.read_bif` relies on it. The readers here ignore it too (rows are addressed by position); `Bif::to_bytes_as(bif_index)` writes it the way originals do, and `Bif::to_bytes()` is `to_bytes_as(0)`.

**Fixed resources.** xoreos throws when the fixed count is not zero (`biffile.cpp` L67); reone, KotOR.js and PyKotor read the field and ignore it. Cotoroid **rejects** a non-zero count (`ArchiveError::Malformed`): the tables that would follow are not understood, and every KotOR BIF has zero (T1: 26 of 26).

### Reading without loading the file

`BifIndex` holds only the header and the table. Build it with `BifIndex::parse_from(&mut reader)` (any `Read + Seek`; reads the 20 header bytes and the table only), `BifIndex::parse(&[u8])`, or `BifIndex::parse_prefix(prefix, file_len)` when only the leading bytes are at hand. Fetch a resource with `read_resource(&mut reader, row)` (seeks to `offset`, reads exactly `size` bytes) or borrow it from an in-memory file with `resource_slice(&data, row)`.

Why `Read + Seek` and not a memory map: the workspace forbids `unsafe` and a map needs it; a mapped file cannot be replaced or deleted on Windows while open; a file truncated under a map faults instead of returning an error; and `Read + Seek` is the same code path for a `File`, a `Cursor` (tests, fuzzing) and any other stream. The biggest reference BIFs are over 100 MB and a run reads a tiny fraction of them.

### Validation

The index is built only if the table lies inside the file and **every extent** `offset + size` (computed in `u64`) is `<= file length`; otherwise `ArchiveError::EntryOutOfRange`. Overlapping extents are accepted (read-only data; sharing is harmless to a reader). The owned `Bif::parse` additionally requires the sum of the resource sizes to be `<=` the input length, which bounds memory when extents overlap.

### Writer

`Bif::to_bytes` / `to_bytes_as` write header, table, then data blocks back to back in row order, no padding. T1: 25 of 25 reference BIFs under 200 MB (the 26th is larger and was skipped) were reproduced byte for byte when the row ids are written with `to_bytes_as(bif_index)`.

## Verification on the reference installs (T1, 2026-10-21)

`cargo test --release -p cotoroid-formats --test t1_archives -- --nocapture` (local only, counts only). Identical for `vanilla-reference` and `k1cp-reference` (K1CP does not touch `chitin.key` or any BIF):

| Item | Result |
|---|---|
| `chitin.key` | parses; 26 BIFs; 25,836 entries; 29 distinct type ids; **0 duplicate `(resref, type)` keys**; 0 dangling BIF indices |
| `data/*.bif` | 26 of 26 parse, 0 fail; 25,836 rows; no BIF unlisted by the KEY and none missing; the recorded `file_size` equals the real size for all 26 |
| KEY <-> BIF | 0 entries without a BIF row; 0 type disagreements; 0 row-id disagreements; 0 BIF rows without a KEY entry |
| 2DA/GFF inside BIFs | 1,571 parsed, 0 failed (2DA 209; GFF family: 2015 x1, 2024 x1, 2025 x557, 2026 x3, 2027 x205, 2029 x32, 2030 x16, 2032 x21, 2040 x65, 2042 x50, 2044 x317, 2047 x84, 2056 x1, 2058 x9) |
| PyKotor | `chitin.key` file list and id -> resref map equal; 6 sampled BIFs: per-row `(resref, type, size, sha256)` multisets equal (`tooling/crosscheck/archives_crosscheck.py`) |

## Open questions

* The drive bit set and the build year/day are preserved but unused.
* The 32 reserved KEY header bytes are not modelled. They are zero in the original files.
