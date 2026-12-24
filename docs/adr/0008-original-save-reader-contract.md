# ADR 0008: Original save reader contract

- **Title:** Contract of the original KotOR I save reader (`cotoroid-save`)
- **Status:** Accepted
- **Date:** 2026-10-21

## Context

Cotoroid loads real mid-campaign state from original KotOR I saves instead of replaying the game (`docs/PLAN.md` section 3). Most of those saves come from the internet and are **untrusted input** (`AGENTS.md`). A save is a folder of six possible files, one of which (`SAVEGAME.sav`) is an ERF archive that nests up to 41 further ERF archives.

The layout, the packing of the global variables and the observed sizes were verified against 225 distinct real save folders and the reference engines; `specs/saves.md` is the detailed normative source, including the places where the references disagree with each other and with the data. This ADR records the contract that `crates/cotoroid-save`, `cotoroid-cli saves ...`, the future game-state loader and the index consumers rely on. Per `AGENTS.md` rule 9 and ADR-0001 point 9 the save schema is a shared contract and changes only by ADR.

## Decision

### 1. What the reader guarantees

1. `OriginalSave::open(dir)` reads one folder, non-recursively, and returns **what it found**. It never panics and never writes. It returns `Err` only when the folder as a whole cannot be trusted: not a directory, unreadable listing, more than 64 entries, or more than 320 MiB of files.
2. Each of the six known files (`savenfo.res`, `GLOBALVARS.res`, `PARTYTABLE.res`, `SAVEGAME.sav`, `Screen.tga`, `pifo.ifo`) is reported as `Part::Absent`, `Part::Loaded(view)` or `Part::Failed(error)`. A bad file never hides the others.
3. File names are matched ASCII case-insensitively (the game writes `Screen.tga`, not `screen.tga`). Only regular files are opened; a directory, symlink or special file carrying a known name is `NotRegularFile`; other files are listed and never opened; sub-directories are recorded and never entered. Resrefs, module names and variable names are lowercased at the load boundary; original spellings are kept only where a byte-exact rewrite needs them (archive key names).
4. Typed views: `SaveInfo` (module, area, play time in seconds, save name, portraits), `GlobalVars` (counts and typed access), `PartyTable` (members, gold, XP, journal, galaxy map, Pazaak, tutorial bits), `PlayerTemplate` (`pifo.ifo`), `SaveGame` (outer ERF with lazily opened nested module archives and `ModuleSummary`, which carries the player's class list from the module IFO). Views interpret only what `specs/saves.md` confirms; everything else is opaque.
5. **Global variable packing** (normative, `specs/saves.md` section 5): booleans are a bit array, **MSB first** (`(byte[i/8] >> (7 - i%8)) & 1`), `floor(n/8) + 1` bytes; numbers are one unsigned byte each; locations are 24-byte slots of six little-endian `f32` (the game writes 100); strings pair by position. Value blocks may be longer than needed (the extra bytes are kept for the rewrite) and may not be shorter than `ceil(n/8)`, `n`, `24 * n` bytes. The writer emits `floor(n/8) + 1`.
6. **Round trip.**
   - *Container level:* `SAVEGAME.sav` and every nested module archive are read into a model that keeps the raw 16-byte key names (case), build year and day, description strref, entry order and raw entry bytes. `ErfArchive::to_bytes` writes the canonical layout. For an archive laid out canonically (`ErfTables::canonical()`; every one of the 224 surveyed `SAVEGAME.sav` files and 4,619 nested archives was) the rewrite is **byte-identical**; for any other accepted archive read, write, read yields an equal model.
   - *GFF level:* read, write, read gives an equal model. Byte identity is **not** promised for `GLOBALVARS.res`, `PARTYTABLE.res` and `REPUTE.fac` with the current GFF writer, which numbers fields depth-first where the game does not (`specs/saves.md` section 7). Typed views never re-serialise a resource they did not change.
7. **Partial saves.** A folder missing required files (for example one with only `savenfo.res` and `Screen.tga`) parses as an `OriginalSave` with `completeness: Partial { missing }`. It is not an error and not "no save". Classification calls it `invalid` with reason `incomplete: missing ...`. A folder whose present files fail to load is `invalid` with reason `unreadable: <file>: <code>`. Folders without a `Screen.tga` (autosaves carry `pifo.ifo` instead) are complete.
8. **Optional module state.** The nested module for `LASTMODULE` may be absent (an autosave); module state is `Option`, never an error.

### 2. Untrusted-input policy

- Sizes are taken from file metadata and checked against the limit **before** reading; reads are capped at the limit anyway (a file can grow between `stat` and `read`).
- No header-derived number is trusted: ERF entry count, both table extents, every entry extent, the per-resource size and the **sum** of the sizes (at most the archive length, which bounds overlapping-extent amplification to a factor of one) are validated with checked arithmetic against the real input length before any allocation sized from them. The key table and the resource table may not lie inside the header or overlap each other.
- Only version `V1.0` and the signatures `ERF `, `MOD `, `SAV `, `HAK ` are accepted. Archives with localized strings are `Unsupported`. Duplicate (name, type) pairs are kept in order and reported as a warning; lookup returns the first.
- Nested archives are opened lazily, only for resources of type `sav` (2057), one level per call, and never deeper than level 3 (`NestingTooDeep`). Nothing recurses.
- GFF parsing uses the limits of `specs/formats/gff.md` (depth 64, memory budget proportional to the input) after the per-file size limit.
- Failures carry a stable short code (`erf-bad-signature`, `file-too-large`, ...) and a message with counts and names of fields only, never file content. Scans write failure **records** (a `reason.txt` per save in a quarantine folder); a failing save is never copied, moved or modified.
- Parsers are covered by proptest (arbitrary and mutated bytes, whole folders), exhaustive truncation and byte-flip tests, and cargo-fuzz targets `sav_erf` and `save_files`.
- `saves intake` treats a downloaded zip as hostile: names, types, counts, sizes and compression ratios are validated from the central directory before any byte is written (no absolute paths, `..`, drive letters or `:`, control characters, reserved names, symlinks, special entries, encryption, executables by name or magic); sizes are enforced on the bytes actually produced; extraction goes to a staging directory and is renamed into `community/<source>/<pack-id>/` only on success. `source` and `pack-id` are slugs, so the destination cannot leave `community/`.

### 3. Limits

All limits are named constants in `crates/cotoroid-save/src/limits.rs` (and `saves_intake.rs` for zips), tested at the limit and at limit + 1. Each is the observed maximum times a factor of roughly 10 to 100.

| Limit | Value | Observed |
|---|---|---|
| Entries examined in one save folder | 64 | 6 |
| `savenfo.res` / `GLOBALVARS.res` / `PARTYTABLE.res` | 1 / 4 / 4 MiB | 1.7 KB / 57 KB / 30 KB |
| `pifo.ifo` / `Screen.tga` (not read) | 8 / 16 MiB | 57 KB / 192 KB |
| `SAVEGAME.sav` | 256 MiB | 17.8 MiB |
| Total bytes per save folder | 320 MiB | 18.1 MiB |
| ERF entries, outer / nested | 1,024 / 256 | 53 / 3 |
| ERF nesting levels | 3 | 2 |
| Single ERF resource | 64 MiB | 2.9 MiB |
| Names per global category | 65,536 | 809 |
| `ValBoolean` / `ValNumber` / `ValLocation` bytes | 8,192 / 65,536 / 98,304 | 102 / 369 / 2,400 |
| Global strings, variable name length | 4,096, 255 | 2, 21 |
| Entries in a `PARTYTABLE` list | 4,096 | 92 |
| Discovery depth below a scan root | **8** | 5 (see below) |
| Save folders per discovery root | 10,000 | 221 |

*Deviation from the proposal in `specs/saves.md`:* discovery depth is 8, not 4. The proposal was derived from the community pack placed directly under `saves/` (2 levels). A pack taken in through `saves intake` sits at `community/<source>/<pack-id>/` and keeps its own nesting, which puts the save folders 5 levels below the saves root. Zip limits: 2 GiB archive, 20,000 entries, 512 MiB per file, 4 GiB total, 200:1 expansion for entries above 1 MiB.

### 4. Classification and the index

Classification is **inferred**, never proven: a save cannot show which patch produced it. A save is checked against each profile's catalogue (`ContentCatalogue`, implemented for `ResourceManager`): the modules it visited, portrait textures, the base items of its inventory (`baseitems.2da` rows), its global variable names (`globalcat.2da`) and the player's class ids (`classes.2da` rows). A reference the catalogue cannot answer for is `Unknown` and never counts against a profile. Classes: `vanilla-consistent`, `k1cp-consistent`, `either`, `references-unknown-content`, `invalid`, plus `unclassified` when a profile could answer nothing. `saves.json` is deterministic (no timestamps, sorted, paths relative to the lab root), identifies a save by the SHA-256 of its files (name, size, hash, lower-cased and sorted), so copies collide, and records the checks behind every class.

### 5. Out of scope; a Cotoroid save schema is a later ADR

This ADR covers **reading original saves** and the container-level rewrite. It does not define how Cotoroid stores its own game state. A Cotoroid-native save schema (what the core serialises, versioning, migration from original saves, whether original `GLOBALVARS` ordering is kept) is a shared contract and will be decided by a separate, later ADR. Until then nothing in the repository writes a file in the original save format except the container round-trip tests and synthetic fixtures, and the `floor(n/8) + 1` boolean length is a reader-side convention, not a commitment for a future writer.

## Consequences

- Tests and tools select saves through `saves.json` and the typed views, not through hard-coded paths or ad hoc parsing.
- The game-state loader can start from `OriginalSave` without re-validating sizes, but must treat module state as optional and the nested GIT (the large part) as not yet interpreted.
- Fuzzing and the limits table are part of the contract; raising a limit needs a justification in this ADR's table.
- Original GFF bytes of `GLOBALVARS.res`, `PARTYTABLE.res` and `REPUTE.fac` are not reproducible until the GFF writer learns the game's field numbering; this affects no model-level guarantee.
- Open items stay recorded in `specs/saves.md` section 10 (autosave semantics, `globalcat.2da` order against the catalogue, `PC.utc`, `TIME_*` units).

## Alternatives considered

- **Fail the whole open when any file is bad.** Rejected: the scan needs per-file counts and categorised failures, and a partial folder is still useful evidence.
- **A separate `incomplete` class.** Rejected: the five classes are a stable vocabulary; `invalid` with a reason code keeps it small.
- **Reusing the general ERF reader of `cotoroid-formats`.** Rejected for the container: it lowercases key names, so a rewrite could not be byte-identical, and it accepts localized strings the save reader refuses. The formats crate is still used for GFF and 2DA.
- **Parsing every nested GFF during a scan.** Rejected: the GITs dominate the cost (2 minutes in a debug build for a large corpus). The default scan reads the header and tables of the archive and one module IFO; nested GFFs are parsed on demand.
- **Following symlinks inside a save folder.** Rejected: a downloaded folder must not be able to make the reader open files outside it.
