<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Voice sets, voiced lines and lip sync

Area: scripts and dialogue
Games: KotOR I partial (voice sets and mouth playback Provisional, facial layers mostly Unknown), KotOR II partial (voice-set data layout, LIP admission and shape sampling, mouth end and release, skip order, head attention setup and combat hold Provisional; mouth clock and the rest Not checked)
Last reviewed: 2026-12-20

Creatures make two kinds of sound with their voice: short reaction lines from a **voice set** (grunts, selection barks), and full voiced lines from dialogue and barks, where the mouth follows a **LIP** file. The simulation never plays audio, but it times conversation lines from voice lengths, and the frontend must move mouths the way the original does. File layouts are in [audio.md](../formats-saves/audio.md) (WAV and LIP) and [2da-tlk.md](../formats-saves/2da-tlk.md). The camera for a spoken line is in [conversation-camera.md](conversation-camera.md); how a line advances is in [conversations.md](conversations.md).

## Summary

- A creature template names a **sound set**. A sound-set table row points at a small file of slots. Each slot holds a string reference; the string entry names the voice WAV.
- (KotOR I) Only the first 28 slots are ever read. Of those, only a handful are played in normal KotOR I play: leader selection, attack grunts, pain grunts, entering stealth and a failed unlock.
- (KotOR I) Voice-set lines have no cooldown, but a creature plays one at a time and a new valid line cuts the old one.
- (KotOR I) Voice-set lines are silent during conversations and cutscenes.
- The mouth is driven by a LIP file: a list of (time, shape) keys. Shape 0 to 15 selects a pose from the speaker model's own `talk` animation.
- The mouth runs on its own clock, which starts at zero and advances with animation time. It does not follow the audio position and does not stop when the audio ends.
- A line ends the mouth in one of two ways: **natural** (hold the last shape, fade out over about half a second) or **explicit** (a skip, the next line or the end of the conversation: full strength until a countdown ends, then cut).

## KotOR I

### Voice sets

Status: Provisional unless stated.

**The lookup chain.** The creature template's `SoundSetFile` is an index into the sound-set table. That row's resref column names an SSF file. Each SSF slot holds a string reference. The talk-table entry that string reference selects names the voice resource. A slot of -1, an invalid reference or an entry with no sound resource plays nothing.

**Slots.** Only slot indices 0 to 27 are read. Indices 28 to 48 are rejected whatever the file length.

| Slots | Kind | Played in KotOR I |
| --- | --- | --- |
| 0 to 5 | Battle cry 1 to 6 | no |
| 6 to 8 | Selection 1 to 3 | yes, when the leader is switched or cycled |
| 9 to 11 | Attack grunt 1 to 3 | yes, on a weapon swing; slot 9 also on visible blood-hit feedback |
| 12, 13 | Pain grunt 1 and 2 | yes, on a hit that the creature survives |
| 14 | Low health | no |
| 15 | Death | no (the gate below exempts it, but no event plays it) |
| 16 to 19 | Critical hit, target immune, lay mine, disarm mine | no |
| 20 | Stealth | yes, entering stealth |
| 21, 22 | Search, pick or attack lock | no |
| 23 | Unlock failed | yes, on a failed Security unlock |
| 24 to 27 | Unlock succeeded, separated from party, rejoined party, poisoned | no |

Rest and level-up lines are not played either. The unused slots stay silent even when the file holds a string for them, and a script cannot start them.

**Triggers.**

| Event | Slot pick | Chance |
| --- | --- | --- |
| Weapon swing (melee or blaster) | uniform from 9, 10, 11, repeats allowed | 1.0 for the controlled creature, 0.20 for any other |
| Surviving hit with audible hit feedback | uniform from 12, 13, repeats allowed | 1.0 controlled, 0.20 other |
| Leader switched or cycled | uniform from 6, 7, 8 on the new leader | always |
| Stealth entered (not left) | 20 | always |
| Security unlock failed | 23, on the acting creature | always |

Damage size does not matter beyond surviving. Silent non-damage effects do not trigger a pain grunt. There is no cooldown: a line that follows another with no delay still plays. There is no repeat avoidance and no fallback: if the picked slot is empty nothing plays and no other slot is tried.

**Gates and concurrency.**

- A request for any slot but death is dropped when a conversation or cutscene is active, or when the party member is dead or invalid.
- A creature plays at most one voice-set line. A new line that resolves to a real resource stops the old one at once. A request that resolves to nothing does not stop the old line.
- Concurrent sounds can suppress or interrupt voices by priority and available capacity. The exact limit is Unknown.

**Hearing distance.** Distance volume is 1.0 out to the near distance and falls linearly to silence at the far distance.

| Speaker | Full volume to | Silent at |
| --- | --- | --- |
| Controlled or other party member | 5 m | 20 m |
| Non-party creature with `soundapptype` above 3 | 30 m | 50 m |
| Other non-party creature | 15 m | 25 m |

`soundapptype` is a column of the appearance table.

**Volume.** Voice-set lines follow the Voiceover Volume setting. Sound Effects Volume and Music Volume do not change them.

**Created player.** Character creation gives the player the default sound-set row for the chosen gender. The choice does not depend on the starting class or the portrait.

### Voiced lines and the mouth

Status: Provisional unless stated.

#### Which resource

- A dialogue entry has `Sound` and `VO_ResRef`. On load the entry takes `Sound` if it has a value, and takes `VO_ResRef` only if `Sound` is blank. That single name is then used for both the voice and the LIP. If both are populated and differ, `Sound` wins, even when only its LIP exists and `VO_ResRef` has the voice. There is no cross-field fallback.
- A LIP is looked up in this order: loose files in `Override` (including subfolders); the active module archive; the active patch archive tier; the module's `<module>_loc` lip archive, then the `localization` lip archive; the base archives. Only the active module's lip archives are mounted; they are dropped when the module is left.
- Changing providers while a line plays is Unknown. The precedence of the patch tier against the lip archives and the reading of `Override` subfolders are not settled.
- The mouth moves even when no voice plays, as long as the LIP is valid. A missing or refused LIP means no mouth movement from the LIP, while ordinary conversation gestures carry on separately.

#### Admitting a LIP

A LIP is accepted only if:

- the signature at the front of the file is the exact 8-byte LIP version string;
- the declared length `D` is positive;
- the first key's time divided by `D` is exactly 0, and the last key's time divided by `D` lies in `[0.99998999, 1.00001001)`. An accepted last time snaps to exactly `D`.

Example (made up): a 1000 ms LIP whose first key sits at 250 ms is refused, and the mouth stays still.

Admission does not test three things: shapes of 16 or more, keys out of time order inside the file, and inner key times beyond `D`. A shape of 16 or more samples the talk clip past its end and clamps to the clip length, so it shows the last pose. A file with zero keys or a non-positive duration is outside the defined cases.

In the KotOR I install patched with K1CP, every LIP passes this test and all 16 shapes occur. Every one starts on shape 0 and nearly all end on it (`content structure`).

#### Shape to pose

Shapes carry no built-in mouth angles. Each speaker model's own `talk` animation holds the poses. For a `talk` clip of positive length `L`, shape `s` (0 to 15) is the clip sampled at time `L * (s + 1) / 16`. Shape 0 is therefore one sixteenth into the clip, not time 0, and shape 15 is the clip's end.

- The poses are read with the clip's own `L`, which differs between rigs. Never assume 0.5 s.
- Any node that the `talk` clip keys takes part. There is no list of mouth bones. Position, orientation and scalar or vector controllers are all sampled; on self-lit droid rigs the keyed value is the self-illumination colour and the jaw does not move.
- The pose replaces the base animation only on nodes `talk` keys. Head turns, eyes and the rest of the body continue from the lower animation layers.
- Where a controller carries a reference position, that reference is added before blending.

#### Blending between keys

For a phase `p` strictly between neighbouring keys `t0 < t1` (times divided by `D`), the game samples the two endpoint poses separately and blends the results by `(p/D - t0) / (t1 - t0)`. It does not blend the sample time first, which would sweep through the shapes in between.

- Scalars and vectors blend linearly. Orientations blend along the shortest arc, with the sign flipped to the near hemisphere and a normalised fallback for tiny angles.
- To find the upper key, scan the keys in file order for the first whose time has reached the current phase. If the phase equals a key time, that key's own shape is shown; for several keys at the same time that is the first of them. A phase above a group of equal times blends from the last of the group.
- Worked example (made up): a 1 s `talk` clip with a scalar channel valued 0 at its 0.0625 s and 0.5 s keys and 100 at 1 s, and a 1 s LIP with keys (0, shape 0) and (1, shape 15). At phase 0.5 the endpoint poses are 0 and 100 at equal weight, giving 50. Sampling the clip at the blended time 0.53125 would give 6.25, which is wrong.
- No `talk` clip in the patched KotOR I install uses cubic (Bezier) controllers, so that case does not arise in practice (`content structure`).

#### The mouth clock

- The mouth phase starts at 0 and advances at rate 1.0 by the animation time admitted to the mouth each update, It is not read from the audio position and it ignores the voice's duration and its end.
- A voice that lasts longer or shorter than its LIP does not stretch or squeeze the LIP. For example (made up), a 1.44 s voice with a 1.35 s LIP leaves a 90 ms difference that is neither an offset nor an error.
- The mouth advances when sound is disabled.
- While the game does not admit animation time (for instance the pause menu), the mouth freezes. A paused voice stream remembers its sample position and seeks back to it on resume. Volume changes scale the stream's gain (channel scaling times the Voiceover Volume slider, zero when muted) and do not change the mouth phase.
- Physical audio latency, display offset and the visible result of pausing or skipping mid-line are Unknown.

#### Starting a line

- **One-line barks.** A dialogue entry with no replies, root `ConversationType` 0, takes the bark path: the LIP is admitted first and the voice stream started after.
- **Full dialogue (an entry with replies).** When the voice stream starts, the mouth request is deferred. On the first "playing" status of the stream, one LIP is admitted for all of the speaker's eligible models and the deferred state is cleared. Later "playing" updates do nothing. If the stream fails to start at once, the LIP is admitted directly.
- **A voiced `BarkString`** from a living speaker (the checked case was out of combat) starts at phase 0 and runs identically with the sound off.
- **Plain-text speech.** `SpeakString` and `ActionSpeakString` queue text only. They look up no voice and no LIP.
- Dialogue lines with no reply links and resource-backed barks look up a LIP and a voice by name.

#### Who moves

Only the speaker. The mouth track is added on the speaker's attached models (body and head for speakers that have both). A listener's gestures and the listener's models do not get a LIP. An attached head resolves its `talk` clip from its own first, then along its supermodel chain. Of the checked head rows, most inherit the standard male or female humanoid clip; a few party heads carry their own. A creature or object model with no `talk` clip at all gets no mouth track.

What the data files show about rigs (`content structure`):

| Rig kind | What its own `talk` clip has |
| --- | --- |
| Standard humanoid supermodels | Mouth, jaw and tongue tracks; a transition time of zero |
| Attached heads and creature rigs | A positive transition time; mostly mouth and jaw tracks, some also brow, cheek, snout, eyelid or glow tracks |
| Self-lit droid rigs without a skeleton | A glow colour keyed across the shapes, no jaw movement |
| One rig | A clip with no keyed nodes at all |

Clip length differs from rig to rig, so shape sampling always uses the clip's own length. A zero transition time means an explicit release cuts at once on that rig. Few models carry their own `talk` clip; most inherit one.

#### How a mouth ends

**Natural end.** When the phase passes `D`, it clamps to `D`. The track keeps the last shape and its weight fades toward the underlying pose over about 0.5 s of admitted animation time, then the track is removed on the next update. The last shape need not be a neutral mouth. A phase exactly equal to `D` does not take the end branch.

**Explicit release.** A skip (when the conversation is skippable), the next conversation advance or the end of the conversation asks the mouth to release. For a skip and for the end of the conversation, the release request comes before the voice stream is stopped. Release does not fade the mouth. The track keeps applying the current interpolated pose at full strength while a countdown of the clip's `transition_time` runs in animation time, and the pose keeps changing as the phase advances. When the countdown ends the track is cut and the underlying pose returns with no blend. A clip with transition time 0 is cut on the first update. If the phase passes `D` during the countdown, the natural fade applies instead, starting from the weight the countdown had left.

For the countdown itself: each eligible update first subtracts `2 * dt / T` from the weight (`T` the transition time). If that reaches 0 or below, the track finishes at weight 0. Otherwise `dt / T` is added back, capped at 1, so the net fall is `dt / T`. For `T` = 0 the track finishes at once with full weight applied that update. A finished track is removed on its next eligible update. (Provisional.)

**Skip detail.** The release applies to the retained speaker when it is a compatible creature. It is a request; no same-frame return to rest is promised. A missing speaker or an unskippable line is outside the rule.

### Head attention, other facial layers and interruption

Mostly Unknown. Bounded rules:

- **Head tracking.** Once attention is set up with a source and a target anchor, the head controller takes its orientation from their current world transforms, limited by a horizontal and a vertical allowance. A missing anchor at setup, a vanished owner, or an anchor distance above the controller's maximum requests a release. A rejected new request need not clear the old controller. Independent eye tracking is Unknown.
- **Layers.** The LIP pose beats idle and conversation gestures on nodes `talk` keys; those gestures keep driving unkeyed nodes. How a mouth combines with a blink or a cutscene head animation changes at the same moment is Unknown.
- **Talking and walking.** For a living, non-combat actor with body and head, a forceful-talking loop already playing at positive phase keeps its entries and advances their phase when ordinary walking is admitted. Asking for the talking presentation again during the overlap does not restart it at zero. If its release is already underway, the entries finish release at weight 0 after idle is admitted; the earlier gesture does not return.
- **A normal talk request while walking** can be replaced by the next locomotion update before the clip is admitted. During an ordinary wait, body and head talking can coexist with the waiting action and its continuation. These are bounded cases, not a general precedence rule.
- **Combat idle.** The combat state of a creature is held by a counter that each admitted non-zero combat-state request resets to 8000 local clock units, including a refresh of the same state. While the combat state stays selected, each eligible update first checks the counter. At 0 or below it asks to leave combat; otherwise it subtracts that update's elapsed local time. An explicit exit clears the counter. At 1000 units a second that is eight seconds of the creature's own clock, which need not match wall time since the last swing or the moment the idle pose shows. Selecting the idle pose is separate from leaving combat: when the matching client has a nonzero combat state the combat idle is requested, and in other cases the ordinary idle.
- **Unknown.** Whether eyes track the listener, how head, mouth and body masks are independent, what wins when a gesture meets a hit, movement or a conversation request, and how long the ready-to-idle change takes.

## KotOR II

- **Voice-set data:** Provisional (`behaviour description`). Same layout as KotOR I: the creature's sound-set field selects a row of the sound-set table, which names the slot file, a string reference and a gender. The field is saved with the creature, a newly created player included. Voiceover, Sound Effects and Music volume are three separate settings.
- **Voice-set behaviour:** Not checked: the slot limit, which events play which slots, the chance of each, interruption of a running line, the distance falloff and the default set a created player receives. KotOR II is not assumed to match KotOR I.
- **LIP admission:** Provisional (`behaviour description`, medium). The same test as KotOR I: the first key's time divided by the declared length must be exactly 0, and the last key's must lie in the same narrow window around 1; an accepted last key becomes exactly 1. A LIP that fails either test is dropped without a sound: the mouth that was already running is left as it is. An accepted LIP first clears whatever mouth sequence the speaker had, then starts.
- **Lip delay:** Provisional. KotOR II reads one number from its sound settings (0 when it is absent or empty) the first time it plays a LIP in a session, and adds it to every key time before dividing by the declared length, so the mouth can be shifted against the voice by a fixed amount. The final key still ends at exactly 1. Changing the setting later in the same session has no effect. Whether KotOR I has the same setting is not checked.
- **Shape to pose and key times:** Provisional. Shape `s` samples the talk clip at `L * (s + 1) / 16`, and key times are divided by the declared length, as in KotOR I. A voice whose reported length differs from the LIP's does not stretch the LIP.
- **Resource choice, lookup order, the mouth clock, blending between keys and how a line starts:** Not checked. The two-pose blend and the clock rule are not assumed to match KotOR I.
- **Natural end of the mouth:** Provisional. Phase clamps to the mouth duration and the final shape fades toward the underlying pose over roughly 0.5 s of animation time that the mouth is allowed to run, starting at full weight. The closing application is tagged separately from ordinary sampling and carries the falling weight. The track is removed on the next update after the fade.
- **Explicit release:** Provisional. Same as the KotOR I rule: with the track at full influence and no competing mouth overlay, a release request keeps applying the current interpolated pose at full strength while phase is not past the duration. A positive transition time gives a hold of that length in admitted animation time, then a cut. A zero transition gives no hold. If phase overruns before removal, the natural fade applies from the remaining weight.
- **Skip:** Provisional. As in KotOR I, an accepted skip on a skippable line asks the speaker's mouth to release first and then stops the voice. A KotOR II dialogue entry can also carry its own flag that forbids skipping; what that flag does to the skip is Unknown. What a skip looks like mid-line and real display and audio offsets: Unknown.
- **Head attention setup:** Provisional. As in KotOR I, the look-at starts with its horizontal and vertical allowances and its distance limit taken as absolute values.
- **Combat hold:** Provisional. As in KotOR I, every admitted non-zero combat-state request, a refresh of the same state included, sets the hold counter to 8000 local clock units, an explicit exit clears it, and a special mode forces the exit. The combat state is mirrored to the visible creature only when it exists and notification is on. The idle selector, the counter's step and the talking-while-walking overlap are not checked.
- **Other facial layers:** Not checked.
- **Recipients, talk clip lengths:** Not checked. KotOR I's table of rig kinds is not carried over.

## Edge cases

- **Silent line.** A voice-set slot of -1, an invalid string reference or a missing resource gives silence and does not stop a line already playing.
- **Zero cooldown.** Two grunts back to back on one creature play the second and cut the first.
- **Slot 28 and up.** Never read.
- **Voice shorter than LIP.** The mouth keeps moving after the voice ends and, in full dialogue, until the node ends or `D` is reached.
- **Voice longer than LIP.** The mouth finishes at `D` and fades while the voice keeps playing.
- **Sound off.** The mouth still moves.
- **First key not at 0.** The whole LIP is rejected and the mouth stays still, though the voice plays.
- **Rig with no `talk` clip.** No mouth track; the voice still plays.
- **Duplicate times.** A phase exactly on the time of a group of equal keys shows the first key's shape. Behaviour for duplicate keys at time 0 is not verified.
- **Module change.** The old module's local lip archives are unmounted. A line in progress when the provider changes is Unknown.
- **Skip with Skippable off.** The line is not cut and no release is requested.

## Evidence

Status is Provisional unless a row says otherwise.

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| Slots 0 to 27 only; 28 to 48 rejected | Provisional | Not checked | behaviour description; synthetic test `extra_slots_beyond_the_named_ones_are_not_played` |
| Played slots: selection, attack, pain, stealth, unlock failed | Provisional | Not checked | behaviour description |
| Attack and pain chance 1.0 controlled, 0.20 other; no cooldown; no fallback | Provisional | Not checked | behaviour description |
| Conversation and cutscene gate; one line per creature, last wins | Provisional | Not checked | behaviour description |
| Distance volumes by party and `soundapptype`; Voiceover Volume only | Provisional | Not checked | behaviour description; synthetic test `channels_follow_control_party_and_soundapptype` |
| Created player's set depends only on gender | Provisional | Not checked | behaviour description; synthetic test `the_created_player_takes_the_set_of_their_gender` |
| Sound-set table and creature field keep the KotOR I layout; three separate volume settings | Provisional | Provisional | behaviour description |
| Creature template, sound-set row, SSF slot, string entry, voice resource chain | Confirmed | Provisional as far as the table row; the rest not checked | content structure; synthetic test `the_set_file_comes_from_the_resref_column_in_lowercase` |
| `Sound` beats `VO_ResRef`; one name for voice and LIP | Provisional | Not checked | behaviour description |
| LIP admission by first and last key | Provisional | Provisional | behaviour description; content structure (every checked LIP passes) |
| Shape `s` sampled at `L * (s + 1) / 16` of the talk clip | Provisional | Provisional | behaviour description |
| Two endpoint poses blended across the key gap; shortest-arc orientation | Provisional | Not checked | behaviour description |
| Mouth clock at rate 1.0, ignores voice length | Provisional | Not checked | behaviour description |
| Deferred mouth request in full dialogue; LIP first for a one-line bark | Provisional | Not checked | behaviour description |
| Natural end fades over about 0.5 s | Provisional | Provisional | behaviour description |
| Explicit release holds at full strength then cuts | Provisional | Provisional | behaviour description |
| Rigs differ in `talk` clip length and transition time; humanoid supermodels have zero transition | Confirmed | Not checked | content structure |
| Head tracking limits and release causes | Provisional | Provisional (setup only) | behaviour description |
| A configured lip delay shifts every key time once per session | Not checked | Provisional | behaviour description |
| A refused LIP leaves the running mouth alone; an accepted one clears it first | Not checked | Provisional | behaviour description |
| Skip releases the mouth before the voice stops | Provisional | Provisional | behaviour description |
| Combat-state hold counter, 8000 local units | Provisional | Provisional | behaviour description |
| Eyes, masks, gesture-versus-hit winners | Unknown | Unknown | none |

## In Cotoroid

Cotoroid builds the mouth rules above for KotOR I. See [ADR-0034](../../adr/0034-faithful-lip-sync.md) and its amendments, and [specs/formats/wav.md](../../../specs/formats/wav.md) for voice lengths. It departs or chose values in these places:

- Cotoroid plays more voice-set lines than the original is described to: its voice sets keep every trigger it has built, including the low-health line and others that the original is described as never playing. It does not cap the total number of voice streams.
- The wait for the first "playing" status of a voice stream is at most two frames in Cotoroid. The original's start latency is not measured.
- Cotoroid does not read `Override` subfolders for lip files and places the patch tier after the lip archives, unlike the original as described. Both follow the shared resource precedence ([ADR-0007](../../adr/0007-resource-precedence.md), [resources.md](../formats-saves/resources.md)), not by lip rules.
- When a node has no line of its own, the mouth is left alone: it runs to the end of its LIP and fades naturally.
- Cotoroid does not gate `BarkString` mouth playback on combat state.
- KotOR I: a forceful-talk loop of a living creature out of combat goes on when it walks and is not restarted by a request for it; the gait is drawn over it ([ADR-0034](../../adr/0034-faithful-lip-sync.md) amendment 7).

## Open questions

- (KotOR I) How do blinks and cutscene head animations combine with the LIP pose when they change at the same moment?
- (KotOR I) What is the physical offset between audio start and the mouth, on a real machine?
- (KotOR I) What does a mid-line skip look like frame by frame, and what happens to overlapping conversation and bark speech?
- (KotOR I) Which provider wins for a LIP when the patch archive and the module lip archives both hold it, and does the original read `Override` subfolders for LIPs?
- (KotOR I) What does a mouth do when a duplicate key sits at time 0?
- (KotOR I) What mixer limit and priorities decide which voice sets are dropped under load, and how does playback behave across mixer changes in conversations and minigames?
- (KotOR I) How long does the visible change from ready stance to idle take, and does death clear the combat hold?
- (KotOR II) How many slots are read, which are played, with what chance, under what gates and at what distances, and which set does a created player get?
- (KotOR II) How is a LIP chosen and started, does the mouth clock and the two-pose blend match KotOR I, and which creature rigs have a `talk` clip?
- (KotOR II) What does a dialogue entry's own no-skip flag change, and what is the visible timing of a skip?
- (KotOR II) Do the head attention limits, the idle selector and combat-state release work as in KotOR I?
- (KotOR I) Does KotOR I have a lip delay setting like KotOR II's?
