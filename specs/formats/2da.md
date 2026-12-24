<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 2DA

Implementation: `crates/cotoroid-formats/src/twoda.rs`.
Tests: `crates/cotoroid-formats/tests/twoda.rs`, `tests/props.rs`.
Fuzz target: `fuzz/fuzz_targets/twoda.rs`.

A 2DA ("two-dimensional array") is a table of strings: named columns, labelled rows, one string per cell. KotOR ships **binary `2DA V2.b`**. A text variant `2DA V2.0` exists in the engine family; this crate reads it but does not write it.

## References

Pinned commits (all in `<lab>/tools/`; read-only):

| Project | Commit | Files |
|---|---|---|
| xoreos (GPL-3.0) | `6774724d5c05e09ce0d01e00b8b62f956ddcb74b` | `src/aurora/2dafile.cpp`, `tests/aurora/2dafile.cpp` |
| reone (GPL-3.0) | `9417f636f2d13c7b2f359308525009f286d765c0` | `src/libs/resource/format/2dareader.cpp`, `2dawriter.cpp` |
| KotOR.js (GPL-3.0) | `002dfe03b9a59ad2adda6404d9632fc78d5bedff` | `src/resource/TwoDAObject.ts` (`read2DA`) |
| PyKotor (LGPL-3.0, oracle only) | `5b7fb9c63b22906fa6c64b410140aaedab5e5c60` | `Libraries/PyKotor/src/pykotor/resource/formats/twoda/io_twoda.py` |

No code was ported; this crate is an original implementation from the layout all four agree on. There are no `THIRD_PARTY.md` entries for it.

## Binary layout (`2DA V2.b`)

All integers little-endian.

| Part | Bytes | Notes |
|---|---|---|
| Signature + version | 8 | `2DA ` then `V2.b` (xoreos also accepts `2DA` + TAB; we do too) |
| Newline | 1 | `0x0A`. xoreos skips to the end of the line; reone, KotOR.js and PyKotor skip exactly one byte. **We require `0x0A` at offset 8.** |
| Column names | variable | each name followed by TAB (`0x09`) or, in some shipped files, NUL (`0x00`); the list ends with one NUL after the last separator. An empty name is a lone TAB. |
| Row count `N` | 4 | `u32` |
| Row labels | variable | `N` labels, each followed by TAB (or NUL, as for column names). No terminator after the last. Usually `0`, `1`, `2`, ... but any text without TAB/NUL is allowed. |
| Cell offsets | `2 * N * C` | `u16` per cell, row-major (`C` = column count); offset into the data segment |
| Data size | 2 | `u16`; byte length of the data segment |
| Data segment | `data size` | NUL-terminated cell strings |

A cell is the NUL-terminated string at `segment[offset..]`. Several cells may share one offset (all four references and the original files deduplicate).

An empty cell is stored as the empty string (a lone NUL). xoreos, KotOR.js and reone map an empty string to `****` on read, so the two spellings are equivalent. A literal `****` in the data segment is also read as empty.

### Reader rules (this crate)

* Cell, column and label text is decoded as Windows-1252 through a bijective table (`text.rs`). Bytes always survive a round trip.
* Cell model: `Option<String>`; `None` for an empty string or `****`.
* Column lookup is by first match, ASCII case-insensitive (`TwoDa::column_index`). Duplicate column names are kept in the model; lookup returns the first.
* **NUL as a separator (observed in original files).** xoreos reads TAB or NUL as the separator of column names and row labels (`TwoDAFile::readHeaders2b`, `skipRowNames2b`), and 13 binary 2DAs in `rims/global.rim` of both reference installs are laid out that way (every TAB of the header and label region is a NUL; the data region is unchanged). The first reader here required TAB and failed on them; it now accepts either. The writer always emits TAB, so those 13 re-serialise to an equal model but are not byte-exact (`nul_separated_names_and_labels_parse_like_tab_separated_ones`). A name or label that never ends is still an error.
* Every offset must lie inside the data segment, and the string must be terminated inside it. Reading is strict about this (reone/KotOR.js would read past the segment).
* **The data segment is the rest of the file; `data size` is read but not used** (2026-12-16). Released KotOR II mods store a wrong size three ways: 0 (13 tables of TSLRCM 1.8.6 + K2CP 1.6.3), too small (TSLPatcher appends cell text and keeps the old size: `baseitems` 4,262 for 4,399 bytes, `weapondischarge` 287 for 391) and too large (TSLRCM's `alienvo`, 10,160 for 10,132). Every offset is still checked against the real data (`a_wrong_declared_size_does_not_matter`, `a_zero_declared_data_size_means_the_rest_of_the_file`, `a_zero_declared_size_still_checks_offsets_against_the_real_data`).
* **No size field for empty tables:** if `N * C == 0` and the input ends right after the row labels, the missing `data size` is accepted as 0. (Writers differ here; reone does not read the field at all when `N == 0`.) The writer always emits it.
* Absurd counts are checked against the input before anything is allocated: `N` must be at most `MAX_ROWS` (1 048 576) and at most the number of remaining bytes (each label needs at least its TAB); `2 * N * C` bytes of offsets must be present; `C` is at most `MAX_COLUMNS` (4096).
* Memory budget: total decoded text is limited to 1 MiB + 64 x input length. This stops a small file in which many cells point at one long string from expanding into gigabytes.
* The reader never panics (proptest + fuzz).

### Writer rules (this crate)

`TwoDa::to_binary`:

* Header, column names, row labels, cell offsets as above.
* **Cell strings are deduplicated and stored in order of first use, row-major.** The empty string is stored the first time an empty cell occurs, not at offset 0 by default.
* Empty cells (`None`) are written as the empty string, never as `****`.
* `data size` is `u16`: a table whose distinct cell text needs more than 65 535 bytes cannot be written (`TooLarge`). Offsets are `u16` too.
* Errors rather than silent changes: row width differs from the column count; a string with a character outside Windows-1252; TAB or NUL in a column name or row label; NUL in a cell; a cell `Some("")` or `Some("****")` (it would read back as `None`).

### Byte-exactness

The writer reproduces the xoreos test vector layout (first-use dedup, `0..N-1` labels) and reone's writer (same strategy). On a K1CP 1.10.1 `override/`: **10 of 10 binary 2DAs re-serialise byte for byte** (`formats scan`). Byte-exactness is therefore a property we expect for canonical files, but it is **not guaranteed**: a file with `****` spelled out, with non-first-use dedup order, or with a `data size` larger than needed re-serialises to the canonical form (the model is equal).

## Text layout (`2DA V2.0`) — single reference

Only xoreos documents this shape (`2dafile.cpp` `read2a`, and its unit test in `tests/aurora/2dafile.cpp`). reone, KotOR.js and PyKotor read binary only. The prompt's condition ("if references agree on its shape") is therefore **not met**; the reader is provided as a convenience, from one reference, and treated as lower confidence.

Shape, as implemented:

1. Line 1: `2DA V2.0`; the rest of the line is ignored.
2. Line 2: the default-value line (may be empty; xoreos honours `DEFAULT: <value>`). Always consumed; its content is ignored here. A file whose second line is the header (no default line) would lose its header; xoreos has the same behaviour.
3. First following non-blank line: column names.
4. Every following non-blank line: a row. The first token is the row label (kept), the next tokens are the cells.
5. Tokens are separated by spaces or TABs; `"` toggles quoting (quoted text keeps spaces); `\r` is dropped; `\n` ends a row.
6. A row with fewer tokens than columns is padded with empty cells; surplus tokens are ignored. `****` and `""` are empty.

The writer always emits binary.

## Where the references disagree

| Topic | xoreos | reone | KotOR.js | PyKotor | This crate |
|---|---|---|---|---|---|
| Byte after version | skips to end of line | skips 1 byte | skips 1 byte | reads 1 byte | requires `\n` |
| Column names and row labels terminated by | TAB or NUL | TAB | TAB | TAB | TAB or NUL |
| Empty cell | `****` | `""` | `****` | `""` | `None` (both spellings) |
| Out-of-segment offset | reads file bytes | reads file bytes | reads file bytes | reads file bytes | error |
| Duplicate column names | allowed, first wins | allowed | allowed | **error** (`KeyError`) | allowed, first wins |
| Non-ASCII bytes in cells | encoding-dependent | raw | raw | **truncates the cell at the first non-ASCII byte; undefined cp1252 bytes become empty** | Windows-1252, lossless |
| Text `V2.0` | yes | no | no | no | yes (from xoreos only) |

The two PyKotor differences were found by a cross-check on synthetic files (`duplicate_columns`, `cp1252`, `undefined_cp1252` in `gen_samples`) and are decided by the tests `duplicate_column_names_resolve_to_the_first` and `windows_1252_cells_round_trip` in `tests/twoda.rs`: this crate keeps every byte the file contains.

## PyKotor agreement (T1)

On the 10 binary 2DAs in a K1CP 1.10.1 `override/`: canonical-JSON hash equal for 10 of 10. The canonical JSON shape is in `apps/cotoroid-cli/src/canonical_json.rs`.
