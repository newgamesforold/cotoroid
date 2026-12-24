# LYT (area layout) and VIS (room visibility), text formats

Implementation: `crates/cotoroid-formats/src/lyt.rs` and `vis.rs`, sharing `textfmt.rs` for line splitting. Where the readers differ from the draft decisions, the "Real files" and "Decisions as implemented" parts say so.

Resource type ids (xoreos `src/aurora/types.h` L176-177): LYT 3000, VIS 3001. Both are line-oriented ASCII text resources named after the module (KotOR.js loads them by the area name: `loadVis` `src/module/ModuleArea.ts` L1240-1243, `loadLayout` L1254-1257). They carry no game logic: LYT places the room models of an area in world space and lists door hooks; VIS says which rooms are drawn when the camera is in a given room.

No real LYT or VIS file was opened to write this spec. Real-file structure is in the last section.

## References

Commits confirmed with `git -C <tools>/<dir> rev-parse --short HEAD` (read-only):

| Project | Commit | Files read |
|---|---|---|
| xoreos (GPL-3.0) | `6774724d` | `src/aurora/lytfile.cpp`, `lytfile.h`, `visfile.cpp`; `src/common/streamtokenizer.cpp`, `strutil.cpp`; tests `tests/aurora/lytfile.cpp`, `visfile.cpp` (hand-built text, not game files); consumer `src/engines/kotorbase/area.cpp` |
| reone (GPL-3.0) | `9417f636` | `src/libs/resource/format/lytreader.cpp`, `visreader.cpp`, `include/reone/resource/format/visreader.h`, `include/reone/resource/layout.h`, `include/reone/resource/types.h`, `src/libs/system/textreader.cpp` |
| KotOR.js (GPL-3.0) | `002dfe03` | `src/resource/LYTObject.ts`, `VISObject.ts`, `src/interface/resource/ILayout*.ts`, `src/module/ModuleArea.ts` |
| PyKotor (oracle only, licence unclear) | `5b7fb9c6` | `Libraries/PyKotor/src/pykotor/resource/formats/lyt/io_lyt.py`, `vis/io_vis.py` |

PyKotor was read for behaviour only; nothing from it is reproduced. The PyKotor test fixtures (`tests/files/test.lyt`, `test.vis`) were deliberately **not** opened: their provenance is unknown and they may derive from game content.

## LYT

### Shape

```
#MAXLAYOUT ASCII
filedependancy <name>.max
beginlayout
   roomcount N
      <model> <x> <y> <z>               (N lines)
   trackcount N
      <name> <x> <y> <z>                (N lines)
   obstaclecount N
      <name> <x> <y> <z>                (N lines)
   doorhookcount N
      <room> <name> <u> <x> <y> <z> <qx> <qy> <qz> <qw>   (N lines)
donelayout
```

Evidence for the order and indentation: the xoreos test text (`tests/aurora/lytfile.cpp` L32-60: 3-space counts, 6-space data, first line `#MAXLAYOUT ASCII`, `filedependancy` before `beginlayout`) and the KotOR.js writer (`LYTObject.ts` L235-280, same order and indentation). The test text is synthetic; whether real files match is a T1 question.

`filedependancy` is the engines' spelling (xoreos `lytfile.cpp` L73 comment: "It's spelled 'dependency', BioWare"). The value is a file name (`foobar.max` in the xoreos test) and is not used for anything.

### Directives each engine accepts

| Directive | xoreos | reone | KotOR.js | PyKotor (oracle) |
|---|---|---|---|---|
| `#...` comment | any line whose first token starts with `#` is skipped (L70-71) | not special; a `#` line is just another unknown first token | only the exact line `#MAXLAYOUT ASCII` is a header token (L58-59); any other `#` line becomes a DATA line (L79-83) | not special |
| `filedependancy` | stored (L72-75). `strings[1]` is read without a length check | ignored | stored; needs a trailing space (`startsWith('filedependancy ')`, L60-62) | ignored |
| `beginlayout` | ignored (L189) | switches state `None -> Layout` (L45-47) | `inLayout = true` (L105-107) | not special |
| `roomcount N` | read N room lines, exactly 4 tokens each (L76-96) | read N lines until the count is reached (L52-65) | switches mode to ROOMS; **N is ignored**, every following DATA line belongs to the mode until the next count line (L114-119, L154-167) | `int(tokens[1])` lines (L39-40, L53-62) |
| `trackcount N` | skip N lines (L98-107) | ignored | mode TRACKS, `>= 4` tokens (L121-126, L169-182) | N lines, `>= 4` tokens (L64-73) |
| `obstaclecount N` | skip N lines (L109-118) | ignored | mode OBSTACLES, `>= 4` tokens (L128-133, L184-197) | N lines (L75-84) |
| `doorhookcount N` | N lines, exactly 10 tokens (L161-187) | ignored | mode DOORS, `>= 10` tokens (L135-140, L199-220) | N lines, `>= 10` tokens (L86-102) |
| `artplaceablecount N` | N lines, exactly 4 tokens (L120-139); not KotOR (Jade/NWN2 style) | ignored | falls into the DATA rule | not special |
| `walkmeshRooms N` | N lines of one token; marks matching rooms `canWalk` (L141-159); comment says "Only relevant for Jade" | ignored | falls into the DATA rule | not special |
| `donelayout` | stops parsing (L191-193) | state `Layout -> None`; parsing continues (L50-51) | `inLayout = false`, mode NONE; parsing continues (L109-112) | not special |
| anything else | **throws** "Unknown token" (L194-196) | ignored in state None / Layout | DATA line (ignored when outside a mode or outside the layout, L143-146, L222-224) | indexes `tokens[0]`, fine unless the line is empty |

Directive matching is **case-sensitive** and exact in all four (`walkmeshRooms` in xoreos is the one mixed-case keyword).

### Data lines

Room / track / obstacle: `name x y z`. xoreos reads the name unchanged (`_rooms[i].model`, L91) and the three floats; reone lower-cases the room name (`lytreader.cpp` L71); KotOR.js keeps case (`LYTObject.ts` L157) but compares room names case-insensitively when it re-sorts the area's rooms (`ModuleArea.ts` L1262-1271) and **skips** layout rooms whose name is empty or `****` (L1264-1266).

Door hook: the three engines that read it agree on the **token positions of the KotOR.js and PyKotor layout** and xoreos disagrees:

| Token | KotOR.js (L199-216) | PyKotor (oracle, io_lyt.py L92-101) | xoreos (L176-186) |
|---|---|---|---|
| 0 | room | room | room |
| 1 | name | door | name |
| 2 | **ignored** (writers emit `0`: KotOR.js L271, PyKotor L147) | ignored | x |
| 3, 4, 5 | position x, y, z | position x, y, z | y, z, `unk1` |
| 6, 7, 8, 9 | quaternion x, y, z, w (`new THREE.Quaternion(x, y, z, w)`) | orientation x, y, z, w | `unk2` .. `unk5` |

xoreos has no consumer of door hooks that was found in `src/engines` (a search for `getDoorHooks` outside `lytfile.*` found none), so its labels are unchecked guesses. This spec adopts the KotOR.js/PyKotor layout (`room name unknown x y z qx qy qz qw`) as the working hypothesis, to be checked against real files (open question 1).

Room order matters: KotOR.js comments that the layout's room order matches the walkmesh transition index numbers (`ModuleArea.ts` L1260 comment above the re-sort). Keep the file order of the rooms.

### Tokenisation, line endings, numbers, errors

| Aspect | xoreos | reone | KotOR.js | PyKotor (oracle) |
|---|---|---|---|---|
| Separators | ASCII space only (`addSeparator(' ')`, `lytfile.cpp` L60); consecutive separators collapse (`kRuleIgnoreAll`, `streamtokenizer.cpp` L170-183, L201). A **tab is not a separator** (becomes part of a token) | `boost::is_space`, compressed, after `trim_copy` (L39-40) | `trim()` then `split(/\s+/)` (L49, L81) | `str.split()` |
| Line end | `\n` is the chunk end, `\r` ignored everywhere (L61-62) | `\r\n`, `\r` or `\n`; after `\r` it skips **two** bytes, so a lone `\r` eats the next character; lines longer than 255 bytes are split (`textreader.cpp` L22-49) | `split('\n')` + `trim` | `splitlines()` |
| Quotes | none | none | none | none |
| Case | sensitive | sensitive (names lower-cased) | sensitive | sensitive |
| Encoding | bytes read as chars | bytes | UTF-8 (`TextDecoder('utf8')`, L37) | `read_string` |
| Blank lines | skipped between directives (L68-69); **inside a counted block they raise** (token count 0) | between directives fine; inside the room block `stof("")` throws | skipped everywhere (L52-55) | an empty line makes `tokens[0]` raise `IndexError` |
| Too few lines for a count | the next directive line is read as data and fails the token-count check, or EOF gives an empty token list and fails | `donelayout` would be taken as a room: `tokens[1]` out of range (undefined behaviour) | not applicable (counts ignored) | `next()` raises `StopIteration` |
| Wrong token count | **exception** (exact count, `lytfile.cpp` L48-54) | `tokens[1..3]` unchecked (UB if short) | exception when `< 4` / `< 10`; extra tokens ignored | `IndexError` if short; extras ignored |
| Number parsing | counts: `strtol` base 0 (so `0x10` and leading-zero octal are accepted), whole token must parse, else exception (`strutil.cpp` L219-244); floats: `strtof` with the same whole-token rule | `std::stoi` / `std::stof` (accept a numeric prefix; throw only if no digits) | no count parsed; `parseFloat` (numeric prefix, `NaN` when none, never throws) | `int()` / `float()` (strict; `float` accepts `nan`, `inf`) |
| Negative / huge count | `int` count, `resize(negative)` is a huge allocation | `stoi` then `reserve` | n/a | `range(count)` |
| Missing `donelayout` | accepted (EOF ends the loop) | accepted | accepted | accepted |

The xoreos line walk is peculiar: after `roomcount N` the loop calls `nextChunk` then `getTokens` per line, and calls `nextChunk` again at the end of every directive (L198). That makes xoreos tolerant of indentation of any width, but not of tabs.

### Where the references disagree (LYT)

| Topic | xoreos | reone | KotOR.js | PyKotor | Cotoroid |
|---|---|---|---|---|---|
| Counts drive reading | yes | yes (rooms only) | no | yes | yes |
| Unknown directive | error | ignored | ignored/DATA | partly | diagnostic, not error |
| Door hook x,y,z at tokens | 2,3,4 | not read | 3,4,5 | 3,4,5 | 3,4,5 (token 2 kept raw) |
| Room name case | kept | lower | kept | kept | kept raw plus lower-case key |
| Data tokens | exactly | at least 4 | at least | at least | exactly (decision) |
| Blank line inside block | error | error | skipped | error | skipped, reported |
| After `donelayout` | stop | continue | continue | continue | stop; report non-blank tail |

### Decisions for cotoroid-formats (LYT)

Reader: `Lyt::parse(&[u8]) -> Result<(Lyt, Vec<Diagnostic>), LytError>`; no `unsafe`, no panics.

* Input cap 4 MiB; line cap 4096 bytes; list cap 65,535 entries per section (rooms, tracks, obstacles, hooks). Counts are checked against these **before** any allocation, and against the number of remaining lines.
* Strip a UTF-8 BOM (report). Lines end at `\n`; a trailing `\r` is removed. A lone `\r` is treated as a line break with a diagnostic (do not copy reone's two-byte skip). Non-ASCII bytes are kept as Latin-1 code points in names and reported.
* Tokens are separated by one or more ASCII spaces **or tabs** (a superset of xoreos). Keywords are case-sensitive and exact.
* Top level before `beginlayout`: blank lines, `#` comments (kept as raw lines; the `#MAXLAYOUT ASCII` header is recorded), `filedependancy <value>`. Missing value: diagnostic, empty string.
* `beginlayout` required before any count line; a count line outside the layout is an error (KotOR.js behaviour, `LytError::OutsideLayout`).
* Counts are decimal `u32` (no hex/octal, no sign, no `+`). A non-decimal count is an error.
* **Count-driven.** After a count, read exactly N data lines, skipping blank lines (diagnostic). If a known directive (`donelayout`, another count) appears before N lines were read: error `ShortSection`. If non-directive extra lines follow N lines in the section: they are tried as the next directive; an unknown directive is a diagnostic (`UnknownDirective`, line kept) so that `artplaceablecount` / `walkmeshRooms` blocks from other games are skipped using their count if recognised, otherwise reported; they are never an error on their own.
* Data line token counts are **exact**: 4 for room/track/obstacle, 10 for door hooks. Anything else is an error with line number (no engine other than xoreos has shown that real files carry extras; revisit if T1 shows otherwise).
* Floats: decimal only. Accept `[+-]digits[.digits][e[+-]digits]` including exponents with leading zeros. Reject `nan`, `inf`, hex floats, trailing garbage. Stored as `f32`. Non-finite results (overflow) are an error.
* Names: 1 to 32 bytes, no whitespace; length over 16 is a diagnostic (resref limit). Keep the raw text; lookups use the ASCII lower-case form. `****` is a legal placeholder name (KotOR.js treats it specially) and is kept, flagged in a `is_placeholder()` accessor.
* `donelayout` ends parsing. Non-blank content after it is a diagnostic. A missing `donelayout` is a diagnostic.
* Preserve room order; the room index is the layout index.
* Writer (not for byte-exact round trip): canonical text with the KotOR.js/xoreos-test shape, LF or CRLF as an option, floats printed with the shortest round-trip form. Round-trip claim is `parse(write(m)) == m`, not byte identity.

### Open questions (LYT)

(Answered by the scan of the reference installs, see "Real files": the door-hook token 2 is always `0`; the layout matches the KotOR.js/PyKotor reading; the quaternion order is not verifiable from the files alone.)

1. Door hook token 2: always `0`? Is the quaternion order x y z w? Does any real file differ from the KotOR.js/PyKotor layout? (T1)
2. Real files: line endings (LF vs CRLF), indentation (3/6 spaces?), presence of `#MAXLAYOUT ASCII` and `filedependancy`, presence of `artplaceablecount`/`walkmeshRooms` in KotOR files, `****` rooms, trailing bytes after `donelayout`, a final line without newline.
3. Are room names in the layout lower-case, and do they all have a matching `.wok` (see `walkmesh.md`)?
4. How many rooms/hooks are typical (to confirm the 65,535 cap is generous)?

## VIS

### Shape

```
<room> <count>
  <visible-room>        (indented; count lines)
  ...
<room> <count>
  ...
```

Each non-indented line opens a block for one room; the indented lines under it name the rooms rendered while standing in it. xoreos test text (`tests/aurora/visfile.cpp` L32-49, synthetic): header `Room01 3`, children with two leading spaces, some with trailing spaces, a header with count 0 and no children.

### Per-engine parsing

| Aspect | xoreos (`visfile.cpp`) | reone (`visreader.cpp`) | KotOR.js (`VISObject.ts`) | PyKotor (oracle, `io_vis.py`) |
|---|---|---|---|---|
| Tokeniser | space separated, collapsing; `\r` ignored (L48-51) | `trim`, split on `is_space`, compress (L33, L43) | `trim`, header split on a single space (`split(' ')`, L116) | `split()` |
| Header | not-indented line with 1 or 2 tokens; more than 2 tokens throws "Malformed VIS file" (L66-71); count taken with `parseString` (strtol base 0) when present (L76-78) | **any line with exactly 2 tokens** (L45-46) | any line whose first two characters are not both spaces (L90-105); `count = parseInt(args[1])` (L119) | every line read at loop level is a header: `tokens[0]` and `int(tokens[1])` (L29-34) |
| Child | line whose first char after the line break is a space, then exactly 1 token (L88-102); a different token count ends the block and re-reads the line as a header | any line not having exactly 2 tokens: its first token is a visible room, **even if not indented, even with 3+ tokens** (L47-50) | line starting with two spaces; the **whole trimmed line** is the child name (L90-100) | next `count` lines, first token each (L35-37) |
| Count use | only a warning on mismatch (L108-110) | unused | unused | **drives** reading: `count` lines follow the header (L35-37) |
| Case | block key lower-cased (L73); lookup lower-cases the argument (L119); child names kept as-is (test `visfile.cpp` L59-61 shows `Room02` preserved) | all lower-cased (L46, L48) | entire file lower-cased (`toLocaleLowerCase` of the text, L63) | kept |
| Empty blocks | a block with no children is **not stored** (L112-113); lookup then returns an empty list, indistinguishable from "unknown room" | cannot appear (no children: no pair) | stored (room with an empty list) | `add_room` is called, so the room exists |
| Duplicate headers | later block replaces earlier (`_map[room] = ...`, L113) | multimap: **all** entries accumulate in order (`types.h` L153) | later replaces earlier (`Map.set`, L137) | merged into the room's set |
| Line endings | `\n`, `\r` ignored | `textreader.cpp` quirks as for LYT | `split('\n')` + `trim` | `splitlines()` |
| `[Adjacent]` | a line that is exactly this token **ends parsing** (Jade Empire; L66-68) | would be a child entry `[adjacent]` of the last room | would be a (bogus) parent room | `IndexError` on `int(tokens[1])` |
| Missing count | accepted, count 0, warning (test `brokenCounts`, `tests/aurora/visfile.cpp` L92-105) | misread as a child of the previous room | `parseInt(undefined)` = `NaN`, harmless | `IndexError` |
| Blank lines | skipped (L57-61) | skipped (L34-36) | skipped (L85-87) | `IndexError` on `tokens[0]` |
| Child before any header | not possible (first line is a header) | attached to the empty room name `""` | attached to a nameless room, dropped (`addRoom` ignores nameless, L131-134) | n/a |

KotOR.js comment (`VISObject.ts` L19-26): child rooms are those drawn when standing in the parent; the engine does not render rooms absent from the list.

### Where the references disagree (VIS)

| Topic | Most engines | Outlier |
|---|---|---|
| Is the count authoritative? | no (xoreos, reone, KotOR.js ignore it) | PyKotor |
| Child detection | indentation (xoreos, KotOR.js) | reone: token count only |
| Header with a missing count | accepted (xoreos, KotOR.js) | reone/PyKotor misparse or fail |
| Case folding of child names | folded (reone, KotOR.js) | xoreos keeps case |
| Duplicate headers | last wins (xoreos, KotOR.js) | reone accumulates |
| Zero-child room is a distinct entry | KotOR.js, PyKotor yes | xoreos no |

### Decisions for cotoroid-formats (VIS)

Reader: `Vis::parse(&[u8]) -> Result<(Vis, Vec<Diagnostic>), VisError>`.

* Same caps and line-ending rules as LYT (4 MiB, 4096 per line, BOM stripped, `\r` handling, tabs and spaces both count as whitespace). At most 65,535 blocks and 65,535 children per block.
* Blank lines skipped. A line whose first byte is a space or tab is a **child line**; otherwise a **header line**. (Indentation, not token count, decides; this follows xoreos/KotOR.js, the engines that load the real game, and avoids reone's misparse of 3-token lines.)
* Header: one or two tokens. With two, the second must be a decimal `u32` (else error). One token: count treated as 0 (diagnostic `MissingCount`, as in the xoreos test). Three or more tokens: error `MalformedHeader`.
* Child: exactly one token (the xoreos rule). More than one token: error. A child line before the first header: error.
* The count is **advisory**: a mismatch is a diagnostic (`CountMismatch { room, declared, actual }`), and the actual lines win. Rooms and children are stored lower-cased (ASCII fold) with the raw text kept alongside.
* Blocks are stored **in file order**, including empty ones, and duplicates are kept. The lookup `visible_from(room)` returns the **last** block for that name (xoreos, KotOR.js), and a diagnostic `DuplicateHeader` is emitted at parse time. A room with no block returns `None` (unknown), distinct from `Some(&[])`.
* A line exactly equal to `[Adjacent]` stops parsing with a diagnostic (Jade section marker). Not expected in KotOR files.
* Child names are not required to exist as a block, nor to be unique inside a block (diagnostics only). Self-reference and asymmetry are legal (the xoreos test has `Room02` listing itself).
* Cross-validation against the LYT of the same module is done by the resource layer, not by the parsers: a VIS room name absent from the layout is a diagnostic there.
* Writer: `name count\n` then `  child\n` per child, in stored order, LF by default, CRLF optional. KotOR.js writes CRLF and omits the last newline (`VISObject.ts` L245-260); PyKotor uses the platform line separator (`io_vis.py` L57-59). Round trip is `parse(write(m)) == m`.

### Open questions (VIS)

1. Real files: indentation width (two spaces?), trailing spaces, line endings, a final line without newline, counts equal to actual, duplicate headers, zero-child blocks, rooms absent from the LYT. (T1)
2. Do real VIS files list rooms in upper or mixed case? (Names are folded anyway.)
3. Is the order of children significant to any consumer?

## Real files (structure observed)

Observed with `formats scan --profile <p> --all-modules`, a structure probe over every LYT and VIS in the vanilla install, and the PyKotor cross-check (counts only). Where a number is given for one profile only it is the vanilla install (`vanilla-reference`); K1CP adds Override files and changes nothing else.

### LYT

| | k1-vanilla | k1-patched |
|---|---|---|
| LYT resources | 124 (all in chitin) | 129 (124 in chitin + 5 in Override) |
| Parse failures | 0 | 0 |
| Line endings | CRLF in 124 of 124 | |
| First line | `#MAXLAYOUT ASCII` in 124 of 124; exactly one `#` line | |
| `filedependancy` | present in 124 of 124 (before `beginlayout`) | |
| Section count lines | all four (`roomcount`, `trackcount`, `obstaclecount`, `doorhookcount`) present in 124 of 124; `roomcount` occurs once per file | |
| Indentation | counts 3 spaces, data 6 spaces in 118 files; 6 files also have a line indented by a TAB | |
| Largest section | 53 rooms, 31 tracks, 22 obstacles, 48 door hooks | |
| Door-hook third column ("unknown") | `0` in every hook | |
| `****` placeholder room names | 11 files (a placeholder repeats, so these are also the 11 files with duplicate room names) | 13 files |
| Door hooks naming a room that is not in the layout | 9 files | |
| No newline at the end of the file | 1 | 2 |
| Content after `donelayout` | 1 | 1 |
| Tabs, NUL, bytes >= 0x80 | tabs in 6 files; no NUL; no byte >= 0x80 | |
| Byte-identical to the canonical writer output (3/6-space indentation, CRLF, shortest float spelling) | 2 of 124 | 2 of 129 |
| PyKotor oracle: rooms, tracks, obstacles, door hooks per file | all four counts agree in 124 of 124 | 129 of 129 |

* The data lines are always exactly 4 tokens (room, track, obstacle) or 10 (door hook); the exact-token-count decision of the draft needed no relaxing.
* The `****` rooms are real entries in the layout; the room index (and therefore the walkmesh transition index) counts them.
* The tab-indented lines were handled by treating tabs as whitespace, which the draft already required (xoreos would treat them as part of the token).
* `artplaceablecount` and `walkmeshRooms` do not occur; unknown directives do not occur.

### VIS

| | k1-vanilla | k1-patched |
|---|---|---|
| VIS resources | 112 (all in chitin) | 122 (112 + 10 in Override) |
| Parse failures | 0 | 0 (after accepting an indented `name count` line as a header, below) |
| Line endings | CRLF in 111, LF in 1 | |
| Child indentation | exactly 2 spaces in 105 files; 7 files have headers only | |
| Final newline missing | 13 | 16 |
| Trailing whitespace on a line | 2 files | |
| Names with upper-case letters | 49 of 112 files | |
| Header count differs from the number of children | 2 files | 4 |
| Header without a count | 1 file | 2 |
| Block with no children | 11 files | 15 |
| Room with two headers | 0 | 1 |
| Room listed as visible from itself | 3 files | 3 |
| Visibility not symmetric (A lists B, B does not list A) | 28 files | |
| A child that has no block of its own | 8 files | |
| VIS and LYT of the same name compared | 111 pairs; in 8 of them the VIS names rooms the LYT does not | |
| PyKotor oracle: distinct room names (headers and children) and distinct (room, child) pairs | agree in 109 of 112; PyKotor cannot read 3 | agree in 116 of 122; cannot read 5; 1 pair-count difference |

* The files PyKotor cannot read are the files whose headers have a missing or wrong count (3 in vanilla: 1 + 2; PyKotor is count driven). This is an inference from the equal numbers, not a trace of PyKotor's failure.
* **One K1CP file** (an Override `stunt_*` list) ends with an indented line of the form `name count` (`  RoomName 5`). It is a header written with indentation. The reader takes an indented line that is exactly `name <decimal>` as a header (the xoreos and reone fallback; KotOR.js would read it as the child `name count`). PyKotor reads the same line as a child, which is the one pair-count difference above.
* Children are matched case-insensitively; the file keeps the case it was written in.

## Decisions as implemented

Differences from the draft decisions:

* **LYT** parsing is as drafted (count driven, exact token counts, decimal floats only, `****` accepted, unknown directives noted not rejected, `artplaceablecount` / `walkmeshRooms` skipped by count). Section names are the only directives; a data line whose first token is one of the six directive words ends the block with `ShortSection`, and the writer refuses names equal to those words. The writer always emits all four sections (3-space counts, 6-space data, `donelayout`) and floats in the shortest round-trip spelling; the guarantee is `parse(write(m)) == m`, not byte identity (2 of 124 real files happen to be identical).
* **VIS**: indentation decides header versus child, with the one exception above. A header may have one token (count 0, noted), or two with a decimal count. Counts are advisory. Duplicate headers are kept and the last wins in `visible_from`. A line that is exactly `[Adjacent]` stops parsing.
* Both: BOM skipped; `\r\n`, `\n` and a lone `\r` are line ends; spaces, tabs, `\x0b` and `\x0c` separate tokens; input cap 4 MiB, line cap 4096 bytes, 65,535 entries per section; notes (not errors) for everything listed in the tables above.
