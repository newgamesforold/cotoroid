<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0071: Lip tracks made from the voice and its words

- **Title:** Lip tracks made on the player's machine from a line's voice and subtitle, as an alternative to the games' own LIP files
- **Status:** Proposed (draft, 2026-12-28). Decision 1 is built, with the poses and the clock, as the setting of ADR-0034 amendment 8, which is off; nothing else of this is. A prototype is in `tooling/lip-tracks`; `tooling/lip-tracks/FINDINGS.md` has the measurements since the first draft and what is next.
- **Date:** 2026-12-28
- **Protocol:** Unchanged.
- **Save schema:** Unchanged if the choice is a host option; one field of `PlayerSettings` if it is saved.
- **Would amend:** ADR-0034 (faithful lip sync), which stays the rule for the games' own tracks.

## Context

The mouth follows the games' LIP files as the original does (ADR-0034), and lip sync still looks poor. The files were measured against the voices to see why. A line's words come from its subtitle, their sounds from a pronunciation dictionary, and the times of the sounds from an acoustic model aligned to the voice.

### What the shapes mean

Measured from which sounds are said under each shape's keys, on random voiced lines of both games. The table is the same in both. It comes from the games' content only; no table of others was used.

| Shape | Sounds | Shape | Sounds |
|---|---|---|---|
| 0 | silence | 8 | f, v |
| 1 | ee | 9 | th |
| 2 | eh, ih, uh, "eye"; also the default | 10 | t, d, l |
| 3 | ah, aw | 11 | m, p, b |
| 4 | oo, oh | 12 | n, ng |
| 5 | w, y | 13 | r |
| 6 | s, z | 14 | k, g |
| 7 | sh, ch, j | 15 | er |

Sixteen shapes are enough: each group of English sounds that looks different has one.

### What the games' own tracks lack

Of 873 lines (417 of KotOR I, 456 of KotOR II), the share of sounds whose own shape is keyed within 80 ms of its place:

| Sound | KotOR I | KotOR II | A track of another line |
|---|---|---|---|
| sh, ch, j | 81 % | 81 % | 3 % |
| s, z | 76 % | 76 % | 8 to 9 % |
| m, p, b | 57 % | 51 % | 7 to 9 % |
| f, v | 54 % | 52 % | 3 to 5 % |
| th | 42 % | 34 % | 2 to 4 % |
| k, g | 30 % | 23 % | 2 % |

- **Timing is not the fault.** A key comes 75 to 80 ms before its sound in both games, as lips do. A trial that delayed the mouth by 150 ms looked worse.
- **The poses may be.** The heads key their 16 poses at `s / 15` of the `talk` clip, and ADR-0034 amendment 2 reads them at `(s + 1) / 16`, between two keys. Read at `s / 15`, shape 0 shuts the mouth and shape 11 presses it shut on most heads. What the original shows was not compared.
- **KotOR II seldom rests the mouth.** In silences of 0.25 s or more KotOR I mostly shows shape 0. KotOR II shows shape 2, one of the widest, more than any other, and hardly ever shape 0.

## Decision (proposed)

### 1. The mouth shuts in silences

In a silence of at least 0.25 s inside a line, the games' own track is overridden by the closed mouth (shape 11; shape 0, as it is read now, shows the teeth on some heads). It needs the loudness of the voice and nothing else, and can be built first and alone.

### 2. Tracks from the voice and its words

1. The subtitle becomes sounds: a list of names written for Cotoroid, then CMUdict, then rules for endings, compounds and spelling.
2. An acoustic model aligns the sounds to the voice: three states for each of 39 sounds, one for silence, mixtures of Gaussians, 0.6 MB. It is not a neural network and needs no library.
3. *Superseded by decision 6.* Rules turn the times into (time, shape) keys: 115 ms early, lips held shut through m, p and b, two shapes for a diphthong, the mouth shut in silences. Short sounds of the tongue alone and short weak vowels are left out (`make_calm_track`), which looked better than keying every sound. The result plays through the same path as a LIP.

### 3. Made ahead, not live

The mouth moves before the sound, and a line is aligned best as a whole, so a track is made before the line plays: on a background thread when a conversation opens, and kept in the player's cache. The generator is Rust, shared by both frontends in `cotoroid-frontend`. It is presentation: no outcome or duration depends on it.

### 4. When it is not used

- A LIP that a mod brings always wins.
- A voice that does not say its subtitle keeps the game's track, with decision 1. The test is how much better the voice fits its own words than another line's. Of 99 KotOR I voices that stand for three or more subtitles, nearly all alien speech, 98 came out under 1.5; of 527 other lines, 10 did. In a second sample it was 99 of 100, and 12 of 500 other lines.
- Text in a language the lexicon does not cover keeps the game's track.

### 5. It is a player setting

The original's own lip sync stays available. Which one is the default is open.

### 6. The parts of the mouth move each by themselves (2026-12-29)

Instead of a row of the 16 poses, the jaw, the lips and the tongue get a curve each from the times of the sounds and the loudness of the voice (`tooling/lip-tracks/movement.py`; FINDINGS.md, "Separate parts"). The models stay as they are: the curves move the bones that `talk` moves. The mouth leads the voice by 50 ms. The maintainer found this much better than the poses, on Carth and Atton.

Such a line does not use its LIP file. The file stays what is played wherever decision 4 says so, for a head without those bones, and for the original's lip sync.

## Evidence for the prototype

The model was trained on 5,000 lines, without any timing, and tried on 873 others:

- word starts agree within 50 ms with those of Windows' speech recogniser for 94 % (KotOR I) and 93 % (KotOR II) of words;
- on a synthetic voice whose timing is known, half the consonants are within 10 ms and 90 % within 34 ms;
- CMUdict has 97.1 % of the words spoken in KotOR I and 97.6 % in KotOR II. With the list of names, 97.6 % and 98.5 % of lines need no guess from spelling.

Speed: 40 lines, 242 s of speech, took 9.7 s one at a time in Python on one thread, or 0.24 s for a line of 6 s. Rust is expected to be faster; it was not measured.

**How it looks.** In side by side trials the maintainer preferred these tracks to the games' own, and the version without the slightest sounds most. The games' tracks were shown 50 ms too early there, so the trial is to be repeated.

**Lead.** With the 115 ms of rule 3 our mouth shuts 130 ms before the lips of the speaker do, as the games' own does. It was 90 ms with the 75 ms of the first draft.

## Open questions

1. **May the trained model be committed?** *Decided 2026-12-29 by the maintainer: it may ship with Cotoroid.* AGENTS.md rule 1 has to name the exception in the change that adds the file. It is statistics of the games' voices: no sound can be played from it, but it is made from game content (AGENTS.md rule 1). The alternatives are training on openly licensed speech, or on the player's machine (half an hour in Python).
2. **CMUdict** is under a BSD-style licence that names the dictionary's contents. If it ships, it needs its notice and an entry in `docs/THIRD_PARTY.md`.
3. **KotOR II's alien voices** are not tested: few could be tied to a subtitle. Many of the voices in its `AVO` folder have no LIP at all.
4. **How long before the sound the mouth should move.** *Decided 2026-12-29: 50 ms, for decision 6.*
5. **The knowledge base** should get what was measured here about the games' LIP files, reviewed as its rules ask.
6. **Which heads have the bones** that decision 6 moves, and whether its movement suits faces other than two men's.
7. **Decoding.** The prototype uses the MP3 codec of Windows. The game would use the voices its frontends already decode.
