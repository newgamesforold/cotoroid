<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Audio files: WAV and LIP

Area: formats and saves
Games: KotOR I Confirmed, KotOR II partial (LIP empty files and loose MP3 files only, WAV not checked)
Last reviewed: 2026-12-27

Sound, music and voice-over are stored under the `.wav` extension (the patched KotOR II adds a few `.mp3` files), but the bytes behind that extension come in several shapes, some of which are not what the name suggests. The simulation never plays audio, yet it needs the **length** of each voice-over line: dialogue timing in the core depends on it. LIP files give the mouth shapes for a spoken line.

How a line is played, how the mouth follows it and what happens at the end of a line are in [../scripts-dialogue/voice-and-lipsync.md](../scripts-dialogue/voice-and-lipsync.md). Where WAV and LIP resources sit in the lookup order is in [resources.md](resources.md).

## Summary

- A `.wav` resource is one of four byte shapes: a plain RIFF/WAVE, a RIFF with a 470-byte decoy MP3 frame in front, a 58-byte RIFF stub followed by an MP3 stream, or (rarely) a RIFF that declares MP3 honestly.
- The real audio is found by shape, never by trusting the header of the outer file. A stub's declared format is a decoy.
- Voice-over is mostly MP3 behind the stub. Sound effects are PCM. Music is IMA ADPCM, PCM or MP3.
- Duration comes from the audio itself: bytes for PCM, blocks for ADPCM, frames for MP3. The talk table (`dialog.tlk`)'s stored sound length is not usable, because every entry stores zero.
- A LIP file is a short header plus a list of (time, mouth shape) pairs. Shapes are numbers 0 to 15 that index the head model's own lip animation.

## KotOR I

### The four shapes of a WAV

| Shape | Test | Audio location |
| --- | --- | --- |
| Plain RIFF/WAVE | `RIFF`, a size, `WAVE`, then chunks; the `data` chunk has a non-zero size | in the `data` chunk; PCM or IMA ADPCM |
| Decoy frame, 470 bytes | the first four bytes are exactly `FF F3 60 C4` (the start of an MPEG frame) | an ordinary RIFF/WAVE that begins at byte 470 |
| MP3 stub, 58 bytes | `RIFF`, a RIFF size of 50, `WAVE`, an 18-byte `fmt `, a 4-byte `fact`, then a `data` chunk header with size **0** | an MP3 stream from byte 58 to the end of the file |
| Honest MPEG tag | a RIFF whose `fmt ` has the MPEG Layer 3 tag (`0x0055`), a non-zero `data` size and often a trailing `LIST` chunk | the `data` chunk |

Status: Confirmed. Every stream in the checked KotOR I installs is one of these shapes. The 470-byte prefix is the same bytes in every decoy-frame file, and the inner RIFF begins at 470 every time. Every stub has an identical 58-byte header. A few files added by the community patch use the honest tag; no reference engine can play them.

**Decoy frame.** Three reference engines agree on the magic bytes and the offset 470. Read the inner file as a normal WAV; offsets inside it are counted from the start of the outer file for reporting.

**MP3 stub.** The stub's `fmt ` chunk is a decoy: format tag 1 (PCM), mono, 22,050 Hz, 8 bits. Its `fact` value and its `data` size are both 0. The reliable test is a `data` chunk of size zero with bytes after it. Two engines use that test; one tests for a RIFF size of 50 instead. The RIFF size is not equal to the file length, and that is by design, so it must not be checked for stubs. A `data` size of zero with nothing after it is simply an empty file.

**Where each kind appears.** Sound effects are plain PCM, with a very small number of IMA ADPCM. Short sounds that stream and music use the decoy frame (PCM or IMA ADPCM) or the MP3 stub. Voice-over lines are almost all MP3 behind the stub, MPEG-1 Layer III, mono, 32 kHz, 48 kbit/s in the stock game; patch content adds a few at other rates. The voice folder for KotOR I is `streamwaves` (see `GameTraits` field `voice_dir` in `specs/games.md`).

### RIFF layout

```
0   "RIFF"        4
4   riff size     u32      file length minus 8 (not reliable for stubs)
8   "WAVE"        4
12  chunks: id[4] size u32 body[size]   (repeat)
```

- `fmt ` has at least 16 bytes: format tag, channels, sample rate, average bytes per second, block alignment, bits per sample, then an optional extension. A smaller chunk is malformed. For the extensible tag `0xFFFE` with a long enough chunk, the real tag is the first two bytes of the sub-format id.
- `fact` has a sample count per channel. Only the first is used.
- `data` is the audio.
- Other chunks (`LIST`, `smpl`, `cue `, `PAD `, `junk`) are passed over. Chunks may come in any order before `data`.
- Odd-sized chunks are padded to even size by the RIFF rule. The reference engines do not skip the pad byte, and the checked files do not need it either way.
- Bytes after the declared `data` size are normal: they are trailing chunks, usually `LIST`, and sometimes `smpl` or `cue `. They are not audio.

### Encodings and duration

Voice-over timing has one source: the length of the audio. The talk table (`dialog.tlk`) has a stored sound length for voiced entries, but every checked entry stores zero, so it cannot be used. Status: Confirmed.

| Format tag | Encoding | Duration from |
| --- | --- | --- |
| `0x0001` | PCM | data bytes |
| `0x0011`, `0x0069` | IMA ADPCM | blocks, or the `fact` count |
| `0x0055`, `0x0050`, a stub or a bare MP3 stream | MP3 | the first MPEG frame and any Xing or Info tag |
| anything else | other | no duration |

Durations in the core use integer arithmetic in milliseconds, rounded to the nearest, ties up: `ms = floor((2 * n * 1000 + d) / (2 * d))` for `n` units at `d` units per second.

- **PCM.** Frame bytes are channels times whole bytes per sample. Frames are the data length divided by frame bytes; a trailing partial frame is ignored. Duration is frames over sample rate. If the declared data length is longer than the file, the file length limits it.
- **IMA ADPCM.** Each block opens with a small per-channel header (a 16-bit sample and a step index, 4 bytes), followed by 4-bit samples. Per channel, samples per block are `(bytes_per_channel - 4) * 2 + 1`. Count whole blocks and add the samples of a final partial block. If the `fact` count is greater than zero and not larger than the block total, it is the count (the encoder cut the final block short); a larger `fact` is ignored.
- **MP3.** Find the first valid Layer III frame header within the first 1,024 bytes of the stream (skipping an ID3v2 tag when there is one). Channels, sample rate and bitrate are taken from that frame, **never** from a stub's decoy `fmt `. A frame holds 1,152 samples (MPEG-1) or 576 (MPEG-2 and 2.5).
  - If the first frame holds a **Xing** or **Info** tag with a frame count, duration is that count times samples per frame over the sample rate. The tag frame itself is not an audio frame.
  - An Info tag (constant bitrate) is checked against the byte length: the audio after the tag frame must come to within a few frames of the size the count predicts. If not, ignore the tag and use the byte rule. A Xing tag (variable bitrate) cannot be checked and is trusted.
  - With no tag, use constant-bitrate arithmetic: audio bytes times 8 over the bitrate. This is wrong for variable bitrate without a tag and a few milliseconds off for 44.1 kHz streams, where padding bits make some frames longer. A free-format stream (bitrate index 0) gets no duration.

Status: Confirmed. A frame-by-frame count of every stock voice-over stream agrees with the header-derived duration to the millisecond. A small number of patch files carry an Info tag that claims a far longer line than the audio holds; the byte check rejects it and the byte rule gives the right length.

Typical voice-over lines run from a fraction of a second to about 26 seconds, with a median near 6.5 seconds.

### Reading only the start of a file

A reader can learn everything it needs from the first 4,096 bytes of a file plus the file's true length: the decoy frame, the RIFF header, up to 64 chunk headers, the longest `fmt ` and the MP3 scan window fit inside it. A header that needs more is reported as needing more data. The result from a prefix equals the result from the whole file.

### LIP (lip-sync) files

A LIP gives the mouth shapes for one voice-over line. It is a pure data file; this page covers its format only. Status: Confirmed (every LIP in the checked KotOR I installs parses and rewrites byte for byte; an independent reader gives the same lengths, keyframe times and shapes).

| Offset | Size | Field |
| --- | --- | --- |
| 0 | 4 | signature `LIP ` |
| 4 | 4 | version `V1.0` |
| 8 | 4 | length, a float in seconds |
| 12 | 4 | keyframe count *N* |
| 16 | 5 x *N* | keyframes: a float time in seconds and a one-byte shape |

A canonical file is exactly `16 + 5N` bytes.

- **Shapes** are numbers 0 to 15. The file does not say what a shape looks like. A shape is an index into the speaking model's own `talk` animation, so each head or body rig decides what its sixteen shapes mean. Names for the shapes in community tools are descriptive guesses and are not read from game data.
- All sixteen shape values occur in the checked data, and no value above 15 does.
- Checked files have a few dozen keyframes on average (a handful to under two hundred) and lengths from under a second to about 26 seconds. A LIP is short even for long lines because keyframes mark changes of shape, not frames.
- A keyframe time should not exceed the length, and times should not decrease. None of the checked files break either rule. Whether the engine accepts a file that does is part of playback and is covered in the voice-and-lipsync page.
- Trailing bytes after the last keyframe are kept when rewriting.

LIP resources are stored in the game's lip-sync archives, not next to the voice files, and the matching of a line to its LIP by resref is part of [../scripts-dialogue/voice-and-lipsync.md](../scripts-dialogue/voice-and-lipsync.md).

## KotOR II

- **WAV shapes, RIFF layout, duration rules.** Not checked. Reference engines use one WAV reader for both games, which suggests the shapes match; that is not evidence. KotOR II keeps voice-over in a different folder (`GameTraits` field `voice_dir`: `streamvoice`).
- **Loose `.mp3` files.** With the community patch, the music folder and the voice folder hold a few files named `.mp3` beside the `.wav` files. Each is a bare MP3 stream with no RIFF, some behind an ID3v2 tag, and the tag's size field is not always followed at once by the first frame. Nearly all have no `.wav` of the same name. Conversations name them, and the patched music table names the music. Status: Confirmed that the files exist and are named; whether the original plays them, and which it takes when both types exist, is Unknown.
- **LIP format.** Not checked on stock KotOR II files. The patched KotOR II profile ships a number of **zero-byte** LIP files in its override folder and in module and lip archives. A zero-byte LIP is not a valid LIP (it has no header). Status: Confirmed that the files exist; what the engine does with one is Unknown.
- **Mouth playback.** Different page: [../scripts-dialogue/voice-and-lipsync.md](../scripts-dialogue/voice-and-lipsync.md).

## Edge cases

- The first four bytes `FF F3 60 C4` alone mark a decoy frame. Another MP3 frame header at offset 0 is a bare MP3, not a decoy frame; no bare MP3 occurs in the checked KotOR I installs; the patched KotOR II has a few, named `.mp3`.
- An inner RIFF that is itself a stub would still report the decoy wrapper; none exists.
- A stub with no bytes after its header is an empty file, not an MP3.
- A RIFF size that disagrees with the file length is normal for stubs and an anomaly for anything else (none seen).
- A file whose declared `data` length exceeds the file is truncated: clamp it. None seen.
- A zero sample rate, zero channels, zero bits or zero block alignment gives no duration; the reader reports the anomaly and does not fail.
- An MP3 with no frame header in the first 1,024 bytes has no duration.
- An MP3 voice file whose Info tag lies about its frame count must fall back to the byte rule.
- A leading ID3v2 tag shifts the first frame; a frame that is not at the start of the stream is reported as leading junk.
- Compressed formats other than PCM, IMA ADPCM and MPEG are not decoded and have no duration.
- A zero-byte LIP is a missing lip track in the patched KotOR II content, not a broken file.

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| Four WAV shapes; decoy frame at 470; stub of 58 bytes with a zero-size `data` chunk | Confirmed | Not checked | content structure; reference engine xoreos 6774724d, reone 9417f636, KotOR.js 002dfe03 |
| Stub `fmt ` is a decoy; real rate and channels come from the MPEG frame | Confirmed | Not checked | content structure; reference engine xoreos 6774724d |
| Duration from audio bytes, blocks or frames in integer milliseconds | Confirmed | Not checked | content structure (frame-by-frame count of every stock voice stream agrees) |
| Talk-table sound length is zero for every voiced entry | Confirmed | Not checked | content structure |
| Info-tag frame count checked against byte length; Xing trusted | Confirmed | Not checked | content structure |
| First 4,096 bytes plus the true length are enough to read the header | Confirmed | Not checked | content structure |
| LIP layout: `LIP `, `V1.0`, length, count, 5-byte keyframes | Confirmed | Not checked | content structure; synthetic test `round_trip_is_byte_identical`; reference engine reone 9417f636, KotOR.js 002dfe03 |
| LIP shapes are 0 to 15 and index the rig's own animation | Confirmed | Not checked | content structure |
| Honest MPEG-tag voice files exist and no reference engine plays them | Confirmed | Not checked | content structure |
| Loose `.mp3` files exist without a `.wav` of the name | Confirmed: none | Confirmed (community patch) | content structure |
| Zero-byte LIP files exist in the patched content | Not checked | Confirmed | content structure |
| The engine treats a zero-byte LIP as no lip track | Not checked | Unknown | — |
| Whether any reachable line uses the honest-tag files | Unknown | Not checked | — |

## In Cotoroid

- WAV, LIP and the sound-set format: [specs/formats/wav.md](../../../specs/formats/wav.md). Cotoroid reads any format tag without rejecting it and gives a duration for PCM, IMA ADPCM and MPEG. It rejects a zero-byte LIP in the strict reader and offers a lenient reader that returns "no lip track", on which the frontend moves no mouth.
- Audio playback is [ADR-0032](../../adr/0032-audio-playback.md). Lip-sync playback is [ADR-0034](../../adr/0034-faithful-lip-sync.md).
- The voice folder differs per game and is a `GameTraits` field: [specs/games.md](../../../specs/games.md).

## Open questions

- (KotOR I) For timing, does the original take the sample rate from a stub's decoy `fmt ` or from the MPEG frame header? Cotoroid uses the frame header.
- (KotOR I) Which of the patch-added honest-tag voice files can a player reach, given that the common reference engines refuse them?
- (KotOR II) Are the WAV shapes, the decoy frame offset and the stub size the same as in KotOR I?
- (KotOR II) Is the LIP layout identical on stock KotOR II files, and how does the original engine treat a zero-byte one?
- (KotOR II) Does the original play a loose `.mp3` file, and which file does it take when a `.wav` of the same name exists?
- (KotOR II) Does KotOR II's talk table (`dialog.tlk`) also store zero for every sound length?
