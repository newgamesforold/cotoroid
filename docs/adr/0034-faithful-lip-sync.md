<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0034: Faithful lip sync

- **Title:** Faithful lip sync: protocol, resource derivation, validation and presentation
- **Status:** Accepted
- **Date:** 2026-10-24
- **Amends:**
  - ADR-0018 (dialogue runtime and entry dispatch: adds ordered lip candidates `lip_resrefs: Vec<String>` to `DialogueNodeEntered` and `DialogueView`)
  - ADR-0033 (bumps `PROTOCOL_VERSION` from 15 to 16)
- **Spec:** `specs/dialogue.md`, `specs/presentation.md`, `specs/formats.md`

## Context

Conversations in *Star Wars: Knights of the Old Republic* accompany spoken lines with character lip synchronization using Bioware LIP files. LIP files map playback timestamps to one of 16 defined mouth shapes (0..=15, corresponding to phonemes and rest poses).

Previously in Cotoroid:
1. `cotoroid-formats` parsed and serialized raw LIP files (`Lip`), providing basic validation diagnostics (`LipIssue`), but the headless core and frontend lacked protocol-level awareness of lip synchronization resources.
2. `cotoroid-protocol` v14 introduced `voice_resref: Option<String>` for voice-over WAV timing in `DialogueNodeEntered` and `DialogueView`. However, lip animation resources (.lip) can resolve to either the entry's `Sound` or `VO_ResRef` field, and can be present in module-specific lip archives (`lips/<module>_loc.mod`), global lip archives (`lips/*.mod`), or the override directory.
3. Voice-over lookup in `cotoroid-core` checks WAV header duration to govern node timing. If a node lacks a voice-over WAV or if its WAV header fails to resolve, lip sync candidates may still exist for presentation.
4. Reference implementations (notably reone) exhibit specific timing artifacts:
   - Advancing lip keyframe playback on a delta-time (`dt`) clock decoupled from the actual audio playback cursor causes drift and desynchronization under framerate fluctuations or audio buffer stalls.
   - A bracket indexing bug in keyframe search can prematurely drop or corrupt mouth shapes near sequence endpoints.
   - Collapsing identical timestamps or altering keyframe ordering discards intentional zero-duration shape transitions present in original game content.
   - Abruptly snapping the mouth to rest when audio completes creates visual pops rather than smooth viseme decay.

## Decision

### 1. Protocol Bump to v16 and Lip Candidates Wire Shape

`PROTOCOL_VERSION` is bumped from 15 to **16**.

In `cotoroid-protocol`:
- `CoreEvent::DialogueNodeEntered` gains:
  ```rust
  #[serde(default)]
  pub lip_resrefs: Vec<String>,
  ```
- `DialogueView` gains:
  ```rust
  #[serde(default)]
  pub lip_resrefs: Vec<String>,
  ```
Old protocol JSON payloads without `lip_resrefs` deserialize with an empty `Vec<String>`.

### 2. Candidate Derivation in Simulation Core

The authoritative simulation core derives lip sync candidates purely from dialogue content (`DlgNode`), completely independent of voice-over WAV resolution or WAV duration:
1. Normalized, non-empty, lowercase `Sound` (if present).
2. Normalized, non-empty, lowercase `VO_ResRef` (if present and distinct from `Sound`).

Candidate derivation is content-driven and stateless:
- `lip_candidates(&DlgNode)` yields `Vec<String>` of 0, 1, or 2 candidate resrefs.
- Candidates are derived on the fly when emitting `DialogueNodeEntered` and building `DialogueView`.
- Native save restoration retains this invariant without adding playback or cache state to the save schema.

### 3. Frontend Resource Resolution and Playback Validation

In `cotoroid-godot`:
- `AudioResources::resolve_lip` queries the resource manager using `ResourceType::Lip` across standard layers (Override, ModuleLips, GlobalLips).
- The presentation boundary exposes `prepare_lip(candidates: PackedStringArray) -> Dictionary` to GDScript.
- Candidates are evaluated sequentially in candidate order. For each candidate:
  1. The raw bytes are parsed via `cotoroid_formats::lip::Lip::parse`.
  2. The parsed LIP structure is evaluated via `Lip::validate()`.
  3. Validation issues are classified:
     - **Reject:** `LipError` parse failure, `BadLength` (negative or non-finite length), `NoKeyframes` (empty keyframe list), `UnknownShape` (shape byte >= 16), `BadTime` (negative or non-finite timestamp), or `OutOfOrder` (timestamp decreasing relative to previous keyframe). When rejected, the engine logs a diagnostic and falls back to the next candidate.
     - **Accept with diagnostics:** `TrailingBytes` (padding or metadata beyond keyframe table), `PastLength` (keyframes timestamped past nominal duration), or finite zero length with otherwise valid keyframes.
- If accepted, keyframes are preserved in exact file order, preserving duplicate timestamps and viseme groupings.
- The method returns a Godot Dictionary:
  ```gdscript
  {
      "resref": String,
      "length_seconds": float,
      "times": PackedFloat32Array,
      "shapes": PackedByteArray
  }
  ```
- Parsed results and rejection tombstones are cached by resource context (invalidated across module transitions and session reloads). If no valid candidate is found, an empty dictionary is returned.

### 4. Presentation Policies and Reone Distinction

To achieve faithful lip animation and eliminate artifacts found in reference engines:
1. **Audio-cursor sync vs dt clock:** Lip playback is driven by the active Godot audio player's playback position (`get_playback_position()`), not by unanchored delta-time increments. If audio is skipped or paused, mouth animation remains sample-accurate.
2. **Proper endpoint hold:** Instead of reference bracket indexing bugs, keyframe evaluation holds the final valid mouth shape until the line ends.
3. **Duplicate group preservation:** Duplicate keyframe timestamps (multiple shapes defined at identical times) are preserved in order rather than collapsed, maintaining original authoring semantics.
4. **Natural viseme decay:** On audio completion or line cutoff, mouth shapes fade to rest over 100 ms instead of snapping abruptly.

## Amendment 1: Indexed Authored Poses (2026-10-24)

- **Status:** Superseded by Amendment 2 for pose extraction; retained as decision history
- **Amends:** Section 4 above, ADR-0004 (bumps `CONVERTER_VERSION` from 7 to 8)

### Context

Earlier reserved pose generation (`__cotoroid_lip_pose_00` .. `15`) in `crates/cotoroid-assets/src/model.rs` used reone's temporal sampling heuristic: `source_time = talk.length * (shape as f32) / 16.0`, interpolating positions and slerping rotations along the track.

However, analysis of original model assets and comparison with KotOR.js (`src/resource/LIPObject.ts` lines 221–242) revealed:
1. KotOR models author distinct discrete viseme poses in the `talk` animation. Tracks with 16 keys place them at intervals of `length / 15`, not `length / 16`. Sampling at `length * shape / 16` sampled between authored keys (for example, sampling shape 15 between row 14 and 15), weakening mouth aperture and lateral lip spread.
2. Many facial tracks contain fewer than 16 keys (e.g. 11, 14, or 15 keys). Temporal interpolation clamped or bled nearby poses instead of reproducing KotOR's authored fallback to key zero (`data[0]`).

### Decision

1. **Direct Indexed Pose Selection:** For each shape $s \in 0..=15$, reserved pose clips extract controller row $s$ directly from the model's typed controller rows (`vector_keys()`, `orientation_keys()`):
   ```rust
   let selected = keys.get(s).or_else(|| keys.first());
   ```
   - If row $s$ exists, that exact authored row is used.
   - If row $s$ is absent, row 0 is used as fallback.
   - No temporal interpolation occurs during pose baking; runtime viseme interpolation between active LIP shapes continues to use linear position lerp and quaternion slerp at the presentation layer.
2. **Converter Version Bump:** `CONVERTER_VERSION` in `cotoroid-assets` is bumped to **8**, cleanly invalidating cached assets without altering protocol or save formats.

## Amendment 2: Talk-time sampled poses (2026-10-25)

- **Status:** Accepted
- **Amends:** Amendment 1 and ADR-0004; converter version **9**
- **Evidence:** a behaviour description. These rules have medium confidence; their candidate fixtures are explicitly unverified.

### Decision

For each numeric shape `s` from 0 through 15, evaluate every eligible talk controller independently at `talk.length * (s + 1) / 16`, using the selected animation's declared length and that controller's timestamps. A short controller is sampled in time; it does not fall back to row zero because it has fewer than 16 rows. Interpolate positions linearly and rotations using normalized shortest-arc slerp. Hold the nearest endpoint outside a controller's authored range and hold single-key channels; these endpoint and exact rotation policies remain provisional because the evidence does not settle them.

Keep the sixteen reserved static clips, coordinate/rest/scale conversion and component scope. At runtime, blend the two separately baked endpoint poses by the LIP interval fraction. Do not blend their talk sample times before evaluating one pose. Using LIP timestamps directly in seconds remains equivalent to normalized-time bracketing for valid positive-duration interior intervals.

Converter version 9 invalidates version-8 cached poses. This changes neither the protocol nor saves. The previous indexed decision followed KotOR.js; neither that reference behavior nor visually larger mouth movement established original-game parity. The former `length * shape / 16` rule also differs from the new target.

### Clock and lifecycle limits

The behaviour description and verified bounded fixtures describe an ordinary direct voiced-bark phase advanced from zero by admitted animation delta and clamped to the LIP duration, without replacing that duration with reported voice duration. They do not establish a conversation clock, physical audiovisual offset, universal recipient ownership, or return-to-rest timing. Identifying the corresponding direct-bark request remains necessary before changing its integration.

Retain the current audio-cursor conversation policy and 100 ms natural completion release pending separate evidence. The release, first/last-key policies, composition masks and physical audio/display alignment are provisional Cotoroid choices, not proven original-game behavior. The existing reference-engine discussion above describes the motivation for those choices rather than evidence of original fidelity.

## Amendment 3: The original's lip sync (2026-12-07)

- **Status:** Accepted
- **Supersedes:** section 2 (two candidates), section 3's rejection list, section 4.1 (audio-cursor clock) and 4.4 (100 ms release), and amendment 2's "Clock and lifecycle limits".
- **Evidence:** a behaviour description. Its rules are medium confidence; the LIP lookup order, one pause-time behaviour and the skip case are unknown.
- **Protocol and saves:** unchanged (v43). `lip_resrefs` keeps its type and now holds at most one name.

### Confirmed, unchanged

Pose `s` is the `talk` clip at `L * (s + 1) / 16` with the clip's own length (amendment 2); two endpoint poses blend linearly across the whole key gap, rotations by shortest-arc slerp; every node `talk` keys takes part, with no anatomical list; the poses replace only the nodes `talk` keys, and the rest of the head's animation plays under them; `talk` resolves own-first along the supermodel chain; only the speaker's mouth moves. No `talk` clip of the profile has a bezier controller.

### Decision

1. **One name.** An entry's `Sound`, when populated, names both its voice and its LIP; `VO_ResRef` is used only when `Sound` is empty. Neither field falls back to the other: a `Sound` with no WAV leaves the line unvoiced even when `VO_ResRef` has one. `lip_candidates` returns that one name; `EntryAudio` loads only its WAV.
2. **LIP archives.** A LIP is found in `Override`, the current module (its capsule and `lips/<module>_loc.mod`) or `lips/localization.mod`; the other `lips/*.mod` are not mounted (ADR-0007 amendment 4). On a K1CP install they are empty, so nothing is lost. Nothing else is lost either: of 24,433 K1CP entries, 5,513 name different `Sound` and `VO_ResRef`, but none has a `Sound` without a WAV whose `VO_ResRef` has one, and none a `Sound` without a LIP whose `VO_ResRef` has one (`content check` counters `dlg.voice.*`).
3. **Admission (`Lip::admit`).** A LIP plays only if its length `D` is positive and finite, it has a key, its times are finite, its first key is at 0 (`first / D == 0` in f32) and its last at `D` (`last / D` in `[0.9999899864196777, 1.0000100135803223)`); the last time snaps to `D`. A shape byte above 15, interior keys out of order and interior times past `D` are played as they are: a shape above 15 samples the talk clip past `L`, which clamps to `L`, so it shows pose 15. 18,234 of 18,234 K1CP LIPs are admitted.
4. **Sampling.** The first key whose time is at or past the phase decides: at its exact time its shape is shown (so the first of a group of equal times), otherwise the mouth blends from the key before it. `sample_lip` is that scan.
5. **Clock.** The mouth's phase starts at 0 and advances by the frame's delta at rate 1.0. It does not read the voice's position and does not stop when the voice stops. No delta is admitted while the game holds its clock (`is_voice_paused`: the pause menu, the tactical pause, a screen, a movie), so the mouth freezes with the voice. A voiced conversation line starts its phase when its voice first reports playing; a line whose voice does not start within two frames, a line with no voice and a one-line DLG bark start at once.
6. **Natural end.** At `D` the phase holds on the last shape and the mouth's weight falls linearly to 0 over 500 ms, then the track ends (amendment 4: 250 ms). It replaces the 100 ms release at the voice's end.
7. **Explicit release.** The next line, a chosen reply, a skip or the conversation's end releases the mouth: each recipient's weight falls by `dt / transition_time` of its `talk` clip (0 s on the two humanoid supermodels: gone after one update; 0.25 s on attached heads and creature rigs) while the shapes keep moving. A mouth already in its natural release finishes it. A module change cuts every mouth at once. The natural end of a one-line DLG bark does not release it (it runs on to `D`).
8. **Barks.** A `BarkString` whose talk-table string has a sound plays the LIP of that name on the speaker, whether or not the voice plays. `SpeakString` and `ActionSpeakString` look up no voice and move no mouth. A second bark of the same speaker replaces the first.
9. **Recipients.** Every model of the speaker that has a `talk` (its attached head and its body) is moved, each with its own poses and transition time.
10. **Droid glow.** A model whose `talk` keys a self-illumination colour (the profile's self-lit droid rigs) glows through the shapes: the colour of shape `s` is that track at `L * (s + 1) / 16`, blended like the poses, drawn over the mesh's own glow by the recipient's weight (`mesh_fx.gd set_lip_glow`). No converter change: the colour tracks of `talk` were already exported (ADR-0004 section 19).

### Provisional

- **The release.** The evidence gives both a weight falling by `dt / transition_time` and holding the active pose for 0.25 s before removal. Cotoroid fades; the question is open.
- **The voice wait.** "Waits for the first playing status" is two frames at most here; the original's stream start latency is not measured.
- **Unknown.** Physical audio/display alignment (no offset is applied; the audio clock's output-latency correction is gone with the audio clock), a pause or menu hold mid-line, a skip seen frame by frame, overlapping conversation and bark speech, and override subfolder or patch precedence for LIPs.
- `BarkString` speech is covered by the evidence for a living speaker out of combat; Cotoroid does not gate it on combat.

## Amendment 4: The natural end fades in 250 ms (2026-12-09)

- **Status:** Accepted (behaviour description, medium confidence). Frontend only: no protocol, save-schema or fingerprint change (protocol 43).
- **Evidence:** a behaviour description of the natural completion, the lookup order and the pause behaviour.
- **Decision 6 is replaced.** At `D` (phase at or past the LIP's length) the phase holds on the last shape and the mouth's weight falls by `4 * dt`, so it is gone after 0.25 s (the original's exit state flags a 0.5 s window, and the weight ramp inside it takes 0.25 s). `mouth_sync.gd` `NATURAL_RELEASE` is 0.25 (was 0.5). Everything else of amendment 3 stands.
- **Still provisional: the explicit release.** The evidence still gives the interrupted release two ways (weight falling by `dt / transition_time`, or the pose held for `transition_time` and then removed). Cotoroid keeps the fade; the question is open.
- **Checked, not changed.**
  - The lookup order. Built: `Override` (top level and `textures` only), the current module's capsules, `lips/<module>_loc.mod` (layer 3), `lips/localization.mod` (layer 4), `patch.erf` (layer 5), then the base archives. The evidence puts the patch tier before `<module>_loc` and `localization`, and counts `Override` subfolders. Neither difference is acted on: precedence is a shared contract (ADR-0007), `Override` is read as the original reads it (ADR-0007 amendment 4), and the evidence marks both as unverified edges.
  - Pause behaviour. A voice stream paused by a held clock resumes at the same position (`audio_frontend.gd` sets `stream_paused` on the Voice player, which keeps the position). The voice-over volume is the Voice bus volume (`settings_audio.gd`) and its mute is the bus mute; the mouth's clock is frame time and reads neither, so the mouth is unaffected.
- **Tests.** `frontends/godot/smoke/mouth_smoke.gd` `_test_natural_release` now expects weight 0.5 after 0.125 s and the track gone 0.15 s later.

## Amendment 5: The natural end fades in 0.5 s; an explicit release holds then cuts (2026-12-12)

- **Status:** Accepted (behaviour description, KotOR I only, medium confidence). Frontend only: no protocol, save-schema or fingerprint change (protocol 43). KotOR II has no evidence of its own; the one rule stays shared and is marked KotOR I evidence only.
- **Evidence:** a behaviour description of the natural end and the explicit release (the rest unchanged).
- **Natural end replaces amendment 4.** At `D` the phase holds on the last shape and the weight falls by `dt / 0.5`, gone after about 0.5 s of admitted time (`NATURAL_RELEASE` 0.5, was 0.25). The earlier 0.25 s was a misreading of the same exit window.
- **Explicit release replaces the fade.** A line advance, a chosen reply, a skip or the end of the conversation starts a countdown per recipient: 1 falling to 0 over its `talk` transition time (0 on the humanoid supermodels, 0.25 s on heads). The weight stays 1 for the whole countdown, the pose keeps following the LIP as the phase advances, and at 0 the track is cut to the head's own animation with no blend. A zero transition is gone on the first update. If the phase reaches `D` during the countdown, the natural fade begins at once from the countdown's remaining weight (`Recipient.countdown`, `mouth_sync.gd` `State.RELEASE`).
- **Checked, unchanged.** Admission, pose times, the sampler, `binary32` phase and ignoring the voice's end are as amendments 3 and 4 built them. The lookup order (patch tier ahead of `<module>_loc` and `localization`; `Override` subfolders) is still not acted on (ADR-0007 contract). One question stays open.
- **Tests.** `mouth_smoke.gd`: `_test_natural_release` (weight 0.5 after 0.25 s), `_test_explicit_release` and `_test_head_and_body` (full weight during the countdown, then gone), new `_test_release_overrun` (fade from the remaining weight).

## Amendment 6: A node with no line of its own does not release the mouth (2026-12-15)

- **Status:** Accepted (2026-12-15: in a hologram talk a speaker's lips stopped while she was still speaking).
- **Evidence (structure only):** in that conversation a speech with a 19.9 s voice and LIP is cut into three nodes: the line (6.3 s, the camera clip's length) and two text-less holds (10.6 s and 3.0 s) that other camera clips fill. The audio frontend keeps the voice running under such nodes (`_voice_node`), and the mouth runs on its own clock, but each automatic reply and the node that followed released the mouth at the first advance.
- **Decision.** An automatic reply (`DialogueReplyChosen` with `automatic`) releases nothing: the next node releases the mouth when it has a line of its own (its `lip_resrefs` are not empty), the conversation's end releases it, and a node with no line of its own leaves it moving to the LIP's end and its natural fade. A reply the player chose and a skip release as before. Frontend only: no core, protocol or save change.
- **Open.** Whether the original keeps the mouth through such holds when the voice is cut by the player's skip is not changed (a skip releases).

### Tests

`smoke/mouth_smoke.gd::_test_silent_node_keeps_the_mouth_while_the_voice_runs` (run headless by `cotoroid-godot` `godot_mouth_sync_smoke_runs_and_passes`); checked in the scene with `smoke/content_camera.tscn` on that module (modded): the mouth runs through the 19.9 s speech.

## Amendment 7: a forceful talk goes on under a walk (2026-12-18)

- **Status:** Accepted. KotOR I (a behaviour description, medium). Presentation only; no protocol or save change.
- **Was.** A looping cue without a duration was dropped when its entity started to move (specs/presentation.md A6), so a forceful talk ended with the first step.
- **Rule.** The forceful-talk loop (`tlkforce`) of a living creature out of combat is kept when it walks: the gait is drawn over it, its phase counts on from the cue's start, and a request for it while the creature walks does not restart it. Any other open loop is dropped as before.
- **Not known.** What the body shows during the overlap (our driver draws one clip per body, the gait), and whether release is under way.
- **Test.** `stride::a_forceful_talk_loop_goes_on_under_a_walk_and_is_not_restarted_by_a_request`.

## Amendment 8: an Enhanced style beside the original's (2026-12-28)

- **Status:** Accepted (2026-12-29). Built in both frontends. Since ADR-0071 the Enhanced style, now the default, follows the voice and its words; what is written here is what it does with a LIP where that cannot be. Presentation only: no protocol, save, core or converter change.
- **Why.** With the original's rules lips still look poor. Heads key their 16 mouth poses at `s / 15` of the `talk` clip, and amendment 2 reads them at `(s + 1) / 16`: silence and the first vowels show mostly the next shape. Of the converted models with mouth poses, 249 of 255 in KotOR I and 265 of 271 in KotOR II have a key at every `s / 15`; the others have 15 keys at the same 1/30 s, or three. What the original shows is still not compared, so the original's style stays as it is.
- **Setting.** "Lip sync" (`dialogue/lip_sync`): Enhanced, the default, or Original. It is a frontend option, read when a line begins.
- **Enhanced** plays the same LIP with four differences (`cotoroid_frontend::lip_style`):
  1. Shape `s` is the `talk` clip at `s * max(L / 15, 1/30 s)`, at most `L`. The frontends read it from the exported `talk`, for the tracks that the baked poses have. A droid's glow is read at the same time.
  2. While the line's voice is heard, the phase follows how much of it was heard, which takes off the delay of the sound device. It never goes backwards by less than 0.15 s; farther away than that it jumps. Without a voice, and after it, frame time counts as before.
  3. In a pause of at least 0.25 s inside a line the mouth is shut (shape 11), from 0.04 s after the voice stops until 0.14 s before it goes on. A pause is 30 dB quieter than the loud parts of its line. Each frontend decodes the voice with its own engine, on another thread; until that is done the mouth waits.
  4. The keys come 75 ms later than in the file (2026-12-30). The files are 125 ms ahead of their sounds in both games, and the lines beside them, which follow the voice, 50 ms (ADR-0071 amendment 2).
- **Mods.** A LIP of a mod is played only where one of the game would be (ADR-0071 decision 3), and in the same way.
- **Differences between the frontends.** The Siloxide frontend also follows the voice of a remark in passing; in the Godot frontend such a remark keeps frame time.
- **Tests.** `lip_style::tests`; `mouth_smoke.gd` `_test_enhanced_poses`, `_test_enhanced_clock`, `_test_enhanced_pauses`, `_test_enhanced_said`; `people::lips::tests::enhanced_*`.
