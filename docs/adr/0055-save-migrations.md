<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0055: Save migrations

- **Title:** A Cotoroid save made under protocol 39 or later is migrated to the build's protocol, one registered step per protocol bump, instead of being refused.
- **Status:** Accepted (2026-11-16: saves from the current version are migrated from now on).
- **Date:** 2026-11-16
- **Protocol:** Unchanged (v39). No command, event or snapshot changes shape. (Amendment 1: v40, the first step. Amendment 2: v41. Amendment 3: protocol 41 is the baseline; steps 39 and 40 removed. Amendment 4: v42, step 41. Amendment 5: protocol 42 is the baseline; step 41 removed. Amendment 6: protocol 43 is the baseline; step 42 removed. Amendment 7: protocol 51 is the baseline; steps 43 to 50 removed.)
- **Save schema:** Unchanged. The container stays format version 1 and the payload stays CSB1. The content fingerprint is unchanged.
- **Amends:** ADR-0031 decision 5 (no migration), which this ADR replaces from protocol 39 on; ADR-0031 amendment 28 points here.
- **Spec:** `specs/saves.md` section 13.6.

## Context

ADR-0031 decision 5 made every protocol bump refuse every older save (`protocol:N`), and the practice since 2026-11-05 has been to delete the saves a bump strands. That was fine while every save was a test checkpoint that scripted runs could remake. Phase 4B closed on 2026-11-15 (a scripted run finished the game), and the next verification is play in Godot across many builds. A playthrough that is lost at every bump is not a playthrough.

The encoding already allows migration: CSB1 is self-describing (struct fields and enum variants are named in the payload; ADR-0031 decision 4), so a payload can be read and rewritten as a tree without the Rust types that wrote it. What was missing was the policy, a place for the steps, a way to keep the old saves to test them against, and a restore path that accepts a world it cannot reproduce byte for byte.

## Decision

1. **Steps, one per protocol bump.** `cotoroid_core::world_save::migrate::STEPS` lists one `Step` for each protocol from the floor to `PROTOCOL_VERSION - 1`, in order. A step reads protocol `from` and writes `from + 1`. It has:
   - `what`: what changed, in words (shown with the restore and in the table below);
   - `payload`: a rewrite of the payload tree `{ content, world, driver }` as a `CsbValue` (`cotoroid_save::native::csb::{to_value, from_value}`), with helpers to rename, set and remove fields by path and to visit every world, kept modules included (`migrate::tree::each_world`). An `Err` refuses the restore (`RestoreError::Migration`, code `migration:<from>`);
   - `world` (optional): a fix of each decoded world, current and kept, after the last step's tree is decoded into this build's types, for what only typed code can derive;
   - `content_digests`: true when the bump changes how a content-manifest digest is computed, so the saved digests cannot be compared with the profile's (decision 4).

   A bump that changes nothing in a save still registers a step, with `payload: migrate::unchanged`, so the chain from the floor has no gaps and each bump states that it looked.

2. **The floor is protocol 39.** `MIGRATION_FLOOR = 39`: saves written from this ADR on are migratable, as decided. Saves older than 39 are refused as before (`protocol:N`). A save from a newer build than this one is refused too. `world_save::protocol_refusal(protocol)` gives the refusal a frontend shows in a save list, or `None` for a save the build restores.

3. **The rule for every protocol bump** (enforced by tests):
   - register the step in `STEPS` (`the_registry_covers_every_protocol_from_the_floor` fails until it is there);
   - commit the new version's synthetic fixture, `crates/cotoroid-core/tests/fixtures/saves/protocol-<N>.cotsav`, written by running `a_fixture_exists_for_this_protocol` with `COTOROID_WRITE_SAVE_FIXTURE=1` (the test fails without it). A fixture is never rewritten: it is the only copy of what that build wrote;
   - `every_fixture_from_the_floor_restores_and_runs_on` restores every fixture from the floor in the new build (each older one through its steps) and runs it on 200 ticks deterministically. The fixture of the current protocol restores exactly, so a change to what a save holds without a bump fails it, which is the tripwire ADR-0031's byte check already gave;
   - restore the Cotoroid saves in a saves folder with the new build before the bump merges, and report the result.

   The fixture is the powers world of `tests/cotoroid_saves.rs` at tick 300: a cast, a timed effect, script continuations, combat rounds, a heartbeat and battle music are live. It is synthetic (rule 1: nothing from game content) and about 26 KB.

4. **Restore.** `restore_world_with` restores a save of the build's protocol exactly as before (every check of ADR-0031 decision 2). An older one it can migrate:
   - is migrated (`Migrations::payload`), decoded, fixed by the world hooks, and given the payload's semantic checks and the header-against-payload checks (tick, module, area, kept modules), as any save;
   - is not compared with its header's content fingerprint, its snapshot hash or its payload bytes: those were computed by the old build. The migrated manifest is compared with the profile's content instead: in `RestoreMode::Exact`, the content read again must give the fingerprint the migrated manifest gives (`content:fingerprint` otherwise, which `content_differs()` marks, so bringing forward may take it); in `RestoreMode::BringForward`, ADR-0031 amendment 26 applies unchanged, unsafe cases included;
   - is reattached in `BringForward` mode whatever the caller asked when a step has `content_digests`, since the old digests cannot be compared; what differs is then reported as brought forward, and unsafe state still refuses.

5. **A migrated world is a new run**, as a world brought forward is (ADR-0031 amendment 26, decision 7). `Restored::migrated` says so (`Migrated { from, to, steps, content_digests }`), and `Restored::header` is the run's: protocol the build's, `content_fingerprint` and `snapshot_hash` the migrated world's, and `start` the saved start line marked `| migrated from protocol <from> to <to>` (after any `brought forward` mark), so a later save or a replay never claims the old run's identity. The next save is an ordinary save of the build and restores exactly. A run resumed from a migrated save does not promise the same events as the old build would have produced: the bump changed behaviour, which is why there was a bump.

6. **Never silent.** Godot's load adds `migrated: <summary>: <steps>` to the run's notes and "Save updated from an older version of Cotoroid (…)" to the content toast; the save list no longer marks a migratable save as refused. The CLI prints `migrated: …` lines to stderr with the `brought forward:` lines (`module run --from-cotoroid-save`, `playtest run|sweep --from-cotoroid-save`). `saves cotoroid inspect` and the payload sweep (`check_payload`) migrate before they decode.

7. **Saves are no longer deleted at a bump.** The 2026-11-05 practice of deleting saves a bump strands applies only to saves below the floor. Seams of scripted runs are remade on request, as before (a migrated seam is a new run and does not reproduce the run's hashes).

## Steps

| From | To | What | Payload | World fix | Content digests |
|---|---|---|---|---|---|
| 39 | 40 | player settings nested under `World.settings` (2026-11-18, amendment 1) | `migrate::v39::nest_player_settings`: in the payload's `world` and in every value of its `transit.kept` map, the keys `difficulty`, `party_tactics`, `party_stances` and `enemy_tactics`, where present, move into a new `settings` struct with the same inner keys in that order; no `settings` key is added when none was present | none | no |
| 40 | 41 | engine-structure store saved sparse; kept worlds drop the run's state (2026-11-22, amendment 2) | `migrate::v40::sparse_struct_store`: the current world's `env.structs.inner.records` list becomes a map from handle (place + 1) to record, with `next` = length + 1; in every kept world (`transit.kept`) the list becomes an empty map with the same `next`, and `env.structs.spell_ids` is removed; in every world, `script.animations` becomes `{ tables, entities }` (ADR-0031 amendment 30); the content manifest's lists become indexes into `named` and `dialogues` (ADR-0031 amendment 31); every world's `items.stat.table` is removed (ADR-0031 amendment 32); the per-world animation tables are left as they are and pooled save-wide by the next save (ADR-0031 amendment 33); the diagnostic fields of ADR-0059 leave every world, the current world's becoming the `world.<name>` entries of a new payload `debug` section | `migrate::v40::shed_kept_worlds`: every kept world drops the run's state (ADR-0023 amendment 11); every world gets its geometry `blockers` from its GIT door and placeable descriptors (ADR-0031 amendment 29) | no |
| 41 | 42 | companion engagement setting removed (2026-11-25, amendment 4) | `migrate::v41::drop_companion_engagement`: in the payload's `world` and in every value of its `transit.kept` map (recursively), the key `companion_engagement` is removed from `settings`, and a `settings` struct left empty is removed too; a world without the key is untouched | none | no |
| 42 | 43 | conversation shot cycle and camera shot fields added (ADR-0029 amendment 11) | `migrate::unchanged` | none | no |
| 43 | 44 | KotOR II crafting: the upgrade-screen request gains `station`, `creation_disabled` and `upgrade_disabled`, left out at their defaults (ADR-0065) | `migrate::unchanged` | none | no |
| 44 to 49 | 45 to 50 | KotOR II crafting and screens, a container's last disturbance, the jump input, an ability refusal, lock blasting: fields left out at their defaults, or nothing saved | `migrate::unchanged` | none | no |
| 50 | 51 | short digests (ADR-0067 decision 6) | `short_digests`: each `digest` of the manifest's `named` and `dialogues` is cut to 16 characters | none | no |

Each later bump adds a row here with its step.

## Amendment 1 (2026-11-18): the first step, protocol 39 to 40

- **Why.** The player settings (difficulty, ADR-0056 party tactics, stances and enemy tactics) were four flat `World` fields carried across module changes by a pair of accessors and guarded by a source-scanning test. The proper version is one nested field. `World.settings: PlayerSettings` (`crates/cotoroid-core/src/settings.rs`) is saved with `#[serde(default, skip_serializing_if = "PlayerSettings::is_default")]`; each saved field inside keeps its own `default` and `skip_serializing_if`. `carry_from` clones the whole set. The host options, the dialogue skip policy (ADR-0018 amendment 5) and the minigame stand-in (ADR-0041), are `#[serde(skip)]` fields of the same struct: carried by the same clone, never saved, hashed or in a snapshot, and `is_default` ignores them, so they never change a save's bytes.
- **Protocol.** v40. No wire type changed; the bump marks the save change. Snapshot determinism hashes are version-neutral (ADR-0049 decision 13) and no pinned hash changed.
- **Where the worlds are.** A payload holds a serialised `World` in exactly two places: `world`, and each value of `world.transit.kept` (`BTreeMap<String, Arc<World>>`, written as a map of whole worlds; a kept world's own `kept` is empty but is walked the same way). `content` (the manifest) and `driver` hold none. The step walks those places by path and does not search the tree for the key names, so an unrelated struct field named `difficulty` (encounters, the content manifest) is never touched. It refuses (`migration:39`) a payload with no `world` struct, a world without `transit.kept` as a map, a kept key that is not a string, or a world that has both a flat setting and a `settings` field.
- **A world that saved no setting** (all at their defaults) gets no `settings` key, which is what protocol 40 writes, so a migrated default world re-encodes to this build's bytes.
- **Fixture.** `protocol-40.cotsav` (the powers world at tick 300, default settings). `protocol-39.cotsav` is unchanged and migrates through the step.
- **Tests.** `world_save::migrate::tests::step_39_nests_the_settings_of_the_world_and_every_kept_world`, `step_39_refuses_a_payload_not_shaped_as_protocol_39`; `tests/transitions.rs` `a_protocol_39_save_with_settings_in_the_current_and_a_kept_world_migrates` (different non-default settings in the current world and a kept one, written flat as v39 wrote them; migrated, restored, all four checked in both worlds, and the re-save equals this build's payload) and `host_options_carry_across_area_changes_and_are_not_saved`; the fixture tests above.

## Amendment 2 (2026-11-22): protocol 40 to 41, the sparse structure store

- **Why.** ADR-0012 amendment 24 releases engine structures nothing refers to, which leaves holes in the store, and stops a kept world saving its stale copy of the run's store. An end-game save of protocol 40 (97 worlds) held 2.43M records, 102 MB of its 222 MB; 2.37M of them were kept worlds' copies that are never read.
- **Protocol.** v41. No wire type changed; the bump marks the save change. Snapshot determinism hashes are unchanged.
- **The step** walks the same two places as step 39 (`world` and each value of `world.transit.kept`) by path. It refuses (`migration:40`) a payload with no `world`, a world without `env.structs.inner.records` as a list (a protocol-41 store is a map), or a world without `transit.kept` as a map. The current world's records keep their handles; nothing is released by the step itself: the first end-of-tick sweep after the restore does that.
- **Fixture.** `protocol-41.cotsav`. `protocol-39.cotsav` and `protocol-40.cotsav` are unchanged and migrate through the steps.
- **Tests.** `world_save::migrate::tests::step_40_makes_the_store_sparse_and_empties_kept_copies`; the fixture tests.

## Amendment 3 (2026-11-22): protocol 41 is the baseline

- **Why.** Every Cotoroid save was re-saved at protocol 41 in container format 2 (ADR-0060 amendment 1), which became the new baseline. No save of protocol 39 or 40 is left, so their steps have nothing to read.
- **Decision.** `MIGRATION_FLOOR` is 41 and `STEPS` is empty. The steps `migrate::v39` and `migrate::v40`, their tests and the fixtures `protocol-39.cotsav` and `protocol-40.cotsav` are removed; their rows stay in the step table above as history. A save below 41 is refused as `protocol:N`. The framework (decisions 1, 3 to 7) is unchanged: the next bump registers its step from 41 and commits its fixture, as before.
- **How the saves were converted.** Each save of protocol 39 or 40 was restored (through its steps) and saved again at its own tick under its own name, by the build of that time; the new file was checked to read as protocol 41, format 2, before it replaced the old one. A converted save is a new run (a migrated save always was, decision 5).
- **Tests.** The framework tests use synthetic steps; `protocol-41.cotsav` is the oldest fixture. Its container was converted to format 2 with its payload unchanged byte for byte (ADR-0060 amendment 1); its contents are not rewritten.

## Amendment 4 (2026-11-25): protocol 41 to 42, the companion engagement setting removed

- **Why.** ADR-0056 decision 16 (amended 2026-11-25) removed the `CompanionEngagement` setting; its rule is always on. Saves written since a2e88d57 (the Settings row was on by default) carry `companion_engagement` in the world's `settings` struct, and a restore refuses a payload that re-encodes to other bytes, so the key must be removed by a step, not ignored (saves are migrated, not deleted).
- **Protocol.** v42; `MIGRATION_FLOOR` stays 41. The command and snapshot field removed were added within v41.
- **Step.** `migrate::v41::drop_companion_engagement` (table above). A `settings` struct that the removal empties is removed, because a world with every saved setting at its default writes no `settings` key (`PlayerSettings::is_default`); a migrated default world re-encodes to this build's bytes. It refuses (`migration:41`) a payload with no `world`, a world without a `transit.kept` map, or a `settings` that is not a struct.
- **Fixture.** `protocol-42.cotsav` (the powers world at tick 300); `protocol-41.cotsav` is unchanged and migrates through the step.
- **Tests.** `world_save::migrate::tests::step_41_drops_the_key_from_the_world_and_every_kept_world`, `step_41_refuses_a_payload_not_shaped_as_protocol_41`; `cotoroid_saves::migration::a_protocol_41_save_with_the_companion_engagement_setting_migrates_adr0056`; the fixture tests.

## Amendment 5 (2026-11-25): protocol 42 is the baseline

- **Why.** Every Cotoroid save was re-saved at protocol 42, as for protocol 41 (amendment 3); no save of protocol 41 is left, so step 41 has nothing to read.
- **Decision.** `MIGRATION_FLOOR` is 42 and `STEPS` is empty. The step `migrate::v41` (`drop_companion_engagement`), its tests, the integration test `a_protocol_41_save_with_the_companion_engagement_setting_migrates_adr0056` and the fixture `protocol-41.cotsav` are removed; the step-table row for 41 stays above as history. A save below 42 is refused as `protocol:N`. The framework (decisions 1, 3 to 7) is unchanged: the next bump registers its step from 42 and commits its fixture, as before.
- **How the saves were converted.** Each save (none needing a bring-forward) was restored through step 41 to 42 and saved again at its own tick under its own name. The resumed run's hash was checked against the save's resume check, and the new file was checked to read as protocol 42 before it replaced the old one. A backup of the folder was kept. A converted save is a new run (a migrated save always was, decision 5).
- **Tests.** The framework tests use synthetic steps; `protocol-42.cotsav` is the oldest fixture and is not rewritten; `a_fixture_exists_for_this_protocol`, `every_fixture_from_the_floor_restores_and_runs_on` and `the_registry_covers_every_protocol_from_the_floor` run from 42.

## Amendment 6 (2026-12-07): protocol 43 is the baseline

- **Why.** Protocol 43 became the new baseline. Every Cotoroid save was re-saved at protocol 43, as for protocol 42 (amendment 5); no save of protocol 42 is left, so step 42 has nothing to read.
- **Decision.** `MIGRATION_FLOOR` is 43 and `STEPS` is empty. Step 42 (`migrate::unchanged`) and the fixture `protocol-42.cotsav` are removed; the step-table row for 42 stays above as history. A save below 43 is refused as `protocol:N`. The framework (decisions 1, 3 to 7) is unchanged.
- **How the saves were converted.** Saves not yet at 43 were restored through step 42 and saved again at their own tick under their own name. The resumed run's hash was checked against the save's resume check, both runs' next-tick hashes were compared, and the new file was checked to read as protocol 43 at the same tick before it replaced the old one. None failed. The originals were kept. The `.seam` sidecars still record the pre-conversion hashes.
- **Tests.** `protocol-43.cotsav` is the oldest fixture; `every_fixture_from_the_floor_restores_and_runs_on`, `the_registry_covers_every_protocol_from_the_floor` and `a_save_below_the_migration_floor_is_refused` run from 43.

## Amendment 7 (2026-12-16): protocol 51 is the baseline

- **Why.** The save format was open to useful changes once more, and the result became the new baseline. Protocol 51 is ADR-0067's.
- **Decision.** `MIGRATION_FLOOR` is 51 and `STEPS` is empty. Steps 43 to 50 and the fixtures `protocol-43.cotsav` to `protocol-50.cotsav` are removed; the step-table rows stay above as history. A save below 51 is refused as `protocol:N`.
- **How the saves are converted.** A build of this branch that still had the steps restored every Cotoroid save of both games and saved it again at its own tick, into a staging folder. Each new file had to read as protocol 51 with the same tick, module and profile, and the old and the new save had to give the same hash after the next tick. The originals are kept.
- **Tests.** `protocol-51.cotsav` is the only fixture; the tests named in amendment 6 run from 51.

## Consequences

- A bump costs a step and a fixture. Most bumps so far added protocol fields within a version or added saved fields skipped at their default (ADR-0031 amendments 4 to 6); those need `unchanged` or a one-line rename.
- A step that cannot be written (state the old build never had and no content can supply) refuses with `migration:<from>` and says why; the floor can be raised by a later ADR, never silently.
- Original KotOR saves (ADR-0008, ADR-0021) are unaffected: they are imported, not restored.
- Determinism: a migrated world is a deterministic function of the save, the steps and the content; `every_fixture_from_the_floor_restores_and_runs_on` checks two runs from one restore agree.

## Tests

- `cotoroid-save`: `native::csb::value_tests` (`a_tree_writes_back_the_bytes_it_was_read_from` by proptest, `arbitrary_bytes_never_panic_the_tree_reader`, path edits, the depth limit).
- `cotoroid-core` unit: `world_save::migrate::tests` (the registry covers every protocol from the floor; plans; a gap is `migration:N`; steps reach kept worlds; the current protocol passes through).
- `cotoroid-core` `tests/cotoroid_saves.rs` `migration::*`: a save one protocol old (a world field under another name) migrates and resumes with the same events at every tick to 700 as the run never saved; a `content_digests` step; a migrated save on other content is refused in Exact and brought forward on request; a missing step, a refusing world fix and a payload the step does not recognise are refused with their codes; the fixtures.
- `cotoroid-godot` `session_save::tests`: the save list refuses a protocol below the floor.

## Amendment 8 (2026-12-17): steps follow the save schema version; the public baseline

- **Why.** The public release starts a new save baseline (ADR-0068). A save's version was its protocol version, so every protocol bump needed a step and a fixture whether or not it changed a save, and a save change without a protocol bump was caught only by one small fixture.
- **Decision.** Decisions 1 to 3 now read "save schema version" for "protocol". `migrate::SAVE_SCHEMA_VERSION` is 1, `MIGRATION_FLOOR` is 1 and `STEPS` is empty. `Step::from` is a schema version; a save of a schema version the build does not migrate is refused as `schema:<N>` (was `protocol:<N>`), and `world_save::schema_refusal` replaces `protocol_refusal`. A migrated run's header has the build's schema and protocol, and its `origin.continued` is one higher (ADR-0031 amendment 48). The fixture rule of decision 3 applies to every schema bump: commit `save-<N>-k1.cotsav` and `save-<N>-k2.cotsav`, regenerate `schema-names.txt` and add the fixtures to `fixture-hashes.txt` (ADR-0068 decision 3). The powers-world fixture `protocol-51.cotsav` is removed.
- **Saves from before the release.** Container format 2 (protocol 51) is refused at the container (`pre-release:2`). The lab's saves were converted once, as for amendments 6 and 7: a build of the baseline branch with a temporary step read each format-2 save, restored it (brought forward where its content digests changed), and saved it again at its own tick into a staging folder; each new file had to read as format 3, schema 1, with the same tick, module and (renamed) profile, and the old and the new save had to give the same hash after the next tick. The step was then removed.
- **Tests.** `the_registry_covers_every_schema_version_from_the_floor`; `tests/save_schema.rs` (ADR-0068); `cotoroid_saves::migration::*` with synthetic steps from schema 0; `dialogue_staging::a_save_below_the_migration_floor_is_refused` (`schema:0`).

## Amendment 9 (2026-12-24): save schema 2

| From schema | To schema | What changed | Payload step | World fix | Content digests |
|---:|---:|---|---|---|---|
| 1 | 2 | an entity gains `hidden`, left out while false (ADR-0029 amendment 28); an action queue can hold `FollowObject` (ADR-0012 amendment 46) | `migrate::unchanged` | none | no |

- **Why a step for an addition.** A schema-1 save reads as it is. The names a save can hold changed, and ADR-0068 decision 3 makes that a new schema. A build of schema 1 refuses a save of schema 2 as `schema:2` instead of failing inside it.
- **Tests.** The fixtures `save-1-*.cotsav` migrate and run on; `save-2-k1.cotsav` and `save-2-k2.cotsav` hold a hidden creature and the player told to follow it.

## Amendment 10 (2026-12-24): save schema 3, the loops scripts leave running

| From schema | To schema | What changed | Payload step | World fix | Content digests |
|---:|---:|---|---|---|---|
| 2 | 3 | an entity keeps the looping clip a script left it in (`open_loop`: the clip, its speed, where the entity stood, when it runs out), left out while there is none | `migrate::unchanged` | none | no |

- **What was wrong.** A script's looping clip is one event, and only the frontend that saw it knew of it. After a load, and on coming back to an area, the cantina dancers stood still, the sleepers stood beside their beds and those who lay hurt or dead were on their feet, until a script played the clip again, if one did. Both games. In 412 such loops (every area of both games, 25 seconds after a first visit) none came back; now all but one do.
- **Decision.** The core keeps the loop on the entity (`cotoroid_core::open_loops`), by the rules a frontend ends it with, and gives the cue again (`World::open_loop_cues`) to a frontend that starts from a save or shows the area again. No rule reads it, and no event or snapshot changes.
- **Older saves.** They hold no loop: their people stand until a script moves them, as before.
- **Tests.** `open_loops::*`; `scripted_entities::a_loop_a_script_started_is_shown_again_after_a_load`; `save-3-k1.cotsav` and `save-3-k2.cotsav` hold a creature in a loop.
