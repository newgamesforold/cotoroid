<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Conversation camera

Area: scripts and dialogue
Games: KotOR I partial (a camera flight that goes on under several lines Confirmed, shot selection and framing Provisional, actor staging mostly Unknown), KotOR II partial (a camera flight that goes on under several lines Confirmed; shot selection, framing, side cache, obstruction, legacy anchors and camera animations at angle 4 Provisional; reply wait and staging Not checked)
Last reviewed: 2027-01-02

While a conversation runs, the game takes the camera from the player. Each line gets a shot: a procedural "dynamic" shot built from the two speakers' positions, an area-placed camera, or an authored camera animation. This page covers how the shot is chosen, how a dynamic shot is framed, how the camera reacts to walls and bodies, and what the DLG camera fields mean. The DLG fields themselves are laid out in [dialogue-files.md](../formats-saves/dialogue-files.md). How a conversation advances and times its lines is in [conversations.md](conversations.md). Voices and mouths are in [voice-and-lipsync.md](voice-and-lipsync.md).

## Summary

- Every presented entry and every offered reply carries a **camera angle**. Angle 0 means "pick for me"; 1, 2 and 3 are dynamic framings (close-up, speaker-far, wide); 5 keeps the current shot; 6 uses an area-placed camera named by `CameraID`.
- An authored camera animation plays where the dialogue has the `AnimatedCut` mark, and at `CameraAngle` 4 without it, if `CameraAnimation` is inside the animation range. At other angles without the mark, the node's angle picks the framing. (Both games, Provisional)
- Angle 0 is resolved from one fixed, repeating sequence of angles. Where in the sequence a dialogue starts depends on the dialogue, so a given dialogue always shows the same shots.
- A dynamic shot is computed from a speaker point and a listener point, a side (which of two mirror positions), the height offsets of the node and a field of view of 55 degrees. The node's own field-of-view field is ignored.
- The side chosen for a pair of speakers is cached, which keeps the camera on a consistent side (the 180-degree rule).
- Dialogue flag `OldHitCheck` switches between two sets of anchor, framing and obstruction rules ("default" and "legacy" below).
- The camera never fades a body that is in the way. It pulls in, or cuts to a close-up.
- (KotOR I) While waiting for the player to pick a reply, the camera shows the first offered reply's shot with the player as the speaker.

## KotOR I

All of this section is **Provisional** unless marked otherwise.

### Fields that drive the camera

| DLG field | Where | Meaning |
| --- | --- | --- |
| `CameraAngle` | entry, reply | 0 pick for me; 1 close-up; 2 speaker-far; 3 wide; 4 the node's camera animation; 5 hold the current shot; 6 area-placed camera |
| `CameraID` | entry, reply | Which placed camera of the area, with angle 6 |
| `CameraAnimation` | entry, reply | An authored camera animation; counts only in the range 1000 to 1727 inclusive |
| `CamHeightOffset`, `TarHeightOffset` | entry, reply | Float offsets added to the eye height and the target height of a dynamic shot (default 0.0) |
| `CamFieldOfView` | entry, reply | Ignored. A dynamic shot always uses 55 degrees; a placed shot uses the field of view stored on the placed camera |
| `CamVidEffect` | entry, reply | A video effect row: negative values mean "keep" or "none" (see below), 0 and up name a row of the video-effects table |
| `Animation` | entry | A speaker animation. A value of 10000 or more selects a row of the dialogue-animations table (index is the value minus 10000); its `CU_PB_Range` column pulls the close-up back |
| `ConversationType` | dialogue root | 0 cinematic letterbox, 1 computer-terminal interface |
| `OldHitCheck` | dialogue root | 0 (also when absent) default mode, non-zero legacy mode |
| `AnimatedCut` | dialogue root | Allows camera animations at any angle |

### Choosing the shot for an entry or reply

In the standard (cinematic) presentation:

1. If the dialogue allows animated cuts and `CameraAnimation` is in 1000 to 1727 and the camera model exists, the animated camera plays. With `AnimatedCut` cleared, an angle of 4 plays it as well (see the next section); any other node's normal angle is used instead, and a valid angle 6 still gets its placed framing.
2. Angle 6 uses the area-placed camera. Per-frame tracking of the speakers is off for it.
3. Angle 5 leaves the active shot running and restores the saved look-at pair of the participants. As the very first entry of a conversation it adds no pose of its own.
4. Angle 3 asked for while angle 3 is already active keeps the previous camera pair, offsets and obstruction state. This is the "wide hold". It is taken even if the speaking pair has since changed, and the held shot keeps tracking its old pair.
5. Angles 1 to 3 (including the result of angle 0) use the procedural framing below. Any other dynamic value reaches the solver and its fallback; where the eye starts for such a first shot is Unknown.

Each new dynamic shot resets the lens to 55 degrees and drops any running video effect. A repeated wide hold leaves the lens as it was but still drops the effect.

### Camera animations without the mark, and over several lines

Provisional (`content structure`; not seen in the original).

- **Angle 4.** Four conversations name a camera model and give camera animations to nodes at angle 4 without the `AnimatedCut` mark. A behaviour description says that the animation field counts for nothing without the mark. The content speaks against it at angle 4: one of the four is the scene in which the main character wakes on Taris, and ordinary framing shows a view that does not fit it.
- **One flight under several lines.** The community patch joins the clips of one of these scenes into a single one and gives its number to all six lines, which only works if a line that names the running clip goes on with it. A creature's repeated animation request keeps its phase in the same way ([../presentation/animation.md](../presentation/animation.md)); the camera does so as well: in play the flight ran on under lines that all named it, without a jump back (Confirmed, `original play`). Once the clip is over, a line that names it begins it again (Provisional, `behaviour description`).
- **A scripted pause.** In two of the four conversations the lines' scripts pause the conversation, in one of them for the length of each flight, rounded to the second. So the pause holds the line, not the flight or the actors' clips.

### Angle 0: the cycle

Every dialogue walks the same fixed sequence of camera angles (1, 2 and 3 in a set order, with repeats). Each dialogue starts at its own point in that sequence and moves through it at its own pace and in its own direction, all derived from the dialogue, so the result is repeatable but differs between dialogues. The sequence itself is a Provisional detail that Cotoroid keeps in code; the observable rules are these:

- Each presented entry, and each reply list once prepared, advances the sequence by one place; at either end it wraps round.
- The step happens even when the node has an explicit angle, including placed and animated shots. Only angle 0 uses the value.
- Angle-0 replies prepared together get one shared value.
- For angle 0, the opening entry and the opening reply list of a conversation always get angle 2 rather than the sequence value.
- An entry may keep its resolved angle if it is reached again in the same loaded dialogue. A new reply list does its own angle-0 lookup.
- Showing the reply menu and choosing a reply use what was prepared before, so they take no further position. A single blank reply that the game takes by itself is also prepared and uses the prepared angle. The next presented entry then steps the sequence.
- Repeats in the sequence can give two shots of the same angle in a row.

### Anchors: where the speaker and listener are

The framing works from two points: `S` for the speaker and `L` for the listener.

**Default mode (`OldHitCheck` = 0).**

- Each point starts as the participant's model root raised by 0.1 m plus the pullback of that participant's own animation.
- If the participant's model has a `CAMERAHOOK` node, the node's world position replaces that starting point entirely.
- The speaker's pullback is also the `dcu` of the close-up formula below.

**Legacy mode (`OldHitCheck` non-zero).**

- The `CAMERAHOOK` node is not used as an anchor. Each point is the participant's stored model origin, which stands at the floor where the creature is placed, without the 0.1 m lift.
- Head height comes separately from a framing height per participant, added inside the framing formulas. For an ordinary creature the height is the first of these that applies:
  1. the height of its main body's `CAMERAHOOK`;
  2. the displacement of the `HEAD_G` node above the creature's base, when that displacement is positive and the node sits at a non-zero world height;
  3. the creature's fallback height.

  A missing body gives zero. (Provisional.)
- For angle 1 both participants take the speaker's framing height; for angles 2 and 3 each keeps its own.
- `CU_PB_Range` is its own input and is not the source of these heights.
- A dialogue entry with no `Animation` uses the default talking row's pullback (zero in the shipped table; `content structure`). A pullback whose absolute value is 0.001 or less is read as exactly 0.

**Both modes.** If `S` and `L` are exactly equal, the shot is marked obstructed and `L` moves by `(1.5, 1.5, 0.1)`.

### Framing geometry

Notation: game space is right-handed with +Z up. `normalize(v)` returns `(1, 0, 0)` when `|v|` is under 1e-6. `rotZ(v, a)` turns a vector counter-clockwise about +Z by `a` degrees. The sign of every rotation is negated when the side is 2. `ch` and `th` are the node's `CamHeightOffset` and `TarHeightOffset`. `d = |L - S|`. `T` is the camera target and `E` the eye.

**Default mode.**

| Shot | Target `T` | Eye `E` |
| --- | --- | --- |
| Close-up (angle 1, or any obstructed shot) | `base = S - 0.2 * horizontal-normalized(S - L)`; `T = base` with z lowered by 0.04, plus `th`, minus `0.2 * dcu` | `E = T - (dcu + 0.5) * w` plus `(0, 0, ch + 0.2 * dcu)`, with `w = normalize(rotZ(S - L, 30))` |
| Speaker-far (angle 2) | `S'` is `S` lowered by `0.1 d`, `L'` is `L` lowered by `0.05 d`; `T = L' + 0.3 * (S' - L')` plus `th` | `E = T - (0.8 + 0.15 / \|w\|) * w` plus `ch`, with `w = rotZ(S' - L', 30)` (not normalised) |
| Wide (angle 3) | `T = L + 0.5 * (S - L)` with z lowered by `0.2 d`, plus `th` | `E = T - 1.5 * w` plus `(0, 0, 0.3 d + ch)`, with `w = rotZ(S - L, 90)` (not normalised) |

`dcu` is the speaker's `CU_PB_Range` for an unobstructed angle 1 and 0 otherwise. The extra pullback therefore applies only to an unobstructed close-up.

**Legacy mode.** The shot kinds are the same but the points are first lifted, and `CU_PB_Range` is applied inside the formulas.

- Angle 1: lift both points by the speaker's pullback, step back in full 3D by 0.2 along the normalised difference, lower the target by 0.04 and add `th`, and place the eye 0.5 back along `normalize(rotZ(S' - L', 30))` plus `ch`. There is no extra pullback distance and no `0.2 * dcu` height term.
- Angles 2 and 3: take `d` from the unlifted points, then lift each point by its own pullback, and apply the angle 2 and 3 formulas above with those lifted points.
- An obstructed shot does not become a close-up in legacy mode. See the obstruction section.
- What lifts the points is described in two ways: as the pullback here, as the framing height under "Anchors" above. This page follows the framing height (Provisional).

**Orientation.** `view = normalize(T - E)`. The pitch is `atan2(view.z, horizontal length of view)` in degrees plus 90, about +X. The yaw is `atan2(-w.x, w.y)` in degrees about +Z, or 0 when `w` has no horizontal part. The orientation is the yaw turn followed by the pitch turn. The camera looks along its local -Z with +Y up.

### Which side: the 180-degree rule

A conversation keeps a cache of four entries `(speaker, listener, side)`, cleared when the conversation starts. Side is 1 (positive rotation) or 2 (negative).

- **Hit.** An entry that matches the pair, in either order, is reused. In default mode a swapped pair flips the side (1 becomes 2 and the reverse), so the camera remains on one world side of the line of action. In legacy mode the cached side is returned unchanged.
- **Miss.** The side is chosen by probing sight lines for both sides across angles 3, 2 and 1 (in default mode also the participant and midpoint probes) and counting blocked probes. Side 1 is chosen only when it has strictly fewer blocked probes; on a tie, including zero against zero, side 2 is chosen. The result fills the next free slot; when all four are taken it goes back to slot 0.

### Obstruction

Probes test whether a body or wall sits between the participants' points and the candidate eye. They ignore the two speakers and their attached head models, anything marked non-blocking or hidden, and any dynamic object whose fade value is below 0.25. A model blocks only where its actual shape is crossed, not a generic cylinder around a creature. Room geometry is tested when enabled. Which other objects (trailing party members, bystanders, placeables, open and closed doors) actually count is Unknown.

- **Default mode.** A blocked probe at the cut switches the shot to the close-up framing (`dcu` = 0, 0.5 m back). The requested angle is remembered for later hold decisions. Per-frame updates then use that fallback without further probing and without pulling the eye in. The cut-time rays run from the shot-cut origin (below) toward the candidate eye: a centre ray and two offset rays at the wide shot, one ray otherwise.
- **Legacy mode.** The requested angle stays. After framing, a single ray runs from the shot-cut origin toward the eye. Each tracked frame also casts from the target toward the eye and, if blocked, moves the eye to 0.1 m short of the hit point.

The shot-cut origin, in the legacy mode of the reference engines, is the midpoint of the two stored origins, each lifted 0.1 m, raised by `0.5 * (h1 - h2) + h1`, where `h1` is the speaker's framing height and `h2` the listener's. The 0.1 m lift is not passed to the framing formulas. Whether the default mode uses the same origin is not stated. (Provisional.)

The camera never fades a body that blocks it.

### Tracking while a line plays

A dynamic shot with a usable pair and side re-reads both participants' positions on eligible frames and recomputes `E` and `T`. The side and the obstruction response stay as decided at the cut. Placed and animated cameras use their own pose.

### Waiting for the player's reply

When an entry ends and replies exist:

- If exactly one reply is shown and the game picks it by itself, there is no wait shot.
- Otherwise the camera reuses what was prepared for the first visible reply: its angle, placed camera, height offsets and video effect. The player, or the active responder, is the speaker of that shot and the previous speaker the listener. Participant overrides can change this. By the description a camera animation never plays on this shot.

### Video effects

| Shot | `CamVidEffect` -1 | -2 | 0 and up |
| --- | --- | --- | --- |
| Dynamic (angle 1 to 3) | the active effect is cleared | cleared | cleared |
| Placed, cinematic dialogue | effect kept | effect kept | previous effect cleared, that row requested |
| Placed, computer dialogue (`ConversationType` 1) | previous effect cleared, row 0 requested | effect kept | previous effect cleared, that row requested |

Angle 5 skips the procedural cut and so does not clear the effect. When the requested row exists, its controls decide whether scan noise and colour modulation apply. How the effect looks on screen was not observed.

### Computer-terminal conversations

`ConversationType` 1 selects the computer interface in place of the letterboxed cinematic one. Its placed shots take the alternate path of the table above.

### Party members during a conversation

Starting a conversation does not move uninvolved followers into a formation. While it runs, the usual recovery of a follower that stands off the walkmesh is suppressed. Where followers stop is Unknown.

### Actor staging and equipment

Provisional.

- Two independent groups are hidden for the scene: actors' **held items** and actors' **head accessories**. An actor is entered into each group once, and only if it is a valid creature.
- At the end of the conversation the held items are put back first, then the head accessories. Each actor is looked up again at that time; a missing actor is skipped and the rest are still handled.
- Putting back means re-attaching each item to the hand or head it was taken from. A missing item is skipped, and the hidden state ends even when nothing could be re-attached.
- None of this restores a skeletal pose, a position or the camera. Ending the conversation gives held items and head accessories back as requests to attach them again (Provisional, both games).

## KotOR II

- **Camera animations at angle 4** (Provisional, `content structure`). In 25 conversations a camera model is named and nodes name a camera animation, and every such node has `CameraAngle` 4. Most of these conversations do not have the `AnimatedCut` mark. Lines after the first often carry the number of an actor's clip (1000 to 1199, or 1400 and up), for which a camera model has no clip; some of them have the flag that waits for the animation. In six conversations a line repeats the number of the flight before it. The likely reading is that angle 4 plays the node's camera animation without the mark, which a behaviour description supports, and that both kinds of number let the running flight go on. For the number of the running flight that is so (Confirmed, `original play`).
- **A number without a clip.** What the camera does on a line with the number of an actor's clip is open. A behaviour description says that such a line ends the flight. In play of a test scene, with the numbers 1005 and 1450, the flight ended and the view was empty (`original play`). The game's own scenes mostly use 1000. Some 40 lines of 14 conversations have such a number, often after a flight far longer than the line that starts it, which fits a flight that goes on (`content structure`). Those scenes were not watched in the original.
- **A camera model that is missing** (Confirmed, `content structure`). Two conversations name a camera model that is in none of the game's files. Those lines are said to get the ordinary framing of a conversation, as if no model were named (Provisional, `behaviour description`).
- **Same as KotOR I** (Provisional, `behaviour description`, high confidence in the description): the field of view of a dynamic shot and the placed camera's own, shot dispatch and its hold rules, the angle-0 sequence, anchors and the equal-anchor shift, the framing geometry, the side cache, the raycast filters with no creature fading, live tracking, and the choice of the computer interface by `ConversationType`.
- **Four differences** (Provisional, `behaviour description`):
  1. **Video effects.** On standard placed and dynamic shots alike, `CamVidEffect` -1 counts as -2. The value -2 clears the running effect, except under a condition that is not identified. Any non-negative value requests that row, on placed and dynamic shots both (in KotOR I a dynamic shot always clears). Placed shots of a computer dialogue follow the KotOR I row.
  2. **Close-up pullback.** For angle 1 the pullback gets 0.25 added when the speaker has one particular appearance, and the last positive pullback is kept across consecutive close-ups until a different kind of shot or a zero clears it.
  3. **Appearance pairs.** When a framing-override mode is enabled, four specific speaker, listener and angle combinations take fixed framing parameters (a fraction, a distance and a rotation) in place of the usual ones. What enables the mode is Unknown.
  4. **A second sequence.** A second sequence of angles runs beside the first. No visible effect of it is known.
- **Reply-wait shot, party placement, equipment hiding, obstruction by object class:** Not checked (the release at the end is the same as in KotOR I).
- **Legacy anchor** (`OldHitCheck` non-zero): Provisional. The field defaults to 0 when absent. In default mode the 0.1 m lift and the `CAMERAHOOK` position are as in KotOR I; for the height term two descriptions disagree, one giving the animation's pullback as in KotOR I, the other the creature's framing height (Unknown which). In legacy mode the stored model origin is passed directly to the framing solver, with no hook substitution. The covered humanoid body models stand at placement height, so the origin is not raised toward the head. Head height comes from the per-participant framing height.
- **Framing heights:** Provisional. The height of the creature's own height query: the main body `CAMERAHOOK`; otherwise the `HEAD_G` displacement, provided the node is at a non-zero world height and the displacement is zero or more; otherwise the fallback height; zero without a body. The pullback is not one of these heights.
- **Collision rays:** Provisional. Default mode at angle 3 casts three rays: one from the shot-cut origin and one from each participant's anchor. Legacy mode at angle 3 casts only the one from the shot-cut origin. At other angles a single ray runs from the speaker's anchor toward the eye in either mode. The shot-cut origin is built as in KotOR I.
- **Live rendered framing and the wall-corner clamp distances:** Unknown.

## Edge cases

- **Single blank reply.** The reply list is still prepared and moves the cycle, but no reply-wait shot is shown.
- **Terminal entry.** An entry that ends the conversation can still prepare an empty reply list and so step the cycle. The cycle ends with the conversation, so the extra step is not visible.
- **Equal anchors.** Two participants at the same point count as obstructed and `L` is displaced.
- **First entry with angle 5.** Nothing is framed by the node. Any view change comes from the conversation's own transition.
- **Placed camera that does not exist.** Not checked in the original. See the question below.
- **Camera animation without the dialogue flag (KotOR I).** At any angle but 4 the node's angle frames the shot as if the animation field were absent.
- **Wide hold after a pair change.** The retained pair is tracked, not the new one.
- **Pullback of 0.** A zero pullback in legacy mode does not put the shot at floor level, because the framing height is added separately.
- **Unsupported angle (KotOR I).** An unsupported dynamic angle, such as 4 with no camera animation, adds only the height offset to whatever eye position the camera already had.

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| Dynamic shots use 55 degrees; `CamFieldOfView` ignored | Provisional | Provisional | behaviour description; synthetic test (suite `dialogue_cameras`) |
| Shot dispatch: animated range 1000 to 1727, angle 5 hold, angle 6 placed, wide hold | Provisional | Provisional | behaviour description; synthetic test (suite `dialogue_cameras`) |
| Angle-0 repeating sequence, per-dialogue start, wrap, first-entry and first-reply 2 | Provisional | Provisional | behaviour description; synthetic test (suite `dialogue_cameras`, unit tests of `dialogue/cameras.rs`) |
| Anchors by `OldHitCheck`; `CAMERAHOOK` substitution; equal-anchor shift | Provisional | Provisional | behaviour description; synthetic test (suite `dialogue_cameras`) |
| Framing formulas for angles 1 to 3, default and legacy | Provisional | Provisional | behaviour description |
| Side cache of four pairs; swap inversion in default mode; tie picks side 2 | Provisional | Provisional | behaviour description |
| Obstruction response differs by mode; no creature fading; fade below 0.25 skipped | Provisional | Provisional | behaviour description |
| Legacy anchor at the stored origin plus a separate framing height | Provisional | Provisional | behaviour description |
| Single collision ray in legacy mode; three at the default wide shot | Provisional | Provisional | behaviour description |
| Reply-wait shot uses the first reply, player as speaker | Provisional | Not checked | behaviour description; synthetic test (suite `dialogue_cameras`) |
| Video-effect handling per shot kind and conversation type | Provisional | Provisional (cinematic rule differs) | behaviour description; synthetic test (suite `dialogue_cameras`) |
| Equipment hide and release order for conversations | Provisional | Provisional (the release only) | behaviour description |
| Nodes with a camera animation are all at angle 4, mostly without `AnimatedCut` | not checked | Confirmed | content structure |
| A line that names the running flight again goes on with it | Confirmed | Confirmed | original play; content structure; synthetic test (suite `dialogue_cameras`) |
| A line with the number of an actor's clip lets the flight go on | Not checked | Unknown (the sources disagree) | behaviour description; content structure; original play |
| A scripted pause holds the line, not the flight or the actors' clips | Provisional | Not checked | content structure; synthetic tests (suites `dialogue_cameras`, `dialogue_staging`) |
| Two conversations name a camera model that no file holds | not checked | Confirmed | content structure |
| Angle 4 plays the node's camera animation without `AnimatedCut` | Provisional (a behaviour description says otherwise) | Provisional | content structure; behaviour description (KotOR II); synthetic test `angle_four_plays_its_camera_animation_without_the_mark` |
| Lines whose camera model is missing get ordinary framing | not checked | Provisional | behaviour description |
| Which object classes block the camera | Unknown | Unknown | none |
| Gesture mapping, stunt clip retargeting, camera-versus-voice precedence | Unknown | Unknown | none |

## In Cotoroid

Cotoroid follows the Provisional rules above for KotOR I. It departs or chose a value in these places. The full list and the code are in [specs/presentation.md](../../../specs/presentation.md) section 8 and [ADR-0029](../../adr/0029-presentation-state.md).

- A model without a `CAMERAHOOK` in legacy mode keeps its pullback as its framing height, because the frontend does not have the head-node and fallback heights.
- The legacy rule is applied to KotOR II as well as KotOR I. KotOR II's own video-effect rule, pullback adjustments, appearance pairs and second sequence are not applied: its shots follow KotOR I's rules.
- In both games camera animations at angle 4 play without the mark, and a line with the number of an actor's clip, or of the running flight, goes on with the flight. Once a flight is over, its number begins it again, and an awaited reply at angle 4 plays its animation too (both chosen; [ADR-0029](../../adr/0029-presentation-state.md) amendments 29 and 31).
- The default-mode centre ray of angle 3, and in KotOR I the ray of the other angles, start at the framing target, not at the shot-cut origin.
- The empty reply list of a terminal entry is not built: the cycle ends with the conversation.
- Which objects block the camera is chosen: walls and closed doors through the core's sight index, living creatures through their own meshes.
- Where a placed camera is missing, Cotoroid frames the shot as angle 2.

## Open questions

- (KotOR I) Where does the camera start for a first shot with an unsupported dynamic angle?
- (KotOR I) Which object classes block the dynamic camera: trailing party members, bystanders, placeables, open doors, closed doors?
- (KotOR I) How is a live legacy-mode shot framed on screen, and where is the wall-corner clamp?
- (KotOR I) Where do followers stop when a conversation starts?
- (KotOR I) What does the game do for an angle 6 whose `CameraID` has no placed camera?
- (KotOR I) What are the full rules for dialogue gestures, stunt clip retargeting, root ownership and the order in which camera, voice, delay, text and gesture completion end a node?
- (KotOR I) What does the on-screen video effect look like, and does a skipped or interrupted line restore actor poses?
- (Both games) Seen in the original: does angle 4 play a camera animation where the conversation has no `AnimatedCut` mark?
- (Both games) What does a line do that names a flight which is already over: hold its last frame, or begin it again?
- (KotOR II) In the game's own scenes, what does the camera do on a line whose camera animation is 1000: does the flight go on, stand still or end?
- (KotOR II) What is shown when the camera model a conversation names does not exist?
- (KotOR II) Do the flight and the actors' clips go on while a script pauses the conversation?
- (KotOR II) What enables the appearance-pair framing, and does the second angle sequence ever change a shot?
- (KotOR II) When does `CamVidEffect` -2 leave the running effect in place?
- (KotOR II) In default mode, is an anchor without a `CAMERAHOOK` raised by the pullback or by the framing height?
- (KotOR II) Which object classes block the camera, and what are the live legacy framing and corner clamp?
- (KotOR II) Does the equipment-hiding step of a conversation behave as in KotOR I?
