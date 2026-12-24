<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0068: The save has a schema version of its own; the public save baseline

- **Title:** A Cotoroid save carries a save schema version, separate from the protocol version, and migrations follow it. Container format 3 with schema version 1 is the public baseline: the first save format of the public release.
- **Status:** Accepted (2026-12-17: the public release starts a new save baseline; the save gets its own version rather than a higher protocol number).
- **Date:** 2026-12-17
- **Protocol:** Unchanged (v51). No command, event or snapshot changes shape. From now on a protocol bump no longer needs a save migration unless it changes what a save holds.
- **Save schema:** Version 1. The container is format 3. The header is restructured (ADR-0031 amendment 48), and the content fingerprint text starts again at `cotoroid-content-1` (ADR-0031 amendment 49). The KotOR I profiles are renamed `k1-vanilla`, `k1-patched` and `k1-modded` (ADR-0064 amendment 10).
- **Amends:** ADR-0055 decisions 1 to 3 (amendment 8: steps follow the schema version), ADR-0031 decision 3 (amendments 48 and 49), ADR-0060 (format 3 keeps its payload compression), ADR-0067 (the header's `character` and its run start).
- **Spec:** `specs/saves.md` section 13.

## Context

Until now a save's version was the protocol version (ADR-0031, ADR-0055). Every protocol bump had to register a migration step and commit a fixture, even when the bump changed no saved type, and a save changed without a protocol bump was caught only by one small fixture. Decision: the public release starts a new save baseline. This is the last time the save format can change freely: once players have saves, every change needs a migration.

A review of the format before the baseline (2026-12-17) found the container and the CSB encoding sound. It found that the schema was barely pinned, the header was not fit for readers outside Cotoroid, the baseline number could be mistaken for an older one, old-save-only fields were still in the schema, and the spec had drifted from the code.

## Decision

1. **A save schema version.** `cotoroid_core::world_save::SAVE_SCHEMA_VERSION` names the shape of everything a save's payload holds: the world, the content manifest, the driver state, the debug section's frame, and every protocol type stored in the world. It is written in the header as `schema_version`. It starts at 1 for this baseline. `protocol_version` stays in the header for information only; nothing is refused or migrated by it.

2. **Migrations follow the schema version** (ADR-0055 amendment 8). `migrate::STEPS` has one step per schema version from `MIGRATION_FLOOR` (1) to `SAVE_SCHEMA_VERSION - 1`; `Step::from` is a schema version. A save of a schema version the build does not migrate is refused as `schema:<N>`. The rule of ADR-0055 decision 3 applies to every schema bump, not to protocol bumps: register the step and commit the fixture of the new version.

3. **The schema is pinned.** Three tests fail when a save changes shape without a schema bump:
   - **Names.** `crates/cotoroid-core/tests/fixtures/saves/schema-names.txt` lists every struct field and enum variant name a rich save of each game writes, sorted, one per line. A test decodes the fixtures as CSB trees and compares. A renamed, added or removed name fails it; the message says to bump `SAVE_SCHEMA_VERSION`, register a step, write a new fixture and regenerate the list (`COTOROID_WRITE_SCHEMA_NAMES=1`).
   - **Rich fixtures.** `save-<N>-k1.cotsav` and `save-<N>-k2.cotsav` are synthetic worlds with the party, the journal, stores, effects, a conversation, script continuations, a kept module and a debug section. Each restores exactly and runs on deterministically.
   - **Hashes.** `fixtures/saves/fixture-hashes.txt` pins each fixture's SHA-256: a fixture is never rewritten.

4. **Format 3.** The container's `FORMAT_VERSION` is 3. A file of format 2 or older is a save from before the public release: it is refused before its header is read, with the code `pre-release:<format>`. Format 3 adds an optional thumbnail after the payload (ADR-0031 amendment 48).

5. **No old-save code.** Fields kept only so that older saves would load, restore-time repairs for saves made before a fix, and the CLI commands that repaired or sorted old saves are removed. Saves made before the baseline were converted once, by a temporary step on the branch that made it; the step was then deleted.

## Consequences

- The public saves start at format 3, schema 1. The first change to what a save holds after the release adds schema 2, its step and its fixture.
- A protocol bump that changes no saved type needs no step. A protocol type stored in the world that changes is a schema change, and the names pin catches it.
- Tools that read saves of the old format must be rebuilt: the playtest bot's kept CLI builds and anything holding a pre-conversion snapshot hash, such as `.seam` sidecars.

## Tests

- `cotoroid-save` `native::container::tests`: a format 2 file is refused as `pre-release:2`; the header round-trips; the thumbnail is bounded and digested.
- `cotoroid-core` `world_save::migrate::tests`: the registry covers every schema version from the floor.
- `cotoroid-core` `tests/save_schema.rs`: the names pin, the fixture hashes, each game's rich fixture restores exactly and runs on.

## Amendment 1 (2026-12-17): a save of another protocol restores

- **Status:** Accepted.
- **Context.** The header's `snapshot_hash` is the determinism hash of the snapshot, which is a protocol type and carries the protocol number (ADR-0049 decision 13). Under decision 1, a protocol bump with no saved type changed needs no migration step, yet every save made before it would fail the exact restore's "reproduces the save" check. The first bump after the baseline (protocol 52, ADR-0029 amendment 24) showed it.
- **Decision.** The exact restore compares the snapshot hash only when the header's `protocol_version` is the build's. A save of another protocol at this schema keeps every other check, the exact re-encode of the payload among them, and the restored header takes the build's protocol number and the restored world's snapshot hash, so later saves and resume checks of the run use this protocol's hash. It is the same run: `origin` does not change.
- **Consequence.** A protocol bump moves no save. The re-encode check holds the payload to the bytes the save has, so a protocol type stored in the world that changed still fails, as decision 3 says.
- **Tests.** `save_schema::a_save_of_another_protocol_restores_and_this_protocols_hash_is_still_checked`; `every_fixture_from_the_floor_restores_and_runs_on` now restores the schema-1 fixtures, written at protocol 51, on protocol 52.
