<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# GFF V3.2

Implementation: `crates/cotoroid-formats/src/gff/` (`mod.rs` model and errors, `read.rs`, `write.rs`).
Tests: `crates/cotoroid-formats/tests/gff_read.rs`, `gff_write.rs`, `gff_xoreos_vectors.rs`, `props.rs`; CLI dumps in `apps/cotoroid-cli/src/canonical_json.rs`.
Fuzz target: `fuzz/fuzz_targets/gff.rs`.

GFF ("Generic File Format") stores a tree of structs with labelled, typed fields. KotOR uses it for creatures (`UTC`), items (`UTI`), dialogues (`DLG`), areas (`ARE`, `GIT`, `IFO`), journals (`JRL`), save-game tables and more. The 4-byte file-type tag says which; this crate does not interpret it.

## References

Pinned commits (all in `<lab>/tools/`; read-only):

| Project | Commit | Files |
|---|---|---|
| xoreos (GPL-3.0) | `6774724d5c05e09ce0d01e00b8b62f956ddcb74b` | `src/aurora/gff3file.cpp`, `gff3writer.cpp`, `locstring.cpp`; `tests/aurora/gff3file.cpp` (test vectors) |
| reone (GPL-3.0) | `9417f636f2d13c7b2f359308525009f286d765c0` | `src/libs/resource/format/gffreader.cpp` |
| KotOR.js (GPL-3.0) | `002dfe03b9a59ad2adda6404d9632fc78d5bedff` | `src/resource/GFFObject.ts` |
| PyKotor (LGPL-3.0, oracle only) | `5b7fb9c63b22906fa6c64b410140aaedab5e5c60` | `Libraries/PyKotor/src/pykotor/resource/formats/gff/io_gff.py`, `common/stream.py`, `common/language.py` |

Also BioWare's public NWN GFF format document (the xoreos source comments point to it). No code was ported (the three xoreos test vectors in `tests/gff_xoreos_vectors.rs` are logged in `docs/THIRD_PARTY.md`).

## Byte layout

All integers little-endian. The file is a 56-byte header followed by six sections; each section's position is given by the header, and the standard order below is what every writer produces.

| Offset | Size | Field |
|---|---|---|
| 0 | 4 | file type (`UTC `, `DLG `, ...): any 4 bytes are accepted and kept |
| 4 | 4 | version: `V3.2`. `V3.3` (The Witcher, different language table) is **rejected** |
| 8 | 4+4 | struct section: offset, **count** of 12-byte entries |
| 16 | 4+4 | field section: offset, count of 12-byte entries |
| 24 | 4+4 | label section: offset, count of 16-byte entries |
| 32 | 4+4 | field-data section: offset, **byte** length |
| 40 | 4+4 | field-indices section: offset, byte length |
| 48 | 4+4 | list-indices section: offset, byte length |

Every section must lie inside the input (`offset + size <= len`, computed without overflow); otherwise `SectionOutOfRange`. There must be at least one struct (the root, struct 0).

**Struct entry (12 bytes):** `id` (`u32`, user-defined; `0xFFFFFFFF` is common at top level), `data_or_offset`, `field_count`.

* `field_count == 0`: no fields. The slot is ignored on read. The writer stores `0xFFFFFFFF` (PyKotor does; xoreos and KotOR.js store 0; see "Open questions").
* `field_count == 1`: `data_or_offset` is the **index** of the field in the field section.
* `field_count > 1`: `data_or_offset` is a **byte offset** into the field-indices section, where `field_count` consecutive `u32` field indices start.

**Field entry (12 bytes):** `type` (`u32`), `label_index` (`u32`), `data_or_offset`.

**Label entry (16 bytes):** the name, NUL padded. A 16-character name has no NUL. The label is the bytes before the first NUL.

**Field types and storage:**

| Id | Name | Storage in `data_or_offset` | Model |
|---|---|---|---|
| 0 | BYTE | value in low byte | `u8` |
| 1 | CHAR | value in low byte | `i8` |
| 2 | WORD | low 16 bits | `u16` |
| 3 | SHORT | low 16 bits | `i16` |
| 4 | DWORD | the value | `u32` |
| 5 | INT | the value | `i32` |
| 6 | DWORD64 | offset into field data; 8 bytes | `u64` |
| 7 | INT64 | offset into field data; 8 bytes | `i64` |
| 8 | FLOAT | the IEEE bits | `f32` |
| 9 | DOUBLE | offset into field data; 8 bytes | `f64` |
| 10 | CExoString | offset; `u32` length + bytes (no terminator) | `String` |
| 11 | CResRef | offset; `u8` length + bytes | `ResRef` (lowercase) |
| 12 | CExoLocString | offset; see below | `LocString` |
| 13 | VOID | offset; `u32` length + bytes | `Vec<u8>` |
| 14 | Struct | struct index | `Box<Struct>` |
| 15 | List | byte offset into list indices | `Vec<Struct>` |
| 16 | Orientation | offset; 4 x `f32` | `[f32; 4]` |
| 17 | Vector | offset; 3 x `f32` | `[f32; 3]` |
| 18 | StrRef | offset; `u32` size (must be 4) + `u32` value | `u32` |

Types 16 and 17 are stored in the field-data section in KotOR (not inline). Type 18 is documented by xoreos and reone; PyKotor and KotOR.js do not read it. We read and write it. It does not occur in the 52 files of a K1CP 1.10.1 `override/`.

**CExoLocString** (in field data): `u32 total` = byte length of the rest; `u32 strref` (`0xFFFFFFFF` = none); `u32 count`; then `count` substrings of `u32 id`, `u32 length`, `length` bytes. `id = language * 2 + gender` (gender 0 male/neuter, 1 female). The substrings must fit in `total`. Unused bytes after the last substring inside `total` are tolerated and dropped on re-serialisation.

**List** (in list indices): `u32 count` followed by `count` struct indices; `data_or_offset` of the field is the byte offset of the count.

## Reader

`Gff::parse(&[u8]) -> Result<Gff, GffError>`; never panics (proptest, fuzzing).

* Walks the graph from struct 0, recursively, **depth-bounded by `MAX_DEPTH` = 64** (root is depth 0). The bound is checked before recursing, so a 50 000-deep chain fails after 65 frames.
* **Each struct is visited at most once.** Reaching a struct already on the current path is `StructCycle`; reaching one already read is `StructReused`. The model is a tree, and the work is bounded by the section sizes.
* **Each field index is used by at most one struct** (`FieldReused`).
* Orphan structs, fields and labels (unreachable or unused) are ignored; they are not in the model, so they do not survive a re-write.
* **Counts are checked against the input before anything is allocated:** section sizes against the input length; a struct's field-index run (`count * 4`) against the field-indices section; a list's count against the list-indices section; a locstring's substring count against the bytes it spans (each substring needs at least 8).
* Field-data reads are bounds-checked **against the field-data section**, not the whole file (xoreos and reone read the whole file).
* **Memory budget.** Several fields may point at the same field data (xoreos's writer deduplicates). Decoded variable-length bytes (strings, blobs, locstring text) are therefore limited to 1 MiB + 16 x input length in total (`BudgetExceeded`). Checked after the bounds check, before decoding.
* Small integer fields use the low bytes of the slot; the high bytes are ignored (so both sign-extended and zero-extended writers read the same).
* A list field whose offset is `0xFFFFFFFF` is an empty list (KotOR.js writes this; no real section can be that large).
* Unknown field type: `UnknownFieldType` (no skipping, since the size is unknown).
* Limits that come from the format, not from policy: struct/field/label counts are `u32`; label length 16; resref length 255.

### Text and encoding

All text (labels, `CExoString`, `CResRef`, locstring substrings) is single-byte. We decode through a built-in Windows-1252 table that is a **bijection on all 256 byte values** (the 5 undefined bytes `0x81 0x8D 0x8F 0x90 0x9D` map to the C1 control code points of the same value, as the WHATWG decoder does). Consequences:

* Every byte string survives read then write, including embedded NULs in `CExoString` and the undefined bytes.
* Substrings in other languages are decoded with the same table. For languages whose code page is not Windows-1252 (Polish, Korean, ...) the characters are not meaningful, but the bytes are preserved. `LocSubstring::language()` is available to a consumer that wants to re-decode.
* The writer fails (`Unwritable`) on a character outside the table.

### ResRef normalisation and round trips

`ResRef::new` lowercases ASCII; the reader calls it for every `CResRef`. A file containing `MiXeD` re-serialises as `mixed`, so **write(read(x)) is not byte-identical to x when x has uppercase resrefs.** The model is stable from the first read on. Non-ASCII characters, whitespace and over-long values are kept as they are: the reader does not trim or truncate (PyKotor trims and cuts at 16). Length and charset policy for resources belongs to the resource layer.

## Writer

`Gff::to_bytes() -> Result<Vec<u8>, GffError>`. Layout, chosen to match the game's files (all 42 GFF files in a K1CP 1.10.1 `override/` re-serialise **byte for byte**, see below):

* Structs numbered in **depth-first pre-order**; root is struct 0.
* Fields numbered in visit order, depth first: a nested struct's (or list member's) fields follow the field that holds it.
* A struct with more than one field gets a contiguous run in the field-indices section, allocated when the struct is visited; a list gets a contiguous `[count, indices...]` run in list indices at that moment.
* Labels stored once, in order of first use; field data **not** deduplicated.
* `CHAR` and `SHORT` slots are sign-extended to 32 bits (xoreos and PyKotor writers do this; unverified against original files, no negative values occur in `override/`).
* Sections in the standard order, packed with no padding; header offsets are exact.
* Empty list: a normal `[0]` entry (not `0xFFFFFFFF`).

Errors (`GffError`): label over 16 bytes or containing NUL; character outside Windows-1252; resref over 255 bytes; locstring `strref = Some(0xFFFFFFFF)` (reserved for `None`); nesting deeper than `MAX_DEPTH`; sizes beyond `u32`.

### Byte-exactness

* Property: `parse(write(m)) == m` and `write` is a fixed point of `write . parse` (proptest `gff_model_round_trips`, fuzz target).
* Evidence: 26 `.utc`, 11 `.dlg`, 4 `.uti`, 1 `.jrl` from K1CP 1.10.1 `override/`: **42 of 42 re-serialise byte for byte**. The provenance of these particular files is unknown (K1CP's patcher may have written them), so this shows our layout equals what the K1CP toolchain emits, **not** necessarily BioWare's original toolset layout. The check should be repeated on GFFs from the base-game BIFs.
* The xoreos vectors (hand-built, not game files): two of three re-serialise exactly apart from the empty list-section offset and resref case; the third (lists) uses breadth-first struct numbering and re-serialises to an equal model with different bytes. Byte-exactness is therefore **not** claimed for GFFs written by other tools.

## Where the references disagree

| Topic | xoreos | reone | KotOR.js | PyKotor | This crate |
|---|---|---|---|---|---|
| Struct numbering written | creation order (BFS-like in the lists vector) | n/a | depth first | depth first | depth first |
| Duplicate labels in one struct | map keeps the last (name list keeps both) | list | list | **dict: last wins, others lost** | all kept, in order; `get` returns the first |
| `CHAR` read | signed 8-bit | the whole 32-bit slot as a signed int (not narrowed) | **unsigned** (`getUint8`) | signed | signed |
| Empty struct data slot (writer) | 0 | n/a | 0 | `0xFFFFFFFF` | `0xFFFFFFFF` |
| Empty list offset (writer) | normal entry | n/a | `0xFFFFFFFF` | normal entry | normal entry; `0xFFFFFFFF` accepted on read |
| `StrRef` (type 18) | yes (size not enforced: the exception is never thrown) | yes | no | **error** | yes, size must be 4 |
| Locstring substrings | all, by id | **only if count is 1**, else warns | all | dict by id: **duplicates collapse, unknown language ids remapped** | all, in order, raw ids |
| Strings | by language encoding | raw | JS chars | cp1252, **ignores undefined bytes, cuts at NUL** | cp1252 bijection, keeps NULs |
| ResRef | raw | raw | raw | **trims whitespace, truncates to 16, ASCII only (non-ASCII is an error)** | lowercase only |
| Bounds of field-data reads | whole file | whole file | whole file | whole file | field-data section |
| Cycles / shared structs | structs loaded flat, links followed lazily (a cycle is representable) | recursive load, unbounded | recursive load, unbounded | recursive load, unbounded | error |
| Struct field-index bound check | `index > count` (off by one) | none | none | none | strict |
| Float NaN payloads | kept | kept | JS number | Python float: **quiets signaling NaNs** | exact bits |

All PyKotor differences were observed by a cross-check on synthetic files (`gen_samples`); each has a decision test in `tests/gff_read.rs` (`decision_*`) or `tests/gff_write.rs`.

## Canonical JSON (for dumps and cross-checks)

`cotoroid-cli inspect gff --json` and `tooling/crosscheck/gff_2da_dump.py` produce the same bytes for the same file. Compact, fixed key order, `ensure_ascii` escaping, floats/doubles as the lowercase hex of their IEEE bits, `VOID` as hex, missing StrRef as `-1`:

```text
{"format":"gff","file_type":"UTC ","version":"V3.2","root":STRUCT}
STRUCT = {"id":N,"fields":[{"label":"L","type":"byte","value":V},...]}
```

Type names are `byte char word short dword int dword64 int64 float double cexostring resref cexolocstring void struct list orientation vector strref`. Locstring value: `{"strref":N,"substrings":[{"id":N,"text":"..."}]}`.

## Open questions (to settle with base-game files)

1. Data slot of a struct with no fields: `0` or `0xFFFFFFFF` in BioWare-written files? Neither occurs in the 42 `override/` files.
2. Sign-extension of `CHAR`/`SHORT` slots in original files.
3. Whether original files ever share field data between fields (xoreos's writer does; the `override/` files do not).
4. Whether any original file carries slack inside a locstring's `total`, or `StrRef` (type 18) fields.
