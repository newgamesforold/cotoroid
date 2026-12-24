# WAV headers (and the KotOR wrappers), LIP and SSF

Implementation: `crates/cotoroid-formats/src/{wav,lip,ssf}.rs`; CLI: `apps/cotoroid-cli/src/formats_audio.rs` (`inspect wav|lip|ssf`, the `wav`, `lip`, `ssf` rows of `formats scan`). Where the readers differ from the draft decisions below, the "Real files" section says so; the code and its tests are authoritative.

The three formats share this file because they share a job: they give the headless core the **timing** of a voice-over line (WAV duration, LIP length and keyframes) and the **sound set** of a creature (SSF). Nothing here decodes audio.

| Part | Format | Resource type id (xoreos `types.h`) |
|---|---|---|
| 1 | WAV (RIFF/WAVE, the two KotOR wrappers, MP3 payloads) | `wav` = 4 (L62); `bmu` = 8 (L65, MP3 with extra header, not used by KotOR I files seen) |
| 2 | LIP V1.0 | `lip` = 3004 (L180) |
| 3 | SSF V1.1 | `ssf` = 2060 (L126) |

## References

Commits confirmed with `git -C <tools>/<dir> rev-parse --short HEAD` (read-only; all under `<lab>/tools/`):

| Project | Commit | Licence at that commit | Files read |
|---|---|---|---|
| xoreos | `6774724d` | GPL-3.0-or-later (`COPYING`, file headers) | `src/sound/sound.cpp` (`makeAudioStream` L256-349), `src/sound/decoders/wave.cpp`, `wave_types.h`, `adpcm.cpp`; `src/aurora/ssffile.cpp`, `ssffile.h`; `src/aurora/types.h` |
| reone | `9417f636` | GPL-3.0-or-later (file headers) | `src/libs/audio/format/wavreader.cpp`, `mp3reader.cpp`; `include/reone/audio/format/wavreader.h`; `src/libs/resource/format/ssfreader.cpp`, `ssfwriter.cpp`; `include/reone/resource/types.h` (`SoundSetEntry`); `src/libs/graphics/format/lipreader.cpp`, `lipwriter.cpp`; `include/reone/tools/types.h` (`LipShape`) |
| KotOR.js | `002dfe03` | GPL-3.0 (`LICENSE`, file headers) | `src/audio/AudioFile.ts`, `AudioFileWaveEncoding.ts`; `src/resource/LIPObject.ts`, `SSFObject.ts`; `src/enums/resource/SSFType.ts` |
| PyKotor (oracle only) | `5b7fb9c6` | LGPL-3.0-or-later (`LICENSE`, `pyproject.toml`) | `Libraries/PyKotor/src/pykotor/resource/formats/lip/{io_lip,lip_data}.py`, `ssf/{io_ssf,ssf_data}.py`. **PyKotor has no WAV reader at this commit** (no `wav` package under `resource/formats`, no RIFF handling outside `scriptlib.py`). |
| xoreos-tools | `c8fa3c3` | GPL-3.0 | searched for WAV/RIFF special cases: none |

Nothing is ported. The readers were written from the byte facts below; the MPEG-1/2 Layer III bitrate and sample-rate tables and the IMA ADPCM block formula are public format facts. There is no `docs/THIRD_PARTY.md` entry for this part.

---

# Part 1 - WAV

## What a KotOR "WAV" is

KotOR stores voice-over, effects and music as resource type 4 (`.wav`). Four kinds of byte stream carry that extension:

| Variant | Code (`Wrapper::code`) | How to recognise it | Where the audio is |
|---|---|---|---|
| Plain RIFF/WAVE | `none` | `RIFF` + size + `WAVE`, then chunks; `data` chunk has a non-zero size | `data` chunk body; PCM or IMA ADPCM (or, rarely, a real MPEG tag) |
| **Fake leading frame** | `fake-frame-470` | first four bytes exactly `FF F3 60 C4` (the bytes of an MPEG-2 Layer III frame header); the file is the 470-byte filler followed by a complete RIFF/WAVE | the inner RIFF, which starts at offset **470** (`0x1D6`) |
| **MP3 stub, 58 bytes** | `mp3-stub-58` | `RIFF`, RIFF size **50**, `WAVE`, 18-byte `fmt `, 4-byte `fact`, then a `data` chunk header with size **0**; header is 58 bytes | an MP3 stream from offset **58** to the end of the file |
| MP3 stub, other | `mp3-stub` | a RIFF whose `data` chunk has size 0 and has bytes after it, but is not the 58-byte shape | an MP3 stream from the end of that `data` chunk header |
| Bare MP3 | `bare-mp3` | no RIFF; starts with `ID3` or an MPEG sync | the whole file |

`fake-frame-470` wraps the inner file, so an inner file that is itself a stub would report `fake-frame-470` with encoding `mp3`; none exists in the installs.

### The fake leading frame (`fake-frame-470`)

* xoreos compares the first four bytes read big-endian with `0xfff360c4` and then reads the stream again from `0x1D6` as an ordinary WAVE (`sound.cpp` L260-263; falls through to `makeWAVStream`, L348).
* reone reads the first four bytes as a string, compares with `"\xff\xf3\x60\xc4"` and seeks to `0x1da`, i.e. 470 + 4, because it has just consumed the `RIFF` tag it expects at 470 (`wavreader.cpp` L33-40).
* KotOR.js compares the same four bytes and slices from 470 (`AudioFile.ts` L10, L117-121).
* All three agree on the magic and on 470. Cotoroid requires the magic **and** a `RIFF` tag at 470 (otherwise `WavError::FakeFrameWithoutRiff`, or `Truncated` if the file ends before byte 482). The magic alone is the test; a different MP3 frame header at offset 0 is not a fake frame.
* Offsets inside the inner file (`data_offset`, chunk positions) are reported **absolute** (from the start of the outer file); `real_offset` is 470.

### The MP3 stub (`mp3-stub-58`, `mp3-stub`)

The stub's `fmt ` chunk is a decoy: format tag 1 (PCM), mono, 22,050 Hz, 8 bits, `cbSize` 0. The `fact` chunk holds 0 and the `data` chunk size is 0. The real audio is MPEG audio and the file ends with it.

* xoreos: after the `fmt ` chunk skips only `fact`, `PAD `, `cue `, `LIST` and `smpl` chunks, expects `data`, and when its size field is **0** treats the remainder of the file as MP3 (`sound.cpp` L265-292).
* reone: any chunk loop ending at `data` with size 0: the rest of the file is MP3 (`wavreader.cpp` L97-106).
* KotOR.js: tests for **RIFF size == 50** and slices from 58 (`AudioFile.ts` L114, L134-137).
* Cotoroid: `data` size 0 **and** at least one byte after the header means MP3 (a `data` size 0 with nothing after it is an empty PCM/ADPCM file, anomaly `empty-data`). The `mp3-stub-58` label is given when additionally the RIFF is at offset 0, its size field is 50 and the header is 58 bytes; every other empty-`data` RIFF with trailing bytes is `mp3-stub`. The RIFF size of a stub is **not** checked against the file length (it lies by design).

### A real MPEG format tag

Two K1CP voice-over files are ordinary RIFFs with format tag `0x0055` (MPEG Layer 3), a 30-byte `fmt `, a non-zero `data` size and a trailing `LIST` chunk. xoreos (`wave.cpp` L106) and reone (`wavreader.cpp` L75-78) throw on tag `0x55` and KotOR.js refuses it (`AudioFile.ts` L192-196), so no reference engine plays them; Miles (the original game's audio library) is not studied. Cotoroid reports them as wrapper `none`, encoding `mp3`, with the MP3 frame read from the start of the `data` chunk body and the duration taken from the declared `data` length.

## RIFF layout (little endian)

```
0   "RIFF"        4
4   riff size     u32      file length - 8 (not checked for stubs)
8   "WAVE"        4
12  chunks:  id[4] size u32 body[size]      (repeat)
```

* `fmt ` (>= 16 bytes): `tag u16`, `channels u16`, `sample rate u32`, `avg bytes/sec u32`, `block align u16`, `bits per sample u16`, then optional extension. xoreos rejects `size < 16` (`wave.cpp` L54); so does Cotoroid (`FmtTooShort`). For `tag == 0xFFFE` (extensible) with `size >= 40` the effective tag is the first `u16` of the sub-format GUID at body offset 24 (general format knowledge; no KotOR file uses it).
* `fact` (>= 4 bytes): `u32` sample count per channel. Only the first one is read.
* `data`: the audio. Its body starts at `data_offset`.
* Everything else (`LIST`, `smpl`, `cue `, `PAD `, `junk`...) is skipped and its id remembered (`pre_data_chunks`, at most 32).
* More than 64 chunks before `data` is `TooManyChunks`; a chunk that runs past the end of the file, or the end of the file, before `data` is `NoDataChunk`.
* **Chunk padding.** The RIFF specification pads odd-sized chunks to an even length; no reference skips the pad byte (xoreos `skip(size)`, reone `skipBytes(size)`). Cotoroid follows the references unless the unpadded position does not look like a chunk id (four printable ASCII bytes) and the padded one does. No installed file exercises this.

## Encodings

| Format tag | `WavEncoding` | Duration |
|---|---|---|
| `0x0001` | `Pcm` | from bytes |
| `0x0011`, `0x0069` | `ImaAdpcm` | from blocks / `fact` |
| `0x0055`, `0x0050`, or an MP3 stub / bare MP3 | `Mp3` | from the first MPEG frame and Xing/Info tag |
| anything else (`0x0002` MS ADPCM, `0x0003` float, ...) | `Other(tag)` | `None`; channels, rate, bits, data extent still reported |

xoreos decodes PCM 8/16 bit, tags `0x11` and `0x69` (MS IMA ADPCM) and `0x02` (MS ADPCM) (`wave.cpp` L84-106; `wave_types.h`). reone accepts only PCM and `0x11`, 1 or 2 channels, 4/8/16 bits (`wavreader.cpp` L75-92). KotOR.js knows PCM and `0x11` (`AudioFileWaveEncoding.ts`). Cotoroid reads the header of any tag and computes a duration for the three it understands; it never rejects a tag.

## Duration (integer arithmetic only)

All durations are `u64` milliseconds computed in `u128` intermediates and rounded to nearest, **ties up**:

```
ms(n units, d units per second) = floor((2 * n * 1000 + d) / (2 * d))
```

`None` when `d == 0` or the result does not fit `u64`. Cases:

* **PCM.** `frames = data_len / frame_bytes`, `frame_bytes = channels * ceil(bits / 8)` (the decoders' definition; the declared block alignment is used only if that is 0, and a mismatch is the anomaly `block-align-mismatch`). `ms(frames, sample_rate)`. A partial frame at the end is dropped. `data_len` is the declared length clamped to the file.
* **IMA ADPCM.** Each block starts with a 4-byte header per channel (one 16-bit sample and a step index) followed by 4-bit samples: per channel `bytes = block_align / channels`, `samples_per_block = (bytes - 4) * 2 + 1`. `blocks = data_len / block_align`; a final partial block holds `((rem / channels) - 4) * 2 + 1` samples if `rem / channels >= 4`, else 0. If the file has a `fact` count greater than 0 and not larger than the block total, the `fact` count is the sample count (the encoder trimmed the last block); a larger `fact` is ignored (`fact-exceeds-data`). `block_align == 0` gives no duration (`zero-block-align`). reone and KotOR.js derive the same block layout (`wavreader.cpp` L144-185; `AudioFile.ts` L174-182); xoreos's MS IMA decoder takes `blockAlign` from the header.
* **MP3.** Let `m` be the first valid Layer III frame header found within 1,024 bytes of the start of the stream (after an ID3v2 tag if present; `mp3-leading-junk` if it is not at the start; `mp3-no-frame` and no duration if none). Channels, sample rate and bitrate come from that header, **not** from the decoy `fmt `. Samples per frame: 1,152 (MPEG-1) or 576 (MPEG-2/2.5).
  * If the first frame contains a **Xing/Info tag** (at `4 + (CRC ? 2 : 0) + side-info` bytes into the frame; side info is 17/32 bytes mono/stereo for MPEG-1 and 9/17 for MPEG-2/2.5) with the frame-count flag, `frames` is the number of audio frames (the tag frame is not one) and `ms(frames * samples_per_frame, sample_rate)`.
  * For an **`Info`** (constant bitrate) tag the count is checked against the bytes: the audio bytes after the tag frame must be within `3 * frame_length + 256` of `frames * samples_per_frame * bitrate / 8 / sample_rate`. If not, the count is ignored and the CBR rule below applies (`mp3-tag-frames-mismatch`). A **`Xing`** (variable bitrate) count cannot be checked and is trusted.
  * Otherwise **constant-bitrate arithmetic**: `ms(audio_bytes * 8, bitrate)` where `audio_bytes` runs from the first audio frame (after the tag frame if there is one) to the end of the payload. This assumes CBR; it is wrong for a VBR stream without a tag, and off by a few ms for 44.1 kHz streams whose padding bits change the frame length (see "Real files"). A free-format stream (bitrate index 0) has no duration (`mp3-free-format`).

## Prefix parsing and `HEADER_PREFIX_LEN`

`WavInfo::parse_prefix(prefix, total_len)` reads only the first bytes of a file whose true length the caller knows (so a content checker reads a few KB of a 200 KB voice-over file and still gets the byte-length-based duration). `HEADER_PREFIX_LEN` is **4096**, enough for: the 470-byte fake frame, 12 RIFF bytes, up to 64 chunk headers, a `fmt ` of up to 40 bytes, and the MP3 scan (1,024 bytes) plus the tag counters. A file shorter than the prefix is parsed whole. If the header needs more than was supplied, the result is `WavError::NeedMoreData { needed, have }` with a length that would suffice (the same input as a whole file is `Truncated`). When it succeeds, the result equals the whole-file result field for field (property-tested; checked over every WAV of both installs: 0 differences). Facts that live past the prefix (a trailing chunk after `data`) are therefore never anomalies that depend on content: `trailing-bytes-after-data` only uses lengths.

## Anomalies

Never errors. Each kind appears at most once per file; `WavAnomaly::code()` gives the kebab-case name used as a `formats scan` note.

`data-length-exceeds-file`, `trailing-bytes-after-data` (more than one pad byte after the declared data; legitimate trailing chunks such as `LIST` count), `riff-size-mismatch` (not reported for stubs), `empty-data`, `zero-sample-rate`, `zero-channels`, `zero-bits-per-sample`, `zero-block-align`, `block-align-mismatch`, `avg-bytes-mismatch` (PCM), `fact-exceeds-data`, `mp3-no-frame`, `mp3-leading-junk`, `mp3-free-format`, `mp3-tag-frames-mismatch`.

`WavAnomaly::is_data_length_disagreement` is true for the first two, which is what "declared data length disagrees with the real size" counts.

## Where the references disagree

| Topic | xoreos | reone | KotOR.js | Cotoroid |
|---|---|---|---|---|
| Fake-frame offset | `0x1D6` | `0x1da` after consuming `RIFF` (same place) | 470 | 470, requires `RIFF` there |
| MP3-stub test | `data` size 0 | `data` size 0 | RIFF size 50 | `data` size 0 with bytes after; label by shape |
| Skipped chunks before `data` | only `fact`, `PAD `, `cue `, `LIST`, `smpl` (L274-284); `fmt ` must come first | any | any (`waveSubChunkParser`) | any, bounded |
| `fmt ` size | `< 16` throws; extra skipped | extra skipped (`skipBytes(size - 16)`, underflows if `size < 16`) | n/a | `< 16` is an error; extra ignored |
| Tags | PCM, `0x02`, `0x11`, `0x69` | PCM, `0x11` | PCM, `0x11` | any tag; duration for PCM, IMA, MPEG |
| Channels / bits | not validated for ADPCM | 1-2 / 4, 8, 16 | n/a | reported as stored, zero is an anomaly |
| Odd chunk padding | not skipped | not skipped | n/a | not skipped unless the id check says otherwise |
| Data longer than the file | clamps (sub-stream) | `readBytes` throws | n/a | clamp, anomaly |
| MP3 header scan | libmad resyncs | libmad resyncs | none (hands bytes to the browser) | first valid Layer III header within 1,024 bytes |

## Decisions

* A header that lies is data, not an error: only a file whose structure cannot be walked is an error.
* The MPEG tables cover Layer III only (all installed files are Layer III); another layer in a frame header is "not a frame".
* No audio is decoded and no checksum of audio is taken.
* `WavInfo` carries both the declared `fmt ` (`declared`) and the effective values (`encoding`, `channels`, `sample_rate`...), so a checker can detect the decoy.
* WAV has no writer: `formats scan` reports `roundtrip_ok = true` and `byte_exact = false` for every WAV.

---

# Part 2 - LIP

Lip-sync data for one voice-over line. The game plays the line's WAV and drives the head model's mouth from the keyframes.

## Layout (little endian)

| Offset | Size | Field |
|---|---|---|
| 0 | 4 | signature `LIP ` |
| 4 | 4 | version `V1.0` |
| 8 | 4 | length, `f32` seconds |
| 12 | 4 | keyframe count `N` |
| 16 | 5 x N | keyframes: time `f32` seconds, mouth shape `u8` |

File size is exactly `16 + 5N` for a canonical file. All of reone (`lipreader.cpp` L28-41, writer `lipwriter.cpp` L35-40), KotOR.js (`LIPObject.ts` L99-120, `HeaderSize = 16` L41) and PyKotor (`io_lip.py` L29-47) read exactly this. xoreos has no LIP reader.

## Shapes

`MAX_LIP_SHAPES = 16` (`LIPObject.ts` L37). The references name the 16 shapes differently (PyKotor `lip_data.py` L132-148: `EE, EH, SCHWA, AH, OH, OOH, Y, STS, FV, NNG, TH, MPB, TD, JSH, L, KG`; reone `tools/types.h` L36-53: `Neutral, IH_IY, EH_ER_EY, AA_AE_AH, OW_OY, UH_UW_W, D_DH_S_Y_Z, CH_JH_SH_ZH, F_V, G_HH_K_NG, T_TH, B_M_P, L_N, R, AW_AY, AO`). Both are descriptive and neither is read from game data, so Cotoroid does **not** name shapes: a shape is a `u8` that indexes the head model's lip animation. Only the range 0 to 15 is defined.

## Decisions

* `Lip { length: f32, keyframes: Vec<{ time: f32, shape: u8 }>, trailing: Vec<u8> }`. Floats are compared by bit pattern, so a NaN round trips.
* **Errors:** input shorter than 16 bytes, wrong signature, wrong version, keyframe table (computed in `u64`) longer than the input. The count is checked against the input length before anything is allocated.
* **Validation list, not errors** (`Lip::validate`): `bad-length` (NaN, infinite or negative length), `no-keyframes`, `unknown-shape` (16 or more), `bad-time`, `out-of-order` (a keyframe earlier than the previous valid one), `past-length` (later than the length), `trailing-bytes`.
* **Round trip:** `parse` + `to_bytes` is byte-identical for every input that parses (trailing bytes are kept).
* **An empty file is no lip track** (2026-12-10). KotOR II patched with TSLRCM + K2CP ships 49 zero-byte LIPs (43 in `override/`, 4 in module archives, 2 in `lips/` archives). `Lip::parse` refuses 0 bytes with `LipError::Empty`, which keeps the round trip; `Lip::parse_optional` reads 0 bytes as `None`, and the frontend then moves no mouth. A header cut to 1 to 15 bytes is still `TooShort`. The resource stack is unchanged: an empty LIP in `override/` still wins over a non-empty one lower down (9 such lines). Whether the original engine skips a 0-byte resource is unknown (`an_empty_file_is_no_lip_track_but_a_cut_header_is_an_error`).
* `length_ms()` rounds the length to nearest, ties up, and is `None` for a non-finite or negative length.

---

# Part 3 - SSF

A sound set: for each situation (battle cry, select, attack, pain...), the StrRef of the `dialog.tlk` entry whose voice-over resref is the sound to play. KotOR's `soundset.2da` names the SSF files; creatures reference a row.

## Layout (KotOR flavour, little endian)

| Offset | Size | Field |
|---|---|---|
| 0 | 4 | signature `SSF ` |
| 4 | 4 | version `V1.1` |
| 8 | 4 | offset of the table (12 in every file seen) |
| table | 4 x S | one `u32` StrRef per slot; `0xFFFFFFFF` = none |

There is no slot count in the file: the table runs to the end of the file. NWN's `V1.0` and NWN2's `V1.1` (resref + StrRef entries) are different layouts; xoreos tells the NWN2 one from the KotOR one by checking whether the offset field leaves room for 40-byte entries (`ssffile.cpp` L103-119) - and notes that for KotOR the field it reads as "entry count" is really the table offset.

## Slot count and names

* reone reads `(file length - table offset) / 4` slots (`ssfreader.cpp` L27-31) and writes the 12-byte header with offset 12 and then the table (`ssfwriter.cpp` L31-36). xoreos does the same for KotOR (`ssffile.cpp` L111-119, L165-170).
* PyKotor reads a **fixed 28** slots from the offset (`io_ssf.py` L40-70) and **writes 28 slots followed by 12 more `0xFFFFFFFF`** (L94-128), i.e. 40.
* KotOR.js reads every whole word, then pads or trims to **28** (`SSFObject.ts` L7, L60-72); on export it writes exactly 28.
* The 28 names, in table order (`SoundSetEntry` in reone `resource/types.h` L111-140; the same order in KotOR.js `SSFType.ts` and PyKotor `ssf_data.py` L69-96): `battle_cry_1` to `battle_cry_6` (0-5), `select_1` to `select_3` (6-8), `attack_grunt_1` to `attack_grunt_3` (9-11), `pain_grunt_1`, `pain_grunt_2` (12-13), `low_health` (14), `dead` (15), `critical_hit` (16), `target_immune` (17), `lay_mine` (18), `disarm_mine` (19), `begin_stealth` (20), `begin_search` (21), `begin_unlock` (22), `unlock_failed` (23), `unlock_success` (24), `separated_from_party` (25), `rejoined_party` (26), `poisoned` (27). (KotOR.js names slots 25 and 26 `SOLO_MODE` and `PARTY_MODE`; the indices agree.)
* The shipped files have **40 or 49** slots (see "Real files"): the 28 named slots plus 12 or 21 unnamed ones. No reference names slots 28 and up. A few files set slot 33; its meaning is unknown.

## Decisions

* `Ssf { gap: Vec<u8>, slots: Vec<u32>, trailing: Vec<u8> }`: `gap` is whatever lies between the 12-byte header and the table (empty in practice), `slots` is every whole `u32` from the table offset to the end (at most 65,536), `trailing` the bytes after the last whole word. `SLOT_NAMES` names the first 28.
* **Errors:** shorter than 12 bytes, wrong signature or version, a table offset below 12 or beyond the file (equal to the length is an empty table), more than 65,536 slots.
* `parse` + `to_bytes` is byte-identical for every input that parses: the table offset written is `12 + gap.len()`, which reproduces any accepted offset.
* `report()` gives slot counts (total, extra beyond 28, missing named, set, zero, extras set), the table offset, gap and trailing lengths; `strref(slot)` gives `None` for `0xFFFFFFFF` and for slots that do not exist.
* StrRef 0 is a valid entry; the report counts slots equal to 0 because it is also a plausible placeholder.

---

# Real files (structure observed)

Observed with a throwaway survey over the two reference installs (counts and header fields only). Counts are **entries in the resolved stack's providers, shadowed duplicates included**. The profile stack here is `chitin.key` BIFs, `rims/global.rim`, `patch.erf`, Override and the `streamwaves`/`streamsounds`/`streammusic` directories; WAVs inside module capsules (`modules/`) are not in these numbers (use `formats scan --all-modules`). Every reader ran in a debug build (overflow checks on) over all of them: 0 rejected, 0 panics.

## WAV: wrappers and encodings

| Group | Wrapper | Encoding (declared tag) | k1-vanilla | k1-patched |
|---|---|---|---|---|
| `data/sounds.bif` | none | PCM (1) | 1,924 | 1,924 |
| `data/sounds.bif` | none | IMA ADPCM (0x11) | 4 | 4 |
| `rims/global.rim` | none | PCM (1) | 242 | 242 |
| `rims/global.rim` | none | IMA ADPCM (0x11) | 4 | 4 |
| `streamsounds/` | fake-frame-470 | PCM (1) | 970 | 970 |
| `streamsounds/` | none | PCM (1) | 0 | 4 |
| `streammusic/` | fake-frame-470 | IMA ADPCM (0x11) | 46 | 46 |
| `streammusic/` | fake-frame-470 | PCM (1) | 4 | 4 |
| `streammusic/` | mp3-stub-58 | MP3 (decoy tag 1) | 68 | 68 |
| `streamwaves/` (voice-over) | mp3-stub-58 | MP3 (decoy tag 1) | 13,799 | 13,809 |
| `streamwaves/` (voice-over) | none | MP3 (tag 0x55) | 0 | 2 |
| **Total** | | | **17,061** | **17,077** |

No other wrapper, no `mp3-stub` (non-58), no `bare-mp3`, and no encoding other than PCM, IMA ADPCM and MP3 occur.

* **The 470-byte prefix is identical in all 1,021 fake-frame files** (970 `streamsounds` + 51 `streammusic` on disk, 50 of which the resolver indexes - the 51st probably has a stem over 16 characters; one SHA-256 for all, 451 non-zero bytes, a `LAME` tag string near the start) and the inner `RIFF` always starts at 470.
* **The 58-byte stub header is identical in every stub file** (13,867 vanilla, 13,877 k1-patched; one SHA-256 across both): decoy `fmt ` = PCM, mono, 22,050 Hz, 8 bit, block align 1; `fact` 0; `data` size 0.
* **Header size** (`data_offset`): 44 (plain PCM: 1,924 bif + 242 rim; +4 k1-patched `streamsounds`), 60 (plain IMA: 4 + 4), 514 (fake frame + 44: 960 `streamsounds` + 4 `streammusic`), 528 (fake frame + 58, PCM with an 18-byte `fmt ` and a `fact` chunk: 10 `streamsounds`), 530 (fake frame + 60, IMA: 46 `streammusic`), 58 (all 68 `streammusic` stubs, all `streamwaves`: 13,799 vanilla; 13,811 k1-patched including the two plain 0x55 files, whose `fmt ` is 30 bytes).
* **MP3 payloads, `streamwaves`:**
  * vanilla: all 13,799 are MPEG-1 Layer III, 32 kHz, mono, 48 kbit/s, with an `Info` frame count in the first frame.
  * k1-patched: 13,785 same with an `Info` count; 11 same shape with no tag frame at all (CBR arithmetic); 11 at 128 kbit/s with a **`Xing`** (VBR) count; 2 at 320 kbit/s with an `Info` count; the two plain 0x55 files (44.1 kHz and 48 kHz, 128 kbit/s, no tag).
  * `streammusic` MP3 stubs: 68, MPEG-1 44.1 kHz stereo 128 kbit/s, no tag frame.
* **Data length vs real size:** 0 files declare more `data` than the file holds. 134 k1-vanilla / 136 k1-patched files have bytes after the declared data; in every case the first four bytes are a chunk id (`LIST` 131 vanilla / 133 k1-patched, `smpl` 2, `cue ` 1; the two k1-patched ones in `streamwaves` are the 0x55 files, with `LIST` chunks over 1,000 bytes), so these are legitimate trailing chunks, not lies. 0 files have a RIFF size other than `file length - 8` (stubs excluded).
* **Lying MP3 tag:** 3 k1-patched voice-over files (stub, `Info` tag) each claim the same 5,868 ms (163 frames) in their `Info` tag while holding 1,188, 3,204 and 1,656 ms of audio. The byte-length check rejects the tag (`mp3-tag-frames-mismatch`) and the duration comes out right.
* `fact` chunks: 4 + 4 (bif, rim; IMA), 114 `streammusic` and 10 `streamsounds` fake-frame files, every stub (value 0).
* `parse_prefix` (first 4,096 bytes + true length) equals `parse` (whole file) for all 17,061 / 17,077 entries.

## WAV: durations (ms, nearest-rank percentiles)

| Group | vanilla n | min | p50 | p90 | p99 | max |
|---|---|---|---|---|---|---|
| `sounds.bif` | 1,928 | 3 | 1,463 | 5,019 | 9,212 | 21,852 |
| `rims/global.rim` | 246 | 3 | 791 | 2,236 | 4,748 | 5,608 |
| `streammusic/` | 118 | 11,833 | 57,913 | 90,836 | 417,288 | 469,690 |
| `streamsounds/` | 970 | 138 | 1,143 | 4,637 | 32,744 | 63,584 |
| `streamwaves/` (voice-over) | 13,799 | 216 | 6,480 | 10,224 | 15,048 | 25,992 |
| all | 17,061 | 3 | 5,760 | 10,044 | 18,180 | 469,690 |

k1-patched differs only in `streamwaves/` (n 13,811, p99 15,012, other columns equal) and `streamsounds/` (n 974, same percentiles); all 17,077 entries get a duration. Voice-over line lengths of 0.2 to 26 s, median 6.5 s.

## WAV: cross-checks

* **PyKotor: NOT RUN for WAV.** It has no WAV reader at the pinned commit (see References). Instead an independent script (`uv run`, Python stdlib only, no Cotoroid code) walked every MPEG frame of each file (`streamwaves`) or used the `wave` module (fake-frame PCM), and compared with the header-derived duration:
  * vanilla `streamwaves`: **13,799 of 13,799 within 1 ms** (max difference 0 ms); `streamsounds`: 970 of 970 (max 0.5 ms, the rounding).
  * k1-patched `streamwaves`: 13,810 of 13,811 within 1 ms; the one outlier (19.3 ms) is a plain-0x55 file with a trailing `LIST` chunk after the declared data (most likely scanned by the frame walker, which does not stop at the declared length). `streamsounds`: 974 of 974.
  * `streammusic`: fake-frame IMA 46 of 46 within 1 ms of the `fact` count, PCM 4 of 4; the 68 untagged 44.1 kHz MP3 stubs are within 8.5 ms (17 within 1 ms): the CBR assumption ignores padding frames.
  * The 10-file sample (ten `streamwaves` files spaced evenly through the list): all ten equal to the frame walk to the millisecond in both profiles.
* **TLK `sound_length`: not usable.** 48,958 (vanilla) and 48,990 (k1-patched) `dialog.tlk` entries carry the sound-length bit and **every one stores 0**, so no voice-over duration can be compared against the talk table; the WAV header is the only timing source.

## LIP

| | k1-vanilla | k1-patched |
|---|---|---|
| LIPs read | 18,206 (15,610 in `lips/*.mod` except `localization.mod`, 2,596 in `lips/localization.mod`) | 18,207 (same 18,206 + 1 in Override) |
| Parse failures | 0 | 0 |
| Byte-exact after `parse` + `to_bytes` | 18,206 | 18,207 |
| Validation issues of any kind | 0 | 0 |
| Shapes used | 0 to 15 only (no unknown shapes) | same |
| Keyframes per file | min 2, p50 51, p90 81, p99 114, max 182 | same |
| Length (ms) | min 175, p50 6,415, p90 10,382, p99 16,107, max 25,958 | same |

LIPs inside module capsules are not in these counts. **PyKotor oracle** (`read_erf`, `read_lip` from the pinned checkout, run with `uv run`): for every LIP of `lips/*.mod` (18,206 per profile) the keyframe count, length (as `f32` bits), shape sequence (position-weighted sum) and time bits (sum) equal the Rust reader's: **0 mismatches** in both profiles.

## SSF

| | k1-vanilla | k1-patched |
|---|---|---|
| SSFs read | 211 | 218 |
| Parse failures | 0 | 0 |
| Byte-exact after `parse` + `to_bytes` | 211 | 218 |
| Table offset | 12 in all | 12 in all |
| Slots per file | 40 in 195, **49** in 16 | 40 in 202, 49 in 16 |
| Gap bytes / trailing bytes | 0 / 0 | 0 / 0 |
| Files with a slot beyond the named 28 set | 4 (slot index 33) | 4 (slot index 33) |
| Slots set per file (files) | 0 (10), 1 (16), 6 (58), 9 (60), 10 (2), 12 (35), 14 (2), 22 (4), 27 (2), 28 (22) | 0 (10), 1 (16), 6 (60), 9 (61), 10 (2), 12 (37), 14 (3), 15 (1), 22 (4), 27 (2), 28 (22) |

**PyKotor oracle** (`read_ssf`): the first 28 slots of every SSF equal the Rust reader's: 211 of 211 (vanilla), 218 of 218 (k1-patched), 0 mismatches. PyKotor's writer therefore reproduces the 40-slot shape (28 + 12 unset); the 49-slot files (the K1CP set adds none) are not produced by any reference.

## Reproduction

`cargo run -p cotoroid-cli -- formats scan --profile k1-vanilla|k1-patched` prints the `wav:wrapper-*`, `wav:encoding-*`, `wav:trailing-bytes-after-data`, `ssf:slots-*` and `lip:*` rows of the "format notes (files affected)" table (counts there include shadowed entries). `inspect wav|lip|ssf <file>` prints one file's shape (no names, no strref values).

## Open questions

Questions 1 to 3 are open; question 4 is a content property (none installed).

Parsed duration and LIP timestamps do not establish audible alignment. Playback tails, calibrated audio-to-mouth timing and authored mouth appearance are provisional. See the [presentation evidence map](../presentation.md#9-audio-evidence-and-remaining-probes) for the related playback probes.

1. What do SSF slots 28 to 48 mean (slot 33 is set in 4 files)? Needs a script/engine consumer; none of the references names them.
2. How does the original engine choose between a stub's decoy `fmt ` and the MPEG header for the *sample rate* it uses for timing? Cotoroid takes the MPEG header (the frame-walk check agrees with it to the millisecond).
3. Which of the 2 plain tag-0x55 voice-over files (K1CP additions) are reachable in the game, given no reference engine can play them?
4. VBR MP3 streams without a Xing tag would be mis-timed by the CBR rule; none is installed (the 11 `Xing` files carry the count).
