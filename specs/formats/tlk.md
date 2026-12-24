# TLK V3.0 (talk table, `dialog.tlk`)

Implementation: `crates/cotoroid-formats/src/tlk.rs`. Where the reader differs from the draft decisions below, the "Real files" section says so; the code and its tests are authoritative.

Resource type id 2018 (xoreos `src/aurora/types.h` L87). A talk table maps a **StrRef** (a number) to a text string and, optionally, to a voice-over resref. KotOR I uses one table per installation: `dialog.tlk` (`dialogf.tlk` is the optional feminine companion, see below). GFF `CExoLocString` fields, 2DA cells and scripts carry StrRefs, not text.

This spec was written from the reference sources only. No real `dialog.tlk` was opened. Real-file facts from a scan of the reference installs are in the last section.

## References

Commits confirmed with `git -C <tools>/<dir> rev-parse --short HEAD` (read-only; all under `<lab>/tools/`):

| Project | Commit | Files read |
|---|---|---|
| xoreos (GPL-3.0) | `6774724d` | `src/aurora/talktable_tlk.cpp`, `talktable_tlk.h`, `talktable.cpp`, `talkman.cpp`, `language.h`, `types.h`, `locstring.cpp`, `aurorafile.cpp`; `src/engines/kotor/kotor.cpp`, `kotor2/kotor2.cpp`; `src/common/encoding.cpp`, `memreadstream.cpp` |
| reone (GPL-3.0) | `9417f636` | `src/libs/resource/format/tlkreader.cpp`, `tlkwriter.cpp`, `src/libs/resource/talktable.cpp`, `strings.cpp`, `src/libs/system/binaryreader.cpp`, `include/reone/system/binaryreader.h` |
| KotOR.js (GPL-3.0) | `002dfe03` | `src/resource/TLKObject.ts`, `TLKString.ts`, `CExoLocString.ts`, `src/enums/resource/TLKStringFlags.ts`, `src/managers/TLKManager.ts` |
| PyKotor (oracle only, licence unclear) | `5b7fb9c6` | `Libraries/PyKotor/src/pykotor/resource/formats/tlk/io_tlk.py`, `extract/talktable.py`, `common/language.py`, `extract/installation.py` |

PyKotor was read for behaviour only; nothing from it is reproduced. KotOR.js file notes: it is the only reference that reads `soundLength` as an integer (see "Where the references disagree").

## Byte layout

All integers little-endian. File = header (20 bytes) + entry table (40 bytes x count) + string block.

### Header (20 bytes)

| Offset | Size | Field | Evidence |
|---|---|---|---|
| 0 | 4 | signature `TLK ` (with trailing space) | xoreos `talktable_tlk.cpp` L40, L61; KotOR.js `TLKObject.ts` L56 (read, not checked) |
| 4 | 4 | version `V3.0` | xoreos L41, L64 (also accepts `V4.0`, Jade Empire, see below); reone `tlkreader.cpp` L34 reads 8 bytes `TLK V3.0` and compares |
| 8 | 4 | language id (u32) | xoreos L67; reone L36 (read and discarded); KotOR.js L58; PyKotor `io_tlk.py` L57 |
| 12 | 4 | string count N | xoreos L69; reone L37; KotOR.js L59 |
| 16 | 4 | string-entries offset S (start of the string block, from file start) | xoreos L77; reone L38; KotOR.js L60 |

The entry table starts at byte **20**, fixed. xoreos hard-codes 20 for V3 (`talktable_tlk.cpp` L73, with the comment that V4 added a table-offset field); KotOR.js seeks to 20 (L63); reone and PyKotor read sequentially after the header. No reference uses `S` to find the end of the table.

### Entry (40 bytes), entry i at `20 + 40*i`

| Offset | Size | Field | Notes |
|---|---|---|---|
| 0 | 4 | flags | bit 0 `0x1` text present, bit 1 `0x2` sound (resref) present, bit 2 `0x4` sound length present. xoreos `talktable_tlk.h` L75-79; reone `tlkreader.cpp` L27-31; KotOR.js `TLKStringFlags.ts` |
| 4 | 16 | sound resref | NUL padded; 16 bytes with no NUL are possible. xoreos reads it as 16-byte ASCII (`readStringFixed`, `createString` appends a NUL and so cuts at the first NUL, `encoding.cpp` L287-295); reone `readString(16)` cuts at the first NUL and lower-cases (L49-50); KotOR.js removes everything from the first NUL (L77) |
| 20 | 4 | volume variance (u32) | unused by all engines (xoreos header comment L90 "Unused"); reone skips it |
| 24 | 4 | pitch variance (u32) | unused (xoreos L91) |
| 28 | 4 | text offset, **relative to S** | xoreos adds `stringsOffset` at read time (L100); reone `S + off` (L60); KotOR.js `subarray(S + off ...)` (L87, L98); PyKotor `off + S` (L98) |
| 32 | 4 | text length in bytes | no terminator is counted or required |
| 36 | 4 | sound length, f32 seconds | xoreos `readIEEEFloatLE` (L102) and comment "In seconds" (`talktable_tlk.h` L92); reone `readFloat` (L56); PyKotor `read_single` (L85). KotOR.js reads it as **u32** (see below) |

Absolute text position = `S + offset`, extent `[S + offset, S + offset + length)`.

### V4.0 (Jade Empire)

xoreos alone reads `V4.0` (header gains a table-offset field; entries are `soundID u32, offset u32, length u16`; `talktable_tlk.cpp` L74-75, L107-114). Not a KotOR format. **Cotoroid rejects it** as an unsupported version.

## Size formula and canonical form

```
table_end  = 20 + 40 * N
file_size  = S + sum(length_i)            (canonical files)
S          = table_end                    (canonical files)
offset_0   = 0
offset_i   = offset_{i-1} + length_{i-1}  (canonical: strings stored contiguously, in entry order, no gaps, no overlap, no tail)
```

Writers in the references produce exactly this: reone `tlkwriter.cpp` L43-55 (running offset), L61 (`S = 20 + 40 * count`), L78-80 (strings in order); KotOR.js `toExportBuffer` L206-224; PyKotor writer L120-171.

A file is **canonical** for byte-identical round trip when all of these hold:

1. `S == 20 + 40*N`.
2. `offset_0 == 0`, `offset_i == offset_{i-1} + length_{i-1}` for every i (including entries whose text flag is clear and entries whose length is 0: they occupy zero bytes at the running offset only if their `offset` field equals that running value; a clear-text-flag entry with some other `offset`/`length` makes the file non-canonical).
3. `file_size == S + sum(length_i)` (no trailing bytes, no gaps).
4. A writer that re-emits every raw field unchanged (flags including unknown bits, all 16 resref bytes, volume, pitch, the f32 bit pattern, the raw text bytes) reproduces the file.

For a round trip that does not depend on canonicality, keep per-entry `offset` and `length` verbatim and a copy of the string block (or the gap bytes). Decision below.

None of the reference writers is lossless: reone always writes flags `7`, language `0`, volume/pitch/sound length `0` (`tlkwriter.cpp` L59, L65, L71-75); KotOR.js clears the resref when the sound bit is clear (`TLKObject.ts` L240) and writes sound length 0 when its bit is clear (L245); PyKotor writes volume, pitch and sound length as 0 (`io_tlk.py` L165-169).

## Text, encodings and languages

Text is stored as raw bytes in the code page of the language, **not** NUL-terminated. Embedded NULs are possible in principle: xoreos `readString` stops at a NUL (`encoding.cpp` L304-312), reone `readString` cuts at the first NUL (`binaryreader.cpp` L107-114), KotOR.js strips from the first NUL (L98); PyKotor does not cut.

Language ids and code pages the engines know for KotOR (the header's language id is the **ungendered** id; xoreos `talktable_tlk.h` L59):

| Id | Language | Code page (xoreos) | Source |
|---|---|---|---|
| 0 | English | CP1252 | xoreos `kotor.cpp` L189 (identical in `kotor2.cpp` L170) |
| 1 | French | CP1252 | L190 |
| 2 | German | CP1252 | L191 |
| 3 | Italian | CP1252 | L192 |
| 4 | Spanish | CP1252 | L193 |
| 5 | Polish | CP1250 | L194 |
| 128 | Korean | CP949 | L195 |
| 129 | Chinese Traditional | CP950 | L196 |
| 130 | Chinese Simplified | CP936 | L197 |
| 131 | Japanese | CP932 | L198 |

PyKotor's `Language` enum (`common/language.py` L10-, L128-133) has the same values for 0-5 and 128-131 and many additions of its own (not KotOR ids; it also gives Polish `cp1250`, `get_encoding` L154-). xoreos's `Aurora::Language` enum (`language.h` L46-65) is an internal index (Czech = 6, Hungarian = 7, ...), **not** a file id; only the `Declaration` tables above give file ids. Gendered ids for locstring languages are `2*id + gender` (`language.h` L106-109); that applies to GFF locstring language fields, not to the TLK header.

How each engine uses the language id and encoding:

* xoreos: decodes with the configured encoding of the current language (`TalkManager::addTable` passes `LangMan.getCurrentEncoding()`, `talkman.cpp` L83; `TalkTable_TLK::readString` L132-135; encoding `kEncodingInvalid` yields the text `[???]`). It does **not** check that the header language id matches. It also runs `LangMan.preParseColorCodes` on the bytes before decoding (L130; `language.cpp` L284-), which rewrites `<cRRGGBB>`-style markup. That is presentation, not part of the file format; our reader returns the bytes untouched.
* reone: ignores the language id and returns the bytes as a `std::string` without conversion (`tlkreader.cpp` L36, L60).
* KotOR.js: ignores the language id; decodes with `TextDecoder('latin1')` (L88) (under the WHATWG Encoding Standard the label `latin1` is windows-1252; this is general knowledge, not read from the sources here).
* PyKotor (oracle): decodes with `Language(...).get_encoding()` (L99).

### `dialogf.tlk` and gender

xoreos loads both `dialog` and `dialogf` for the main table (`kotor.cpp` L291, `TalkMan.addTable("dialog", "dialogf", false, 0)`), and `live1`/`live1f` as the "alt" table when a `live1` key exists (L293-294). A missing file is tolerated (`talkman.cpp` L58-77); both missing is an error (L85-86). Lookup (`TalkManager::find`, L159-176): iterate the tables from highest priority; **only when the requested gender is female**, test the female table first with `hasEntry` (`strRef < entry count`, `talktable_tlk.cpp` L142-144); otherwise or on a miss use the male table. So a female entry with an empty text still wins over a non-empty male one.

reone, KotOR.js and (for `get`) PyKotor load only `dialog.tlk` (reone `strings.cpp` L30; KotOR.js `TLKManager.ts` L87). PyKotor's `Installation` models `dialogf.tlk` (`installation.py` L154, L766-768) and its docstring says it belongs to the **Polish** K1 release (L1152). This is a secondary source; the T1 scan should record whether the install has a `dialogf.tlk`.

Structure of `dialogf.tlk` is identical to `dialog.tlk`.

## StrRef semantics

A StrRef is a `u32` in the files that store it (a GFF `StrRef`/locstring field is usually read as `i32`).

| Value | xoreos | reone | KotOR.js | PyKotor (oracle) |
|---|---|---|---|---|
| `0xFFFFFFFF` (-1) | `kStrRefInvalid` (`types.h` L447); `TalkManager::getString` / `getSoundResRef` return "" (`talkman.cpp` L135-136, L149-150); `LocString::getStrRefString` also returns "" (`locstring.cpp` L107-109) | negative: `Strings::getText` returns "" (`strings.cpp` L41-42) | callers test `!= -1` / `> -1` (`CExoLocString.ts` L64; `ItemProperty.ts` L17 and others); `GetStringById(-1)` indexes an array: `undefined` | `string(-1)` returns "" (`talktable.py` L59-60) |
| `0 <= r < N` | the entry | the entry | the entry | the entry |
| `r >= N` (no high bits) | `hasEntry` false, no table has it, returns "" (`talkman.cpp` L138-140; `talktable_tlk.cpp` L147-149) | returns "" (`strings.cpp` L41-42); `getSoundText` likewise (L50-52) | `TLKStrings[r]` is `undefined`; `GetStringById(...).Value` throws `TypeError`; `CExoLocString.getValue` guards with `?.` (L65) | returns "" (`talktable.py` L66-67, L94-95) |
| any of the top 8 bits set (`r & 0xFF000000 != 0`) | "use the alternate tables" flag: search `_tablesAlt` with `r & 0x00FFFFFF`, then fall back to the main tables with the masked value (`talkman.cpp` L178-198) | no special meaning: value is out of range, so "" | no special meaning | no special meaning |

Notes:

* xoreos treats **all four high bytes** as the flag, not only `0x01000000`. In KotOR the alt table is the optional `live1.tlk`. The NWN convention of bit 24 = "custom TLK" is the same mask in practice for ids below `0x02000000`.
* xoreos quirk, as read: `TalkManager::getString` calls `table->getString(strRef)` with the **unmasked** value (`talkman.cpp` L142), while `find` masked its own copy. A flagged StrRef is found by `hasEntry(masked)` but then looked up with the unmasked value, which is `>= N`, and yields "". Treat as an xoreos bug, not behaviour to copy.
* The maximum addressable StrRef by the xoreos mask is `0x00FFFFFF`, so a table of more than 16,777,216 entries is not addressable there.
* No reference rejects or reports an out-of-range StrRef as an error; the result is "no text". Cotoroid's lookup returns `None`/empty and counts the miss (decision below).

## Entries whose flags lack bits

| Case | xoreos | reone | KotOR.js | PyKotor (oracle) |
|---|---|---|---|---|
| text bit clear | text never read, stays empty (`talktable_tlk.cpp` L117-119); offset/length ignored | text not read, empty (`tlkreader.cpp` L58-61) | `Value` "" and `StringLength` 0 (`TLKObject.ts` L97-99, L106); `getDisplayText` "" if the bit is clear (`TLKString.ts` L78-81) | reads the text at the offset **regardless** of the bit (`io_tlk.py` L92-101); the bit is kept as `text_present` |
| text bit set, length 0 | empty | empty (reads 0 bytes) | empty (`strLen > 0` guard L97) | empty |
| sound bit clear | `getSoundResRef` returns the stored resref **regardless of the flag** (`talktable_tlk.cpp` L156-161) | resref kept **regardless** (L49-63), lower-cased | `SoundResRef` "" (L101-102 `hasSound ? ... : ''`) | resref kept as `voiceover`; flag kept |
| sound-length bit clear | value read and available (no flag test) | value read, discarded (L56) | `SoundLength` forced 0 (L107) | value read; flag kept |
| bits above bit 2 | ignored | ignored | `flags` kept in the record | ignored |

## Offset and length validation

* xoreos: none at load. Entry table reads are checked reads, so a truncated table throws (`readChecked`). `_entries.resize(stringCount)` is done before any size check (L69-70): a huge count allocates or throws `bad_alloc`. At access time: `seek(entry.offset)` on a memory stream throws if the offset is beyond the end (`memreadstream.cpp` L76-82); the length is clamped to the remaining bytes (`talktable_tlk.cpp` L125); the sum `offset + stringsOffset` is a `u32` and wraps (L100).
* reone: none; reads with `readString(int len)` at `S + off` (`tlkreader.cpp` L60; `binaryreader.h` L56-60); a short read throws `EndOfStreamException` (`binaryreader.cpp` L110-112); `len` is an `int`, so a length >= 2^31 becomes negative. The whole table is read eagerly; any bad entry that has the text bit set fails the load, even if never looked up.
* KotOR.js: none; `Uint8Array.subarray` clamps, so an extent past the end silently gives a short or empty string (`TLKObject.ts` L98). Records are read with a `BinaryReader`; behaviour for a truncated table was not examined.
* PyKotor (oracle): none; `ValueError` only for a bad signature or version (L61-66).
* No reference checks `S >= 20 + 40*N`, that extents are in order or disjoint, or that the header language id matches the game's configured language.

## Where the references disagree

| Topic | xoreos | reone | KotOR.js | PyKotor (oracle) | Cotoroid |
|---|---|---|---|---|---|
| Signature/version | `TLK ` + `V3.0` or `V4.0` | `TLK V3.0` (8 bytes) | not checked | `TLK ` / `V3.0` | `TLK ` + `V3.0` only |
| Table location | fixed 20 | sequential | seek 20 | sequential | fixed 20 |
| Sound length type | f32 | f32 (discarded) | **u32 integer**: reads (`TLKObject.ts` L82) and writes (L245) the raw bits as an unsigned number, so a float is shown as a huge integer, but the bits survive when the sound-length bit is set | f32 | f32 (keep bits) |
| Text if text bit clear | empty | empty | empty | **reads text anyway** | empty text; keep `offset`/`length` raw |
| Resref if sound bit clear | returned | returned | "" | returned | keep raw bytes; accessor ignores the flag |
| Resref case | as stored | lower-case | as stored (trimmed on display) | `ResRef` | lower-case at the accessor, raw bytes kept |
| Language id use | decoding by game's current language | ignored | ignored (latin1) | decodes by the file's id | use the file's id, report if unknown |
| Bad extent | clamp / seek throws (lazy) | load throws (eager) | clamped silently | per-reader | reject at load, strict |
| Alt-table flag | any high-byte bit | none | none | none | decoder-level, see decisions |

## Decisions for cotoroid-formats

Reader shape: `Tlk::parse(&[u8])` (dialog.tlk is a few tens of MB at most, but a `Read + Seek` `TlkIndex` as for BIF is acceptable later). The model keeps, per entry, the **raw** fields: `flags: u32`, `sound_resref: [u8;16]`, `volume_variance: u32`, `pitch_variance: u32`, `offset: u32`, `length: u32`, `sound_length_bits: u32`. Text stays as bytes (slice into the input or an owned blob); decoding is on demand and never part of the parse.

Rejected (`Err`):

* input shorter than 20 bytes; signature not `TLK `; version not `V3.0` (`V4.0` gets its own "unsupported" message; anything else "unknown").
* `20 + 40*N` (computed in `u64`) greater than the input length.
* `N` greater than `2^24` (the largest StrRef space xoreos can address; also bounds allocation). The limit is checked before any allocation.
* `S < 20 + 40*N` (string block overlapping the table) or `S > input length`.
* For every entry with the text bit set and `length > 0`: `S + offset + length` (in `u64`) greater than the input length.
* A single entry `length` greater than 1 MiB (mirrors a sane cap; not a reference behaviour; revisit after the T1 scan).

Accepted and reported (a `TlkReport`/diagnostics list, not an error):

* unknown flag bits (> bit 2); language id not in the table above; text bit clear but `length != 0` or `offset != running offset`; sound bit clear but resref bytes non-zero; sound-length bit clear but the value is non-zero; overlapping or out-of-order extents; gaps between strings; trailing bytes after the last string; embedded NUL inside a text; NaN or negative sound length; resref bytes after the first NUL non-zero; resref longer than 16 without NUL (kept).
* `canonical: bool`, true only when conditions 1-3 under "Size formula and canonical form" hold. Non-canonical files round-trip only through the "verbatim" writer (keeps every raw offset/length and re-emits the original string block bytes and tail).

Text decoding: by the table above. CP1252 uses the same bijective mapping as the GFF reader (every byte round-trips, undefined bytes map to private-use or C1 control characters), CP1250 for Polish. CJK ids (128-131) are parsed (bytes kept) but decoding is `Unsupported(codepage)` until a decision on a code-page dependency is made (`cargo deny` licences). Never panic on invalid bytes.

Accessors: `entry(strref: u32) -> Option<&TlkEntry>`; `None` for `strref >= N`; `0xFFFFFFFF` is `None` without being counted as a miss. The high-byte alt-table flag is handled by a layer above `Tlk` (the resource/talk-table manager), not by the format: `strref & 0xFF000000 != 0` selects the alt table with `strref & 0x00FFFFFF`, and the **masked** value is passed to the lookup (do not copy the xoreos unmasked-lookup quirk). The text accessor honours the text bit (clear = no text); the resref accessor honours the sound bit (clear = no resref) and lower-cases; raw access is available.

Writer: canonical layout (`S = 20 + 40*N`, running offsets); fields written from the raw values, flags verbatim. The model builder must not derive flags from content (unlike KotOR.js `syncFlagsFromContent`). Round-trip tests: hand-built bytes (canonical, with and without gaps, flags 0/1/3/7), proptest of `parse(write(m)) == m`, fuzz target for `parse`.

## Open questions

1. Do real `dialog.tlk` files have entries where the text bit is clear but offset/length are non-zero? Does the real file use flags `7` throughout, or `5`/`3`/`0` for some entries? (T1)
2. Are real files canonical (condition 1-3)? Is there a tail after the last string?
3. Do real strings contain NUL terminators inside the counted length? (xoreos/reone cut at NUL; the length would then be one larger than the visible text.)
4. Is the K1CP-patched `dialog.tlk` (if shipped) different in language id, count or canonicality from the base game's?
5. Is there a `dialogf.tlk` in the reference installs (the PyKotor docstring says only Polish K1)?
6. CJK code pages: needs a licensed decoder dependency decision before ids 128-131 can be decoded.
7. Whether the alt-table (`live1.tlk`) path is needed at all for a KotOR I install.

## Real files (structure observed)

Observed with `cotoroid-cli formats scan --profile <p> --all-modules` and `inspect tlk` on the two reference installs (counts only).

| | vanilla `dialog.tlk` | k1-patched `dialog.tlk` |
|---|---|---|
| Size | 5,394,446 bytes | 5,400,520 bytes |
| Header language id | 0 (English) | 0 (English) |
| Entries (N) | 49,265 | 49,297 (+32) |
| String offset S | 1,970,620 (= 20 + 40 N) | 1,971,900 (= 20 + 40 N) |
| Flags `0x7` (text, sound, sound length) | 48,560 | 48,592 |
| Flags `0x6` (sound, sound length; no text) | 398 | 398 |
| Flags `0x8000` (bit 15 only) | 307 | 0 |
| Flags `0x0` | 0 | 307 |
| Empty texts (length 0) | 705 (all the `0x6` and `0x8000` entries) | 705 (all the `0x6` and `0x0` entries) |
| Offset stored for an empty text | **0** | **the running offset** (end of the previous text) |
| Entries with text bit set and length 0 | 0 | 0 |
| Volume variance, pitch variance | all 0 | all 0 |
| Longest text | 7,531 bytes | 9,095 bytes |
| Texts decoded as Windows-1252 | 48,560 of 48,560 | 48,592 of 48,592 |
| Texts containing a NUL byte | 0 | 0 |
| Gaps, overlaps, trailing bytes | none | none |
| Canonical (see below) and byte-exact after `Tlk::parse` + `to_bytes` | yes / yes | yes / yes |
| Lazy reader (from a `Read + Seek`) equals the slice reader | yes | yes |

* **Two conventions for empty texts.** Both files are contiguous and in entry order, but the unpatched game stores offset 0 for an empty entry, while the K1CP file (rewritten by a different tool) stores the running offset. The model remembers which one it read (`EmptyOffsets`), and the writer reproduces either, so both files round trip byte for byte. The draft's "canonical" definition (running offset for every entry) matched only the K1CP file.
* **Unknown flag bit.** 307 vanilla entries carry the bit `0x8000` with no text and no sound; K1CP clears it. Nothing reads it. It is reported (`unknown_flag_bits`) and preserved.
* Neither install has a `dialogf.tlk`.
* No entry has the text bit clear with a non-empty extent in vanilla; in K1CP the 705 empty entries have a non-zero offset, which the report does not count as an extent once it matches the running offset.
* PyKotor oracle (`tooling/crosscheck/layout_walkmesh_crosscheck.py`): entry count and language id agree; for every entry the SHA-256 and length of the text bytes and the lowercased voice-over resref agree (0 of 49,265 differ in vanilla, 0 of 49,297 in k1-patched).

## Decisions as implemented

Differences from the draft decisions above:

* `Tlk::parse` is not the only reader: `TlkIndex` validates the header and table and decodes one string at a time (from a slice or a `Read + Seek`); `Tlk` is the full model. They share one validation core.
* An entry with the text bit set and length 0 is "present but empty": its offset is neither validated nor followed, in either reader (the fuzzer found the two readers disagreeing before this was fixed).
* The text-bit-clear entries are not range checked. The per-entry length cap is 1 MiB, the entry cap `2^24`.
* Out-of-range StrRefs and `0xFFFFFFFF` give `None`; the high-byte alternate-table flag is not interpreted by the format layer.
* Only Windows-1252 languages (ids 0 to 4, and unknown ids) are decoded; Polish and the CJK ids return `UnsupportedCodePage` (the bytes stay available). Neither install needs them.
* `Tlk::parse` has a memory budget (64 bytes of decoded text per input byte plus 1 MiB) against files whose extents overlap.
