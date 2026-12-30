<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Compatibility

What Cotoroid supports today, by subsystem. This page is a status summary, not a history: changes from the first public release on are listed in [CHANGELOG.md](../CHANGELOG.md). The details live elsewhere: what Cotoroid implements in [specs/](../specs/), why in [docs/adr/](adr/), and how the original games behave in the [knowledge base](kb/README.md).

KotOR I is the main target. KotOR II runs on the same engine and is experimental: it is off until the player turns it on in Settings, Game files (ADR-0064).

## File formats

Formats Cotoroid reads and writes (both games). "Round trip" means `write(parse(x))` equals the original bytes; for every format the model-level guarantee `parse(write(m)) == m` holds. Parsers never panic on malformed input (property tests and fuzz targets exist for each).

| Format | Read | Write | Notes |
|---|---|---|---|
| 2DA binary (`V2.b`) | yes | yes | Canonical files round-trip byte for byte. The reader accepts TAB or NUL after the column names, as xoreos does, and takes the cell data as the rest of the file (the stored data size is not used; every offset is still checked). |
| 2DA text (`V2.0`) | yes | no | Synthetic tests only. |
| GFF V3.2 (areas, modules, templates, conversations, journals, ...) | yes | yes | Most types round-trip byte for byte. A few (conversations, instance lists, path data, stores, factions, palettes, GUI, player characters) re-read equal but the writer's field and label order differs from the original toolset's. Labels longer than 16 bytes are cut to 16. |
| KEY V1 | yes | yes | Round trips. |
| BIFF V1 | indexed range reads, no whole-file load | yes (whole file) | Every row is checked against its KEY entry. |
| ERF / MOD / SAV / HAK V1.0 | indexed range reads | yes | Some archives round-trip; texture packs and the patch archive do not (upper-case resrefs are lowercased by design). |
| RIM V1.0 | indexed range reads | yes | The original aligns data blocks to 16 bytes; the writer does not, so module RIMs do not round-trip. |
| Resource type registry | 62 ids, unknown ids kept as `Unknown(u16)` | n/a | |
| TLK V3.0 | lazy index (header, table, one string on demand) and full model | yes | Both conventions for the offset of an empty entry are modelled; files round-trip. |
| LYT, VIS (text) | yes | yes (canonical text) | Quirks of real files (missing counts, empty blocks, indented headers, content after the end marker) are tolerated. |
| BWM V1.0 (WOK, PWK, DWK) | yes, structural parse plus separate validation | yes (canonical layout) | Degenerate faces and inconsistent adjacency are reported, not rejected. |
| NCS V1.0 | yes, lossless | yes | Every script decodes and re-encodes byte for byte; jump targets are checked. |
| DLG, JRL (typed views over GFF) | yes, unknown fields kept in `Extra` | via GFF | See [specs/formats/dlg.md](../specs/formats/dlg.md), [jrl.md](../specs/formats/jrl.md). |
| IFO, ARE, GIT and the template kinds, UTI | yes (typed views) | via GFF | |
| WAV headers (PCM, IMA ADPCM, MP3-in-WAV with its wrapper variants) | header only | no | Duration is computed in integer milliseconds from the header; no audio is decoded. A lying MP3 frame count falls back to the byte length. An 8-byte `BMU V1.0` prefix before an MP3 stream is read; a 0-byte LIP is "no lip track" ([specs/formats/wav.md](../specs/formats/wav.md)). |
| LIP, SSF | yes | yes | Round trip. SSF has 40 or 49 slots depending on the file. |
| MDL + MDX models | yes (node tree, meshes, controllers, animations); `ModelTiming::parse` reads animation timing from the MDL alone | test-fixture builder only | A model's MDX is resolved through the resource stack, so it may live in a sibling archive. The emitter node header is 224 bytes with `flags` read after the depth-texture name; a malformed header or a null child entry gives a reader warning, never a panic. |
| TPC, TGA, TXI | yes (DXT1/DXT5, RGB(A), greyscale, mips, cube maps; TGA types 2, 3, 10, 11) | no | A dimension-chain fallback handles tiny texture-pack TPCs whose stated data size is wrong ([specs/formats/tpc-tga.md](../specs/formats/tpc-tga.md)). |
| BIK (Bink) | yes, video and audio, headless (`cotoroid_formats::bik`, ported from FFmpeg's Bink code, see [THIRD_PARTY.md](THIRD_PARTY.md)) | no | |


## Subsystems

| Subsystem | Status | Where it is specified |
|---|---|---|
| Resources | Resource precedence as the original resolves it (chitin, module capsules, Override, patch archives), with provenance tracing per lookup; content profiles for both games; a converted-asset cache (glTF and images) built from the player's install. | [specs/resources.md](../specs/resources.md), [ADR-0007](adr/0007-resource-precedence.md), [ADR-0004](adr/0004-asset-cache-format.md) |
| Saves | Reads original save folders (untrusted input) and can start a world from one; Cotoroid's own deterministic saves (format 3, save schema 3; the public baseline is schema 1) with their date, play time and a thumbnail, one folder per playthrough, autosave, and migrations from the baseline on. Saves from development builds before the release are not read. | [specs/saves.md](../specs/saves.md), [ADR-0031](adr/0031-cotoroid-save-format.md), [ADR-0055](adr/0055-save-migrations.md), [ADR-0067](adr/0067-saves-in-runs.md), [ADR-0068](adr/0068-save-schema-version.md) |
| Scripts | NCS virtual machine with continuations; engine-action registry built from the install's own `nwscript.nss`; every routine that either game's content calls has a handler; deterministic scheduler for events, heartbeats and delayed commands; Cotoroid Fixes for content bugs. | [specs/ncs-vm.md](../specs/ncs-vm.md), [specs/engine-actions.md](../specs/engine-actions.md), [specs/scheduler.md](../specs/scheduler.md), [ADR-0063](adr/0063-cotoroid-fixes.md) |
| Modules and areas | Module loading, transitions, doors, encounters, area maps, the galaxy map, and the minigames. | [specs/module-loading.md](../specs/module-loading.md), [ADR-0023](adr/0023-module-transitions.md), [ADR-0049](adr/0049-real-minigames.md) |
| Movement | Walkmesh, pathfinding round placeables, doors and creatures, collision and line of sight, all in the core; direct steering of the leader. | [specs/movement.md](../specs/movement.md), [ADR-0015](adr/0015-locomotion-and-steering.md) |
| Conversations | Dialogue runtime with line timing from voice-over, KotOR II's dialogue extensions, lip sync, staged cutscene actors and conversation cameras. | [ADR-0018](adr/0018-dialogue-runtime.md), [ADR-0033](adr/0033-actor-staging.md), [ADR-0034](adr/0034-faithful-lip-sync.md), [ADR-0071](adr/0071-generated-lip-tracks.md) |
| Combat and rules | D20 rounds, attacks, damage, saves, feats, skills, experience and level-up, difficulty, alignment, stealth, locks, traps and mines, grenades, pazaak with each game's cards and rules; KotOR II's forms, prestige classes and regeneration. | [specs/combat.md](../specs/combat.md), [ADR-0022](adr/0022-combat.md), [ADR-0026](adr/0026-effects-and-derived-values.md) |
| Effects, items and powers | Effects and derived values, Force powers, items, stacks, containers, equipment and worn properties, stores, the workbench and upgrades, KotOR II crafting. | [ADR-0025](adr/0025-items-and-inventory.md), [ADR-0028](adr/0028-force-powers.md), [ADR-0065](adr/0065-kotor2-crafting.md) |
| Party and AI | Party control and selection, following, factions and perception, hostile AI, companion combat with optional party tactics; KotOR II's player switch, influence and puppets. | [ADR-0027](adr/0027-party.md), [ADR-0024](adr/0024-factions-and-perception.md), [ADR-0056](adr/0056-party-tactics.md) |
| Interface and presentation | Godot frontend over core queries: one modern interface with key remapping, UI scaling and controller support, lighting, particles and visual effects, audio, movies, fades and title screens; Report a problem in the pause menu. | [ADR-0016](adr/0016-ui-state-surface.md), [ADR-0029](adr/0029-presentation-state.md), [ADR-0032](adr/0032-audio-playback.md), [ADR-0069](adr/0069-report-a-problem.md) |
| Mods and setup | First-run setup finds and checks the install and waits for the community patches, installed into the game folder (on Linux, K1CP and K2CP are applied from their downloads), before it builds the game data; a mod manager per game with a `k1-modded` profile; the main menu links to the community patches' pages. | [ADR-0054](adr/0054-mod-manager.md), [ADR-0061](adr/0061-windows-installer.md), [specs/installer.md](../specs/installer.md) |

## Known gaps

- KotOR II is experimental and off by default; its campaign is less tested than KotOR I's.
- KotOR I has been played through to the end in the game window; small bugs are still expected. KotOR II has not been verified that way.
- The packages are not code-signed ([RELEASING.md](RELEASING.md)). The game updates itself from the signed GitHub releases (ADR-0061 amendment 7).
- Where the original's behaviour is not yet established, the knowledge base lists it as an open question and Cotoroid's chosen value is recorded in the relevant ADR.
