<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ERF / MOD / SAV / HAK V1.0 and RIM V1.0

Implementation: `crates/cotoroid-formats/src/erf.rs`, `rim.rs`, shared plumbing in `archive.rs` and `resref.rs`.
Tests: unit tests in those files; `crates/cotoroid-formats/tests/archives.rs` (hand-assembled bytes), `archive_props.rs` (proptest), `t1_archives.rs` (local data).
Fuzz targets: `fuzz/fuzz_targets/erf.rs`, `rim.rs`.
CLI: `cotoroid-cli inspect erf|rim <file> [--listing]`.

Both are resource archives that carry names. ERF is the general archive: modules (`.mod`, K1CP), dialogue archives (`*_dlg.erf`), texture packs (`TexturePacks/*.erf`), `patch.erf`, `lips/*.mod` and save games (`.sav`). RIM is the read-only module archive (`modules/*.rim`, `rims/*.rim`). Which archive extension means what in a profile is the resolver's business (`specs/resources.md`); the readers only parse.

## References

Pinned commits are those of `docs/UPSTREAM.md` (all in `<lab>/tools/`, read-only).

| Project | Commit | Files |
|---|---|---|
| xoreos (GPL-3.0) | `6774724d5c05e09ce0d01e00b8b62f956ddcb74b` | `src/aurora/erffile.cpp` (`verifyVersion` L167, `readV10Header` L318, `readDescription` L505, `readV10KeyList` L562, `readV10ResList` L588), `src/aurora/erfwriter.cpp` (`initV10` L88, `addV10`), `src/aurora/rimfile.cpp` (`RIMFile::load` L49, `readResList` L77), `src/aurora/locstring.cpp` (`readLocString`) |
| reone (GPL-3.0) | `9417f636f2d13c7b2f359308525009f286d765c0` | `src/libs/resource/format/erfreader.cpp`, `erfwriter.cpp`, `rimreader.cpp`, `rimwriter.cpp` |
| KotOR.js (GPL-3.0) | `002dfe03b9a59ad2adda6404d9632fc78d5bedff` | `src/resource/ERFObject.ts` (`parseHeader` L72, `parseStructures` L90), `src/resource/RIMObject.ts` (`readHeaderFromBuffer` L71) |
| PyKotor (oracle only) | `5b7fb9c63b22906fa6c64b410140aaedab5e5c60` | `Libraries/PyKotor/src/pykotor/resource/formats/erf/io_erf.py` (`ERFBinaryReader.load`), `rim/io_rim.py` (`RIMBinaryReader.load`) |

No code was ported: the layouts are re-derived from the field-by-field reads in the files above and checked against a KotOR I install (section "Verification on the reference installs").

## ERF layout

All integers little-endian. Header 160 bytes:

| Offset | Size | Field |
|---|---|---|
| 0 | 4 | signature: `ERF `, `MOD `, `SAV ` or `HAK ` (same layout; the kind is kept in `ErfKind`) |
| 4 | 4 | `V1.0`. Other versions (`V1.1` NWN2, `V2.x`/`V3.0` Dragon Age) are **rejected** |
| 8 | 4 | language count (number of localized description strings) |
| 12 | 4 | description size in bytes |
| 16 | 4 | entry count |
| 20 | 4 | offset of the localized description |
| 24 | 4 | offset of the key list |
| 28 | 4 | offset of the resource list |
| 32 | 4 | build year (since 1900) |
| 36 | 4 | build day |
| 40 | 4 | description string reference (`0xFFFFFFFF` = none; HoloPatcher/PyKotor-written files store 0) |
| 44 | 116 | reserved |

**Localized description:** `language count` substrings of `u32 id` (`language * 2 + gender`), `u32 length`, `length` bytes (no terminator added). They must fit in the description size. The list is treated as absent when the language count is 0 or the offset is `0` or `0xFFFFFFFF` (xoreos `readDescription` does the same; KotOR.js seeks regardless). Text is decoded with the bijective Windows-1252 table of `crate::text`, so bytes survive a round trip whatever the language.

**Key list, 24 bytes per entry:** 16-byte resref, `u32` resource id, `u16` type, `u16` unused.

**Resource list, 8 bytes per entry:** `u32` offset (from the start of the file), `u32` size.

The key at position `i` pairs with the resource at position `i`.

### Decisions where the references differ

* **Key "resource id".** xoreos (`readV10KeyList`: `skip(4)`), reone (`readKeyEntry`) and PyKotor pair key and resource entry **by position** and ignore the id; KotOR.js uses the id as the **index into the resource list** (`parseStructures`: `this.resources[key.resId]`). Cotoroid follows xoreos/reone/PyKotor (position) and keeps the stored id as `ErfEntryInfo::key_id` for diagnostics. The writer stores the entry index, which satisfies both readings. T1: in all 222 reference ERF/MOD files (49,623 entries) the stored id equals the entry index, so the choice is not observable on real content.
* **Resref text.** The name is the bytes before the first NUL, ASCII-lowercased, **not** whitespace-trimmed. KotOR.js additionally `trim()`s (an observable difference only for a name with a leading or trailing space; none exists in the reference installs: all names are `[a-z0-9_]` after lowercasing).
* **Bounds.** None of the references checks that an entry's data lies inside the file; a bad entry shows up as a short read. Cotoroid validates every extent at index time (`offset + size <= file length`, in `u64`) and fails the whole archive with `EntryOutOfRange`. T1: no reference archive trips this.
* **Duplicates** are preserved (`ErfIndex::entries` in file order; `find_all(resref, type)`). The references disagree on which wins (xoreos: last indexed; reone `Resources` map: first; KotOR.js map: last; PyKotor: last, keeping the first position). That is a precedence question for the resolver, not the parser. T1: no reference ERF/MOD/RIM has a duplicate `(resref, type)`.
* **Version tolerance.** xoreos also reads `V1.1` and the Dragon Age versions; those are not KotOR formats and are rejected.

### Limits

Entry count <= 2^20; both tables must lie inside the file; the description count must fit its region (each substring takes at least 8 bytes), so allocations are bounded by the input length. `Erf::parse` (the owned view) also requires the sum of the resource sizes <= the input length, which bounds memory when extents overlap; the index view accepts overlap.

### Two views

* `ErfIndex` - header, description, entries (offset and size), **no data**. `ErfIndex::parse(&[u8])` or `parse_from(&mut impl Read + Seek)` (reads the header, the description and the two tables only); `read_resource(&mut reader, i)` and `resource_slice(&data, i)` fetch one entry.
* `Erf` - everything in memory, with `to_bytes()`. Used for synthetic fixtures and save round trips.

### Writer and byte-exactness

`Erf::to_bytes` lays out: header; description at offset 160; key list; resource list; data blocks back to back in table order. Key ids are the entry indices, the key's unused field and the 116 reserved bytes are zero.

`Erf::parse(&m.to_bytes()?) == m` is guaranteed (property test). Against original files:

* `lips/*.mod`: **123 of 123 byte-identical** after parse + write.
* Differences seen in other files, all in bytes the model does not carry: K1CP `modules/*.mod` store description offset `0` (the writer stores 160) - 94 files, first difference at byte 20; `patch.erf` and the texture packs have **upper-case characters in resrefs**, which are lowercased at load by design (rule: resrefs normalised at the load boundary). Re-reading any written file yields an equal model.
* Original archives written by BioWare's tools may pad or reorder data blocks; the writer does not reproduce that.

## RIM layout

Header 120 bytes:

| Offset | Size | Field |
|---|---|---|
| 0 | 4 | `RIM ` |
| 4 | 4 | `V1.0` |
| 8 | 4 | reserved (0) |
| 12 | 4 | entry count |
| 16 | 4 | offset of the entry table (120 in practice) |
| 20 | 100 | reserved |

**Entry, 32 bytes:** 16-byte resref, `u32` type word, `u32` id, `u32` offset, `u32` size.

* The **type word** is 32 bits on disk (reone, PyKotor); xoreos reads the low `u16` and skips the rest; KotOR.js reads `u16` plus an unused `u16`. `RimEntryInfo::res_type` is the low 16 bits; the high 16 bits are kept as `res_type_high` for diagnostics. T1: zero in every reference RIM entry.
* The **id** is conventionally the entry index; all references ignore it. It is kept as `RimEntryInfo::id`.
* The reserved header words are ignored on read.

The same decisions as for ERF apply: lowercase resrefs, extent validation, duplicates preserved, entry count <= 2^20, `RimIndex` / `Rim` views with `parse` / `parse_from` / `read_resource` / `resource_slice`.

### Writer and byte-exactness

`Rim::to_bytes` writes: header (reserved fields zero), entry table at offset 120 (id = entry index), data back to back in table order. Observed against originals:

* Original module RIMs **align each data block to 16 bytes** (first data offset 224 for a 3-entry file whose table ends at 216, and so on), so the writer's output differs from every module RIM (first difference at the first entry's offset field). Reading the written file gives an equal model.
* The six `*dx.rim` files in `rims/` carry a non-zero `u32` (value 1) at header offset 20, inside the reserved area. It is not modelled. Of the six other `rims/*.rim`, two were byte-identical after a rewrite and four differ in the data offsets (alignment).
* Resrefs are lowercased on load, as for ERF.

## Verification on the reference installs (T1, 2026-10-21)

`cargo test --release -p cotoroid-formats --test t1_archives -- --nocapture` (local only, counts only):

| Group | `vanilla-reference` | `k1cp-reference` |
|---|---|---|
| `modules/*.rim` | 234/234 parse, 20,575 entries | same |
| `modules/*.mod` | none | 94/94 parse, 19,867 entries |
| `rims/*.rim` | 12/12, 1,936 entries | same |
| `lips/*.mod` | 123/123, 18,206 entries | same |
| `patch.erf` | 1/1, 97 entries | same |
| `TexturePacks/*.erf` | 4/4, 11,453 entries | same |
| duplicate `(resref, type)` within one capsule | 0 | 0 |
| ERF key id != entry index | 0 | 0 |
| RIM type-word high bits non-zero | 0 | 0 |

PyKotor cross-check (`tooling/crosscheck/archives_crosscheck.py`, sampled by size from each install; per entry `(resref, type, size, sha256)`, duplicates collapsed last-wins on both sides): 23 archives on `k1cp-reference` (chitin, 6 BIFs, 6 module RIMs, 4 module MODs, 2 `lips`, 2 `rims`, `patch.erf`, `swpc_tex_gui.erf`) and 19 on `vanilla-reference` all agree.

## Open questions

* ERF build year/day and the description strref are preserved. The reserved header bytes of ERF and RIM are not.
* The writers do not pad. If byte-identical module RIMs are ever needed (they should not be: they are read-only) the 16-byte data alignment and the `dx` flag are the two things to model.
