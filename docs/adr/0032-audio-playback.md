<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0032: Audio playback

- **Status:** Accepted, 2026-10-23.
- **Amends:** ADR-0004 (audio cache), ADR-0029 decision 5 (`PlaySound` and area defaults), ADR-0018 (voice resource on the presentation surface).
- **Builds on:** ADR-0031 native saves. Resource precedence (ADR-0007) is unchanged.

## Decisions

1. Protocol v14 adds the selected `voice_resref` to dialogue node events and the active view, and a `DialogueNodeSkipped` event to distinguish an explicit interruption from natural completion. This version follows the merged animation protocol v13. Existing header-derived timing and camera-animation precedence remain authoritative. A frontend stops an explicitly skipped, replaced or aborted voice, but lets a naturally ended line finish playing its tail. Playback completion never advances the core.
2. `PlaySound` names a WAV resref at the calling entity, not a sound-object tag. The named-sound event carries that entity. A missing/non-spatial caller is counted and produces no invented emitter. This replaces the earlier provisional tag lookup.
3. GIT `AreaProperties` already exists in the parsed document. Interpret its music and ambient defaults, resolve their 2DA references, and expose UTS playback metadata with instance overrides. Existing script switches and volume/track cues override the defaults. Daytime defaults apply until the core has a day/night state.
4. A frontend consumes every cue in a step batch in order. Continuous playback is reconciled without restarting each frame. Entity destruction and module replacement discard corresponding players and schedules.
5. Sound-object repetition is presentation work. Publish resolved settings and derive a stable per-object seed from the session seed and entity identity. An engine-independent frontend scheduler makes random choices, interval and pitch variations without consuming gameplay RNG, emitting core repeat traffic, or changing determinism hashes. The schedule restarts in a fresh session. No playback cursor or audio RNG is added to saves.
6. Tactical pause policy is provisional: music and area ambience continue; world-time sound-object players and schedules pause. Conversation pause is distinct. Measure the original game before claiming fidelity.
7. Convert audio lazily outside simulation ticks, prewarming reachable module voices where practical. PCM becomes standard WAV, Microsoft IMA tag 0x11 becomes PCM16 WAV, and MP3 payloads retain their compression. Decode bounds, channel interleaving and `fact` trimming are tested synthetically. Xbox/tag 0x69 is unsupported.
8. Audio has an independent versioned cache/index under the configured private cache root. Keys include source digest and audio converter version; index records retain profile, normalized resref and source provider provenance. Sharing a payload must not lose multiple source references. Audio changes do not invalidate model caches. Never copy the whole streamwaves library on startup.
9. Preserve current resolver precedence. A read-only probe on 2026-10-23 found 797 cross-provider WAV resref overlaps in each vanilla/K1CP reference profile, all BIF versus streamsounds, and no overlap between stream folders. This does not establish precedence for every possible mod; retain provenance and cover collisions synthetically. Category-aware lookup requires a future resource ADR if evidence warrants it.
10. Use Music, Voice and SFX buses, a mute option and deduplicated resource diagnostics. A playback flag is insufficient proof of sound: the smoke test must capture nonzero mixed samples, or explicitly report that the driver could not mix.
11. Automatic battle music is a core decision based on hostile combat involving the party. An explicit script battle switch takes precedence over automatic activation; stopping battle playback restores background music only when the background switch permits it. The effective state is published and deterministic. Music delay is native milliseconds between background plays, not a delay before initial playback.
12. Native saves preserve logical switches and track/volume selections through the existing presentation state. Restore rebuilds content-derived area/UTS metadata and selected voice resources, then the frontend restarts persistent playback from that logical state, including a currently speaking voice from its beginning with its saved pause state. No playback cursor or frontend random sequence is serialized, and a failed restore leaves existing playback intact. Save/content compatibility uses ADR-0031's existing version checks and a `cotoroid-content-v3` fingerprint containing audio metadata; session-derived sound seeds are excluded from the content digest. Protocol v13 checkpoints are refused by protocol v14 rather than silently migrated.

## Delivery and deferred work

Slice A is conversion/cache, existing cues and voices. Slice B is area defaults and sound objects. Slice C is automatic hostile-combat music and logical save integration. Lip sync is implemented in ADR-0034; footsteps, new combat effects, creature soundsets, UI sounds, movie audio, exact playback-position restoration and sound-object RNG continuation across saves are deferred.

Protocol changes receive a version bump and serde defaults for additive fields where possible. Event changes intentionally change hashes; frontend playback, cache failures and sound-object repeats do not. Content-derived audio, recordings and reports stay in the private cache and are never committed; committed fixtures are synthetic.
