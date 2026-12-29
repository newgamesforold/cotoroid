<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Lip sync: what was found, and what is next

State on 2026-12-29. The design is in [ADR-0071](../../docs/adr/0071-generated-lip-tracks.md) (a draft); this page has the measurements, what looked right to the maintainer, and how to go on. **No generated track is built in the game.** What needs no track of ours is there as the setting "Lip sync: Enhanced", which is off (ADR-0034 amendment 8): the poses at `s / 15`, the clock of the voice, and the mouth shut in pauses.

## In short

1. Tracks made from the voice and its words look better than the games' own. The version *in between* (`make_calm_track`) looked best of three. The games' tracks were shown 50 ms too early in that comparison (see Timing), so it should be repeated.
2. Our tracks moved the mouth about 40 ms later than the games' tracks do. That is corrected: `LEAD` is 0.115 s, and the demo has no offset.
3. Cotoroid probably reads the 16 mouth poses at the wrong places of the `talk` clip. Not proved: the original game was not compared.
4. Sixteen poses of our own were made for two heads. In motion they looked about as good as today's, so there is no reason to use them.

## Poses

ADR-0034 amendment 2 shows shape `s` at `(s + 1) / 16` of the `talk` clip. The heads (98 models of KotOR I, 207 of KotOR II) have their 16 keys at `s / 15`, so that rule shows a mix of two neighbouring poses: shape 0 is 94 % pose 1.

| Opening between the lips, mm (Carth / Atton) | At (s + 1) / 16 | At s / 15 | Our own |
|---|---|---|---|
| 0, silence | 3.3 / 5.0 | 0 / 0 | 0 / 0 |
| 11, m p b | 0.8 / 0 | 0 / 0 | 0 / 0 |
| 3, ah aw | 9.0 / 17.5 | 8.8 / 16.5 | 12.8 / 12.8 |

- Of 99 different `talk` clips pose 11 is the most shut in 93, and pose 0 in the other 6, when read at `s / 15`. That fits the measured meaning of the shapes: silence, and m p b.
- The meaning of the shapes was checked again from the sound alone, without words or aligner. The table of ADR-0071 stands. Shapes 9 and 10 cannot be told apart that way.
- Read at `s / 15` a few poses are still odd: Atton's "oo" opens wider than his "ah".
- This shows what the artists keyed, **not** what the original engine shows. **The check that settles it:** in the original game, does Carth's mouth shut when he pauses in the middle of a line (`s / 15`), or does he show his teeth (`(s + 1) / 16`)?
- A change needs an amendment to ADR-0034, a new converter version and both frontends: `crates/cotoroid-assets/src/model.rs`, `frontends/godot/scripts/mouth_sync.gd`, `frontends/siloxide/src/people/lips.rs`.

`mouth.py` prints the table for any head with the same bones and makes our own poses.

## Timing

For p and b the lips must be shut, and that can be heard: the voice falls silent above 1.2 kHz and then bursts. In 441 closures in 218 lines of both games:

| | The mouth is most shut, before the real closure |
|---|---|
| The games' tracks | 130 to 135 ms |
| Ours | 90 ms |
| Ours, moved 50 ms earlier as was liked best | about 140 ms |

With `LEAD` at 0.115 s and the model trained again, on another PC: the games' tracks 130 ms in both games, ours 130 ms in both (217 closures of KotOR I, 176 of KotOR II).

`timing.py` repeats this; a second sample of 397 closures gave 130 and 135 ms, and 95 and 85 ms for ours.

- **Not the cause:** the decoder (the tools and the engine agree within 0.1 ms on 19 lines), the demo's clock (within 2 ms of the sound on average), the sound device (31 ms on that PC, counted by the engine), or where the poses are read (0 to 20 ms, and the other way). A Bluetooth headset or a television can add a delay that no program sees.
- **The sound cannot say which lead looks best.** Exact sync would mean delaying the games' tracks by some 130 ms. A trial with 150 ms looked worse. Studies of filmed speech agree that people accept a picture that leads far more than one that lags: from about 30 ms behind to 170 ms ahead in [van Wassenhove et al., 2007](https://scholar.usuhs.edu/en/publications/temporal-window-of-integration-in-auditory-visual-speech-percepti/). [Schwartz and Savariaux, 2014](https://www.ncbi.nlm.nih.gov/pmc/articles/PMC4117430/) find smaller natural leads. Nothing was found on game characters.

Every offset tried so far, and where it came from:

| Offset | From |
|---|---|
| 150 ms later | A fit of the mouth's opening to the loudness; looked worse |
| 120 ms earlier | By eye, on the game's track, in the first demo. Does not fit the rest |
| 75 ms (the first `LEAD` in `track.py`) | Median time from a key to the start of its sound in the games' tracks |
| 50 ms earlier | By eye, on our track |
| 115 ms (`LEAD` now, 40 ms more) | The table above |

## How busy the mouth is

On 113 lines of Atton, with the poses as shown today:

| | Keys a second | Travel, mm a second | m p b shut |
|---|---|---|---|
| The game's track | 8.1 | 42 | 51 % |
| `make_track` | 11.2 | 46 | 98 % |
| `make_calm_track` | 9.3 | 38 | 99 % |
| Rules of JALI, every key decided again | 7.4 | 31 | 99 % |

The last looked much worse than `make_track` and was dropped. Of [JALI](https://dgp.toronto.edu/~elf/JALISIG16.pdf) (Edwards et al., 2016) what stayed is that sounds of the tongue alone and short weak vowels leave the lips where they are.

## Separate parts

The maintainer was still not happy with the shapes and movements, so `movement.py` has no row of poses. The jaw, the lips and the tongue have a curve each, for 14 kinds of sound and rest:

1. **Parts.** A sound asks only something of what makes it: a T between two "oo" leaves the lips round.
2. **Priority.** Lips shut for m p b, the lower lip under the teeth for f v, and the teeth together for s sh always win. The closures of p and b are at the times heard in the sound, where they can be heard.
3. **Strength.** A vowel opens the mouth by how loud, long and stressed it is.
4. **Overlap.** Lips begin to round some 150 ms before "oo" and shut within 70 ms.

| Ten lines each, Carth / Atton | Travel, mm a second | Top speed, mm a second |
|---|---|---|
| `make_calm_track`, keyed poses | 37 / 49 | 289 / 430 |
| Separate parts | 32 / 27 | 272 / 260 |

Measured on the skin, the lips were shut in all of 120 m, p and b (60 of each man).

The mouth leads the voice by 50 ms, which the maintainer chose by eye: lips are shut 50 ms before the closure is heard, and the way there starts earlier by itself. The 130 ms of the games' tracks do not carry over, as those have no overlap of their own. The maintainer found it much better than the other two faces of the demo. It uses the bones the heads have (the jaw, the upper lip, two of the lower lip, two corners and the tip of the tongue), and was tried on two heads only.

## Next

1. **The blind test of the lead** (`lipdemo blind-lead`, see the README), done once on 2026-12-29 and set aside: the viewer was not sure of the answers. The search went to about 250 ms early, but in its ten checks 130 ms was picked eight times, 250 ms once and neither once. The mouth of the game's track shuts 130 ms before the voice does; that is measured from the tracks, not known to look best. The test starts with leads far apart and narrows them by the answers, with the keyed poses, then compares the lead found with the games'. Simulated viewers who slip once in ten answers got their own best lead within 20 ms nine times of ten, in 16 to 19 questions on average; a real one may be less steady. It comes first, since a wrong lead spoils every way of the next test alike. If another one wins, Enhanced may play the games' tracks by it, and `LEAD` changes with it.
2. **The blind comparison of poses** (`lipdemo blind`, see the README), not done yet. Two faces say a line and the viewer picks one, 48 times: 24 with Carth, 24 with Atton. It compares the game's track with today's poses, with the poses at `s / 15`, and with those and the mouth shut in pauses (the setting Enhanced), and the track in between with the poses at `s / 15`. All four are on the clock of the voice.
3. **The default of the setting**, by the result of both.
4. **The check in the original game** under Poses.
5. Then the open questions of ADR-0071. The first is answered: the trained model may ship.

## Going on from another PC

The repository has the code and this page. What is made from the games is not in it and has to be made again, or copied by hand: the trained model (about half an hour with `train.py`), the tracks and the poses. The [README](README.md) has the commands. Both games and their converted models (`cotoroid-cli` or a first start of the game) are needed.
