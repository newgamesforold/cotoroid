<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Presentation state (ADR-0029; audio amended by ADR-0032)

What scripts set for the player to see and hear, which the core owns, times and hashes, and a frontend draws. The code is `crates/cotoroid-core/src/presentation.rs` and `script/presentation_routines.rs`; section 4 describes the original v10 wire additions, with audio amended by ADR-0032. Choices without original-engine evidence are provisional; the audio evidence still needed is listed in section 9. Nothing here names a module, area, tag or resref of the game.

## 1. References

| Question | reone | KotOR.js | xoreos | Cotoroid |
|---|---|---|---|---|
| `SetGlobalFadeOut/In(wait, length, r, g, b)` | declared, not implemented | overlay `FadeOut(duration, r, g, b, wait)`; opacity eased in-out quad; a fade in starts at full opacity at the call | none | start tick, end tick, two opacities; linear in ticks; In from full, Out from the current opacity |
| `HoldWorldFadeInForDialog` | none | a global flag; a request to hold the fade in at the start of a module until a dialog starts | none | nothing: the routine does not exist in K1, so it is a no-op counted `ignored_hold_world_fade_in` (ADR-0029 amendment 16); nothing of it is saved or sent (amendment 24) |
| `SetAreaUnescapable` / `GetAreaUnescapable` | stored on the area, never read | stored on the area; read by the map (return button) and the party screen only | none | the module's flag, starting from the ARE `Unescapable` field; gates no transition |
| `SetCameraFacing` | declared, not implemented | sets the camera's yaw at once | none | an absolute order with a serial |
| `SetCameraMode` | not implemented | no action | none | stored for a party member, modes 0 to 2 |
| Music and ambient routines | not implemented | take the area; drive the audio engine | none | take the area; switches and tracks in the view |
| `PlaySound(name)` | none | the name is a sound object's tag | none | WAV resref at the calling entity (ADR-0032) |
| `CutsceneAttack` | none | an attack with a fixed animation row, result and damage; the row is `animations.2da` `rows[n].name` | none | no dice; the row's `name` is the clip (ADR-0029 amendment 2); one hit at the `hit` event |
| `PlayRumblePattern` | not implemented | starts a camera shake, returns TRUE | none | event; TRUE |

## 2. Data

| Source | Field | Meaning | Read from |
|---|---|---|---|
| ARE | `Unescapable` (byte) | the area's starting flag | root of the ARE |
| script constants | `CAMERA_MODE_CHASE_CAMERA`, `CAMERA_MODE_STIFF_CHASE_CAMERA` | the valid modes | `nwscript.nss` (fallbacks 0 and 2) |
| script constants | `ATTACK_RESULT_*`, `DAMAGE_TYPE_UNIVERSAL` | the results that hit; the damage type | `nwscript.nss` (fallbacks 1 to 4, 8) |
| the attacker's model | animation length and `hit` event | when a scripted hit lands | MDL (ADR-0012 amendment 1) |

ADR-0032 supersedes the original audio scope: GIT `AreaProperties` music and ambient defaults are read and resolved through the 2DAs; UTS settings supply sound-object playback metadata. Script switches and track/volume changes override those defaults.

## 3. Rules

| Question | Rule | Evidence |
|---|---|---|
| Seconds to ticks | `DelayCommand`'s rule: seconds * 60, half to even; negative and non-finite are 0 | ADR-0006 |
| Colour | each component clamped to 0..1, in thousandths, half to even; NaN is 0 | choice |
| Fade out | from the current opacity to 1000; at `from` until `start = call + wait` | provisional |
| Fade in | from 1000 to 0; at 1000 until `start` | documented default; provisional |
| Opacity at a tick | `from + (to - from) * (tick - start) / (end - start)` truncating; `from` before `start`, `to` from `end` | choice |
| Phases | `Clear` (no fade, or a finished fade in), `Waiting`, `Ramping`, `Held` (a finished fade out) | choice |
| A conversation line's fade | an entry or reply with `FadeType` 1 to 4 starts one (ADR-0029 amendment 10); an **entry** with `FadeType` 0 or none, blank or not, clears a line fade out in force at once (counted `line_fade_lifted`); a reply with `FadeType` 0 does not; a script's fade is never cleared (amendment 16) | provisional |
| Input | a fade locks nothing | provisional |
| Module change | the fade travels; the rest is the module's. A covered screen is faded in by the core: 60 ticks from the first tick after the arrival, unless the new module asks for a fade (`HoldWorldFadeInForDialog` holds nothing) | provisional |
| Content start | the screen is clear | provisional |
| Unescapable | a flag; no transition, door, trigger or `StartNewModule` is refused for it | provisional |
| Camera facing | script degrees (0 east, 90 north) as `SetFacing`; absolute; a non-finite value is ignored | provisional |
| Camera mode | party members only; `CAMERA_MODE_*` 0..=2 | provisional |
| Music / ambient | the argument must be the area; any other object is ignored and counted | provisional |
| Sound objects | sound-object routines require a sound entity; `PlaySound` resolves a WAV resref at its caller | ADR-0032 |
| Movies | events; `IsMoviePlaying` is FALSE; the queue empties when played; at most 64 queued | provisional |
| `CutsceneAttack` | creature to creature, living attacker; hits for the three hit results with damage above 0 | provisional |
| Hit tick | the model's `hit` event for the animation, else 90 ticks after the call | provisional (the round's default) |
| Animation argument | a row of `animations.2da`; its lowercase `name` is the clip, resolved on the attacker's model (the clip, else `default`, else none); an out-of-range row, an empty name or a clip the model lacks plays nothing, is counted (`cutscene_animation_*`), and the hit lands at the default tick with no reaction | provisional |
| Scripted hit | universal damage through `apply_damage`; dropped (counted) if the target is gone or dead | provisional |

## 4. Protocol (v10 additions)

`WorldSnapshot::presentation: PresentationView` (`fade: FadeView`, `unescapable`, `return_button`, `camera: CameraView`, `music: MusicView`, `ambient: AmbientView`, `sounds`, `lightsabers`, `video_effect`); `FadeDirection`, `FadePhase`, `SoundSwitch`; `CoreEvent::Presentation { tick, change: PresentationChange }` with `MusicCue`, `AmbientCue` and `SoundCue`; `CoreEvent::CutsceneAttack`; `DamageCause::Cutscene`.

## 5. Routines

| Routine | K1CP call sites | Behaviour |
|---|---:|---|
| `SetGlobalFadeOut`, `SetGlobalFadeIn` | 539, 460 | decision 1 |
| `HoldWorldFadeInForDialog` | 36 | no-op, counted `ignored_hold_world_fade_in` |
| `SetAreaUnescapable`, `GetAreaUnescapable` | 29, 1 | the flag |
| `SetReturnStrref` | in the opening | records the return button |
| `SetCameraFacing`, `SetCameraMode` | 0, 0 | an order |
| `MusicBackgroundPlay/Stop/SetDelay/ChangeDay/ChangeNight`, `MusicBattlePlay/Stop/Change`, `SetMusicVolume` | 16, 27, .., 5, 5, 16, 8, .., 1 | switches and tracks |
| `AmbientSoundPlay/Stop/ChangeDay/ChangeNight/SetDayVolume/SetNightVolume` | 2, 3, .. | switches and tracks |
| `SoundObjectPlay/Stop/SetVolume/FadeAndStop`, `PlaySound` | 186, 52, 6, 28, 196 | sound objects; a named cue |
| `PlayRumblePattern`, `StopRumblePattern` | 26, 0 | event; TRUE |
| `PlayMovie`, `QueueMovie`, `PlayMovieQueue`, `IsMoviePlaying` | 55, 1, 1, 0 | events; FALSE |
| `EnableVideoEffect`, `DisableVideoEffect`, `ShowTutorialWindow`, `BarkString`, `SetLightsaberPowered` | 1, 2, 4, 2, 44 | state and events |
| `DisplayMessageBox`, `DisplayDatapad` (KotOR II) | none | a popup at each call, drawn by the tutorial window; the game is held while it shows (ADR-0029 amendment 28) |
| `EnableRendering` (KotOR II) | none | whether the object is drawn; its own state, saved and carried with the party |
| `SoundObjectSetPosition` | 0 | the sound object, and what it is playing, stand at the point as given |
| `UnlockAllSongs` (KotOR II) | none | no-op, counted `UnlockAllSongs` in the routine defaults |
| `CutsceneAttack` | 60 (48 pass a constant row, 12 a computed value; `ncs args --routine CutsceneAttack --values 2`) | decision 7; ADR-0029 amendment 2 |

## 6. Tools

`module run ... --presentation-trace` prints one line per presentation event and scripted attack (ticks, ids and numbers; names of movies and sounds are resrefs); the counters (`fade_out`, `fade_in`, `entry_fade_in`, `unescapable_set`, `music_*`, `sound_*`, `rumble_*`, `cutscene_*`, `ignored_*`) and the state at the end print whenever a script made any presentation call. The headless Godot smoke prints `presentation: ...` before the hash.

## 7. Tests

`crates/cotoroid-core/tests/presentation.rs` (26 tests) and `presentation_props.rs` (one proptest: random presentation scripts never panic, keep the fade within bounds and replay to the same hash), on the synthetic module; `crates/cotoroid-godot/tests/presentation_adapters.rs` (2) and the unit tests of `cotoroid-frontend/src/presentation.rs`; protocol round trips (`v10_presentation_types_json_round_trip`).

## 8. Conversation and flyby cameras (ADR-0029 amendment 1, protocol v11)

What the camera does while the core says content owns it (`ControlView::camera` is `Content`: a conversation other than a bark is in progress). The core emits one `DialogueCamera { shot }` per entered entry (ADR-0018 decision 9); this section says how a frontend draws it, and the one thing the core times itself. Code: `crates/cotoroid-core/src/dialogue/cameras.rs` (timing and the static camera view), `crates/cotoroid-frontend/src/camera.rs` (placement, engine-free), `crates/cotoroid-godot/src/world/camera_api.rs` and `frontends/godot/scripts/content_camera.gd` (the Godot side). Choices without original-engine evidence are provisional.

### 8.1 References

| Question | reone (`9417f636`) | KotOR.js (`002dfe03`) | xoreos | Cotoroid |
|---|---|---|---|---|
| What `CameraAngle` means | not read; a random variant per entry | the enum `DLGCameraAngle`: 0 random, 1 speaker, 2 speaker behind the player, 3 speaker and player side, 4 animated, 5 focus on the player, 6 placeable (static) camera | none | KotOR.js's meaning, with reone's geometry (8.3) |
| A conversation with a camera model | the entry plays `cut%03dw`, number `CameraAnimation - 1200 + 1`, on the model's `camerahook`; field of view `CamFieldOfView`, else 55 | the same name (`CUT%03dW`); an angle-4 entry (or any entry with a camera model and an animation) plays it | none | animated shot (8.2) |
| Length of an entry with a camera animation | `waitAnimFinish` (`WaitFlags` bit 1) and the clip exists: the clip's length, before the delay and the voice-over | an entry whose angle is 4 ends when its camera animation does; the voice-over and the fade are not waited for | none | the clip's length |
| Static cameras | `StaticCamera`: position plus `Height` up, orientation times a turn of `Pitch` degrees about X; never used in conversations | `ModuleCamera`: `FieldOfView`, `Height`, `Pitch`, `Orientation`, `Position`; used for angle 6, by `CameraID` | none | static shot (8.4) |
| The dialogue camera | five variants around speaker and listener (close or far on either, and both); line of sight clips the eye to the walls | speaker, over the shoulder, two-shot and listener shots with collision fallbacks | none | close-up, speaker-far and wide shots, a cached side per pair, a cut to the close-up when the view is blocked (8.3) |
| After the line | the listener variants (`_entryEnded`) | the player-focus camera when the replies are shown | none | the first reply's camera with the player as speaker (8.3) |
| Letterbox | two black frames on the dialogue screen; the line in them | none (a menu overlay) | none | two black bars |

### 8.2 Camera animations (the opening's flyby)

The directive names the conversation's `CameraModel` and the entry's `CameraAnimation`. The model is a normal MDL converted by `assets build` with the module (`assets build --module` adds the camera models of the module's conversations): a root dummy node, a `camerahook` node and one animation `cut001w`.. per shot, each animating the hook's position and orientation. The frontend puts the model at the area's origin (the animation is in area space), seeks its clip `cut%03dw` to the core's time and puts the camera at the hook (reone `AnimatedCamera::setModel` attaches the camera to the hook).

- **Which clip.** `cut` plus the number `CameraAnimation - 1200 + 1` in three digits, plus `w` (`camera_animation_name`, `camera_clip_name`). An id below 1200 or from 1400 on names none: the camera goes on with the clip in force, from where it is (the core gives that clip's id again and keeps its time), or the model stands at rest when there is none (ADR-0029 amendment 29). The id of the clip that is running goes on with it as well, until it is over; then the id begins it again (amendment 31).
- **When.** At angle 4, on the reply wait as well. In a conversation marked `AnimatedCut` also at every other angle, but not on the reply wait (amendments 12, 29 and 31). A script's pause of the conversation does not stop the flight (ADR-0018 amendment 53).
- **Time.** `(render tick - the directive's tick) / 60` seconds, clamped to the clip's length: the core's tick plus the render interpolation, never a Godot playback clock.
- **Orientation.** The hook is a camera in the OpenGL convention in the game's axes (looks down local -Z, +Y up). The converter maps game axes to glTF as `(x, y, z) -> (x, z, -y)`, so a node's rotation is conjugated by that map; the camera's basis in the frontend is the hook's basis times the map's matrix (`content_camera.gd`, `KOTOR_TO_GLTF`). The first shot of the K1CP opening frames the player upright and centred with it.
- **Field of view.** `CameraShot::field_of_view_millideg` (never the entry's `CamFieldOfView`: the original overwrites it at load, ADR-0029 amendment 8), so 55 degrees for a dynamic or animated shot; vertical.
- **Missing model or clip.** The dialogue camera takes over (8.3), counted by the scene (`fallback`).

### 8.3 Dynamic shots (ADR-0029 amendments 11, 12 and 17)

The original's rules, from a behaviour description (reone's `DialogCamera` was used before 2026-11-30). Game axes below: metres, +Z up; the frontend converts game `(x, y, z)` to its own `(x, z, -y)`, and a turn about game +Z is a right-handed turn about frontend +Y (`dialog_camera.rs`).

**Which shot.** An animated cut and a placed camera (angle 6) are 8.2 and 8.4. Otherwise the effective angle is `CameraShot::cycled_angle`, else the authored `CameraAngle`. The core gives `cycled_angle` to a dynamic node authored 0 from the conversation's shot cycle: a 19-entry table `[1,3,1,3,2,2,1,3,1,2,1,2,1,3,2,3,1,1,1]` with a cursor, step and direction seeded from the DLG resref (`h = sum((10^i + 1) * byte_i) mod 2^32`, cursor `h % 19`, step `h % 5 + 1`, direction `h & 1`); every presented entry and every prepared reply list reads the table and moves the cursor one step with a single wrap (past 18 to 0, below 0 to 18), whatever the node's angle (placed and animated shots too), and the first entry and the first reply list take 2. A reply list is prepared at the reply wait and also when the core takes a single blank reply itself (no shot is shown then); picking a reply takes no slot. A camera animation plays only in a dialogue marked `AnimatedCut` and never on the reply-wait shot; otherwise the node's own angle frames it ). Angle 5 holds the camera where it is; a second 3 in a row keeps the running shot; 1, 2 and 3 are framed below; any other angle aims at the speaker from where the camera is (raised once by `CamHeightOffset`). An animated cut whose model is not in the cache, and an angle 6 without that camera, are framed as 2.

**Reply wait.** When the player's reply is awaited the core cuts to the first offered reply's camera (`reply_wait`); the player is that shot's speaker S and the previous speaker its listener L. No cut when the core takes a single blank reply itself, though that reply list still moves the cycle. A terminal entry that ends the conversation prepares no list that can be seen: the empty-list slot of the behaviour description is not built, the cycle ending with the conversation.

**Anchors.** S and L are the participants' `camerahook` nodes; a model without one gives its root raised `0.1 m + CU_PB_Range` (`speaker_pullback_mm`, `listener_pullback_mm`: `dialoganimations.2da` `cu_pb_range` of the node animation, `Animation - 10000`). A legacy dialogue (`OldHitCheck`, `old_hit_check`) anchors each participant at its stored model origin, with no hook and no 0.1 m lift, and adds that participant's framing height inside the formulas (ADR-0029 amendment 19): the height of its `camerahook` above the origin, which replaces the animation pullback there. A participant without a hook keeps the pullback as its height (provisional: the description's head-height and fallback heights are not known to the frontend). KotOR I evidence only (medium confidence); KotOR II uses the same rule until it has its own. Two equal anchors count as obstructed and L moves by (1.5, 1.5, 0.1).

**Framing.** `normalize(v)` is (1, 0, 0) under 1e-6; `rotZ(v, a)` turns about +Z; side 2 negates every angle; `ch`, `th` are `CamHeightOffset`, `TarHeightOffset`; `d = |L - S|`.

| Shot | Target T | Eye E |
|---|---|---|
| close-up (angle 1, or obstructed) | `S - 0.2 normalize(horizontal S - L)`, down 0.04, plus `th - 0.2 dcu` | `T - (dcu + 0.5) w + (0, 0, ch + 0.2 dcu)`, `w = normalize(rotZ(S - L, 30))`, `dcu` = the speaker's pullback for an unobstructed angle 1, else 0 |
| speaker far (2) | `L' + 0.3 (S' - L') + th`, with `S'` lowered `0.1 d`, `L'` lowered `0.05 d` | `T - (0.8 w + 0.15 normalize(w)) + ch`, `w = rotZ(S' - L', 30)` |
| wide (3) | `L + 0.5 (S - L) - 0.2 d + th` | `T - 1.5 w + 0.3 d + ch`, `w = rotZ(S - L, 90)` |

Legacy dialogues use the B variants of the description (the close-up steps back in 3D and is not used for obstruction). The view's yaw is the heading of `w` and its pitch points at T; the field of view is 55 degrees.

**Side.** A four-pair cache of (speaker, listener, side) per conversation, filled round-robin. The same pair keeps its side; a swapped pair takes the other (default mode only), so the camera stays on one side of the line between them. A new pair probes sides 1 and 2 over angles 3, 2 and 1 (rays target-to-eye, and for 3 also each anchor to the eye) and takes side 1 only with fewer blocked rays, else 2.

**Obstruction.** At the cut the shot's rays are tested; a blocked ray makes the shot the close-up (default mode), or in a legacy dialogue pulls the eye in every frame to 0.1 m short of the first hit. Walls and closed doors block through the core's sight index (`World::segment_blocked`, a presentation read). Living creatures and the player other than S and L block by their own models: a ray must enter the model's bounding sphere and then cross one of its triangles, skinned meshes posed from the skeleton as they stand (`sight_bodies.rs`; the model is its visible meshes that cast a shadow). Which objects block in the original is unknown, so the choice of objects is provisional. Objects faded below 0.25 alpha are transparent to the rays in the original; no living creature is drawn faded here. Nothing is faded: the original never fades a body for the camera.

**Pullback range (ADR-0029 am. 18).** An entry with no `Animation` takes `Talk_Normal`'s `CU_PB_Range` (0), and any `CU_PB_Range` of absolute value 0.001 or less is exactly 0. **Rays.** Default mode casts three rays at the wide shot (target, speaker, listener to the eye). Legacy mode casts one, from the midpoint of the two stored origins lifted 0.1 m, raised by `0.5 (h1 - h2) + h1` (`legacy_ray_origin`; h1, h2 the speaker's and listener's framing heights). The default-mode centre ray still starts at the framing target; the description's origin is not applied there. KotOR I evidence only.

**Tracking.** Every frame E and T are recomputed from the live anchors; side and obstruction stay as decided at the cut.

**Video effect.** A dynamic shot shows none; a placed shot shows its row, and `-1` and `-2` keep the effect in force (the standard presentation). In a computer conversation (`ConversationType` 1) a placed shot maps `-1` to row 0 (clears the effect and asks for it), `-2` keeps the effect and a value of 0 or more asks for that row (ADR-0029 amendment 17). An absent field is none. An effect a script enabled (`EnableVideoEffect`) follows the same cuts: a dynamic shot or a placed shot with a row of its own clears it, before the entry's script runs, and any other shot keeps it; it ends with the conversation (the end is provisional; ADR-0029 amendment 20).

### 8.4 Static cameras

`ModuleView::cameras` lists the GIT `CameraList` entries that have a `CameraID`, in list order, in fixed point. A directive with `CameraAngle` 6 whose `CameraID` is in the list is a static shot (the core already resolves the entity into `CameraShot::static_camera`). The pose (reone `StaticCamera::loadTransformFromGIT`, ported):

- **Eye** = `Position` raised by `Height` metres.
- **Orientation** = the quaternion (file order `w, x, y, z`; in the opening's data only `w` and `z` are non-zero, a turn about the up axis) times a turn of `Pitch` degrees about its own X axis.
- **View.** Looks down its local -Z with +Y up, so `Pitch` 90 looks level, below 90 down and above 90 up, and the identity quaternion looks along +Y (north).
- **Field of view.** `FieldOfView` degrees (40 to 75 in the opening's cameras), vertical; 55 when the file has none.

An angle-6 entry whose camera does not exist is a speaker shot.

### 8.5 Letterbox and the panel

While a **cinematic** conversation is in progress and content owns the camera, two black bars cover the top and the bottom 12 % of the screen each; a computer conversation and a bark have none. The bars slide in from the edges over 0.5 s (eased) and slide back out the same way when the conversation ends (Cotoroid's own presentation choice); the slide is frontend wall-clock presentation and the core's `content_letterbox` stays the only switch. The dialogue panel is shown only when the node has something to say: the entry's text resolves to more than white space, or an offered reply's does (`panel_wanted`). The four silent flyby shots of the opening have text references whose strings are white space, and Trask's first node has no text at all: neither shows a panel, and the empty single reply they offer is taken by the core at the line's end. The debug dots of entities without a model are hidden while a content camera is in force.

### 8.6 Timing (the core)

An entry whose conversation has a camera model, whose `WaitFlags` has bit 1 and whose `CameraAnimation` names a clip of that model lasts the clip's length: `NodeTiming::CameraAnimation`, `scaled_ticks(length, 1000)` (`round_half_even(seconds * 60)`, at least 1), ahead of the voice-over, `Delay` and the text rule. The lengths come from the camera model's MDL, read with the module (`DialogueContent::model_animations`). Anything missing falls through to ADR-0018 decision 5. In the K1CP opening the four flyby entries last 298, 232, 292 and 248 ticks.

### 8.7 Protocol (v11 additions)

`ModuleView::cameras` (`StaticCameraView`: `entity`, `camera_id`, `position`, `height_mm`, `pitch_millideg`, `field_of_view_millideg`, `orientation_micro`), `CameraShot::field_of_view_millideg`, `NodeTiming::CameraAnimation`. All additive with `serde(default)` where a stored value could lack them; `PROTOCOL_VERSION` 11.

### 8.8 Tests

`crates/cotoroid-core/tests/dialogue_cameras.rs` (the timing rule and every way to miss it, precedence over a voice-over and a delay, the line really ends at the animation's length, the field of view, the module view's cameras, determinism), the unit tests of `dialogue/cameras.rs` (clip names, fixed-point conversion, bad fields), of `cotoroid-frontend/src/camera.rs` and `stepper/camera_track.rs` (the shot table, the awaited-reply turn, static poses at pitch 0, 90 and 180 and a quarter turn, speaker poses, coincident and non-finite inputs, `panel_wanted`), the protocol round trip, and the Godot smoke `frontends/godot/smoke/content_camera.tscn` (headless: the camera is where the directive puts it in every frame of the opening, animated shots move it, the headless hash equals the CLI's; windowed with `--shot=T:<png>`: screenshots written to a folder of your choice).

## 9. Audio evidence and remaining probes

[ADR-0032](../docs/adr/0032-audio-playback.md) defines playback, lazy conversion/cache, area defaults, frontend sound-object scheduling, automatic battle music and logical save restoration. Its implementation and synthetic playback checks establish that audio can play; original-game fidelity still needs probes in the original game; the evidence needed is listed below.

| Evidence needed | Status |
|---|---|
| Pause, natural voice tails, caller placement, script overrides, looping and battle triggers | provisional |
| Listener location/orientation, attenuation and random placement; UTS variation units and bounds | provisional |
| Music transitions, cursor resumption, delays, voice priority and ducking | provisional |
| Measured audible speech versus mouth timing, device latency and natural drain | provisional; visual pose comparison is also open |
| Header-derived duration, conversation pause and camera-versus-voice timing | provisional |
| Loose streamsounds versus BIF precedence | provisional ([resource probe P-WAVDUP](resources.md)); ADR-0032 records the absence of cross-stream-folder collisions in the surveyed profiles |

Timing measurements must distinguish the core's logical line duration, the decoded audio duration, the frontend playback clock and the sound actually presented with the rendered mouth. Matching parsed durations, a nonzero bus capture or a moving mouth alone does not establish perceptual alignment. Record the playback device, build and recording timing uncertainty with private evidence; do not infer a universal offset or stretch rule from one line or device.

## 9a. The Godot animation driver

Presentation only: no protocol, converter, cache, save or core change, and core replay hashes do not move. The core still owns when anything starts, how long it holds an entity and where it faces; the adapter decides which loop plays, at what rate, from which phase and over what blend. The original's clocks, gaits and layering are unknown, so these are designs for feel, not copies.

| Item | Rule | Where | Provisional |
|---|---|---|---|
| A1 blends | Every change of clip crossfades over the incoming clip's MDL transition time (`extras.kotor.transition` of the cached GLB); zero is a cut. Out of a walk or run the blend is at most 0.25 s and the stride holds the pose it was in: the body stands still at once, while the standing clip of most people blends over 1 s, in which the feet went on over the ground (ADR-0015 amendment 39). Cues still seek to the core's elapsed time every frame. Staged actors blend between stunt clips; entering and leaving staging cut (a stunt clip is in area space with the node at the origin, an ordinary clip in the entity's space, so a crossfade across staging drags the actor). When content gives the camera back, or the leader changes, the orbit camera cuts to behind the leader, low; a staged actor enters area space only when a stunt clip drives it. | `module.gd` `_drive_player`, `_drive_staged`, `_blend_into` | A clip without the extra (an older cache) blends over 0.15 s, the former flat rest blend. A blend is capped at 2 s. |
| A2 stride | A walk or run loop plays at `measured ground speed / the clip's natural ground speed` (horizontal distance per tick between the two latest snapshots, smoothed with weight 0.5, clamped to 0.1..3; a tick without ground covered counts as 0). The natural speed is the entity's own: `creaturespeed.2da` `walkrate` or `runrate` of the row its appearance's `moverate` names (the clips match it within about 3%), read once when the module opens into `GaitSpeeds` and looked up by the appearance of `World::sheet`. An entity with no sheet, appearance row or rate falls back to the core's gait speed (the earlier reference, which leaves the run about a fifth too fast). A gait with no ground covered for 6 ticks (held against a blocker) plays the resting idle. | `gait_speeds.rs`, `stepper/stride.rs`, `entity_animation_state_at` | A creature template's own movement-rate override is not read (a known limit); the measured ground speed carries haste and slow. The fallback uses the core's provisional constants (`PLAYER_SPEED_MM_PER_TICK`, `PLAYER_WALK_MM_PER_TICK`). 6 ticks and 0.5 are choices. |
| A3 hold | While the clock is held every body and head loop pauses and resumes from the held phase; cues keep their own hold. The mouth stays on the audio clock (`mouth_sync.gd` advances its player itself). | `EntityAnimationState::is_held`, `module.gd` | none |
| A4 idle phase | A creature's resting loop starts at a fraction of its length taken from a SplitMix64 hash of its entity id. No RNG state. | `idle_phase_offset` | The spread (uniform over the loop) is a choice. |
| A5 gait switch | A switch between two walk or run loops seeks the new clip to the old one's normalised phase. | `module.gd` `_drive_player` | none |
| A6 stale loops | A looping cue with no duration (`ticks: None`) is dropped when the entity starts to move (a cue older than the move; **not** the forceful-talk loop `tlkforce` of a living creature out of combat, which goes on under the gait and is not restarted by a request for it, ADR-0034 amendment 7), when a steer, interaction, attack or cast of the entity ends with `ClearAllActions`, and when a new cue replaces it. | `stepper/stride.rs` | A `ClearAllActions` on an entity that had none of those running has no event, so its loop stays until the next cue, move or node. Closing that needs an `AnimationStopped` event (a protocol change). |
| A7 conversation | (a) The speaker talks while its line is spoken and keeps its talking layer while a reply is awaited. (b) The node's listener listens, as the owner and the player do. (c) The drawn yaw of a participant turns toward the core's by the turn law of A9 (this replaced an earlier 0.3 s exponential ease). The core still turns instantly. | `stepper/conversation_pose.rs`, `module.gd` `_drawn_yaw` | Staged actors keep the staging pose. |
| A8 weapons | The held weapons of the participants of a non-bark conversation are hidden and shown again when it ends, **only when the conversation file sets its held-item option** (`UnequipItems`). Head gear follows its own option (`UnequipHItem`, `entity_head_gear_hidden`) and the two do not stand in for each other (protocol v22). A bark never enters the conversation context, so it is not affected. The items in both hands are also hidden while the body plays a clip whose `animations.2da` row sets `hideequippeditems`, until a clip that does not starts (both games, ADR-0033 amendment 5). | `entity_weapons_hidden`, `entity_head_gear_hidden`, `held_item_clips.rs`, `module.gd` `_update_entity_weapons`, `_note_hands_clip` | Outside conversations the player's standard pistol is in hand outside combat and through the attack (a behaviour description, medium, pistol and player only): this matches the default of always shown, so nothing changes; other weapons and other creatures stay unknown. |
| A9 turning | The drawn body of every creature turns toward the core's facing at the original rate and never snaps. Each frame, with `d` the dot product of the drawn and the target planar direction, the step is at most `delta_ms * 0.004 * clamp(3 * (1 - d), 0.55, 1)` radians (the unclamped value doubled while running), or onto the target when that is nearer: about 0.93 s for 180 degrees, 0.89 s running. The core keeps its instant facing and the entity moves at once. Snaps instead: spawn, load, module entry, a teleport (a snapshot move of more than 1 m plus 12 m/s of frame time between two frames), a staged actor and the frame its staging releases it. Frozen while the clock is held. | `stepper/turning.rs`, `world/turning_api.rs`, `module.gd` `_drawn_yaw`, `_pose_entity` | The snap rule and the teleport threshold are choices; the law comes from a behaviour description, at medium confidence. |
| A10 turn clips | A living creature or the player that stands still (no gait loop, no cue) and has more than 15 degrees left to turn plays `turnleft` (counter-clockwise) or `turnright` on body and head until the drawn body arrives, then its idle. 73 of the 76 humanoid body models have both clips (1.0 s); no non-humanoid body has one. A model without the clip keeps its idle. | `Stepper::entity_turn_clip_allowed`, `module.gd` `_turn_clip_side`, `_with_turn_clip` | Clip names, the side convention, one play at natural rate for the length of the turn, and no clip for non-humanoids. |
| A11 stride per appearance | A walk or run loop plays at `measured ground speed * clip length / appearance.2da walkdist` (or `rundist`), read as the ground distance of one clip cycle (the measured ground distance per clip), bounded to 0.1..4; a missing or non-positive cell keeps the A2 rate. A2's stall and A5's phase carry-over stand. The head plays `pause1` during a gait, so the head never has to follow the body's phase. | `gait_speeds.rs` `CycleDistances`, `stepper/stride.rs` `entity_stride_cycle`, `module.gd` `_stride_rate`, `_gait_rate` | The bounds; the head's idle during a gait. |
| A12 slope tilt | A non-humanoid creature (`modeltype` S or L) leans onto the walkmesh face under it: the target is the shortest rotation from +Y onto the face normal, the shown tilt is the spherical halfway point between the previous target and the new one, the new target (not the output) is kept, and the node is posed as tilt times heading. Humanoids stay upright. | `stepper/turning.rs` `entity_ground_normal_m`, `tilt_target`, `tilt_blend`, `module.gd` `_tilt_for`, `_tilt_step` | Humanoids upright is our design. |
| C1 camera collision | Room meshes and closed doors pull the orbit camera in toward its target: five rays (centre and four at 0.2 m) from the target to the wanted position; the camera sits 0.2 m short of the nearest hit, at least 0.4 m from the target, pulled in at once and eased back out over 0.3 s. The wanted distance is unchanged. Open doors are switched off on their own physics layer (layer 21; rooms are layer 20, no mask, nothing else collides). The content camera is unaffected. | `module.gd` `_camera_clearance`, `_add_camera_collision`; `entity_open` | The original's camera also pulls in against walls; its numbers and easing are unverified. |

**A9 to A12** are presentation only like the rest of this section.

**A7 (d), the body holds (ADR-0029 amendment 25).** A participant whose head covers the partner (`head_turn.gd` `covers`) keeps its drawn facing while the partner is within 40 degrees of it and otherwise turns only enough to leave the partner 5 degrees inside that range; the turn clip follows that aim. A body whose head cannot follow or is locked turns fully (A9). Injured talk and listen variants are not built: no threshold is known.

**Unnamed attack (ADR-0029 amendment 25).** A scripted attack whose animation row has no name plays the attacker's idle (`cutscene_animation_idle_fallback`); the hit lands at the default tick.

**Reticle and cleanup (ADR-0029 amendment 25).** The ring over a mesh-less object is 64 px up to 5 units, linear to 16 px (placeable, door) or 32 px (creature) at 30 units. A bolt is removed 180 ticks after its launch at the latest.

**Godot facts the driver relies on** (spiked on 4.7.2). The glTF importer exposes no animation `extras` (not on the `Animation` resource and not on `GLTFAnimation`), but `GLTFState.get_json()` keeps the document, so `_read_transitions` reads `animations[i].extras.kotor.transition` when a model is loaded and stores it as `Animation` metadata `kotor_transition`. A crossfade started with `play(clip, blend)` survives a `seek(t, true)` every frame: the outgoing clip keeps advancing and its weight decays. `play()` of the clip already playing does not restart it; `pause()` then `play()` resumes; `current_animation` is empty while paused (use `assigned_animation`). The importer drops tracks that never change, so a clip with no keyed track for a node blends that node toward its rest pose.

**Tests.** Rust: `gait_speeds.rs` (matching a `moverate` by row number, `2daname` or label; rows that cannot move; an empty table) and `stepper/stride.rs` (the per-entity stride reference and its fallbacks, idle phase spread and stability, stride ratio at, above and below the nominal speed and its clamps, the stall to idle and the recovery, gait change and held ticks, open loops dropped on movement, kept when they should be, replaced by a new cue, dropped by each cleared-actions event, the phase offset only for creatures), `stepper/conversation_pose.rs` (talk, listen while awaiting, the listener, a door, the ease and weapon flags through a conversation, a bark), and `stepper.rs` (`a_held_clock_marks_every_loop_as_held_and_a_release_clears_it`). Godot smoke `frontends/godot/smoke/module_animations.tscn`, asserted in `godot_smoke.rs`: the transition time reaches the clips and the blend, idle phases differ, a held clock freezes the loops and a release resumes them, a steered run is a locomotion loop at about the nominal rate. Further tests: `stepper/turning.rs`, the `gait_speeds.rs` and `stepper/stride.rs` cycle-distance tests and the Godot smoke `module_turning.tscn` (`godot_headless_module_script_turns_at_the_original_rate_and_snaps_on_a_teleport`: the turn time, the turn clip, the teleport snap, the held clock, the stride rate from `walkdist`, the tilt). Not observable headlessly and left for a windowed run: the look of the blends, the turns, the stride, the lean, the hidden weapons, the stunt blends.

**One set of clips a model (2026-12-24).** A model's clips are shared by every creature that shows it (`scripts/clip_share.gd`); they are completed once, where the model is read, on a worker thread. Godot keeps the loop mode on the clip, so a shared clip is never changed: a player that wants the other loop mode plays the clip's twin, a copy made once per clip and put under the same name in that player's library `turned`. Code that looks a clip up by the model's name (emitters, mesh effects, footsteps, detonations, pose slides) takes `clip_name` of what the player has assigned. Two things have their own clips: a staged actor's stunt clips, which are fitted to that actor's body (ADR-0033), and the models of the mini-games, which change theirs. A creature of a humanoid model has some 450 to 480 clips of a million and more keys, so a set for each creature took 8.1 GB in an area with 116 clip players, and 1.7 GB since.

An entity that is gone keeps its index and its descriptor. It gets an empty node: no model is read or built for it (`module.gd` `_build_entity`, `stepper/shown_models.rs`).

## 9b. Combat feedback

Presentation only (no protocol, converter, cache, save or core change). `frontends/godot/scripts/combat_fx.gd`, created by `module.gd` like the audio frontend, draws from `AttackResolved`, `CombatRoundVisual`, `CutsceneAttack` and `Damaged`.

| Item | Rule | Where | Provisional |
|---|---|---|---|
| C1 hit | At `hit_tick`, on the defender: a spark for a hit, a stronger red-orange accent for a critical, a small pale puff for a miss, a cyan spark at the weapon for a parry. Floating damage numbers from `Damaged.applied` (any cause), on by default (`--no-damage-numbers`, key N). | `combat_fx.gd` `_spawn_impact`, `_make_number` | Sizes, colours and lifetimes are choices. |
| C2 bolt | A ranged attack (an `AttackResolved`, or a `CutsceneAttack` whose attacker holds a ranged weapon: the resolver is asked for the attacker's own weapon, base item -1) draws a cosmetic bolt at 42 m/s that arrives at `hit_tick` (launched at `hit_tick - distance/speed`, not before the round start); a miss flies past, a ranged parry glances off a deflection spark, and one whose event says `bolt_returns` flies back to its shooter at the same speed (ADR-0022 amendment 43). Ranged comes from the resolver when present, else from the attacker wield (5, 6, 7, 9) or a `b<digit>` clip. Gameplay timing is unchanged. One mechanism: every ranged attack is counted (`stats().bolt_counts`: ranged, scheduled, spawned, skipped flight, unresolved, ...) so a bolt cannot be lost unseen. | `combat_fx.gd` `_schedule_bolt`, `_update_bolts` | The speed, the muzzle timing and the colour are invented. |
| C2 content | With the resolver's `combat_fx_ex`, a bolt uses `projectile_model` and a launch flash `muzzle_flash_model`, loaded from the asset cache (`module.instance_model`); a model that is missing, has no meshes and no drawn particles, or is of an odd size draws the default streak (counted once; the same quad and shaders as a content bolt). The longest bounding-box side is turned onto the flight. The launch point is the weapon's `bullethook`; a ranged hit lands on `impact_bolt` then `impact`, a melee hit on `impact`; a deflection on `deflecthook`, then `lightsaberhook`, then the weapon. | `combat_fx.gd` `_model_instance`, `_muzzle_point`, `_impact_point`, `_deflect_point` | The K1CP projectile and flash models are emitter-only (no mesh) and all five bolts draw from their own emitters. A bolt is a blended pass in the emitter colour under an additive HDR glow pass (additive alone washed out on a lit wall). |
| C3 sounds | `scripts/combat_sound.gd` plays the resolver's sounds from the `cue` signal through `audio_frontend.gd` `play_combat_cue` (positional SFX, held-clock pause, once-only missing report, mute): shot at the launch, melee swing 12 ticks before `hit_tick` (never before the round starts), hit or impact at `hit_tick`, parry from the weapon's parry then clash group (a ranged parry: the defender's), critical sounds else the hit sound. The variant is a hash of action, round, hit tick and cue kind. | `combat_sound.gd`, `audio_frontend.gd` | The 0.2 s swing lead stands in for the original's clip events; the choices are provisional. |

## 9c. Getting up (rules 1 to 7, 2026-12-08)

A frontend steps from one clip to the next by crossfading over the incoming clip's MDL transition (A1); from a lying pose to `pause1` (1 s) that lifts the whole body rigidly. The core now follows which creatures it has shown lying and plays a rise before the standing cue. Code: `crates/cotoroid-core/src/rise.rs`, `effects/pose.rs`, `dialogue/runtime.rs`; the composed clip `crates/cotoroid-formats/src/mdl/getup.rs` and `crates/cotoroid-assets/src/model.rs`. Every rule is Cotoroid's own presentation (provisional, not from an original-game description); only cues change, never an outcome.

**Clip evidence** (the K1CP humanoid supermodel, structure only). `prone` is a 2 s static loop lying on the back, head behind the feet. `die` and `die1` fall forward and end face down; `getupdead` and `getupdead1` (3 s each) start exactly on those last frames and rise to standing. `dead3` lies on the back like `prone`, and nothing rises from it. No humanoid has a `knockdown` clip. `getfromgnd` (2.17 s, picking something up) crouches to its lowest at about 1.0 s and rises to standing.

| Row | Rule |
|---|---|
| 1 | Each lying clip has a rise: `prone` → `__cotoroid_getup_back`; `die`, `dead` → `getupdead`; `die1`, `dead1` → `getupdead1` (`rise::RISES`). `__cotoroid_getup_back` is composed by the asset converter (converter version 31, ADR-0004 section 42) when a model has `prone` and `getfromgnd`: `prone`'s first frame, a 0.8 s sit-up into `getfromgnd` at 46 % of its length, then the rest of `getfromgnd`. Its MDL transition is 0.25 s. The core gives it the same length (`rise::composed_length`), kept out of the model's clip list, which a save's content digest reads (putting it there made every existing save refused). A model without the rise clip keeps the plain cues |
| 2 | When a standing cue replaces a lying one, the rise is emitted in its place (once, its own length) and the standing cue waits; it is emitted when the rise ends, shortened by the time it waited (dropped if its length ran out). A cue of zero ticks (the end of a held pose) only rises. While a creature rises, each new standing cue replaces the waiting one; a new lying cue ends the rise and keeps it down |
| 3 | A timed lying cue that runs out rises on that tick (a scripted `ActionPlayAnimation(ANIMATION_LOOPING_PRONE, …, 6.0)`) |
| 4 | While it rises the creature's action queue does not advance and it does not move, as under a state effect |
| 5 | A dead creature never rises; its lying record stays, so one revived later rises from its death pose. A staged actor of the conversation in progress (ADR-0033) never rises: its next clip is the scene's own (a death clip after `prone`), and its lying record is dropped. Records of creatures that are gone are dropped |
| 6 | A Force push on a model without `knockdown` lies in `dead`: its arrival plays `die` once (held on the last frame) instead of cutting to the loop, and the end of the push rises through `getupdead`. After a load the pose is the `dead` loop |
| 7 | A dialogue node's animation (not a staged actor's) is not played on a participant the core shows lying: a conversation can give a thrown party member `Pause` on the lines while its scripts hold them `prone` |

**Saved.** `World.rise` (lying and rising records) is saved and left out while empty (ADR-0012 amendment 26); the counters are not.

**Tests.** `crates/cotoroid-core/tests/rise.rs` (every row), `effects_poses.rs`, `mechanics_69c.rs`; converter: `anim_conformance.rs` `getup_back_*`.

**Loops scripts leave running (2026-12-24, both games).** The core keeps a creature's or placeable's scripted loop (`open_loops.rs`, ADR-0055 amendment 10), and the adapter shows it again when it starts from a save or shows an area again (`Stepper::restore_open_loops`), after the poses of state effects. An entity that no longer stands where its loop began has none.

## 9d. The first use of an effect

What an effect needs is made at its first use: the graphics driver's pipelines for its materials, the programs of its particles, the letters of a font at a size, its model from the disk. All of it holds up the main thread, by tenths of a second on built-in graphics, so none of it may be left to the moment a script or a fight asks for it.

1. **Shader files** are loaded and drawn once behind the first loading screen (`scripts/shader_warmup.gd`).
2. **Effects** are rehearsed there too (`scripts/effect_rehearsal.gd`): one of each kind (hit flash, sparks, smoke, damage number, bolt and muzzle flash of each weapon type, explosion, grenade families, small class effects, the outline on a body, the video look, a conversation's text) is built by the code that plays it, drawn for a frame and freed. Its materials are kept for the session, because the last user of a material takes the compiled programs with it.
3. **The models** of the weapons' bolts and flashes and of the grenade effects, which scripts use for what blows up in a scene, are read with the first module's own models and not freed at a module change.
4. **Force powers, status looks and lit lightsabers** are rehearsed area by area (`scripts/power_rehearsal.gd`): behind each loading screen, the first one and those of module changes and loads, the real runners play the powers that the area's living creatures and the party know, each look once a session, on a stage in front of the camera. An area with no Force user adds nothing. The status looks come with the first power, the blade with the first lightsaber in the area or the party's pack. A power learned in play, or a creature a script brings in later, waits for the next loading screen. The core is asked for names and tables and is told nothing.
5. A new kind of effect with a material, a particle program or a model of its own is added to the rehearsal, and `smoke/effect_rehearsal.tscn` checks that everything it draws with is kept. A new designed power look is rehearsed without a change; `smoke/power_rehearsal.tscn` plays every one of them.

`smoke/hitch_probe.gd` finds the frames that stall while a scripted event plays from a save and says what they spent their time on. Shader caches hide a first start: point `APPDATA` at an empty folder to see one, and use `--gpu-index` to try a machine's built-in graphics.

## 10. Original animation evidence still needed

Original-game measurements are still needed for: transition blending; gait phase and root displacement; clocks and resumption; body, head and lip composition; detailed combat choreography; contact, projectile and event timing; door and placeable state; and loop interruption, ownership and inherited tracks. Lip timing against speech is also open.

These probes do not change the current contracts. In particular, ADR-0036's recovery-slot pairing, deterministic variant rotation, lethal fallback and reaction arbitration remain Cotoroid rules pending original comparison. Record source metadata and reference-engine interpretations separately from observed original behavior; update the governing ADR and synthetic regression when evidence changes a rule.
