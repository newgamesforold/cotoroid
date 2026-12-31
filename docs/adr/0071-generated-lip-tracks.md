<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0071: Lip tracks made from the voice and its words

- **Title:** Lips that follow a line's voice and subtitle, worked out on the player's machine, instead of the games' own LIP files
- **Status:** Accepted (2026-12-29), and built in both frontends as the Enhanced style of the setting "Lip sync", the default. The prototype and what was measured are in `tooling/lip-tracks`.
- **Date:** 2026-12-28
- **Protocol:** Unchanged.
- **Save schema:** Unchanged: the choice is a frontend option.
- **Amends:** ADR-0034 (faithful lip sync), which stays the rule for the games' own tracks, and AGENTS.md rule 1, for the model of decision 2.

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

## Decision

### 1. The voice and its words, not the LIP

1. **Words to sounds.** The subtitle becomes sounds: a list of names written for Cotoroid, then CMUdict, then rules for endings, compounds and spelling.
2. **When each is said.** An acoustic model aligns the sounds to the voice: three states for each of 39 sounds, one kind for silence, mixtures of Gaussians, 0.6 MB. It is not a neural network and needs no library. It was trained on the games' voices, and ships with Cotoroid (the maintainer's decision, 2026-12-29). It holds means and variances of sounds over thousands of lines; no voice and no text can be had from it.
3. **Parts of the mouth.** The jaw, the lips and the tongue get a curve each, not a row of the 16 poses:
   - a sound asks only something of the parts that make it, so a T between two "oo" leaves the lips round;
   - lips shut for m p b, the lower lip under the teeth for f v and the teeth together for s sh always win. The closures of p and b are taken from the sound where they can be heard;
   - a vowel opens the mouth by how loud, long and stressed it is;
   - each part has its own reach in time: lips round some 150 ms before "oo", and shut within 70 ms.
4. **The lead** is 50 ms, chosen by eye by the maintainer. The way to a shape starts earlier by itself.
5. **The head.** The curves move the bones that the clip `talk` moves; no model or converted file changes. A head is measured once a run: some poses are tried, and the skin between the lips seen from the front gives four numbers that say how the jaw and the lips open it.

### 2. Made when a line begins

(Amendment 1: lines are mostly prepared before they begin.) A thread listens to the decoded voice when a line begins, which takes some 50 ms, and the mouth joins in over 80 ms. The generator is Rust, `cotoroid_frontend::speech`, shared by both frontends. It is presentation: no outcome or duration depends on it. The mouth follows how much of the voice was heard. Nothing is written to the disk.

### 3. When the LIP is played

By ADR-0034 amendment 8, with its poses at the artists' keys and the mouth shut in pauses:

- a voice that does not say its subtitle, mostly alien speech. The test is how much better the voice fits its sounds than the same ones the other way round, which has to be at least 1.0 a frame;
- a model without the seven bones, or whose face the bones do not fit: droids, Selkath, masks. A missing tongue does not matter;
- a talk table that is not English;
- a line without a voice.

**A LIP that a mod brings is no exception** (the maintainer's decision, 2026-12-29): the voice has better times than any file. A mod's voice is used like any other.

A line without a LIP file moves the mouth all the same when it has a voice.

### 4. It is a player setting

"Lip sync": Enhanced, the default, or Original, which plays the LIP as the original does.

### Superseded

Rows of (time, shape) keys made from the voice (`track.py`), a cache on the disk, and mods' files going first were in the draft of 2026-12-28. The rows looked better than the games' own, and the separate parts much better than either.

## Evidence

The model was trained on 5,000 lines, without any timing, and tried on 873 others:

- word starts agree within 50 ms with those of Windows' speech recogniser for 94 % (KotOR I) and 93 % (KotOR II) of words;
- on a synthetic voice whose timing is known, half the consonants are within 10 ms and 90 % within 34 ms;
- CMUdict has 97.1 % of the words spoken in KotOR I and 97.6 % in KotOR II. With the list of names, 97.6 % and 98.5 % of lines need no guess from spelling.

**How it looks.** In side by side trials the maintainer preferred rows of keys made from the voice to the games' own, though the games' were shown 50 ms too early there, and still did not like the mouth. The separate parts of decision 1 were judged much better, in a demo and not blind.

**The Rust generator** (`lipdemo check`, on lines drawn by chance):

| | KotOR I | KotOR II |
|---|---|---|
| Heads with the lip bones that have a mouth | all 469 | all 275 but 2 with masks |
| Usual voices that come out under 1.0 | 4 of 399 | 4 of 396 |
| Voices of three or more subtitles that do | 150 of 150 | 2 of 3 |
| Time for a line, median and 95 % | 48 and 171 ms | 44 and 123 ms |
| The bones against the prototype's, median | under 0.7 mm | under 1.3 mm |

Fifteen heads of each game, women and aliens among them, were looked at saying a line; the shapes were sound on all.

**In the games** (2026-12-29): in both frontends and both games, the lines of conversations begun in play moved the mouth by their words (Dantooine and Citadel Station). An alien's line without a voice left the mouth at rest.

## Open questions

1. **KotOR II's alien voices** were hardly tested: few could be tied to a subtitle. Many of the voices in its `AVO` folder have no LIP at all.
2. **Other languages.** Each needs a dictionary, and probably a model.
3. **The knowledge base** should get what was measured here about the games' LIP files, reviewed as its rules ask.

## Amendment 1: a line is known before it is heard (2026-12-30)

- **Status:** Accepted, and built in both frontends. No protocol or save change.
- **Why.** By decision 2 the voice began at once and the mouth joined in when it was ready: some 50 ms late, 170 ms for long lines, and then 80 ms to join in. The first sounds were lost.
- **Prepared ahead.** While no other voice is listened to, a frontend listens to one that may be heard soon (`VoicesAhead`). First come the voiced lines that may follow in the running conversation, by the replies on offer, past lines without a voice. Then come the lines with which the people here may begin a conversation, the nearest to the player first, looked at again every 2 s, so that whoever the player walks up to goes ahead. The core names them (`World::lines_after_this`, `opening_lines`) and runs no condition for it, since a condition is a script; so some lines are prepared that are never spoken. It is one voice at a time, on one thread.
- **A short wait for the rest.** When a line of a conversation begins that is not known yet, the world stands still, with its voice, until it is, for at most 0.15 s (`Stepper::await_voice`). After that it is spoken and the mouth joins in as before. No tick is lost or added: nothing the core decides changes. A remark in passing does not wait, and neither does a recorded run.
- **A line that is known when it begins** moves the mouth from its first moment, without joining in.
- **Kept in memory** until the next module, and nowhere else. Not on the disk: a line takes 50 ms and is mostly heard once, and a file would have to be told apart by voice, subtitle, head and version.
- **Not the whole module while it loads.** An area has 62 voiced lines in the middle in KotOR I and 85 in KotOR II, which is some 4 to 5 s of work on one thread, but the largest have 732 and 862, some 45 to 50 s.
- **In the games:** of 51 lines of five conversations in both games and frontends, 48 were known when they began. The other three were in the scene with which Citadel Station begins, and waited.
- **How long the opening lines take:** six busy areas had 13 to 163 of them. With six games running at once, five areas were done within 11 s but for a line or two, and the largest (`tar_m02ae`), within 21 s.
- **Tests.** `tests/dialogue_ahead.rs` of the core; `the_world_stands_still_while_a_voice_is_awaited`; `stepper::ahead::tests`; `mouth_smoke.gd` `_test_enhanced_ahead`; `people::lips::tests::the_world_goes_on_*` and `people_talk::a_voice_that_may_come_next_is_named_once`.

## Amendment 2: the mouths of the games' voices come with Cotoroid (2026-12-30)

- **Status:** Accepted (the maintainer's decision), and built in both frontends. No protocol or save change. The parts of decision 2 and amendment 1 that say nothing is stored hold only for voices that the file does not have.
- **Why.** Listening to a line takes some 50 ms on a fast processor, and was never measured on a slow one. The voices are the same for everybody, so it need be done once.
- **The file `mouths.bin`** is made beforehand. For each voice it has the seven curves of decision 1 at 60 moments a second, or its pauses if it does not say its text (decision 3). The rest, which bones move and how far, is worked out for each head in play, as before. No sound, word, text or name is in it.
- **A voice is known by its file:** the key is the first 64 bits of the SHA-256 of the voice as the game or patch has it. So one file serves both games, with and without their patches, and a voice that a mod replaced is not taken for the game's.
- **What it does not know is listened to,** as amendment 1 has it: voices of other mods or other versions of them, and lines whose speaker has no mouth that can be moved, whose pauses are needed.
- **`METHOD`** in `speech/mouths.rs` rises with every change that makes the curves come out otherwise. A file of another method is not used, and a test fails until it is made again.
- **Made by** `lipdemo bake` (`tooling/lip-tracks`) from both installed games, with and without their patches, and with the mods of the recommended full builds that bring speech: 27,466 voices with curves, 46 hours, and 1,684 with pauses. The mods add 0.1 MB. Text that a conversation holds itself counts as well as that of the talk table. It takes some two and a half minutes on 12 threads. The file has 14.9 MB.
- **A head is read** by `game_files::read`, so it is measured with an asset cache and without one (ADR-0072).
- **Against listening on the spot,** on 412 voices of each game (`lipdemo check`): all were in the file, the curves differ by the rounding of the file only, but for a voice of KotOR II with more than one text, and one takes 0.2 ms to look up.
- **In the repository** (the maintainer's decision, 2026-12-30): it is `crates/cotoroid-frontend/data/mouths.bin`, beside the speech model, and compiled into the program like that. So a build from source has it, and there is nothing to find or to package. It is our own work and no game material (AGENTS.md rule 1). Every new version of it stays in the history with its whole size: make it again only when the curves change.

### The games' own files with our movement

Tried first, since it would need no file at all: the LIP says which sound is said when, and the parts of decision 1 make the movement. Both were given the same time before the voice. Share of sounds whose shape is there when they are heard, about 150 lines of each game, KotOR I / KotOR II:

| | m, p, b: lips shut | f, v: lip under teeth | Pauses: mouth shut |
|---|---|---|---|
| The LIP with the heads' poses | 39 / 46 % | 23 / 54 % | 0 / 1 % |
| The LIP with separate parts | 64 / 56 % | 74 / 69 % | 26 / 8 % |
| and the loudness and pauses of the voice | 65 / 58 % | 74 / 71 % | 100 / 100 % |
| Our sounds with the heads' poses | 94 / 96 % | 99 / 99 % | 95 / 92 % |
| Our sounds with separate parts | 100 / 100 % | 100 / 100 % | 94 / 96 % |

The times that count as right are those of our own aligner, which favours the last two rows. Side by side, the maintainer found the last row better than the others.

**The files' keys** come 125 ms before the middle of their sound in both games, mostly 100 to 150 ms for a line, and do not drift. (The 75 to 80 ms above are to its start.) Our movement leads by 50 ms. So where the Enhanced style plays a LIP, its keys come 75 ms later (ADR-0034 amendment 8).

- **In the games:** in conversations played in both games and frontends, every voice was in the file. A thread was needed once for each head that was not measured yet, and for the few whose voice has to be listened to after all, such as droids.
- **In Siloxide,** a line is prepared only once the model of its speaker is there. Before, it was listened to for nobody, and again when it was spoken.
- **Tests.** `speech::mouths::tests`; `mouth_smoke.gd` `_test_enhanced_known`; `lipdemo check` compares the file with what is made on the spot.

## Amendment 3: the corners of the lips go inward less (2026-12-31)

- **Why.** In play, rounded lips looked silly. A sound such as "oo" or W asks each corner to go 12 mm inward, and the corners of these heads did all of it, so a mouth 54 mm wide lost 44 % of its width. People lose about a fifth.
- **What.** The corners go 45 % of the way inward that a sound asks for (`INWARD` in `speech/head.rs`), and the lower lip follows them as before. Outward, as for "ee", they go the whole way.
- **How the number was found:** the same moments of a line in each game, on five heads each, at 100, 60, 45 and 30 %. At 60 % some mouths still looked pinched, and at 30 % the rounding could hardly be seen.
- **The file of mouths is the same.** It holds what the sounds ask for; how far a head follows is worked out in play. So `METHOD` did not rise.
- **Test.** `rounded_lips_narrow_the_mouth_by_a_fifth_and_a_smile_widens_it_in_full`.
