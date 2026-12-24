<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0033: Actor staging and protocol v15

- **Title:** Reusable, content-driven actor staging for animated conversations, active camera restoration, and protocol v15
- **Status:** Accepted (2026-10-24); amended 2026-11-01 (amendment 1), 2026-12-08 (amendment 2) and 2026-12-14 (amendment 3)
- **Date:** 2026-10-23
- **Amends:**
  - ADR-0018 amendment 1 (animation-source selection: stunt-model animation metadata for bound actors vs ordinary `ModelAnimations`; reference-based fallback; staging playback record; entry timing unchanged)
  - ADR-0029 amendment 1 decision 7 (saved camera directives: replaces "wait for the next entry event" by persisting and exposing the active camera directive with conversation/node identity, `CameraShot`, start tick and playback timing state; paused playback frozen)
  - ADR-0031 and amendment 1 (protocol 15 payloads, `cotoroid-content-v3` fingerprint prefix, dialogue content records covering ordered stunt sources and resolved animation source chains, protocol mismatch rejection before payload restoration)
  - ADR-0004 §11 (stunt variants under `stunts/v1/`, equipment-dependent discovery for staged actors)
- **Spec:** `specs/dialogue.md`, `specs/presentation.md`, `specs/saves.md`

## Context

Cinematic conversations in KotOR can be marked as animated cutscenes (`AnimatedCut` non-zero) and specify a `StuntList` mapping participant tags (`"owner"`, `"player"`, or area tags) to stand-in stunt models (such as `<stunt model>`). In vanilla and K1CP content, the opening sequence and later cutscenes animate participant bodies in area space while the characters remain authoritative entities in the headless simulation.

Previously:
1. `DlgNode.anims` (`AnimList`) dispatch (ADR-0018 amendment 1) resolved participant IDs against creature `ModelAnimations`, ignoring `StuntList`.
2. ADR-0029 amendment 1 decision 7 did not persist the active camera directive across saves, requiring the frontend to "wait for the next entry event".
3. Actor presentation transforms in Godot always positioned models at the entity's gameplay transform, resulting in incorrect placement or collisions when area-space stunt animations assumed origin-relative placement.
4. ADR-0004 §11 noted that creature models depending on equipment were excluded from module asset discovery. Staged actors wearing equipment need converted variants and attached models.

## Decision

### 1. Area-space transform model and timing contract

We follow reone’s area-space model (`DialogGUI::updateParticipantAnimations` and `Object::startStuntMode` / `stopStuntMode`):
- When an actor is bound to a stunt source in an animated conversation, its rendered body node is placed with identity transform (position `(0, 0, 0)`, rotation `0`) relative to the area root.
- The simulation crate never alters the entity's authoritative gameplay transform (position, facing, collision).
- **Entry timing is unchanged.** Precedence remains: camera-animation duration (if `waitAnimFinish` set) -> voice-over -> `Delay` -> text rule -> 3 s. Stunt clip durations govern playback and final-pose clamping only; they never lengthen entries, occupy action queues or advance the conversation.

### 2. AnimList dispatch extension and explicit fallback policy

In `World::enter_entry`:
1. Preserve existing participant resolution: `"owner"` -> conversation owner, `"player"` -> player/listener, else `by_tag`. Unresolved participants increment `dialogue_stats.participants_unresolved`.
2. Check if the resolved entity has a binding in the active conversation's `StuntList`.
3. If bound: resolve the animation against the binding's stunt-model animation metadata.
4. If unbound: retain ordinary `ModelAnimations` path unchanged.
5. Emit `AnimationStarted` and increment `dialogue_stats.node_animations` through the existing dispatch. Update the authoritative staging playback record for bound actors.
6. **Fallback policy (following reone `DialogGUI::updateParticipantAnimations`):**
   - Missing or unreadable stunt source: do not acquire staging for that actor; retain ordinary presentation and increment `dialogue_stats.stunt_sources_missing`.
   - Missing clip in a valid stunt source: retain previous staged playback; do not fall back to ordinary model; increment `dialogue_stats.stunt_clips_missing`.
   - No preceding clip: retain staged model's area-space rest pose.
   - Unresolved participants retain existing `participants_unresolved` counting. Duplicate bindings in `StuntList` keep the first item and increment `dialogue_stats.stunt_duplicate_bindings`.

### 3. Authoritative presentation state

`DialogueView` in `WorldSnapshot` and `Conversation` in `World` state carry a serialized staging record:
- Conversation identity (`ConversationId`).
- Deterministically ordered entity-to-stunt-source bindings (`Vec<StagedActorView>` sorted by `EntityId`).
- For each actor: active clip name, playback generation, start tick, elapsed playback ticks, duration ticks, looping policy, and pause state.
- One-shot clips clamp playback at their final pose (`elapsed_playback_ticks.min(duration_ticks)`); looping clips wrap or cycle according to plan.
- Entries without a new animation for a bound actor leave preceding pose and playback intact.

### 4. Active camera restoration

Amending ADR-0029 decision 7:
- The active camera directive (`ActiveCameraView`) is persisted on `Conversation` and exposed in `DialogueView`.
- It records conversation identity, node identity (`DialogueNodeId`), `CameraShot`, start tick, elapsed playback ticks, and paused flag.
- Both entry-generated directives and `SetDialogPlaceableCamera` update this active camera state.
- Stepper and frontend camera trackers hydrate their active shot from `DialogueView::active_camera` on initial binding and on save restoration, while preserving `DialogueCamera` events for active observers.
- Dialogue pause freezes both actor playback and animated-camera playback; elapsed playback ticks are preserved across native saves and resumed without restarting clips.

### 5. Lifecycle and kept-module isolation

- Actor staging and active camera state are cleared on conversation finish, abort, replacement, content invalidation, and module departure.
- Destroyed entities are immediately removed from staging.
- Departed worlds have their staging cleared before being placed into `transit.kept`. Re-entering a kept world never revives finished staging.
- Native save/restore processes active and kept worlds consistently.

### 6. Content fingerprint and save validation

- Save container `FORMAT_VERSION` remains 1.
- `PROTOCOL_VERSION` bumps from 14 to **15**. Protocol mismatch rejects older saves with `protocol:14` before payload restoration.
- Content fingerprint prefix is `cotoroid-content-v3`.
- `DialogueRef` records include ordered stunt-source identities and digests covering the resolved animation source chain. Restore compares these records; any discrepancy yields the standard named `content:dialogue` refusal detailing the missing or changed stunt source.

### 7. Asset preparation and dedicated stunt variant library

- Extends cache-v5 supermodel baking to bake stunt clips onto target actor body models with position delta scale `1.0`.
- Stunt variants live in dedicated namespace `stunts/v1/` beneath the profile cache, keyed by body resref, stunt source resref, and dependency digests. Global `CONVERTER_VERSION` is kept unchanged.
- Head-specific variants are created only when stunt tracks target nodes in that head after head filtering (`head_g`/`necklwr_g` filtering skipping `cutscenedummy`, `rootdummy`, `torso_g`, `torsoupr_g`).
- Module asset discovery enumerates dialogue stunt sources, resolved actor body/head appearances, loaded party actors, available spawn-kit actors, and equipment-dependent body/weapon/head models (closing ADR-0004 §11).

### 8. Presentation ownership in the frontend

- The frontend synchronizes staging ownership from `DialogueView::staging`.
- While an actor is staged:
  - Stepper per-entity `AnimationStarted` cues for that actor are ignored.
  - Stale ordinary cues are cleared on staging acquisition and release.
  - Module ordinary animation updates skip staged actors.
  - The staged actor node is rendered at area origin (identity placement).
  - Selection rings, nameplates, interaction highlights, and debug markers are hidden.
  - Actor picking and hover highlighting are suppressed.
- Upon staging release:
  - The actor's authoritative gameplay transform is restored immediately.
  - Ordinary animation selection resumes from current authoritative state without resurrecting stale cached cues.
  - Marker and picking eligibility are restored before drawing the frame.

## Consequences

- Animated conversations play area-space stunt animations with exact visual placement matching reference engines.
- Mid-conversation checkpoints and paused saves resume both camera and actors at the exact elapsed frame without restart.
- Disconnected gameplay transforms remain authoritative; pathfinding, collision, and party state are unaffected.
- Protocol 14 saves are cleanly rejected; save container format 1 is preserved.
- Verification matrix covers 12 opening configurations across vanilla and K1CP, plus three later cutscenes.

## Amendment 1 (2026-11-01): a camera model stages the stunt actors; stunt variants converted on first use

- **Status:** Accepted (2026-11-01: a scene's camera framed an empty bed, and another framed nothing). Provisional choice.
- **Amends:** decision 2 (when staging applies), decision 7 (where stunt variants come from), ADR-0018 amendment 1 (the same gate for `AnimList` dispatch).
- **No protocol, save-schema or fingerprint change.** `DialogueView::staging` already exists; stunt animation metadata was already read for every `StuntList` source regardless of `AnimatedCut`, so the content fingerprint is unchanged.

### Decision 1. Which conversations stage their `StuntList`

A conversation stages its `StuntList` participants when it is marked an animated cutscene (`AnimatedCut` non-zero, as before) **or** when it names a `CameraModel` (`DlgHeader::stages_stunt_actors`). A conversation with neither is not staged (unchanged).

Evidence (structure only, no text): of the 36 K1CP conversations with a non-empty `StuntList`, 28 have `AnimatedCut` 1; the others are `AnimatedCut` 0 or absent. Four of those have a camera model, and their stunt models' `cutscenedummy` tracks hold area coordinates within a few metres of the module's entry point, exactly as the `AnimatedCut` 1 cutscenes. One of them is a wake-up conversation: its camera clips frame the bed, and its player stunt clips lie on it, sit up and stand. reone and KotOR.js gate staging on `AnimatedCut` alone; that does not decide it. The content wins: a camera clip in area space whose actor stays at the entry point frames an empty set.

Not staged, open: two K1CP additions put stunt models in conversations with neither flag nor camera model (two static-camera scenes). One of those stunt clips holds its `cutscenedummy` at the origin, so area-space placement would move the actor to the area origin; whether the original treats such a clip as actor-relative is unknown.

### Decision 2. Stunt variants on first use

`assets build --all` builds no stunt variants, and `--module` builds them only for the module named. A frontend that finds no variant for a staged `(body, stunt)` pair now converts it into the cache it holds (`cotoroid_assets::convert::convert_stunt_variant_on_demand`; Godot `CotoroidWorld.stunt_model_path`), adds it to `index.json` (stamp and `LATEST` untouched) and reuses it afterwards. A cache whose index is of another converter version or fingerprint is never written; a pair that cannot be converted is remembered and not retried in that session. The core is unchanged by this decision.

### Tests

`cotoroid-formats` `dlg::tests::stunt_actors_are_staged_with_an_animated_cut_or_a_camera_model`; `cotoroid-core` `tests/dialogue_staging.rs::a_camera_model_stages_stunt_actors_without_an_animated_cut`; `cotoroid-assets` `tests/build_cache.rs::a_missing_stunt_variant_is_converted_on_demand_into_the_cache`.

## Amendment 2 (2026-12-08): an area-space stunt model stages a conversation with neither flag

- **Status:** Accepted (2026-12-08: in a death scene the actor got up and lay down again, and the camera angle was wrong). Provisional rule.
- **Amends:** decision 1 of amendment 1 (which conversations stage), ADR-0018 amendment 1 (which clips a staged actor takes).
- **No protocol, save-schema or fingerprint change.** The test reads the stunt model's own MDL, whose bytes the stunt chain digest already covers (`LoadedDialogue::stunt_area_space` is derived, not saved).

### Decision 1. Which conversations stage

A conversation also stages its `StuntList` participants when it has neither `AnimatedCut` nor a camera model but names stunt models, and every one of them has its clips in area space: the model has animations of its own and each keys the position of its `cutscenedummy` (`cotoroid_formats::mdl::stunt_area_clips`, `Dlg::stages_stunt_actors_with`, `LoadedDialogue::stages_actors`). The asset converter (`module_targets`) and Godot's stunt prefetch apply the same test.

Evidence (structure only): K1CP 1.10.0 has exactly two conversations with a `StuntList` and neither flag. The first names one stunt model with one clip (12.5 s), whose `cutscenedummy` is keyed at the place of the scene's waypoint and within 0.1 m of where the actor lies after the fight; the actor's last line names that clip. K1CP adds a scripted death for that character, which only works if the original plays the stunt clip there. The other conversation's stunt model has three clips, two of which leave `cutscenedummy` unkeyed (the model origin), so it stays unstaged and its case stays open.

### Decision 2. Which clips a staged actor takes in such a conversation

In a conversation staged only by decision 1, a line's clip plays as a stunt clip only when it is one of the stunt model's own area-space clips (`LoadedDialogue::plays_stunt_clip`). An ordinary clip the line names (`prone`, which the stunt model reaches only through its supermodel and which keys no area place) plays on the actor's own model, in its own place, as in an unstaged conversation (`LoadedDialogue::plays_own_clip`; correction of 2026-12-08, below). Conversations marked by either flag are unchanged.

**Correction (2026-12-08).** As first built, the ordinary clip was not sent, on the belief that the actor keeps the clip it had. It does not: the frontend ends a looping cue at every new line, and it ignored every cue of a staged actor, the script's own endless `prone` included. A windowed look with a per-actor dump showed the actor standing in the talk idle for every line from the start of the conversation to his death clip. Now (a) the core sends such a clip as an ordinary cue, and (b) the frontend ignores the cues of a staged actor only while a stunt clip drives it (`StagedActorView::clip` set), and drops its cue when one starts (`drop_stunt_driven_cues`). Until then a staged actor is drawn in its own place on its own clips, so it takes cues like any actor. Tests: `an_area_space_stunt_model_stages_a_conversation_with_neither_flag` (now: the staged body gets the same ordinary clip as an unstaged one), `stepper::tests::a_staged_actor_without_a_stunt_clip_takes_its_own_cues`.

### What it fixes

Before, the conversation was unstaged, so the lines' `prone` reached the actor as ordinary clips timed by each line. Two lines last one tick while scripts hold the conversation paused for 2.6 s; the clip ran out after one tick and the frontend stood him up until a script laid him down again. His last line's clip is not in his creature model, so he stood for its 10 s. Headless, the actor now gets the script's endless `prone`, then `cut001w` for 750 ticks; a windowed look shows him lying throughout and his face in the death shot.

### Tests

`cotoroid-formats` `mdl::tests::stunt_clips_are_in_area_space_when_every_clip_keys_its_cutscenedummy`, `dlg::tests::stunt_actors_without_either_flag_are_staged_when_every_stunt_model_is_in_area_space`; `cotoroid-core` `tests/dialogue_staging.rs::an_area_space_stunt_model_stages_a_conversation_with_neither_flag`; `cotoroid-godot` `stunt_prefetch_api::tests::pairs_are_sorted_deduplicated_and_skip_what_is_unknown`.

## Amendment 3 (2026-12-14): a stunt entry with no model stages the participant's own model

- **Status:** Accepted (2026-12-14: a hologram conversation).
- **Evidence (structure only):** the conversation is an animated cutscene with a camera model. Its `StuntList` gives some participants stunt models and one hologram participant **no stunt model** (an empty `StuntModel`); that participant's own model keys its `cutscenedummy` in area space in every `cut0NNw` clip, as the stunt models do. The camera model's shots frame that place.
- **Before.** An entry with an empty model counted as a missing source (`stunt_sources_missing`) and was left unstaged. That participant's clips then played as ordinary entity clips, whose area-space dummy key carried the body some 50 m from its place, out of every shot; the hologram's fade is also keyed by the clip, so a figure that plays none draws nothing.
- **Decision.** The entry is staged with the participant's own body model (`World::own_stunt_model`: the worn body, else the module descriptor's model) as its stunt model, and the conversation times and plays its clips from the animations the world already holds for that entity. Nothing about a named stunt model changes. No protocol or save change: the staged actor's stunt model is the own model's resref, and the conversation's stunt source references still list only the models the file names. A participant with no body model is still counted as a missing source.
- **Frontend.** The prefetch (`stunt_prefetch_api::stunt_pairs`) lists the pairs of the participant's models with the own body model. The variant `(body, body)` is converted on first use where the build does not hold it yet.
- **Open.** Whether the original stages every empty-model entry this way is not known; the rule follows the content (the camera frames the area-space place). This is provisional.

### Tests

`cotoroid-core` `tests/dialogue_staging.rs::a_stunt_entry_without_a_model_stages_the_participants_own_model`; `cotoroid-godot` `stunt_prefetch_api::tests::an_entry_without_a_stunt_model_pairs_with_the_own_body`.

## Amendment 4 (2026-12-15): holograms of the movie-style hologram mod are staged

- **Status:** Accepted (2026-12-15: the same talk under a modded profile, the hologram still missing).
- **Evidence (structure only):** a hologram mod replaces the hologram bodies and gives the conversation stunt models. Three things kept a hologram from its place: (1) one stunt model has one null (offset 0) entry in a node's child list in each of its 50 animations; the reader took offset 0 for a node and refused the model, so neither it nor the hologram body was ever converted, and its stunt clips never loaded; (2) a full-body model that carries `head_g` (every hologram figure has `pelvis_g` as well) counted as a bare head for the stunt variant, which a head gets only when the stunt animates its head nodes; (3) the hologram body has no clips of its own, so its body had no `AnimationPlayer`, and the frontend returned before applying the stunt library, leaving it at its placed spot, 2.4 m from the place her clips key and the shots frame.
- **Decision.** (1) The MDL reader skips a null child offset with the warning `NullChildOffset`; the rest of the model reads as usual. (2) One definition of a bare head (`head_g` or `necklwr_g`, and no `pelvis_g` or `headhook`: `cotoroid_assets::model::is_head_only_model`) serves the animation writer and the stunt-variant check, so a full body always gets its variant. (3) The frontend makes an `AnimationPlayer` for the body of a staged actor that has none. A cache built before this lacks those models; building the module's assets makes them.
- **Saves.** No change.

### Tests

`cotoroid-formats` `tests/mdl.rs::a_null_child_offset_is_skipped_with_a_warning`; `cotoroid-assets` `tests/build_cache.rs::a_full_body_model_with_its_head_gets_a_stunt_variant_that_a_bare_head_does_not`. The frontend part was checked by `smoke/content_camera.tscn` on that module (modded) with screenshots at four ticks: the hologram is in the shots.

## Amendment 5 (2026-12-19): an animation can hide the held items

- **Status:** Accepted, both games. Provisional: a behaviour description, high confidence for the column, medium for when the items come back.
- **Presentation only.** No core, protocol, save-schema or converter change.
- **Rule.** While a creature's body plays an animation whose row of `animations.2da` has 1 in `hideequippeditems`, the items in both hands are not drawn. Nothing happens at the end of the clip: the items come back when the next animation starts, if that one does not hide them; if it does, they stay hidden.
- **Which animation.** The clip the body really plays, by name (`HeldItemClips`, read once from the profile when a session opens). A model without the requested clip plays its resting loop and keeps its weapon. A staged actor follows its stunt clip's name in the same way. A missing table, column or cell hides nothing.
- **With the other reasons.** A weapon is drawn only when nothing hides it: the conversation option (`specs/presentation.md` A8), a thrown main-hand weapon in flight, and this rule each count alone. The flying blade of a saber throw is its own model and is not affected; the blade's lit state goes on while it is hidden.
- **Not built.** The description names a further condition that can keep the items hidden, without saying what it is in play.
- **Tests.** `cotoroid-godot` `held_item_clips::tests`; smoke `module_gear` (`a_hiding_clip_empties_the_hand` and the four after it) and `module_animations` (`hands_hidden`).

## Amendment 6 (2026-12-24): an actor goes on with a clip a line repeats, and through a scripted pause

- **Status:** Accepted, both games, provisional. No protocol, save-schema or tick-model change.
- **A repeated clip.** A line that names the clip its staged actor is playing goes on with it, as the camera does (ADR-0029 amendment 31, with the evidence): no new `AnimationStarted`, the same `generation`, start and elapsed time. A looping clip always goes on; one that plays once begins again when it is over.
- **A scripted pause.** `ActionPauseConversation` no longer holds the clips (ADR-0018 amendment 53). Where this ADR says a pause of the conversation freezes playback, that is replaced.
- **Tests.** `dialogue_staging::a_line_that_repeats_an_actors_running_clip_goes_on_with_it`, `::a_scripted_pause_leaves_the_actors_and_the_camera_playing`.
