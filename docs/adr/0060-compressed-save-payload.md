<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0060: Compressed save payload (container format 2)

- **Title:** A Cotoroid save stores its payload as one zstd frame: level 6, long-distance matching, a 2^27-byte window. The header keeps describing the decompressed payload. Format 1 files stay readable.
- **Status:** Accepted (2026-11-22: zstd-6 long). Amendment 1 (2026-11-22): format 1 is no longer read; `saves cotoroid compact` removed.
- **Date:** 2026-11-22
- **Protocol:** Unchanged (v41). The world and the payload are unchanged; only the container changes.
- **Save schema:** Unchanged. The container's format version goes from 1 to 2.
- **Amends:** ADR-0031 decision 3 (the file layout).
- **Sources:**
  - the save-size programme (stages 1 and 2: ADR-0031 amendments 29 to 33, ADR-0059);
  - the measurements of 2026-11-22 (below).

## Context

Stage 2 slimmed the payload. What it still holds is state, with repetition that only a compressor removes: names, ids, small structs of the same shape. The compressor was to be chosen on the final payload, so the choice was measured on four saves from successive stages of a playthrough, each slimmed and re-saved by this build:

| Save | Slimmed | zstd-3 | zstd-6 | zstd-6, long | zstd-19 | brotli-11 | deflate-6 | lz4 |
|---|---|---|---|---|---|---|---|---|
| Early | 1.32 MB | 0.22 | 0.20 | 0.21 | 0.18 | 0.17 | 0.26 | 0.37 |
| Mid | 3.71 MB | 0.62 | 0.58 | 0.59 | 0.52 | 0.47 | 0.77 | 1.11 |
| Late | 7.69 MB | 1.25 | 1.16 | 1.17 | 1.02 | 0.93 | 1.57 | 2.29 |
| End game | 10.41 MB | 1.78 | 1.66 | 1.68 | 1.49 | 1.33 | 2.32 | 3.29 |

Speed on the end-game save, on a development machine (release build, one thread):

| Method | Compress | Decompress |
|---|---|---|
| zstd-3 | 16 ms | 7 ms |
| zstd-6, long | 56 ms | 7 ms |
| zstd-19 | 1.4 s | 7 ms |
| brotli-11 | 8.5 s | 17 ms |
| deflate-6 | 170 ms | 14 ms |

The saves already on disk were never slimmed. Compacting them only recompresses them, and long-distance matching decides the result there. On the 222 MB end-game original:

| Method | Size |
|---|---|
| zstd-6 | 18.1 MB |
| zstd-6, long | **9.6 MB** |
| zstd-3, long | 10.2 MB |
| zstd-19, long | 7.9 MB, in 8.8 s |

## Decision

1. **Compressor.** zstd (the `zstd` crate, which builds the reference C library):
   - level 6;
   - long-distance matching on;
   - window log 27 (128 MB);
   - one thread, no checksum (the file has its own digests), no dictionary.

   Brotli at level 11 is about 20% smaller but more than a hundred times slower to write, which an autosave cannot afford. Plain zstd loses half its ratio on unslimmed saves. Level 6 with long matching is within 1% of the best zstd level that is cheap enough to write, on both kinds of save.

2. **Layout of format 2.** As format 1 (ADR-0031 decision 3), except:
   - the prefix's version is 2;
   - the section after the header is the **stored payload**, one zstd frame (`stored length` u64 LE, then the frame);
   - the trailing SHA-256 covers the file as stored.

3. **Header.**
   - `format_version` is 2 and `payload_encoding` stays `csb1`.
   - A new field, `payload_compression: "zstd"`, appears only in format 2.
   - `payload_bytes` and `payload_sha256` describe the **decompressed** CSB, exactly as in format 1. The exact-restore check (ADR-0031 decision 2), ADR-0055 migrations and every tool that reads the payload are therefore unchanged.

4. **Reading.**
   - Format 1 and format 2 are both read. Any other version is refused, as before.
   - The stored payload is limited to `MAX_PAYLOAD_BYTES` (256 MB), and so is the decompressed size.
   - Decompression is bounded: the decompressor gets exactly `payload_bytes` of room, and a frame that would produce more, or less, is refused. It also refuses a window larger than 2^27.
   - A failure is `NativeError::Decompress`, code `decompress`, and never a panic. A save is untrusted input.

5. **Writing.** This build writes format 2 only. Writing is deterministic: the same payload, the same library version and the same parameters give the same bytes. Outside tests nothing depends on that, because identity is the decompressed payload's digest.

6. **Existing saves.** `cotoroid-cli saves cotoroid compact [--apply]` rewrites the Cotoroid saves folder in format 2:
   - It is a dry run unless `--apply` is given.
   - For each file it reads it, writes the new file to a temporary path, parses that back, checks that the payload digest is unchanged, then renames it over the original.
   - The payload is not changed, so the run, the restore and every hash are those of the original save.
   - It never touches saves of the original game or downloaded saves (AGENTS.md rule 2), nor anything other than `.cotsav` files.

## Consequences

- An end-game save goes from 222 MB (format 1, before stage 2) to about 1.7 MB.
- Writing an end-game save costs about 56 ms more (release build); reading it costs about 7 ms more.
- A build from before this ADR cannot read a format 2 save. It refuses it with `unsupported-version:2`, and does not misread it.
- A new third-party dependency, `zstd` and `zstd-safe` (BSD-3-Clause, now allowed in `deny.toml`), with `zstd-sys` (BSD-3-Clause and BSD-2-Clause), which builds the zstd C library. All are GPL-3.0-compatible.

## Tests

In `native::container::tests`:
- format 2 round trips, and its bytes are the same twice;
- a format 1 file still parses;
- a header claiming fewer or more bytes than the frame holds is refused;
- a corrupt frame is refused;
- the mutation and arbitrary-bytes proptests cover format 2.

The CLI's `compact` has tests for the dry run, for `--apply`, and for a file left as it was when the check fails.

## Amendment 1 (2026-11-22): format 2 is the only format

- **Why.** Every Cotoroid save was converted: those of protocol 41 by `saves cotoroid compact --apply`, the older ones by restoring and saving them again (ADR-0055 amendment 3). Protocol 41 in format 2 became the baseline.
- **Decision.** `NativeSave::parse` and Godot's header-only reader (`session_save::read_header`) accept format 2 only; format 1 is refused as `unsupported-version:1`. `FORMAT_VERSION_PLAIN`, `NativeSave::to_plain_bytes` and the `saves cotoroid compact` command (decision 6) are removed. Decisions 1 to 5 are unchanged.
- **Tests.** `native::container::tests::a_format_1_file_is_refused_since_the_protocol_41_baseline_adr0060` replaces the format 1 read test.
