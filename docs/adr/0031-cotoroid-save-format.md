<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0031: Cotoroid save format

- **Status:** Accepted (2026-10-23). Amended by Amendment 14: a pending fade and the body bag; Amendment 15: the conversation's facing state; Amendment 16 (2026-10-29): the facing kept at the start of a conversation; Amended by Amendment 18: party and faction state; the content fingerprint prefix is `cotoroid-content-v14`. Decision 5 is replaced from protocol 39 on by ADR-0055 (amendment 28).
- **Date:** 2026-10-23
- **Spec:** `specs/saves.md` section 13.
- **Builds on:** ADR-0006 (determinism), ADR-0008/0021 (original saves), ADR-0011/0012 (VM and scheduler), and the world-state contracts in ADR-0014 through ADR-0029.

## Context

An original KotOR save starts a world through the tolerant ADR-0021 importer; it cannot preserve Cotoroid's exact scheduler, RNG and action state. The playtest bot and a player need checkpoints that resume the simulation exactly, with content read from a legitimately obtained install. Cotoroid-native saves use a separate format and extension, `.cotsav`.

## Decision

1. **Save between ticks.** Serialize the whole `World` through serde, including entities, sheets, effects, inventories, party, queues and action ids, scheduler and VM continuations, dialogue, AI, combat, powers, presentation, locals, globals, current tick and recursively kept module worlds. Added world fields participate automatically when their types derive serde; unsupported types fail compilation. A save during script execution or with pending per-step output is refused. Existing skipped diagnostic counters in party and presentation restart at zero; they do not affect gameplay.

   The per-step output, script frames and party arrivals are transient. Content handles are rebuilt: script engine and registry, dialogue library, item templates, rules tables, talk table and module source. Module data, walkmesh, animations, sight and blocking indices and faction repute data are serialized. Dialogue cameras are recorded in the content manifest. RNGs are stored as seed, stream and word position, including combat dice; restore does not reseed or draw.

2. **Exact continuation.** Saving after tick N, restoring, then applying the same commands through M must produce the same events and snapshot at every subsequent tick as an uninterrupted run. Restore verifies both the saved snapshot hash (without events) and a byte-for-byte re-encoding of the payload. The resumable CLI runner saves its dialogue reply driver's next command id and answered prompts, so it does not answer the same prompt twice. Scheduled commands remain caller input; a resumed CLI run needs the same future command flags. `--ticks M` is the absolute final tick.

3. **Container and content identity.** (Format version 2, ADR-0060, stores the payload as a zstd frame; format 1 is still read.) Format version 1 has a fixed magic, readable JSON header, deterministic binary payload and SHA-256 trailer; section 13 specifies the bytes and bounds. The header includes protocol, profile, content fingerprint, module/area, tick, origin, kept modules, snapshot hash, payload size and digest. Restore refuses another protocol, another profile, changed or missing required content and malformed input with explicit errors. Tick, module, area and kept-module header fields must match the decoded world.

   The fingerprint hashes canonical manifest text with the profile. Per world it covers registry identity, program and dialogue digests, voice-over durations, talk digest, effective rules digest and named item-template digests. Rules are SHA-256 of CSB serialization of `RulesTables`: typed rows with retained extra columns, loaded table names and per-class attack/save maps. Templates hash canonical GFF bytes from retained fields plus the UTI's typed fields. This checks resolved semantics; it does not assert byte identity of every raw 2DA or identity of an entire installation. Digests detect corruption and differences; they are not signatures or authenticity checks.

4. **Encoding.** The payload uses CSB1, a self-describing serde encoding implemented in `cotoroid-save::native::csb`. Named fields and enum variants use an interned name table; maps are key/value pairs in deterministic iteration order. Integers use canonical varints where applicable and floating point values retain exact bits. Section 13 defines tags, limits and container lengths. Writes exclusively create a temporary file, sync it and rename it, so a stale/conflicting temporary file is refused and a failed write does not leave a partially written destination.

5. **Migration.** This implementation has no migration between format or protocol versions and refuses unsupported versions. CSB's named fields permit decoding an added field with `#[serde(default)]` and ignoring an unknown field, but successful decoding alone is insufficient: restore's exact re-encoding check still has to pass. Therefore schema evolution that changes encoded bytes requires an explicit migration and version policy in a later ADR. Missing required fields are errors. Never silently drop state or claim compatibility solely from a matching version number.

6. **Paths.** The optional `cotoroid_saves` config key defaults to a `cotoroid` folder in the lab's saves folder (since 2026-12-16 its `k1` folder, and `k2` for KotOR II: ADR-0064 amendment 7); a bare name resolves there. AGENTS.md rule 2 lists it as writable. Never write a native save into `inbox`, `own` or `community`, and never change an original save. Native saves remain private because their world state can contain game-derived data.

7. **Untrusted input.** Validate bounded lengths, tags, UTF-8, canonical varints, name references, depth and full consumption. Header limit: 1 MiB; payload: 256 MiB; CSB nesting: 256; names: 65,536 of at most 1 KiB each. Invalid inputs return errors. Synthetic malformed-input/property tests and the `cotoroid_save` fuzz target cover the parser.

8. **Frontend.** Godot delegates save/restore to the core. F5 quicksaves, F9 quickloads, `--load=<path>` starts a native save and `--from-save=<id>` uses the original-save importer. Input is reasserted after restore by the frontend. No frontend timing or playback state becomes simulation authority.

## Amendments and consequences

ADR-0012 amendment 2's sentence “A `Steer` is live input and is not saved” is superseded: the core steering intent **is saved**, because it is part of an exact checkpoint. The frontend reconciles held input after load. The same applies to any earlier non-persistence or future-save statements in ADR-0019, ADR-0022, ADR-0024, ADR-0025, ADR-0026 and ADR-0028: state now held by `World` is covered by decision 1. These amendments apply to native checkpoints, not to fields the original-save importer has never applied.

The save is tied to simulation schema, protocol and required content. It is a resumable checkpoint, not an original-game writer or evidence of faithfulness to the original. Tests in `crates/cotoroid-core/tests/cotoroid_saves.rs` check the continuation invariant with a cast, timed effect, running continuations, combat rounds, conversation/reply driver and following party member.

## Amendment 1: the world state of the first action, party and object changes (2026-10-23)

The changes that merged with this ADR added world state and content-derived structures. The rules of decision 1 held: state in `World` is saved by its serde derive, and what the module load derives from content is read again. The additions are:

- **Saved by serde:** the party selection screen and its pending exit script (`PartyState::screen`, `exit_pending`) and the control state's `screen_open` flag; the objects made at run time (`CreatedRecord`s) and the entity index `next_index` that the next object takes (handles are never reused, so the index is state, not a count of live entities); `ObjState::{corpse, last_move_target}`; `Action::MoveAway`, `MoveTo::force_ticks_left` and the interaction `Act::Security`; the lock and durability fields of `Interactable`; `CastAction::item`; `Job::DestroyItem`; `Item::props`; `PlayerSpec::skills`; `EventData::activation`; the presentation state's map; and the counters `World::use_stats` and `ObjectsStats` (tooling counters, saved so a resumed run's reports continue).
- **Read again from the profile on restore, and checked by digests that the content fingerprint covers (`cotoroid-content-v2`):**
  - the `CreateObject` templates (`ScriptState::spawn_templates`), the spawn catalog (`SpawnCatalog`, one prepared entry per template) and `plot.2da` (`PlotTable`). The manifest names every template by kind and resref with a digest of the template fields, of the script state a new object starts with and of the data the load resolved for it (model, head, interaction, sheet, perception, talents, name, animations); `plot` is a digest of the table's rows. The restore builds the templates with the function the install uses (`make_spawn_template`) and the catalog with `spawn_catalog::build`, on the template names the save lists (not on a new scan of the programs, which now include programs added during the run). The descriptors of the created entities are derived from the records and the catalog (`rebuild_created_descriptors`), not saved;
  - the party spawn kits (`PartyState::kits`): the manifest lists the templates, and each kit is built again with `party_kits::build_kit` and compared by a digest of the creature it makes and of the hook programs it runs;
  - the camera animations of each conversation (`LoadedDialogue::camera_animations`, ADR-0029 amendment 1): the manifest holds the digest of the animation lengths of the conversation's camera model, and the restore reads the model through the function the load uses (`model_animations_of`). Silent nodes last their camera animation, so a library that lost them would time the conversation otherwise.
- **Not saved because it cannot outlive a tick:** the shape and persistent-object iterators of a script run (`Frame::iterators`). A frame is created when a run starts and dropped when it ends; a `DelayCommand` or `AssignCommand` continuation resumes in a new frame with no iterator, so an iterator is never part of a continuation a save holds. `ScriptState::frames` stays empty between steps and a save inside a step is refused (decision 1).
- **Checked, not repaired:** the party table and the control state both hold whether the party screen is open; a save whose two flags disagree is refused (`mismatch`).
- **Caller input, not saved:** the scripts a tool forces to run at a tick (`World::force_script`, test-only). A run resumed from a save installs the same words; a tick the world has already stepped past queues nothing. The headless runner's frontend driver for `--party-select auto` is a function of the world and holds no state; the command ids it takes are in the saved driver state.

A changed template, kit, plot table or camera model is refused with `content:spawn template`, `content:spawn kit`, `content:plot table` or `content:dialogue`, naming the resource.

## Amendment 2: Actor staging, active camera directive, and protocol v15 (ADR-0033)

Protocol 15 payloads serialize dialogue actor staging (`Conversation::staging`) and the active camera directive (`Conversation::active_camera`). Content fingerprint prefix is `cotoroid-content-v3`, and dialogue content records (`DialogueRef`) extend to ordered stunt sources and their resolved animation source chains. Restoring reloads and compares these records before accepting the world; changed or missing stunt sources produce `content:dialogue` naming the stunt model. Protocol mismatch rejects older saves (such as protocol 14) before payload restoration. Container format version remains 1.

## Amendment 3: spawn kits carried from an earlier module (2026-10-25)

A spawn kit travels with the party across a module change (`party/carry.rs`), so the party table of the module entered can hold a kit whose creature template lives in the resources of an earlier module (the companion who was made available there). Decision 1 reads kits again from the profile for the module of the world being restored, and that module cannot give such a template: a save made after the first module change of the opening could not be restored in a new process (`content:spawn data`, required resource not found). No schema, header, fingerprint or protocol field changes. The rules are:

- The restore builds the kits the manifest names with the resources of the world's own module first. The templates that module cannot give are built with the resources of each other module of the manifest in turn, in the manifest's order (the current world first, then the kept modules), until none is left (`resolve_in_other_modules` in `world_save/content.rs`). The module is selected through the same `select` the programs use, and the world's own module is selected again afterwards. A template found in no module is the same `content:spawn data` error as before, naming the template.
- Which module gave the template is not saved. The digest of the kit in the manifest decides whether what was found is the creature that was saved (`content:spawn kit` otherwise), as for every other kit.
- A kit now holds every hook program of its creature, also those the engine of the module that built it already had (`party_kits::load_program`, `own`). The digest of a kit reads a hook program from the kit first and from the engine second, so a kit that left a program to the engine digested to another value when it was built again with another engine, and a kit spawned in the module entered lacked the program its hooks name. The digest value is unchanged for a program the engine had (same bytes); `add_program` still adds only what the engine lacks.

Pinned by `a_carried_kit_brings_its_hook_programs_to_the_module_entered` (`crates/cotoroid-core/tests/party_screen.rs`) and the unit tests of `resolve_in_other_modules`.

## Amendment 4: the commerce state, and what protocol v19 does to older checkpoints (2026-10-26)

ADR-0037 adds `World.commerce` (the party's credits, the stores of the module with their stock entries, the open store, the `ChangeItemCost` factors, the counters) and `Item.value` (the value of an item that carries its own fields). Decision 1 applies: both are serde fields of the world. The rules of this amendment keep the payload of a world that never met a store or a credit change **byte-identical** to the one the schema wrote before:

- `World.commerce` has `#[serde(default, skip_serializing_if = "Commerce::is_default")]`, and inside it every field is skipped at its default (`credits` at `None`, the maps empty, `open` at `None`, the counters at their default). A plain `#[serde(default)]` would write the field's name and an empty value into every payload and break the byte-for-byte re-encoding check of decision 2 for a checkpoint that was read from the old schema. The encoder counts the fields it writes (`Compound::written`), so a skipped field leaves no trace in the name table either.
- `Item.value` is skipped at 0. It is set only for an item read from a save's own fields (no template), so every item made from a template keeps the bytes it had.
- The stock of a store is ordinary items held by the store entity, so it is in the item store; the stock list, the rates and the flags are in `commerce.stores`. The content fingerprint is unchanged (`cotoroid-content-v3`): the stock templates are named item templates, and a changed price on one is `content:item template`.
- A UTM is read at module load only; nothing of it is read again on restore.

Checked: the payload of a checkpoint of the first module at tick 4,000 (no store, no credit change) has the same SHA-256 and size under protocol 18 and 19; only the header's protocol and the snapshot hash differ.

**Consequence for older checkpoints.** Decision 5 stands: no migration, and `restore_world` refuses a header whose protocol is not the build's before it reads the payload. Protocol 19 therefore refuses every checkpoint made under protocol 18 (`protocol:18`), as protocol 18 refused those of 14 (amendment 2). The payload of such a checkpoint would decode under this schema, but a world with stores would then restore with no store state (the module load that made the checkpoint did not read the UTMs), so a migration for a store module needs a reload, not a rewrite of the header. Checkpoints must be made again with the v19 binary. Pinned by `a_checkpoint_with_an_open_store_resumes_exactly`, `a_changed_stock_template_is_refused_on_restore` and `a_world_that_never_met_a_store_saves_no_commerce_state` (`crates/cotoroid-core/tests/stores.rs`).

## Amendment 5: item text, and what protocol v20 does to older checkpoints (2026-10-26)

ADR-0025 Amendment 2 adds `Item.text` (`Option<Box<ItemTexts>>`: the name and descriptions of an item that carries its own fields, with no template to read them from). Decision 1 applies: it is a serde field of the item. It has `#[serde(default, skip_serializing_if = "Option::is_none")]`, so the payload of a world with no such item is **byte-identical** to what it was (unit tests `an_item_without_text_saves_the_bytes_it_saved_before` and `an_item_with_its_own_text_round_trips`, `crates/cotoroid-core/src/items/store.rs`). An item made from a template keeps nothing: its text is the template's, content that is re-read by name on restore. The content fingerprint is unchanged. The determinism hash and every event carry only talk-table references, never a resolved string (ADR-0025 A2.5).

**Consequence for older checkpoints.** Decision 5 stands: no migration, and `restore_world` refuses a header whose protocol is not the build's before it reads the payload. Protocol 20 therefore refuses every checkpoint made under protocol 19 (`protocol:19`), as protocol 19 refused those of 18 (amendment 4). The payload of such a checkpoint would still decode under this schema, because the new field is skipped at its default, but a world whose events had been hashed under 19 could not be compared under 20 anyway. Checkpoints that are needed must be made again.

## Amendment 6: item handles across modules, and what it does to older checkpoints (2026-10-26)

ADR-0025 Amendment 3 changes how item handles are numbered (stable across a module change, never reused within a run). The saved state needs no new structure: every `ItemStore` is already saved with its counter (`next`), its items by handle and the order of each inventory, in the current world and in every kept one (decision 1), and a handle that does not start at 0 or leaves gaps is an ordinary value. Restoring keeps every handle (`item_handles_survive_a_save_and_restore_in_the_current_and_kept_worlds`: a current world and a kept one with handles 12, 500 and 7, 9; the restored stores equal the saved ones, the high-water mark is 501, and the restored world encodes to the very bytes it was read from).

- **One field is added: `ItemStats::id_collisions`**, the count of carried items that could not keep their handle. It has `#[serde(default, skip_serializing_if = "is_zero_u64")]`, so a world with no collision (which is every world the rule governs) has **the bytes it had before** (`a_world_with_no_id_collision_saves_no_collision_counter`). A plain `#[serde(default)]` would have written the name and a 0 into every payload and broken the byte-for-byte re-encoding check of decision 2 for a checkpoint read from the old schema.
- **The content fingerprint is unchanged** (`cotoroid-content-v3`). Handles are state, not content.
- **No protocol bump.** `PROTOCOL_VERSION` stays 20, so `restore_world` does not refuse a checkpoint made by a build before this change. Its payload decodes. Its worlds are numbered each from 0, so a transition made after restoring it can meet a handle the world entered already holds; the carried item then gets a fresh handle and `id_collisions` counts it (ADR-0025 A3.5). Nothing is lost or duplicated, but the stability of Amendment 3 starts with a run made again.
- **Hashes.** See ADR-0025 A3.4: the determinism hash of a run that names an item after a module change moves with the handles; the save and restore invariant of decision 2 (a world saved and restored gives the same events as the one never saved) is not affected, and holds for the new numbering.


## Amendment 7: the attack-variant stream, and what the fingerprint bump does to older checkpoints (2026-10-26)

ADR-0022 amendment 4 adds saved combat state:

- **`CombatState::variants`** (`VariantStream`): the attack-variant generator as seed, stream (3) and word position, through the same `RngPosition` serde as the combat dice (decision 1: "RNGs are stored as seed, stream and word position"), and a draw counter. It is always present, so every payload gains the field and its bytes.
- **`Combatant::last_attack_variant`** (`Option<u8>`): `#[serde(default, skip_serializing_if = "Option::is_none")]`, so a creature that never attacked keeps the bytes it had.
- **`CombatStats::reactions`** (a map of counters): `#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]`, and `presentation.stats` gains the key `cutscene_reaction_no_clip` only when it is bumped. Counters are not hashed.

Decision 2 holds: saving after tick N, restoring and applying the same commands gives the same events and snapshot, including the clips (`a_save_in_the_middle_of_a_fight_replays_the_same_attack_variants`, which also checks that the restored world re-encodes to the bytes it was read from). `PROTOCOL_VERSION` stays 20.

**The content fingerprint prefix goes from `cotoroid-content-v4` to `cotoroid-content-v5`.** What the fingerprint covers (content) is unchanged. The prefix is bumped so that a checkpoint written before this amendment is refused up front with a `content` mismatch, instead of decoding and failing the byte-for-byte re-encoding check, because its payload has no variant stream (decision 5: no migration). `cotoroid-content-v4` is named in ADR-0036 section 7 and ADR-0035; read it as v5 from now on. Checkpoints that are needed must be made again.

## Amendment 8: the animation rows in the content manifest, and the fingerprint bump to v6 (2026-10-26)

ADR-0029 amendment 2 makes the animation argument of `CutsceneAttack` a row of `animations.2da`, so the catalog (`CombatAnimationCatalog`) keeps the `name` column by row. The catalog is not saved: it is read again from the profile on restore (`rebuild_load_content`). What changes is the manifest:

- **`WorldContent::combat_animations` is the digest of the reaction entries and of the row names** (`combat_animations_digest`: `(entries, row_names)`), so a profile whose `animations.2da` names a row differently is refused on restore as `combat animations: catalog`, with the same check as before. The field keeps its name and type; its value changes for every world.
- **The content fingerprint prefix goes from `cotoroid-content-v5` to `cotoroid-content-v6`.** The digest above would change every fingerprint anyway; the prefix is bumped so that a checkpoint written before this amendment is refused up front with a `content` mismatch (as amendment 7 did), not after a partial read. `cotoroid-content-v5` (named in ADR-0036) reads as v6 from now on.
- **No payload, schema or protocol change.** The world's serde fields, `PROTOCOL_VERSION` (20) and the container are unchanged; only checkpoints (and playtest recordings, whose header holds `world_content`) made before this amendment are refused. They must be made again.

Pinned by `the_animation_rows_are_part_of_the_content_fingerprint` (`crates/cotoroid-core/tests/presentation.rs`).


## Amendment 9: creature speeds and the start-up ramp, and the fingerprint bump to v7 (2026-10-27)

ADR-0015 amendment 6 gives every creature its own walk and run speeds from `creaturespeed.2da` and adds a start-up ramp. Decision 1 applies; what it touches in a save:

- **Saved by serde, already in the schema:** `Entity::speed_mm_per_tick` and `Entity::walk_mm_per_tick`. They hold the new per-creature values from the load, so a save made after this amendment carries them and restores them as they are (they are state, not content to be read again).
- **Saved by serde, a new field:** `Entity::ramp_ticks`, the ticks the entity has moved without a stop (`u8`, 0 to 12). It has `#[serde(default, skip_serializing_if = "is_zero_u8")]`, the same device as amendment 4: an entity that is idle, held or just arrived has the counter at 0 and encodes with no trace of it, so the payload of a world in which nothing moves is byte-identical to the one the schema wrote before. The encoder counts the fields it writes, so a skipped field leaves nothing in the name table either.
- **Read again from the profile on restore:** nothing new. `Prepared::gait` (the speeds of a `CreateObject` template) is derived at the load from the same two tables and is not part of the template digest: the entity of a created object stores its own speeds, so a changed table changes the speeds of objects made after the restore only, like any other content read at run time.
- **The party spawn kits** hash their entity (`kit_digest`: `&c.entity`), so the digest of every kit changes with the speeds.
- **The content fingerprint prefix goes from `cotoroid-content-v6` to `cotoroid-content-v7`.** The kit digests change every fingerprint of a world with a party, and the speeds of the creatures in an older checkpoint would be the old provisional 75 and 30. The prefix is bumped so that an older checkpoint is refused up front with a `content` mismatch, not restored with the old speeds beside the new ones or refused later by `content:spawn kit`. `cotoroid-content-v6` reads as v7 from now on.
- **Old checkpoints and recordings.** Every Cotoroid save and every playtest recording (whose header holds `world_content`) made before this amendment is refused. They must be made again. No migration is written (decision 5): the speeds of an old world could be rewritten from the tables, but its tick-by-tick history would not be the one the new rules produce, and the point of a checkpoint is the exact continuation.
- **No schema, container or protocol change.** `PROTOCOL_VERSION` (21) and the container (format version 1) are unchanged.

Pinned by `the_animation_rows_are_part_of_the_content_fingerprint` (`crates/cotoroid-core/tests/presentation.rs`, which now reads the `cotoroid-content-v7` prefix) and `a_save_in_the_middle_of_the_start_up_ramp_resumes_exactly` (`crates/cotoroid-core/tests/cotoroid_saves.rs`: a save on every tick of the ramp resumes with the very steps of the uninterrupted run).

## Amendment 10: the item texture variation

Armour bodies (`specs/module-loading.md` "Armour bodies") need the `TextureVar` of a body item, which `Item` did not keep. Decision 1 applies. `Item` gains **`texture_variation: u8`** (0 when the template names none; the presentation rule reads 0 as 1), with `#[serde(default, skip_serializing_if = "is_zero_u8")]`, the device of amendments 4, 5 and 9. An item without a texture variation (every item of the synthetic worlds, every weapon, every item whose template has no `TextureVar`) encodes with no trace of the field, so the payload of a world that holds none is **byte-identical** to what it was; a payload written before the field decodes with 0. Pinned by `an_item_without_a_texture_variation_saves_the_bytes_it_saved_before`, `an_item_with_a_texture_variation_round_trips` (`crates/cotoroid-core/src/items/store.rs`) and `an_items_texture_variation_survives_a_save_and_restore` (`crates/cotoroid-core/src/world_save/tests.rs`, which also checks that the restored world re-encodes to the very bytes it was read from).

- **Not changed:** `PROTOCOL_VERSION` (24), the container, the content fingerprint prefix (`cotoroid-content-v7`; the item template digest hashes the retained GFF and the typed fields it always did, so it does not move) and the determinism hash (the snapshot and events carry no body model or texture; `equipping_armour_does_not_move_the_determinism_hash`, `crates/cotoroid-core/tests/body_appearance.rs`). Older checkpoints are not refused.
- **A checkpoint of a world that holds a body item with a `TextureVar`** gains the field for that item only. A world made before this amendment restores with 0 for it, which the rule reads as variation 1; nothing else about it changes.
- **No table is saved for the rule.** The letter (`baseitems.2da` `bodyvar`) and the appearance columns are read from the rules tables, which are content digested in the manifest (`RulesTables` digest) and read again on restore; `BodyAppearance` is never stored.

## Amendment 11: the random-walk action, the walk stream and floor items, and the fingerprint bump to v8

ADR-0012 amendment 11 adds a queued action and a random stream; ADR-0025 amendment 5 adds floor items. Decision 1 applies; what they touch in a save:

- **Saved by serde, a new enum case:** `Action::RandomWalk(RandomWalk { target: Option<Position>, pause_left: u32, legs: u32 })` on an object's action queue. A queue that holds none encodes as before.
- **Saved by serde, a new field:** `ScriptEnv::walk`, the `ActionRandomWalk` stream (stream 4 of the world's generator) as seed, stream and word position, with `#[serde(default, skip_serializing_if = "Option::is_none")]`: it exists from the first draw, so a world in which no creature walked at random encodes with no trace of it (the device of amendments 4, 5, 9 and 10). It travels across module changes with the rest of the environment (`transition.rs` clones `env`).
- **Saved by serde, a new field:** `ObjectsState::floor_items` (`BTreeMap<EntityId, FloorItem>`, the model resref of each floor container), with `#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]`. The floor entity, its item and its open state are the generic entity, item and interaction state; the descriptor (`created_descriptors`) is derived on restore from the created records and this map.
- **Not saved:** the new counters (`random_walk_*` in `ObjectsStats`, `floor_*` in `ItemStats`) are `#[serde(skip)]`.
- **The content fingerprint prefix goes from `cotoroid-content-v7` to `cotoroid-content-v8`.** The item templates found through `CreateItemOnFloor` call sites join `item_templates` (the digest of a world whose scripts call it differs), and a checkpoint or recording made by an older build has no walk stream and no floor record, so its queued world would continue under rules it never ran. The prefix is bumped so that every older checkpoint and recording is refused up front with a `content` mismatch. `cotoroid-content-v7` reads as v8 from now on. No migration is written (decision 5).
- **Determinism hash.** The hash is events plus snapshot; the bump alone moves no hash. The new behaviour does, in a world that calls the routines.
- **No schema, container or protocol change.** `PROTOCOL_VERSION` (24) and the container (format version 1) are unchanged.

Pinned by `the_animation_rows_are_part_of_the_content_fingerprint` (`crates/cotoroid-core/tests/presentation.rs`, which now reads the `cotoroid-content-v8` prefix), `a_random_walk_in_a_leg_and_in_a_pause_resumes_exactly` and `a_floor_item_taken_by_the_player_resumes_exactly` (`crates/cotoroid-core/tests/cotoroid_saves.rs`: a save every few ticks, mid-leg and mid-pause, before and after the container is opened and emptied, resumes with the very steps of the uninterrupted run; the restore also re-encodes the payload byte for byte).

## Amendment 12: the galaxy map state, and the fingerprint bump to v9 (ADR-0040)

ADR-0040 adds the galaxy map to the world. Decision 1 applies; what it touches in a save:

- **Saved by serde, a new field:** `World::galaxy` (`GalaxyState`): the available mask, the selectable mask (`u32` each, bits as the routines left them, bits no planet row owns included), the selected row (`i32`, -1 before the first `ShowGalaxyMap`), the point count (`u32`, 16 unless an original save said otherwise), the screen (`Option<MapScreen { here, open }>`, so a map that is open or waiting at the save is restored open or waiting) and a flag for a pick whose selection script has not run yet (an `apply` between the command and the next step). It has `#[serde(default, skip_serializing_if = "GalaxyState::is_default")]`, the device of amendments 4, 5, 9, 10 and 11: a world that never met the map (no routine called, no original `GlxyMap`) encodes with no trace of the field and no name in the name table, so its payload is byte-identical to what the schema wrote before. `GalaxyState::is_default` compares the state and ignores the counters.
- **Not saved:** the counters (`GalaxyStats`, `#[serde(skip)]`) and the planet table (`World::planets`, `#[serde(skip)]`): `planetary.2da` is content, read again from the profile on a restore (`rebuild_load_content`) like the journal texts, and is **not** in the manifest or the fingerprint. The restore checks that the open screen of the world and the control state's flag agree (a save in which exactly one of them is open is refused with a `Mismatch`), and that the party selection screen and the map are not both open.
- **Read again from the profile on restore:** the galaxy-map selection script (a content script) is an ordinary loaded program of the world whose scripts call `ShowGalaxyMap` (it is loaded at module load by the scan of `module/party_kits.rs`), so it is in the manifest's program list by name and digest and read again like every program.
- **The content fingerprint prefix goes from `cotoroid-content-v8` to `cotoroid-content-v9`.** An older checkpoint or recording holds a world whose galaxy-map routines were fallbacks (a console that opens nothing, a `GetPlanetAvailable` that answered 0), and a world aboard the party's ship gains a program. The prefix is bumped so that every older checkpoint and recording is refused up front with a `content` mismatch. `cotoroid-content-v8` reads as v9 from now on. No migration is written (decision 5). `PROTOCOL_VERSION` is 25 in the same change (ADR-0040), which would refuse them anyway; the prefix keeps the two contracts independent.
- **Original saves.** `PARTYTABLE.res` `GlxyMap` is applied to a world started from an original save (ADR-0021): the available mask (raw), the selected row and the point count; the selectable mask starts clear. `party.galaxy_map` is no longer a not-applied category; the unowned mask bits are counted as `party.galaxy_mask_unowned_bits`.
- **Determinism hash.** The hash is events plus snapshot. The bump to protocol v25 moves every hash (the snapshot carries `protocol_version`); the behaviour of a run that never opens the map is otherwise unchanged.

Pinned by `an_open_galaxy_map_resumes_and_choosing_after_the_restore_runs_the_script` and `a_world_that_never_met_the_map_saves_no_galaxy_state` (`crates/cotoroid-core/tests/cotoroid_saves.rs`: a save on each of nine ticks around the request, the opening, the pick and the script's run resumes with the very steps of the uninterrupted run; the restored world re-encodes to the same bytes; a default world's payload holds no `galaxy` name), `the_animation_rows_are_part_of_the_content_fingerprint` (`crates/cotoroid-core/tests/presentation.rs`, which now reads the `cotoroid-content-v9` prefix) and `a_synthetic_original_glxy_map_sets_the_available_planets_and_the_selected_one` (`crates/cotoroid-core/tests/galaxy_save.rs`).

## Amendment 13: the creature rating on the sheet, and the fingerprint bump to v10 (ADR-0026 amendment 5)

ADR-0026 amendment 5 (experience for kills) adds one field to the saved world and it is a save-schema change (AGENTS.md rule 9). Decision 1 applies; what it touches in a save:

- **Saved by serde, a new field:** `Progression::challenge_rating` (`i32`), the creature's `ChallengeRating` in hundredths, read from the UTC and the GIT instance (and from the creature structs of an original save) and kept on every creature sheet, the player's and the companions' included. It is written only when it is not 0 (`skip_serializing_if`), so a sheet without a rating re-encodes to the bytes it had. The kill-experience counters in `EffectStats` are `serde(skip)` and not saved.
- **The content fingerprint prefix goes from `cotoroid-content-v9` to `cotoroid-content-v10`.** A checkpoint or playtest recording made by a v9 build holds creature sheets without the rating, so a kill after its restore would pay nothing, and the digests of the spawn templates in its manifest hash the sheet. Every v9 checkpoint and recording is refused up front with a `content:` error. The container (format version 1) and the protocol (v25) are unchanged.
- **Determinism hash.** Events plus snapshot; the fingerprint string is not in it. A run's hash changes only through the awards (ADR-0026 amendment 5).

Pinned by `the_rating_and_the_award_survive_a_cotoroid_save` (`crates/cotoroid-core/tests/kill_experience.rs`) and the prefix check in `crates/cotoroid-core/tests/presentation.rs`.

## Amendment 14: a pending fade, the body bag, and the fingerprint bump to v11 (ADR-0025 amendment 6)

ADR-0025 amendment 6 (bodies that fade) adds saved state and it is a save-schema change (AGENTS.md rule 9). Decision 1 applies; what it touches in a save:

- **Saved by serde, new:** `Job::Fade { entity }` in the scheduler's queue (ADR-0012 amendment 12); `ObjectsState::corpses` (`CorpseStats`, counters; left out of the payload while it is the default); the bag, which is an ordinary entity at the handle `EntityId { index, generation: 1 }` of the body it replaces, with its pack in the item store, its record in `ObjectsState::created` and its model in `floor_items` (amendment 11 of this ADR already saves those). `ScriptState`'s `ObjState::corpse` (the `SetIsDestroyable` flags) was saved already. The body-bag table (`BodyBagTable`) is static content, read again at module load and not saved.
- **The content fingerprint prefix goes from `cotoroid-content-v10` to `cotoroid-content-v11`.** A checkpoint or playtest recording made by a v10 build holds dead creatures with no pending fade, so their bodies would lie for ever after the restore, and its replays would not reproduce the removal of bodies. Every v10 checkpoint and recording is refused up front with a `content:` error. The container (format version 1) and the protocol (v25) are unchanged.
- **A handle with a generation above 0** can now appear in a world and so in a save: the entity map, the item store's owners and the created records are keyed by the full `EntityId`, which serde already carried.
- **Determinism hash.** Events plus snapshot; the fingerprint string is not in it. A run's hash changes through the fades, the bags and the sight rule (ADR-0022 amendment 8).

Pinned by `a_pending_fade_survives_a_cotoroid_save` (`crates/cotoroid-core/tests/corpse_fade.rs`: a save made 30 ticks after a death restores, fades the body at the same tick, makes the same bag and hashes the same as the uninterrupted world) and the prefix check in `crates/cotoroid-core/tests/presentation.rs`.

## Amendment 15: the conversation's facing state, and the fingerprint bump to v12 (ADR-0018 amendment 6)

ADR-0018 amendment 6 adds saved state to the dialogue. Decision 1 applies; what it touches in a save:

- **Saved by serde, new, all with `#[serde(default, skip_serializing_if = ...)]`:** `Conversation::last_line` (`Option<LineRoles>`, left out while `None`), `Conversation::facing_restore` (`Vec<FacingRestore>` in entity order, left out while empty), `DialogueState::carried_facing` (the same list type) and `DialogueState::carried_until` (`Option<Tick>`). `FacingRestore` is an entity, a position, the facing found and the facing the conversation gave. Lists kept in entity order and options only, so the order is deterministic.
- **Bytes.** A world outside a conversation, and outside the six ticks after one, writes none of the four fields: its payload has exactly the bytes it had, and decision 2's byte-for-byte re-encoding still holds for a payload written by a v11 build (it decodes with the fields at their defaults and re-encodes without them). Pinned by `a_world_outside_a_conversation_saves_no_facing_state` (`crates/cotoroid-core/tests/dialogue_facing.rs`: none of the four names is in the payload before a conversation or after one).
- **The content fingerprint prefix goes from `cotoroid-content-v11` to `cotoroid-content-v12`.** By the byte rule alone a bump would not be needed, because older checkpoints still decode and re-encode. It is needed by decision 5: decoding "alone is insufficient" and state is never silently dropped. A v11 checkpoint taken inside a conversation, or in the six ticks after one, holds a conversation that has not kept the facings it turned, so restored by this build it would finish without turning the player back and differ from the same run uninterrupted (decision 2 would not hold across the versions); and a playtest recording made by a v11 build does not replay here, because its hashes lack the facings. Both are refused up front with a `content:` error. The container (format version 1) and the protocol (v25) are unchanged.
- **Determinism hash.** Events plus snapshot; the fingerprint string is not in it. A run's hash changes through the facings of the player and the party after a cinematic conversation and through the listener of lines with none named.

Pinned by `a_save_made_mid_conversation_restores_when_it_ends`, `a_save_made_while_the_facings_wait_restores_them` and the prefix check in `crates/cotoroid-core/tests/presentation.rs`.

## Amendment 16: the facing kept at the start of a conversation, and the fingerprint bump to v13 (2026-10-29, ADR-0018 amendment 7)

- **No schema change.** The same four fields as amendment 15. `Conversation::facing_restore` now holds the player and every party member from the start of a conversation, so a save made inside any non-bark conversation writes it.
- **The prefix goes from `cotoroid-content-v12` to `cotoroid-content-v13`,** by decision 5, as in amendment 15. A v12 checkpoint taken inside a conversation holds only the entities the conversation had turned, with the facing it gave them, not the facing at the start; restored by this build it would end differently from the same run uninterrupted. v12 recordings lack the new facings in their hashes. Both are refused with a `content:` error, and every Cotoroid save made by a v12 build has to be made again. The container (format version 1) and the protocol (v25) are unchanged.

Pinned by the prefix check in `crates/cotoroid-core/tests/presentation.rs` and `a_save_made_mid_conversation_restores_when_it_ends`.

## Amendment 17: a carried item's template is read from the module it came from (2026-10-30)

An item carried into a module keeps its template: the world adopts the template from the module it left (`items/carry.rs`). The manifest lists that template by name and digest like any other. The restore read every template with the save's own module current, so the adopted one was missing there, or shadowed by a different file of the same name in that module's archive. Every save holding an item carried out of another module was refused (`content:item template`).

- **Decision.** A template the save's module does not give with the saved digest is looked for in the save's other modules, in the manifest's order, as programs (ADR-0027 decision 4) and spawn kits already are. The digest decides: the first copy whose digest matches is taken, and a template that no module gives with the saved digest is still refused, as "another item template" if some module held it under another digest, else "missing or unreadable". `ReloadReport::item_templates_from_other_modules` counts the templates found that way.
- **No schema change and no fingerprint bump.** The bytes of a save are unchanged, and a save the restore accepted before is restored the same way, since the save's own module is still read first. Saves made since `24c88e1` that were refused now restore.
- **Limit.** The fallback reaches only modules the save keeps a world for. A template adopted from a module whose world the save no longer holds would still be refused. No such case is known.

Pinned by `a_template_carried_from_another_module_is_read_from_that_module_on_restore` and `a_carried_template_changed_in_its_module_is_refused_on_restore` in `crates/cotoroid-core/tests/item_transition.rs`. Both use an install laid out as a real one, with each module in its own archive. A test that stacks both modules' files into one layer, so it could not see the failure.

## Amendment 18: party and faction state, and the fingerprint bump to v14

Twenty-four routines whose calls were fallbacks are implemented (`specs/party.md` section 14). Decision 1 applies; what it adds to a save:

- **Saved by serde, new, all with `#[serde(default, skip_serializing_if = ...)]`:** `NpcSlot::state_saved` (`SaveNPCState`; left out while `false`), `PartyState::pending_switch` (`Option<i32>`, a `SwitchPlayerCharacter` asked during a scene; left out while `None`), `ObjState::encounter_inactive` (`SetEncounterActive`, or an encounter placed with `Active` 0; left out while `false`), `ObjState::map_pin_enabled` (`Option<bool>`, `SetMapPinEnabled`; left out while `None`), `BlockingState::last_door` and `last_creature` (what last stopped each mover, for `GetBlockingDoor` and `GetBlockingCreature`; maps, left out while empty), and one new variant at the end of `Action`: `Action::Quick(QuickAct)` (`Surrender`, `Lock(entity)`, `Bark(strref)`; the queued forms of `ActionSurrenderToEnemies`, `ActionLockObject`, `ActionBarkString`).
- **Bytes.** A world that never calls one of these routines (and meets no door or creature that stops a walker) writes none of the new names: its payload has exactly the bytes it had, and decision 2's re-encoding holds for a payload written by a v13 build. Pinned by `a_world_that_never_meets_the_new_state_saves_none_of_its_fields` (`crates/cotoroid-core/tests/mechanics_66b.rs`). Note `last_door`/`last_creature` appear once a mover has been stopped by a door or a creature, which ordinary play does; such saves differ from those of a v13 build, which the bump refuses anyway.
- **The content fingerprint prefix goes from `cotoroid-content-v13` to `cotoroid-content-v14`,** by decision 5. A v13 checkpoint holds a world where these calls did nothing: a restored v13 world would answer `GetEncounterActive`, `GetBlockingDoor` and the queued forms differently from the same run on this build, and its encounters that content places inactive would fire. Every v13 checkpoint and recording is refused up front with a `content:` error. The container (format version 1) and the protocol are unchanged by this amendment.
- **Behaviour changes that move hashes.** An encounter set inactive (or placed with `Active` 0) fires no `TriggerEntered`/`TriggerExited` and no `OnEntered`/`OnExit`. `SurrenderToEnemies` is unchanged (its body moved to `World::surrender_to_enemies_of`).
- **Determinism hash.** Events plus snapshot; the fingerprint string is not in it. A run's hash changes only through the inactive encounters and through scripts whose calls now act.

Pinned by `the_new_state_survives_a_save_and_the_restored_world_runs_on_identically` (`crates/cotoroid-core/tests/mechanics_66b.rs`: a save with a saved NPC state, an inactive encounter, a map pin, a queued bark and a waiting switch restores, re-encodes to the same bytes and runs on with the same events) and `the_animation_rows_are_part_of_the_content_fingerprint` (`tests/presentation.rs`, which now reads the `cotoroid-content-v14` prefix).

## Amendment 19: effects with a rule, and the fingerprint bump to v15

ADR-0026 amendment 6 adds effect kinds. Decision 1 applies; what it adds to a save:

- **Saved by serde, new:** the `EffectKind` variants `Poison`, `Immunity`, `DamageResistance` (with its `absorbed` count), `DamageReduction`, `DamageImmunityIncrease`, `DamageImmunityDecrease`, `Regenerate`, `Haste`, `Slow`, `Concealment`, `MissChance`, `Disguise`, `AssuredHit`, `AssuredDeflection`, `Invisibility`, `TrueSeeing`, `SeeInvisible`, `Entangle`, `Frightened`, `ForceResistanceIncrease`, `ForceResistanceDecrease`, `SpellImmunity`, `ModifyAttacks` and `StateKind::Choked`, inside a creature's saved effect list. No field is added to any struct.
- **Bytes.** A world that never holds one of these effects writes none of the new names: its payload has exactly the bytes it had. Pinned by `the_new_kinds_survive_a_save_of_the_effect_state_and_run_on_identically` (`crates/cotoroid-core/tests/mechanics_67a.rs`).
- **The content fingerprint prefix goes from `cotoroid-content-v14` to `cotoroid-content-v15`,** by decision 5. A v14 checkpoint holds a world where these constructors were refused and counted; restored by this build, a poison, resistance or immunity that content applies later would behave differently from the same run uninterrupted, and the derived sheet of a creature with a passive feat differs (saves, maximum hit points), so a recording of a v14 build does not replay. Every v14 checkpoint and recording is refused up front with a `content:` error. The container (format version 1) is unchanged; the protocol wire additions are recorded in ADR-0026 amendment 6 (v29).
- **Later changes** add saved fields that default and are skipped while empty under v15 and say so in their own amendments.
- **Behaviour changes that move hashes.** A creature with a conditioning, Jedi defence or toughness feat has higher saves or maximum hit points; a wielded weapon's focus feat adds 1 to the attack roll and its specialisation feat 2 to the damage; `GetSpellSaveDC` includes the Wisdom modifier; poison, regenerate, damage resistance and the others act.

## Amendment 20: a resumed run sends the future words with their original ids

**Defect.** A command script is numbered by position in the whole script (`number_commands`, from 1). The command line drops the words at or before a save's tick on a resume, so the remaining words were numbered from 1 again and reached the core with other `CommandId`s than in the uninterrupted run. The ids are in the `CommandResult` events, accepted commands as well as rejected ones, and the events are in the determinism hash. The snapshots and the snapshot chain matched at every tick; only the hash of the events after the save differed, and only when a scripted word came after the save (for example the first word after a save at tick 300,000, `--party-select 314697:6,8`, was rejected `no_party_selection`). The code is in `module_cmd.rs` and `cotoroid_saves.rs`: the defect is old. The reply driver's ids were never affected (decision 2: `DriverState::next_id` is saved).

**Decision.** The ids are client input, so the save keeps them with the client's state:

- `DriverState` gains `script: Vec<ScriptMark { tick, id }>`, the ticks and ids of the scripted commands still to be sent when the save was made, in script order. It is `#[serde(default, skip_serializing_if = "Vec::is_empty")]`: a driver with no marks encodes to the very bytes it had before, and a save made before this amendment decodes with no marks and re-encodes unchanged (decision 5's byte rule holds). The content fingerprint stays at v15 and the container, the protocol and the determinism hash are unchanged: the fingerprint exists to refuse saves whose restored world would diverge, and the world of such a save restores exactly; only the ids a later run gives its words can differ, and those are reported (below).
- `module run --save-at` writes the driver whenever a plan is set or a scripted word is still to come (before: only with a plan) and fills the marks from the script it runs.
- `module run --from-cotoroid-save` gives the future words (tick above the save's) the saved ids when their ticks equal the marks' in order (`continue_script_ids`). If they do not (another number of words, other ticks, or a save without marks), the words keep their positional ids and the run prints `WARNING: the N command words after tick T are not the M the save was made with ...`: its hash is then not the save's `resume check`.

Pinned by `a_resumed_run_sends_the_future_words_with_the_ids_of_the_uninterrupted_run` (accepted and rejected commands after the restore; the positional numbering is shown to give another hash, the snapshot chain equal) and `a_driver_without_script_marks_encodes_as_it_did_before` (`crates/cotoroid-core/tests/cotoroid_saves.rs`).

**Not covered.** A frontend that numbers its commands with its own per-process counter (the Godot stepper) has the same property; nothing there compares event hashes across a restore.

## Amendment 21: Pazaak state, and the fingerprint bump to v16

ADR-0043 adds the Pazaak match to the world. Decision 1 applies; what it adds to a save:

- **Saved by serde, new:** `World.pazaak` (`PazaakState`: the match asked for or in progress with both sides' tables, hands, stage, delay and stake; `last_result`; the draw counter `draws`; an end script waiting; the chosen side deck) and the protocol types it holds (`PazaakCard`, `PazaakCardKind`, `PazaakStage`, `PazaakSide`, `PazaakTableCard`, `PazaakSetOutcome`). The field is `#[serde(default, skip_serializing_if = "PazaakState::is_default")]`; the tooling counters and the test hook for forced draws are `#[serde(skip)]`.
- **Not saved:** the opponents' decks (`pazaakdecks.2da`): content, read again on a load and a restore, like the planet table.
- **Bytes.** A world that never calls `PlayPazaak` writes none of the new names: its payload has exactly the bytes it had. Pinned by `a_world_that_never_met_pazaak_saves_no_pazaak_state` (`crates/cotoroid-core/tests/pazaak.rs`).
- **Restore check.** The modal screens must agree with the control state: at most one of the party selection screen, the galaxy map and the Pazaak match is open, and the control state's `screen_open` is true exactly when one is.
- **The content fingerprint prefix goes from `cotoroid-content-v15` to `cotoroid-content-v16`,** by decision 5. A v15 checkpoint holds a world where `PlayPazaak` and `GetLastPazaakResult` were unbound fallbacks and the end script was not loaded; restored by this build, a script that calls them would behave differently from the same run uninterrupted. Every v15 checkpoint and recording is refused up front with a `content:` error. The container (format version 1) is unchanged; the protocol additions are recorded in ADR-0043 (v30).
- **Later changes** add saved fields that default and are skipped while empty under v16 and say so in their own amendments.

Pinned by `a_save_in_the_middle_of_a_match_resumes_exactly` (`crates/cotoroid-core/tests/pazaak.rs`: saves at eleven ticks around the request, the wager stage, the turns and the end of the match restore, re-encode to the same bytes and run on with the very hashes of the uninterrupted run) and `the_animation_rows_are_part_of_the_content_fingerprint` (`tests/presentation.rs`, which now reads the `cotoroid-content-v16` prefix).

## Amendment 22: survival state, and the fingerprint bump to v17 (ADR-0027 amendment 8)

ADR-0027 amendment 8 adds the survival rules. Decision 1 applies; what it adds to a save:

- **Saved by serde, new:** `World.survival` (`SurvivalState`: `no_rest`, the area's `NoRest` byte; `last_player_died`). The field is `#[serde(default, skip_serializing_if = "SurvivalState::is_default")]`; the regeneration table (content, read again on a load and a restore like the planet table), the "party down sent" flag and the counters are `#[serde(skip)]`.
- **Not saved:** a downed member (it is a dead creature, and the revival is derived from sheets and the combat window), the party down (derived), the regeneration phase (keyed on the tick number).
- **Bytes.** A world with the area's `NoRest` clear and no player death writes none of the new names. Pinned by `a_world_that_never_met_survival_saves_no_survival_state` (`crates/cotoroid-core/tests/survival.rs`).
- **The content fingerprint prefix goes from `cotoroid-content-v16` to `cotoroid-content-v17`,** by decision 5: a v16 checkpoint restored by this build would revive and regenerate where the uninterrupted v16 run did not. The protocol version moves to 31 in the same change, so every earlier checkpoint and recording is refused up front. The container (format version 1) is unchanged.
- **A later change** adds its defaulted, skipped fields under v17 and says so in its own amendment.

Pinned by `the_animation_rows_are_part_of_the_content_fingerprint` (`tests/presentation.rs`, now reading the `cotoroid-content-v17` prefix).

## Amendment 23: wider facing restore, longer corpse linger, and the fingerprint bump to v18 (2026-10-31)

No saved field changes. Two provisional constants that a resumed run replays change value:

- **Facing restore** (ADR-0018 amendment 7 note): `FACING_RESTORE_RADIUS_MM` 50 → 1000 and `FACING_HANDOVER_TICKS` 6 → 90. A v17 checkpoint taken inside or just after a conversation would turn the party back where the uninterrupted v17 run did not.
- **Corpse linger** (ADR-0025 amendment 6 note): `CORPSE_LINGER_TICKS` 180 → 1800. Pending fade jobs are saved with absolute due ticks, so a v17 checkpoint would fade its queued bodies 3 s after death and new ones after 30 s.
- **The content fingerprint prefix goes from `cotoroid-content-v17` to `cotoroid-content-v18`,** by decision 5, so v17 checkpoints and recordings are refused up front. The container (format version 1) and the protocol version are unchanged.

Pinned by `the_animation_rows_are_part_of_the_content_fingerprint` (`tests/presentation.rs`, now reading the `cotoroid-content-v18` prefix).

## Amendment 24: the player spec and sheet fields of character creation, and the fingerprint bump to v19 (2026-11-01, ADR-0044)

- **Saved fields.** `PlayerSpec` (inside `SheetOrigin::Player`) gains `name`, `portrait`, `feats` and `creation`; `CreatureSheet` gains `name`. All are `#[serde(default)]` and skipped while unset, so a world without them encodes to the bytes it had and a v18 payload decodes with them unset and re-encodes unchanged (decision 5's byte rule holds; no migration). The container (format version 1) and the protocol are unchanged.
- **The content fingerprint prefix goes from `cotoroid-content-v18` to `cotoroid-content-v19`,** by decision 5. A v18 checkpoint restores exactly (its sheet is restored as saved, and the level-1 fill never runs on a restored sheet), but a v18 recording replays from its spec, and this build gives that spec its level-1 picks, so the replay would diverge from the run it records. Every v18 checkpoint and recording is refused up front with a `content:` error.

Pinned by `the_animation_rows_are_part_of_the_content_fingerprint` (`tests/presentation.rs`, now reading the `cotoroid-content-v19` prefix).

- **Saved by serde, new (2026-11-04):** `FactionState::surrendered` (ADR-0012 amendment 14) and `DialogueStats::journal_xp_paid` (ADR-0018 amendment 10), both skipped while empty or zero, so a save without them encodes the same bytes and no format version changes.

## Amendment 25: the mod set in the header, and `modded` saves (2026-11-10, ADR-0054 decision 10)

- **Header field.** `NativeHeader` gains `mod_set`: the applied mod-set fingerprint (full lowercase SHA-256) of a save made on the `modded` profile. It is written **only when present**, so the header of every `vanilla`, `k1cp` and tool save is byte-identical to one written before, and an older header reads with it absent. The profile name was already in the header (`profile`). The container (format version 1), the payload, the content fingerprint and the protocol are unchanged.
- **Restore.** The fixed profiles still refuse each other (`RestoreError::Profile`). A save made on `modded`, or loaded on it, is only a difference of mod set: `world_save::profiles_compatible` lets it through and `world_save::save_difference` names the difference, which the Godot adapter adds to the run's notes and the CLI prints to stderr as a `warning:` line. It is never refused for that alone; the content check of decision 3 still refuses a save whose scripts, conversations, item templates, tables or talk table differ.
- **Later saves** of a restored run record the run's own profile and mod set, not the restored header's.

Pinned by `the_mod_set_is_recorded_additively_and_only_warns_on_restore` (`world_save/tests.rs`) and `the_mod_set_field_is_additive` (`cotoroid-save`, `native/container.rs`).

## Amendment 26: bringing a save forward onto other content (2026-11-10, ADR-0054 decision 10)

Decision 3 refuses a save unless every digest of its content manifest reads the same from the profile. ADR-0054 decision 10 promised that a save from another mod set "loads with a warning ... never refused only for that"; amendment 25 relaxed only the header's profile check, so an unmodded `k1cp` save still failed on the talk table with Play with mods on. This amendment adds a second restore mode. Nothing changes for a save whose content matches.

1. **Exact restore stays the default and the first try.** `restore_world` is `restore_world_with(.., RestoreMode::Exact)` and behaves exactly as before: the same checks, the same first-difference `RestoreError::Content`, byte-for-byte reproduction of the payload and the snapshot hash. In `RestoreMode::BringForward` a save whose content reads the same takes the very same path and checks (`matching_content_brought_forward_is_the_exact_restore`: same header, same world, the save of it is the very file). No protocol, payload, fingerprint prefix or simulation hash changes.

2. **Bringing forward.** Where content differs, the restore takes the profile's version instead of refusing: the saved version first, wherever the save's modules hold it (as the exact restore looks for a carried program or template), then the version the world's module reads, then another module's; a resource the profile no longer has is left out. Every manifest kind, with its decision:

   | Manifest kind | Decision | Why |
   |---|---|---|
   | `registry` (the `nwscript.nss` fingerprint) | **unsafe** | Every saved action id, engine-structure value and continuation's call into the engine would mean something else under another table. |
   | `programs` | take current; **unsafe** for a program that saved suspended state points into | A continuation holds an instruction offset and a stack image of the program it was captured from; resumed in other code it would run garbage (`run_continuation` would drop it, losing the work). A changed program nothing suspended refers to is static code. |
   | `dialogues` (DLG digest, the voice-over lengths of its timing, the camera model's animations, the stunt sources) | take current; **unsafe** for the conversation in progress (`DialogueState::active` of any world) | A conversation in progress holds a node and entry index, offered replies, timing and staging read from the saved DLG and its models. |
   | `cameras` (the area's static cameras by `CameraID`) | kept as saved | World data the library holds; it comes from the saved manifest, not the profile, and cannot differ. |
   | `module`, `audio` | cannot differ | Digests of the saved module view, which is world state and not read again. |
   | `talk` (`dialog.tlk`) | take current (or none) | Stateless strings; saved state holds strrefs only. |
   | `rules` (the effective rules tables) | take current | Static data; saved state refers to rows by index, which a mod keeps (see risks). |
   | `combat_animations` (`animations.2da`, `combatanimations.2da`) | take current | Static mapping; an attack in progress holds its computed timings. |
   | `item_templates` | take current; a template the profile lacks is left out | Items in inventories and on the floor carry their own copies; a template is read only to make a new item, and one not found is refused (`TemplateUnavailable`) as for any name the load did not find. |
   | `spawn_templates` (the `CreateObject` templates and the catalog's prepared data) | take current; a missing one is left out (`RebuildSpec::lenient`) | Objects already made keep their saved state; their descriptors are rebuilt from the catalog as on every restore. |
   | `encounters` (ADR-0053 static data) | take current | `EncounterRuntime` holds counts, ticks and entity ids, never an index into the static data. |
   | `plot` (`plot.2da`) | take current | Static table. |
   | `kits` (spawn kits) | take current; **unsafe** for a kit the profile cannot build | A party member is built from it. |

   Data a restore already reads again from the profile without pinning it (the area's minigame, journal definitions, planets, regeneration rates, Pazaak decks, shields, placeable names, door destinations, body bags) is taken from the profile in both modes, as before. Module resources (GIT, ARE, LYT, walkmeshes) are not pinned and never read again on restore: the saved world is the module's state, so a mod's change to them shows in modules entered afresh, not in the current or kept ones.

3. **Where suspended VM state lives** (`world_save::forward::suspended_programs`). Only `cotoroid_ncs::vm::Continuation` holds a program reference with an instruction offset and a stack image, and it is saved in exactly these places, in the current world and every kept one: the scheduler's `Job::Continuation` (`DelayCommand`, `AssignCommand`; `ScriptState::queue`); `Action::DoCommand` (`ActionDoCommand`) in the action queues of the module object, the area object and every object (`ScriptState::{module, area, objects}`); and `Action::DoCommand` in the player's combat orders (`CombatState::orders`, ADR-0047). A script run in progress (`ScriptState::frames`) never outlives a tick and is not saved (decision 1). Everything else names programs by resref only (hooks, heartbeats, conversation node scripts, `ExecuteScript`) and runs the current version. A continuation counts only when the save could have resumed it (its program and digest are in the saved manifest), and is unsafe when the restored engine no longer holds that digest under that name.

4. **Closure.** In a world whose programs or conversations were taken in another version or left out, the programs and conversations are closed over what the new versions name, as the module load does (`module::close_brought_forward`: `ExecuteScript` targets by constant name, the scripts a conversation names, the conversations a script names), so a fix that adds a node script works at once. New item or `CreateObject` templates named only by a changed script are not added until a module is loaded afresh.

5. **Report.** `restore_world_with` returns `Restored::brought_forward: Option<BroughtForward>`: `changed` lists every item that differs (`ContentChange { kind, name, change: Changed | Added | Removed }`, the worlds merged, found by comparing the saved manifest with the one the restored world gives, so no kind is missed; an unnamed difference is reported as `content other`), the save's and the new content fingerprints, and the new start line; `summary()` counts them in words (`talk table, 12 conversations, 3 scripts`). A refusal is `RestoreError::Unsafe(Vec<UnsafeItem { kind, name, why }>)` with every unsafe item found (code `unsafe`); `RestoreError::content_differs()` marks the refusals bringing forward may help with.

6. **What is checked.** A brought-forward world does not reproduce the save's snapshot hash, payload or fingerprint (the talk table alone changes resolved text), so those three checks are skipped once something differs; the payload's semantic checks (`validate`), the header-against-payload checks, the manifest-against-world checks and the modal-screen agreement still run. The restored world is a deterministic function of the save and the content (`a_world_brought_forward_runs_deterministically`).

7. **A new run.** After bringing forward, the world's content manifest is the current content's, so the next save pins it and restores exactly (`a_changed_item_template_is_brought_forward_and_the_next_save_pins_it`). The run is a new run: `Restored::header` carries the brought-forward world's `content_fingerprint` and `snapshot_hash`, and its `start` is the saved start line marked `| brought forward from content <old 16> to <new 16>` (`forward::forward_start`), which later saves record (ADR-0017 decision 3, ADR-0021 decision 5: a replay refuses another start). The CLI's run header adds `brought forward to content <new 16>`. A playtest scenario records `bring_forward: true` (left out while false, so other recordings are unchanged) and a replay applies it.

8. **Fallback: the save's own content.** When bringing forward is unsafe or unwanted, a save can be loaded on the content it was made with, for that game only: `ResolvedConfig::profile_of_save(profile, mod_set)` builds it (for `modded`, `ModSet::pinned` reads the save's mod set by fingerprint, whatever `APPLIED` names). It is offered only when it can be opened: the profile is `vanilla`, `k1cp` or `modded`; a `modded` save's resolved index is still under `<cache_root>/mods/resolved/<fp>/`; and that content's asset cache exists (`session_save::own_content`). The game then records the save's profile and mod set in its later saves.

9. **Frontends.**
   - **Godot** (`session_save::{check_saved, open_saved_with, LoadMode}`, `CotoroidWorld.{save_from_other_content, check_saved, load_saved_mode, content_note, running_profile}`, `scripts/save_forward.gd`). The exact load is the first try. On the title, a save whose header names another profile or mod set is checked first by a trial restore that is dropped; one whose header matches loads exactly, and if that fails because its content differs the module scene goes back to the title with the choice (`LAUNCH.set_choice`). The pause menu and the death screen try the exact load and ask only when it fails for content. The dialog, in the UI kit's modal style, names the save's and the current content and counts the changes, with [Bring forward] [Load without mods] (or "Load with its mods" for a modded save) [Cancel]; when bringing forward is unsafe it says why and offers only the fallback and Cancel; the fallback button shows only when the save's own content can be opened. Never silent: the actions toast says what was brought forward or that mods are off for this game, and the log lists every item. A game on its save's own content keeps to that profile for its later loads and lists until the scene closes; the Play with mods setting is not changed.
   - **CLI.** `module run --from-cotoroid-save` and `playtest run|sweep --from-cotoroid-save` take `--bring-forward` (refused without a save start). Without it a content refusal names the flag; with it every item is printed to stderr as a `brought forward: <change> <kind> <name>` line.

10. **Risks.** Rows a mod removes or renumbers in a rules table (feats, spells, appearances) that saved state refers to are taken as they are; the readers of those tables treat a missing row as absent, but nothing is checked at restore. A changed conversation that the saved world had queued to start (`ActionStartConversation`) starts in its new version. A changed `CreateObject` template applies only to objects made after the restore.

Pinned by `crates/cotoroid-core/tests/cotoroid_saves.rs` `bring_forward::*` (matching content is the exact restore; talk table, rules, item template, conversation and program brought forward; a conversation in progress, a `DelayCommand`, an `ActionDoCommand` and another `nwscript.nss` unsafe; a new script a changed conversation names brought in; the next save pins the new content as a new run; determinism), `world_save::forward::tests`, `cotoroid-resources` `a_pinned_mod_set_ignores_applied_and_needs_its_index`, `cotoroid-godot` `session_save::bring_forward_tests` and `godot_headless_save_forward_modal`, and the CLI's `a_content_refusal_names_the_bring_forward_flag` and `bring_forward_needs_a_cotoroid_save_start`.

## Amendment 27: a carried spawn kit is looked for until a module builds the saved one (2026-11-14)

Amendment 3 took a carried kit from the first module of the manifest that could build its template, and let the digest check decide. A module can hold another creature under the same template name: one module has its own version of a companion's template, so a save made after it, in a module that has none, built the companion's kit from that module and was refused (`content:spawn kit`) although another module of the manifest builds the saved one. No schema, header, fingerprint or protocol field changes. The rules are now:

- A kit the world's own module builds as another creature than the saved one (digest differs) is looked for in the other modules too, as one it cannot build is.
- The other modules are asked in the manifest's order, as before. A kit is settled by the first module that builds it with the saved digest. A kit some module built, but none as saved, keeps the last one built, and the digest check names it (`content:spawn kit`) as before; a kit no module builds is still `content:spawn data`, required resource not found.
- Bringing forward (amendment 26) is unchanged: a kit no module builds is unsafe; a kit built as another creature is taken as built.

Pinned by `a_kit_built_as_another_creature_is_looked_for_further` and `a_kit_no_module_builds_as_saved_is_not_reported_missing` (unit tests of `resolve_until_saved` in `world_save/content.rs`).

## Amendment 28: save migrations replace decision 5 from protocol 39 on (2026-11-16, ADR-0055)

Decision 5 ("no migration between format or protocol versions") and the "Consequence for older checkpoints" paragraphs of amendments 4 and 5 hold only for saves older than protocol 39. From protocol 39 on, a save of an earlier protocol is migrated by the registered steps of ADR-0055 and restored as a new run, instead of refused. Decision 2's exact-continuation checks (snapshot hash, byte-for-byte re-encoding, the header's content fingerprint) still apply to every save of the build's own protocol; a migrated save is checked as ADR-0055 decision 4 says. The container stays format version 1 and the payload CSB1; nothing in a save changes.

## Amendment 29: a module's geometry is built again on restore, not saved (2026-11-22: smaller saves)

- **Why.** A save audit found that each world saved its geometry three times: the area walkmesh (`ModuleStatic.walkmesh`), its protocol copy (`ModuleView.walkmesh`), and the sight index (ADR-0024), plus the blocking index (ADR-0015). All of it comes from content at the module load and nothing changes it afterwards. In an end-game save (97 worlds) that was about 49 MB of 93 MB.
- **Decision.** `ModuleStatic.walkmesh`, `PerceptionState.sight` and `BlockingState.index` are `#[serde(skip)]`, and `ModuleView.walkmesh` is written empty. The module load records two things it already had:
  - `ModuleStatic.blockers`: each GIT door and placeable with its model and its placement at load. A door destroyed since then is still listed, so the indexes are the same.
  - `ModuleStatic.geometry`: the SHA-256 of the CSB of (walkmesh, sight index, blocking index).
- **Restore.** For each world, `content::rebuild_derived` calls `module::rebuild_geometry`. It reads the area's LYT and room WOKs and `surfacemat.2da` again, then the door DWKs and placeable PWKs at the recorded placements. It uses the same two functions as the load (`area_walkmesh`, `blocker_indexes`), so the result is identical, and compares the digest:
  - **Exact restore:** a different digest is `RestoreError::Content { what: "geometry", name: <area> }`.
  - **Bringing forward:** the profile's geometry is taken and the area is listed as a `geometry` change, so the run is a new one.
  - A world migrated from protocol 40 has no digest and takes what is built.
- **Not changed.** The rest of the view stays saved: rooms, polygons, cameras, audio, lighting and entity descriptors. It is small, and for a run started from an original KotOR save it came from that save's GIT, which the profile does not hold.
- **Report.** `ReloadReport.geometry` counts the worlds rebuilt; `geometry_changed` names the areas brought forward with other geometry.
- **Older saves.** The protocol 40 to 41 step (ADR-0055 amendment 2) gives every world its `blockers` from its GIT door and placeable descriptors, at their positions now. One destroyed before the save is left out, since nothing records where it stood. A migrated world is a new run.
- **Tests.** `transitions::the_geometry_is_built_again_on_restore_and_checked`: the current and a kept world, a placeable destroyed at load, a run on after a return compared with the straight run, other room geometry refused, then brought forward.

## Amendment 30: animation tables are saved once per world (2026-11-22: smaller saves)

- **Why.** `ScriptState.animations` maps each entity to the animation table of its model: lengths and events from the MDL and its supermodels. Entities of one model share one `Arc` in memory, but the encoding wrote every entity's table out again. That was 17.75 MB of a 45 MB end-game save, the same table appearing up to 839 times.
- **Decision.** The field is saved as `{ tables, entities }`: each distinct table once, in the order an entity first names it, and each entity's index into `tables`. The restore shares one `Arc` per table. Equal tables are merged by value, so two entities whose separate models give the same table share one; tables are read-only, so nothing can tell the difference.
- **Considered and not done.** Not saving the tables and re-reading every model on restore would remove the rest. But a party member's model may have been read under another module (as kits are), so that would need a digest per model and a search across modules. The repeats left across worlds are what compression removes (stage 3 of the plan).
- **Older saves.** The protocol 40 to 41 step converts each world's map the same way (`migrate::v40`).
- **Tests.** `script::state::shared_tables::tests::equal_tables_are_saved_once_and_shared_after_a_restore`; the save fixtures; `transitions::a_protocol_39_save_with_settings_in_the_current_and_a_kept_world_migrates`.

## Amendment 31: the content manifest saves each name and digest once (2026-11-22: smaller saves)

- **Why.** Each world's manifest entry lists its programs, conversations, item templates, `CreateObject` templates and spawn kits by name and digest. A module change merges the whole script engine (ADR-0027 decision 4), so each world listed nearly every program of the modules before it. An end-game save repeated the same pairs across 97 worlds: 16.9 MB, 170,633 program entries.
- **Decision.** The save body writes the manifest as `{ named, dialogues, worlds }`:
  - `named`: each distinct (name, digest) pair once.
  - `dialogues`: each distinct conversation reference once.
  - `worlds`: each world's lists as indexes into those tables.
  
  Tables are filled in the order first met. The manifest in memory, its `canonical_text`, its fingerprint and every check of the restore are unchanged. Only the encoding changes (`world_save/manifest_serde.rs`). Programs, templates and kits share `named`, since a name with the same digest is the same resource.
- **Older saves.** The protocol 40 to 41 step converts the manifest tree the same way (`migrate::v40`).
- **Tests.** `world_save::manifest_serde::tests::shared_pairs_are_saved_once_and_the_manifest_comes_back_whole`; `world_save::migrate::tests::step_40_makes_the_store_sparse_and_empties_kept_copies`; the save fixtures.

## Amendment 32: the item table is built again on restore, not saved (2026-11-22: smaller saves)

- **Why.** `ItemStatic.table` holds `baseitems.2da` and the tables the item layer reads with it: the property cost tables, property names and meanings, `upgrade.2da` and the saber crystals of `upcrystals.2da`. It comes from content at the module load and nothing changes it afterwards. Every world saved it whole, the same table in each: 1.71 MB of a 16.6 MB end-game save.
- **Decision.** `ItemStatic.table` is `#[serde(skip)]`. The module load records `ItemStatic.table_digest`, the SHA-256 of the table's CSB. The load and the restore build the table with one function (`module::base_item_table`).
- **Restore.** For each world, `content::rebuild_derived` calls `module::rebuild_item_table` and compares the digest:
  - **Exact restore:** a different digest is `RestoreError::Content { what: "item table", name: <area> }`. Another `baseitems.2da` is already refused by the rules digest (decision 3), which is checked first; this check covers the tables only the item layer reads.
  - **Bringing forward:** the profile's table is taken and the area is listed as an `item table` change.
  - A world migrated from protocol 40 has no digest. It takes what is built and records its digest, as its load would have. A world with no module (never built by a module load) records none, so it re-encodes to the bytes it was restored from.
- **Older saves.** The protocol 40 to 41 step removes `items.stat.table` from every world (`migrate::v40`).
- **Report.** `ReloadReport.item_tables` counts the worlds rebuilt; `item_table_changed` names the areas brought forward with another table.
- **Tests.** `transitions::the_item_table_is_built_again_on_restore_and_checked`: the current and a kept world, the table absent from the payload, both digests back after a restore, another `upgrade.2da` refused, then brought forward.

## Amendment 33: animation tables once per save; audio track lists read again (2026-11-22: smaller saves)

- **Why.** After amendment 30, each world saved its distinct animation tables once, but the same tables came again in every world: the party's models are in almost every module. In the end-game save that was 4.31 MB of tables, about 3.8 MB of it copies. Every world also saved the whole `ambientmusic.2da` and `ambientsound.2da` as its view's track lists (0.24 MB), which nothing changes after load.
- **Animation tables.**
  - The save body becomes `{ content, animations, world, driver }`. `animations` is the pool: every distinct table of the current world and its kept worlds, once, in the order an entity first names it (each world's entities in order, then its kept worlds by name, depth first).
  - Each world's `script.animations` is written as `{ entities }`, indexes into the pool.
  - A world encoded on its own (outside a save) still writes `{ tables, entities }`.
  - The reader takes both forms: a world with tables of its own uses them, one without uses the pool. A protocol 41 save written before this amendment, or migrated from protocol 40, therefore still reads; its next save writes the pool.
  - On restore, worlds share one `Arc` per table across the whole save.
  - The pool is kept on the encoding or decoding thread only for the duration of one body (`script::shared_tables`).
- **Audio track lists.**
  - `ModuleView.audio.music_tracks` and `ambient_tracks` are written empty.
  - The module load records `ModuleStatic.audio_tracks`, the SHA-256 of the two lists' CSB.
  - The restore reads both tables again (`module::rebuild_audio_tracks`). A different digest is `content:audio tracks` on an exact restore. Bringing forward, the profile's lists are taken and an `audio tracks` change is listed.
  - A world without a recorded digest takes what is read and records its digest.
- **Not done.** Walkable polygons look saved twice (`ModuleView.polygons` and `ScriptState.polygons`), but the script copy changes at run time: a destroyed trigger is removed, a placed trap adds one. It is state, not a copy.
- **Tests.** `transitions::animation_tables_are_pooled_and_audio_tracks_read_again`; the protocol 39 migration test; the save fixtures.

## Amendment 34: kept modules get their content after the load (2026-11-22: faster save loads)

- **Why.** A save holds every module of the run, and a restore builds each one's content again from the files (scripts, conversations, kits, geometry, tables: amendments 29-33 moved more of it out of the save). An end-of-game save has 97 worlds. After the shared builds above, its core restore still took 9 to 13 s, of which 7 to 8 s were the kept modules, which the player does not see until they go back to one.
- **Decision.** An exact load may build the current world's content at once and the kept modules' after it. Nothing in the save, the manifest, the snapshot hash or the run changes: the content is what the files give, whenever it is built.
  - `world_save::restore_world_deferring`: every check of an exact restore on the current world (its content's digests, the fingerprint over a manifest whose kept entries are the saved ones, the snapshot hash, the payload encoded again byte for byte). It returns `Restored::deferred` (`DeferredKept`), and the world holds a `DeferredContent` that refuses until its caller replaces it. A migrated save, one brought forward, or one with no kept module restores in full and returns none.
  - `world_save::attach_deferred` builds the kept modules' content on copies of them, with its own resource stack, and checks it as an exact restore does (each digest while it is read, then the kept worlds' manifest against the saved one). It reads and changes nothing of the running world.
  - `World::install_deferred_kept` puts each built world in place of the kept one when that is still the very world the restore left (`Arc::ptr_eq`), between ticks, and clears the world's `DeferredContent`.
  - **A module change into a kept module that has no content yet** asks the world's `DeferredContent` (`TransitionState.deferred`, never saved) inside the tick's transition phase, and waits for it. An error refuses the change (`TransitionRefusal::LoadFailed`) and leaves the module kept.
  - **A save** while a kept module has no content is refused (`SaveError::KeptContentPending`); the caller puts the content in first.
- **Who uses it.** The Godot adapter, for an exact load (`session_save::open_saved_with`): `kept_loader::KeptLoader` builds the kept modules on a thread of its own, `CotoroidWorld` puts them in at the first physics frame after they are built, and a save waits for them (`finish_kept`). The CLI and the bot restore in full as before.
- **A late refusal.** A save from another profile or mod set is found from its header before the load and takes the full check and the bring-forward choice as before. If game files changed without the profile or mod set changing, and only a kept module reads the changed file, the build after the load fails: the reason is logged and in `last_error`, saving is refused with it, and entering that module is refused. Before this amendment the load itself was refused.
- **Measured.** End-of-game save, in the game, headless: core load 9.0 s to 1.1 s; the 96 kept modules follow on their own thread.
- **Tests.** `item_transition::a_deferred_restore_saves_the_same_bytes_once_its_kept_modules_are_in` (the same hash at once, saves and module changes refused until the content is in, then the same payload bytes as a full restore); `item_transition::a_module_change_into_a_kept_module_builds_it_first_and_runs_the_same`; `kept_loader` unit tests; `bench-load --deferred` on large saves (the same payload bytes).

## Amendment 35: a late refusal ends the run with the bring-forward choice (2026-12-06, after FIX-003)

- **Why.** Amendment 34's late refusal left the player in a run that could neither save nor go back to any module visited earlier (the kept modules are built as one, so one changed script refuses them all), with the reason only in the log. A Cotoroid Fix that wraps a module script (ADR-0063) changes exactly that: a module's own script, read only when that module is built, with the profile and mod set unchanged. A save made before FIX-003 merged loaded, played, and refused every save.
- **Decision.** The Godot frontend treats the late refusal as an exact load that failed up front (amendment 26). `CotoroidWorld.kept_failure()` gives `{reason, file}` once the build has failed (`file` is the save as the load named it, carried in `DeferredSession.file`). `module.gd` checks it every frame; `save_forward.gd::after_kept_failure` checks the save again (`check_saved`) and sends the player to the title with the load's words and, when the save can be brought forward or loaded on its own content, the same choice the title offers after a failed exact load. A headless run has nobody to choose: it prints the reason and quits with code 4.
- **Not changed.** The deferral itself (checking every kept module up front costs about 5.5 s of a 6.5 s load on a 60-module save, `bench-load --deferred kp-hrk-home`), the core, the save format and the CLI, which restores in full and refuses such a save outright with the bring-forward hint.
- **Tests.** `godot_smoke::godot_headless_save_forward_modal` (new checks `kept_forward`, `kept_refused`, `kept_no_file`). A headless run from such a save: the build fails on the wrapped script and the run quits with 4 and the reason.

## Amendment 36: bringing forward finds the `CreateObject` templates again (2026-12-07)

- **Why.** A world's `CreateObject` templates are found by the module load's scan (ADR-0012 amendment 5) and a save keeps their names; a restore builds those names again and nothing else. A scan the build improved (names built as prefix + name + suffix) therefore never reached a world saved before it. Saves made in a scene a mod adds had a catalog that lacked the mod's templates, so their spawn stayed refused. This is a generic change to what a restore finds, not a repair of one save, so it does not conflict with the rule that restore does not repair old saves.
- **Decision.** Bringing forward ([`RestoreMode::BringForward`]) closes every world over its programs and conversations (`module::close_brought_forward`, before only when a program or conversation had changed) and runs the module load's template scan over them as well. The templates it finds are added to the saved ones; their hook scripts and conversations are loaded like any others the closure finds. An exact restore is unchanged, and so is a bring-forward whose content matches (it is the exact restore).
- **Not a story repair.** Nothing names a module, script or template. A creation the content already attempted and that was refused stays refused: an event that has passed does not run again.
- **Tests.** `objects_create.rs`: `a_save_brought_forward_finds_its_create_object_templates_again` (fails without the rescan: refused `not_in_catalog`).

## Amendment 37: the check before a load tries the exact restore first (2026-12-11)

- **Why.** The load screen checks a save made on another profile or mod set (and one whose exact load failed) with a trial restore in [`RestoreMode::BringForward`]. Since amendment 36 that restore rescans every world for `CreateObject` templates and reports what the rescan adds, so a save whose content had not changed was offered the bring-forward choice. A save whose mod set was fingerprinted before the reference install folder was renamed for KotOR II (which changes the base digest) has another fingerprint than the same mods applied afterwards. The check reported 49 additions (29 conversations, 19 templates, content other) while every build from the save's own to `main` restored it exactly.
- **Decision.** The check (`world_save::fit_check`, `session_save::fit_of`) tries the exact restore first: a save it accepts fits exactly and loads without a choice. Only when the exact restore refuses is the bring-forward trial run, and its report is what the player sees. A migration whose content digests changed still reports as before. Choosing to bring forward (the modal's button, `--bring-forward`) is unchanged and still rescans, as amendment 36 needs.
- **Not changed.** The mod-set fingerprint still covers the base digest, which a renamed install folder changes; a save on an older fingerprint is still checked before its load, and now loads exactly when its content matches.
- **Tests.** `objects_create.rs`: `a_save_that_restores_exactly_needs_no_bring_forward` (bringing forward reports the rescanned template; the check reports none; another talk table is reported).

## Amendment 38: a continuation resumes in the same bytes under another name (2026-12-11, FIX-006)

- **Why.** A Cotoroid Fix that wraps a script (ADR-0063) serves the pre-hook under the script's name and the original, byte for byte, under an alias. A suspended continuation (`DelayCommand`, `AssignCommand`, `ActionDoCommand`) captured in the original names the original's resref, so amendment 26 refused to bring forward any save that held one: the program of that name changed. A creature's `OnUserDefined` script, wrapped by FIX-006, queues an `ActionDoCommand` on it nearly all the time, so almost every save made in that area would have been refused.
- **Decision.** A continuation resumes in the program of its name when that still has the digest it was captured from, and otherwise in the first loaded program, by resref, with that digest (`ScriptEngine::program_with_digest`, used by `run_continuation`). The same bytes are the same code: the instruction offset and the stack image mean the same thing whatever the program is called. The bring-forward check (`forward::unsafe_state`) refuses a continuation only when no loaded program has its digest.
- **Not changed.** A continuation whose code changed is still refused, and an exact restore is unchanged (the program of its name has the digest). Nothing names a script or a fix.
- **Tests.** `cotoroid_saves::bring_forward::a_continuation_resumes_in_the_same_bytes_under_another_name` (refused before the change; the command runs in the alias after it; the same change without the alias is still refused).

## Amendment 39: an exact restore looks in the install's other modules last (2026-12-12)

- **Why.** A world holds programs, conversations, item templates and spawn kits carried out of other modules (`merge_programs`, ADR-0023, ADR-0027). A restore looked for them in the world's own module and then in the other modules of the save. A module `modulesave.2da` never keeps is no world of the save, so what came out of it was found nowhere and the save was refused. KotOR II's opening passes such a module: every save made aboard the party's ship afterwards was refused.
- **Decision.** An exact restore looks in the save's modules as before, then in the install's other modules in name order. The digest decides, so what is found is what was saved, and without a find the save is refused as before. Bringing a save forward looks in the other modules only for a program no module of the save has.
- **Saves.** No field and no protocol change. Saves refused for this reason before load now.
- **Tests.** `item_transition::a_save_made_after_a_module_that_is_not_kept_restores` (refused without the change).

## Amendment 40: KotOR II's gestures and poses (2026-12-12)

- **Status:** Accepted, provisional where marked. No protocol, save-schema or tick-model change.
- **Finding.** The two clip tables held only what KotOR I names. KotOR II adds script constants and rows of `dialoganimations.2da`. A conversation line or script asking for one did nothing but count it. They are asked for often: sitting on a chair, nodding, shaking the head, pointing, shrugging.
- **Decision.** The rows take the clip whose `animations.2da` description is the row's name (`Nod_Yes`, `Touch_Heart`, `Raise_Cloak_Hood`). The five chair poses are `animloop01` to `animloop05` of the humanoid supermodel, in the order of the constants; KotOR.js maps the first three so (`ModuleObject.ts`). Ids 1600 to 1699 are the looping cut clips with a weapon (`cut001wl`).
- **Provisional.** The clips of the two computer poses (KotOR.js plays `animloop01`) and of some other constants are unconfirmed. KotOR II scripts use animation constants of 10000 and up whose table is unknown.
- **Limit.** The table marks nods, points and shrugs as overlays, played over the pose held. They are played as whole-body clips. One conversation gives them to a seated character (two lines).
- **Test.** `script::animation::tests::kotor_ii_gestures_and_poses_have_their_clips`.

## Amendment 41: the check before a load runs on a worker (2026-12-13)

- **Why.** The check of a save made with other content (amendments 26 and 37) is one or two trial restores of the whole save. The frontend called it on the main thread, so the game stood still for as long as a load before it asked anything: up to 38 s for a large save. It looked like a freeze.
- **Decision.** Windowed, the check runs on a worker (`CotoroidWorld.check_saved_start`, `_progress`, `_done`, `_finish`, `_cancel`) with a notice and a bar on screen (`save_check.gd`), or with words on the loading screen when a load from the title or a start failed under it. The notice has a Cancel, which loads and asks nothing; the check then stops before the next module of the save ([`RestorePhases::stop`]). The check after a failed build of the kept modules (amendment 34) pauses the game and has no Cancel: that run is over.
- **Not changed.** What the check does and answers, and the synchronous `check_saved`, which headless runs use. No save-schema or protocol change.
- **Tests.** `session_save::bring_forward_tests::a_cancelled_check_ends_in_either_trial`, `check_job_api::tests`, `godot_smoke::godot_headless_save_forward_modal` (`notice_*`).

## Amendment 42: a load takes what the check brought forward (2026-12-13)

- **Why.** The check ended with the save brought forward and dropped it. Choosing "Bring forward" then restored the save again, which took as long as the check.
- **Decision.** `fit_check_observed` returns the trial that fitted. When the save can be brought forward the adapter keeps it (`session_save::CheckedForward`, one at a time, `check_job_api::KEPT`) until the player chooses, and the load takes it in place of its own restore. It serves only a load that brings forward the same file bytes (the file's SHA-256) on the same content profile; any other load restores as before. Cancel, any other load, the next check and the extension's unload let it go. It is a static because the title asks after the game scene has checked.
- **Cost.** The world of a late save is held while the question is on screen: about 0.9 to 1.2 GB for a late save.
- **Not changed.** What is loaded: the trial and the load are the same restore. No save-schema or protocol change.
- **Tests.** `session_save::bring_forward_tests::a_checked_save_brought_forward_serves_its_own_load_only` (same header and same saved bytes as a fresh restore), `godot_smoke::godot_headless_save_forward_modal` (`cancel_forgets`, `forward_keeps`).

## Amendment 43 (2026-12-13): KotOR II's animation numbers above 10000

- **Status:** Accepted. No protocol or save-schema change.
- **Finding.** KotOR II's scripts ask for animations by numbers above 10000, which we did not know, so nothing played at about 200 call sites. They are rows of `animations.2da`: the number less 10000.
- **Rule.** KotOR II only (`GameTraits::script_animation_rows_above`). The row's name is the clip, and its `looping` cell says whether it loops.
- **Corrected with it.** Which of KotOR II's own constants play once and which loop (33, 34, 41, 121, 122, 124). A direct request (a negative duration) covers constants up to 46 there, 32 in KotOR I (`GameTraits::last_direct_animation`).
- **Left.** The constants 4, 1022 and 1077 (six call sites) are still unknown and counted.
- **Digest.** The loop column is left out of the table digest: it decides no rule, and counting it would have asked every KotOR II save to be brought forward.
- **Tests.** `script::animation::tests::script_numbers_above_ten_thousand_are_rows`, `script_animation_committed::kotor_two_scripts_play_rows_of_the_animation_table`.

## Amendment 44 (2026-12-13): KotOR II's worship is the meditate clip

- **Status:** Accepted, KotOR II only. No protocol or save-schema change.
- **Rule.** `ANIMATION_LOOPING_WORSHIP` (4) on a creature plays `meditate` (`GameTraits::worship_meditates`). In KotOR I it stays unknown: not asked.
- **1022 and 1077** show the idle in the original. Ours plays nothing for them, which looks the same.
- **Test.** `script_animation_committed::worship_meditates_in_kotor_two_only`.

## Amendment 45 (2026-12-13): bringing forward keeps the templates of items from modules left for good

- **Status:** Accepted, both games. No protocol or save-schema change. Extends amendments 26 and 39.
- **Finding.** Most datapads had lost their description. The text of an item stays in its template (ADR-0025 amendment 2). Bringing a save forward looked for a saved template in the save's modules only. A module `modulesave.2da` does not keep is none of them, so the template of an item carried out of it was left out, and every later save lacked it too. Amendment 39 had given scripts the search of the whole install, not templates. On one save the party's items lost 32 templates.
- **Decision.** Bringing forward looks for a template in this order: the saved version (by digest) in the save's modules, the saved version in the install's other modules, the profile's version in the save's modules, the profile's version in the other modules. Each saved version is looked for once a restore.
- **Never silent.** `BroughtForward::nameless` lists the templates carried items name and the restore did not find (`World::carried_without_template`: the party's items, their fitted upgrades, the bench). The summary the player reads before choosing names the first three; the log names them all.
- **No repair on load.** (The `restore-templates` command was removed with the public save baseline, ADR-0068.) A save that already lost a template has lost its digest with it, and some saves have several versions under one name: a restore would have to guess. The repair is a command, `saves cotoroid restore-templates NAME... [--from EARLIER]... [--apply --backup DIR]`. It takes the version an earlier save pins, else the install's only version, else leaves the item alone and says so. The search of the save's own modules on restore stays as it was.
- **Tests.** `item_transition::*_am45` (four), `world_save::forward::tests::the_summary_names_the_carried_items_left_without_text`.

## Amendment 46 (2026-12-14): of two conversations of one name, the saved one is restored

- **Status:** Accepted, both games. No protocol or save-schema change. Extends amendment 39.
- **Finding (KotOR II).** A world can hold a conversation a party member brought from another module. The restore looked for it by name in the save's modules, then in the install's, and took the first. Two modules hold a conversation of the same name, so once the second had been visited the build refused every save it made itself (`content:dialogue`).
- **Decision.** The digest decides, as it does for scripts (amendment 39): the world's own module, the save's modules, the install's others. Only when no module holds the saved version is the first of the name taken, and then only to say in the refusal what differs.
- **Test.** `party_bench::a_carried_conversation_is_told_from_anothers_of_its_name_on_restore`.

## Amendment 47 (2026-12-15): bringing forward looks everywhere for what the party carried, the saved version first

- **Status:** Accepted, both games. No protocol or save-schema change. Extends amendments 39, 45 and 46.
- **Finding.** An exact restore looks for carried scripts, conversations and spawn kits in the whole install (amendment 39). Bringing the same save forward looked in the save's own modules only. A companion's templates are in a module the run had left for good, so every save after it was refused, though the install had them. The same gap took 13 scripts of that save in another version of the same name from a module of the save, without a content change to explain it.
- **Decision.** Scripts, conversations and spawn kits follow the order item templates have (amendment 45): the saved version (by digest) in the world's own module, the save's modules, the install's other modules; only then a version the profile has now, nearest first. For a spawn kit that is the world's own module, else the first module that builds it. A template no module has is still refused.
- **Cost.** A module of the install whose archives do not hold the wanted resource is not selected. Measured with both builds: the same time to within a second (12 s, 35 s, 54 s).
- **Limit.** A changed conversation whose file is in a shared layer and whose voice files are only in a module left for good is taken without their lengths; the exact restore finds them.
- **Tests.** `party_bench::*_am47` (five; four fail without the change, the fifth keeps the refusal).

## Amendment 48 (2026-12-17): the header of the public baseline (ADR-0068)

- **Why.** The header is what a reader outside Cotoroid sees of a save, and it is fixed once players have saves. It mixed a growing free-text start line (the player-creation JSON and every bring-forward and migration mark, more than 25 entries in long runs), an optional compression field that was required in practice, and a class list of bare pairs.
- **Decision.** Container format 3 (`specs/saves.md` section 13.1):
  - `schema_version` (ADR-0068) and `game` (`k1`, `k2`) are required. A known profile's game must be the header's game (`mismatch` otherwise), and a save of the other game than the run's content is refused (`game`).
  - `payload_compression` is required (`zstd`).
  - `character.classes` is a list of `{class, level}` objects.
  - `origin` replaces `start`: how the run began, structured (`content` with the player spec, `original-save` with its hash and module, `tool` with a name), and `continued`, a count of the times the run went on as a new run. What happened at each of those times (the content it was brought forward from and to, the schema it was migrated from) is in the debug section's run history (ADR-0059), not in the header. The run-header line the CLI and Godot print is derived from the origin (`RunOrigin::header_line`).
  - `saved_at` (RFC 3339 UTC) and `play_seconds` are optional and written by the frontend; the CLI writes `saved_at`. The simulation never reads them (AGENTS rule 6).
  - An optional PNG thumbnail follows the payload, inside the file digest, described by the header's `thumbnail` (format, size, bytes, SHA-256) and bounded (1 MiB, 1024 pixels a side). `read_thumbnail` reads it without the payload.
- **Writes.** The temporary file of a write has a name of its own (process id and a counter, moving on from a name taken), so a stale one a crash left behind no longer blocks that save slot. The folder is synced after the rename on platforms that can.
- **Tests.** `cotoroid-save` `native::container::tests`: `the_header_is_plain_json_with_its_required_fields`, `the_origin_says_how_the_run_began_and_how_often_it_went_on`, `the_save_date_is_rfc3339_utc`, `a_thumbnail_round_trips_and_is_bounded_and_digested`, `a_stale_temporary_file_does_not_block_the_save`, `a_save_from_before_the_public_release_is_refused_with_its_own_code`.

## Amendment 49 (2026-12-17): the content fingerprint text starts again (ADR-0068)

- **Why.** The canonical manifest text kept quirks whose only purpose was to give older saves the same digests: special abilities cleared from a sheet before its digest, and fields left out at their defaults so old manifests encoded the same.
- **Decision.** The canonical text begins `cotoroid-content-1`. A sheet's digest covers the whole sheet. `DialogueRef.stunts`, `WorldContent.encounters` and the upgrade screen's `station` are always written. The restore-time repairs for saves made before a fix (fitted upgrade templates read again, `restore_carried_templates`, the offline `regrant-worn`, `restore-templates` and `sort` commands) are removed: a save of the baseline lists what it needs.
- **Saves.** Every save of the lab was converted once on the branch that made the baseline (ADR-0055 amendment 8); a save whose digests changed was brought forward.

## Amendment 50 (2026-12-18): a pointer row is stored, a missing dark texture keeps the one shown

**Status:** accepted (2026-12-18; from two behaviour descriptions, high confidence for both, all fixtures unverified).

- **Pointer rows (KotOR II).** A creature whose `appearance.2da` row points at another row for its body (`model<letter>` cells of `&` and a number) has its stored row (`CreatureSheet::appearance`) changed when the body rebuilds: a body-slot item put on or taken off, and a module load. The new row is the one that shows the body of what it wears now (pointers followed, then the game's dark or light row, `GameTraits::dark_appearance_rows`). `GetAppearanceType` therefore reports the new row. This **replaces** the rule of `specs/module-loading.md` and the note of ADR-0031 amendment 10 item 6 that the pointer is followed in the query and nothing is stored: the query still follows the pointers, now from the stored row, so the look does not change. A disguise leaves the stored row alone. A creature's body radius, speeds and perception, which read the stored row, read the new one.
- **Saved state.** None added: the sheet's appearance row was saved already. The schema version and the protocol are unchanged; no older save is repaired (a save made before holds the template's row, which the next switch changes).
- **Missing dark texture.** When the resource of a dark texture (the body's `tex<letter>evil` name ending `01`, or a head's dark stage) is not in the cache, the frontend keeps the texture it showed before (the head dressed in an earlier stage, the body's last texture on the same model) and, with none before, the model's own. This **replaces** "a texture the stack lacks leaves the usual look". An empty dark cell still gives the usual texture, as the core names it. Frontend only; nothing is hashed or saved.
- **Source.** Behaviour descriptions of 2026-12-15 (both games for the texture, KotOR II for pointer rows); the question of an older save's stored row stays unverified.
- **Tests.** `body_appearance::a_pointer_row_is_stored_anew_when_the_body_switches`, `a_disguise_leaves_the_stored_pointer_row_alone` (`cotoroid-core`); `smoke/armour_bodies.gd` (a missing face or body texture keeps the one shown before).

## Amendment 51 (2026-12-29): a conversation is read once in a restore

- **Status:** accepted. What a restore gives, checks and reports is unchanged; no save-schema change.
- **Why.** Bringing a late KotOR II save forward took minutes, over 90% of it on conversations. One that is not as saved anywhere was looked for in every kept module, for every world, and parsed each time with all its voice-over lengths. The step that adds what changed scripts name read every conversation of the world again, twice, and each party kit read its companion's.
- **Decision.** `Conversations` (`world_save/content.rs`, held by the restore's `KitCache`) keeps every conversation of one restore: parsed once for the files it is made of (as amendment 34's shared builds: the same provider wins every key), and looked up once per module. The exact restore, the search for the saved version, the closing step (`module::close_brought_forward`) and the party kits all take it from there. A kit still records every file of its conversation as its own.
- **Measured.** The check before a load (`saves cotoroid bench-load --fit`), three at a time: 38 kept modules 431 s -> 23 s, 36 kept 382 s -> 20 s, 18 kept 134 s -> 9 s. Nine saves of both games gave the same world hash, list of changes and counts before and after.
- **Tests.** `world_save::content::shared_builds_tests::a_conversation_is_parsed_once_for_the_files_it_is_made_of`; the `bring_forward` tests of `cotoroid_saves`.

## Amendment 52 (2027-01-01): a missing module is changed content

A save whose current module, or one it keeps, is not in the run's content was refused outright, with the words of the failed load. A mod that adds a module makes such saves, and they were refused whenever the mods were off. The check of amendment 26 now counts a missing module as content that cannot be brought forward, so the player is asked, and the save's own content is offered if it can be opened. Nothing about the save file changes.
