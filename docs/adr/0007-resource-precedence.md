# ADR 0007: Resource precedence

- **Title:** Resource precedence for KotOR I content profiles
- **Status:** Accepted
- **Date:** 2026-10-21
- **Amended 2026-12-10 by ADR-0064 decision 4:** the stack takes the game from the profile. `patch.erf` is KotOR I only, `X_dlg.erf` is a KotOR II module capsule below its RIMs, the voice folder is the game's (`streamwaves`/`streamvoice`), and `StackOptions::override_scope` is `Option` (`None`: the game's rule; KotOR II top level only, provisional). Register: `specs/games.md`.

## Context

Every part of the simulation that needs game data asks for a `(resref, type)` pair: a 2DA, a dialogue, a script, a walkmesh, a texture, a voice-over. The original game can hold the same pair in several places at once (loose files in `Override/`, a module's capsules, `patch.erf`, a texture pack, loose stream directories, the chitin KEY/BIF set), and which copy is used decides behaviour. K1CP relies on this: its install adds 561 Override files and 94 `modules/*.mod` files next to unchanged `.rim` files, changes loose voice-over files in place, and leaves `chitin.key`, every BIF, `patch.erf` and the texture packs untouched.

The order is a shared contract. It decides what the Rust `ResourceManager` returns, what `resources trace` reports, which resources the T1 parse-all run visits, and, later, how saves, scripts and the walkmesh find their data. Changing it silently would change simulation outcomes without a code diff in the simulation crates. Per `AGENTS.md` rule 9 (and ADR-0001, point 9) resource precedence is therefore a contract that changes only by ADR.

The reference engines (xoreos, reone, KotOR.js, and PyKotor as an oracle only) agree on most of the order and disagree on a few points. Their behaviour at the pinned commits, with citations, the evidence class of every rule, and the open points are recorded in `specs/resources.md`. That file is the detailed normative source; this ADR records the decision and the process.

## Decision

1. **Identity.** A resource is identified by `(resref, type id)`. Resrefs are at most 16 bytes, are normalised to **ASCII lowercase** at the load boundary, and are matched case-insensitively everywhere (names of directories, archive files and resources alike). Type ids come from one registry (`specs/resources.md` §2); unknown ids are kept as `Unknown(u16)`.

2. **Precedence, highest first.** One ordered stack of layers, searched top to bottom, the first hit wins:

   1. `Override/` (loose files: the top level and `Override/textures` only, per the profile option `override_scope`, amendment 2);
   2. the **current module's capsules**: `modules/<m>.mod` if it exists (it replaces the RIM pair), otherwise `<m>_s.rim` then `<m>.rim`; `_dlg.erf`, `_a.rim` and `_adx.rim` are not used for KotOR I;
   3. `lips/<m>_loc.mod` for the current module;
   4. the global lip-sync archive `lips/localization.mod` (amendment 4: the other five `lips/*.mod` are not mounted);
   5. `patch.erf` (KotOR I only);
   6. the **quality texture pack** (`swpc_tex_tpa`, `_tpb` or `_tpc`, selected by a profile option `texture_quality`, default High = `tpa`);
   7. loose stream directories, recursive: `movies`, `streammusic`, `streamwaves`, `streamsounds`;
   8. the GUI texture pack `swpc_tex_gui.erf`;
   9. the global RIMs in `rims/`, as decided by the probes recorded in `specs/resources.md` (open item O8);
   10. `chitin.key` and its BIFs; for duplicate keys the last KEY entry wins.

3. **Current module.** There is at most one current module. Changing it replaces layers 2 and 3 atomically and leaves every other layer in place. Changing the texture quality replaces layer 6 only.

4. **Not in the stack.** `dialog.tlk` (a separate talk-table provider), `swkotor.exe`, and loose files in the game root.

5. **One rule set for both profiles.** The content profile (`k1-vanilla` or `k1-patched`) selects only the install root. There is no profile-specific precedence.

6. **Open points carry a default.** Where the references disagree or are silent, `specs/resources.md` records each claim with its source, names a proposed default and gives a deciding synthetic test and, where the install can answer, a content probe. The defaults in decision 2 are the ones listed there: Override above the module layer (O1), Override recursion on (O2), a `.mod` replacing the RIM pair (O3), `patch.erf` above chitin (O4), last KEY duplicate wins (O5), quality pack above GUI pack (O6), loose streams above chitin (O10). The implementation includes the deciding tests so each default is pinned and visible.

7. **Traceability.** Every lookup returns the winning provider and the ordered list of shadowed candidates. `trace` lists every candidate in precedence order, with provider id, container-relative path, offset, size and optionally a hash, and never returns content.

8. **Determinism.** Provider listings and duplicate resolution are deterministic (sorted keys, no `HashMap`/`HashSet`, no filesystem-order dependence). Duplicate files within one directory tree resolve by shallower path first, then lexicographic order of the lowercased relative path.

9. **How this changes.** Any change to the order of layers, to which archives are members of a layer, to the rule for a `.mod` versus its RIM pair, to the case-folding rule, or to a default in decision 6 needs a new ADR that supersedes the relevant decision here, and an update of `specs/resources.md` and its tests in the same commit. A content probe that contradicts a default does not change it by itself: it is evidence for such an ADR. Adding a provider that does not alter the existing order (for example a future mod layer reserved above Override) is also an ADR, because it joins the contract.

## Consequences

- The resolver can be written and tested without the original game: every rule has a synthetic collision test built from tiny ERF/RIM/KEY fixtures and directory trees (`specs/resources.md` §7.2).
- Both profiles are exercised by the same code. The K1CP-versus-vanilla provenance summary is a direct consequence: it only reports which layer wins per resource in each install.
- Several defaults are chosen by majority or by plausibility and are not proven against the original executable. The probes in `specs/resources.md` §7.2 narrow this using the install's own contents, and any remaining question is an experimental-install probe (PLAN §6). If a default turns out to be wrong, the fix is an ADR and a small, localised change: the layer order is data in one place. These defaults are provisional.
- The Override recursion choice and the `.mod`-replaces-pair choice cannot change any result on today's reference content (no Override subdirectories; K1CP `.mod` files are expected to be supersets), so the risk is concentrated in future mods and in the Override-versus-module order (O1).
- Reading archives lazily (offset and size, never whole files) is a requirement of the provider contract; large texture packs (up to about 400 MB) and BIFs must not be loaded into memory.
- The cursors and icons inside `swkotor.exe` are out of scope here; reading them needs its own decision, because the executable is never decompiled (`AGENTS.md` rule 4).

## Alternatives considered

- **Copy xoreos priorities verbatim.** Rejected. xoreos does not load `.mod` at the pinned commit and places the module layer above Override, which contradicts two other references and the shape of the K1CP install. Its numeric priorities are used as one input among four.
- **Copy reone's layered `.mod` (rim, `_s.rim` and `.mod` all visible).** Rejected as the default. PyKotor documents a replacing `.mod`, and K1CP ships complete `.mod` files next to the RIMs. The layered reading is kept as the alternative that the probe in O3 would be needed to confirm or refute.
- **Make precedence a runtime configuration with several named orders.** Rejected. It spreads the contract over config files, makes `trace` output depend on the configuration, and invites per-profile divergence. A single ordered stack with a small number of typed profile options (`texture_quality`, `override_recurse`) is enough.
- **Search every module's capsules, as PyKotor's default installation search does.** Rejected. The game has one current module; searching all modules would return resources a running game cannot see and would make resolution depend on directory order.
- **Index `rims/`, `lips/` and the stream directories lazily by file name without layers.** Rejected. Collisions would then be resolved by accident of discovery order, and `trace` could not explain a result.
- **Case-sensitive resource names.** Rejected. All references fold case, the install mixes cases (for example mixed-case Override and module file names), and a case-sensitive filesystem would otherwise change outcomes.

## Amendment (2026-11-10, ADR-0054): the `k1-modded` profile's overlay

The `k1-modded` profile reads a virtual install. That is the vanilla install plus a copy-on-write overlay of what its mods' installers would have written. The overlay adds **no layer** and changes **no order**:
- overlay Override files join layer 1;
- an overlay `modules/<m>.mod` takes part in the `.mod`-versus-RIM rule of layer 2 exactly as an installed file would;
- overlay streams join layer 7.

Decision 4 still holds: `dialog.tlk` stays outside the stack. It is read through one profile accessor that sees the overlay.

One deviation applies only in `k1-modded`. Within the overlay, a later mod's texture of another type replaces an earlier mod's texture of the same name (ADR-0054 decision 9). The `strict_shadowing` switch turns this off per mod.

## Amendment 2 (2026-11-25): the Override scope and long loose names

Resource precedence changes only by ADR (AGENTS.md rule 9). A behaviour description (medium confidence, not verified in a running game) and a decision change two rules. The order of the layers is unchanged.

**Decision.**

1. **Override is read non-recursively (specs/resources.md O2).** Layer 1 indexes the files directly in `Override/` and the files directly in `Override/textures` (the folder name matched ignoring case). Files in any other subfolder, and in a folder below `textures`, are ignored. A top-level file and a `textures` file of the same key resolve by RL16: the shallower path wins. `StackOptions.override_recurse: bool` becomes `StackOptions.override_scope: DirScope` (`TopLevel`, `TopLevelAndTextures` (the default), `Recursive`). `Recursive` is kept so a wrong answer can be reversed without a code change; the stream and movie directories stay recursive. The `k1-modded` overlay follows the same rule: an overlay file under `override/<other folder>/` is not indexed.
2. **A loose file name longer than 16 bytes is kept whole (specs/resources.md N3, O12, decision 2026-11-25).** The original game truncates such a name to 16 bytes; that behaviour description says the same. The decision is otherwise: Cotoroid neither truncates nor skips. The directory provider indexes the file under its full lowercased name (up to 64 bytes, `MAX_LOOSE_NAME_LEN`; a longer stem is skipped with `StemTooLong`), and `ResourceKey::parse` accepts such a name so a lookup by the full file name finds it. The name is a different key from its first 16 bytes, so it cannot collide with a legitimate resref. `ResRef::new` and `ResRef::from_bytes` still reject more than 16 bytes, so every value read from or written to a 16-byte field (GFF ResRef fields, KEY, ERF and RIM keys, saves, `cotoroid-formats::ResRef16`) keeps the 16-byte rule and nothing can be truncated by accident. A key longer than 16 bytes never matches an archive entry.

**Consequences.** `ResRef` grows from 17 to 65 bytes (inline, still `Copy`); nothing in a save changes (a resref serialises as text). Mods that ship files in `Override` subfolders other than `textures` no longer load, as in the original game. The setup's override scan lists them as "in subfolders (not read)" and says the game and Cotoroid ignore them; names over 16 characters stay listed, with a note that the original game shortens them and Cotoroid does not.

## Amendment 3 (2026-11-29, ADR-0063): the Cotoroid Fixes providers

Resource precedence changes only by ADR (rule 9). Two providers are added at the top of existing layers. No layer is added and the order of the layers is unchanged.

- **`cotoroid-fixes:<module>`** is the first member of layer 2 while that module is current, and only if one of its fixes applied. It serves the module's fixed resources: a wrapped script under its own name, the original under the fix's alias, and GFF resources with a field fixed. Everything else in the module still resolves from its capsules.
- **`cotoroid-fixes`** is the last member of layer 1. It serves the pre-hook scripts (`cotfix_*`) by name, compiled against the stack's `nwscript.nss`.
- Both are present in every profile unless `StackOptions::content_fixes` is off. The fixes patch what wins below them, so they come after K1CP and after the mod set.

## Amendment 4 (2026-12-07): one global lips archive

A behaviour description (medium confidence) says the original mounts only the current module's `lips/<module>_loc.mod` and `lips/localization.mod`, and a loose LIP in `Override` wins over both. Layer 4 is now `localization.mod` alone (`GLOBAL_LIPS_ARCHIVE`, `crates/cotoroid-resources/src/stack.rs`); `global.mod`, `legal.mod`, `mainmenu.mod`, `miniglobal.mod` and `subglobal.mod` are not opened. Nothing is lost on a KotOR I install: those five are empty ERFs (160 bytes, no entries), and `localization.mod` holds all 2,596 global LIPs. Precedence among override subfolders and patch containers for LIPs remains unknown. Tests: `lips_only_localization_mod_is_global`, `lips_loose_override_beats_localization_and_module_loc` (`tests/precedence.rs`). Details: ADR-0034 amendment 3.

## Amendment 5 (2026-12-11): KotOR II's module capsule set

A behaviour description answers O3 for KotOR II (medium confidence, unverified in live play). A readable `X.mod` is the module's whole capsule set: it replaces the stock `.rim`, `_s.rim` **and** `_dlg.erf`, and a key missing from it does not fall back to them. With no `.mod`, the module-local order is base `.rim`, then `_s.rim`, then `_dlg.erf`. KotOR I is unchanged (no `_dlg.erf`; `_s.rim` above the base RIM, RL4). The order difference is the `GameTraits` field `module_rim_before_s_rim` (`specs/games.md`); the `.mod`-replaces-`_dlg.erf` behaviour already held and is now pinned by a test. Nothing saved changes; protocol v43. Tests: `a_mod_replaces_the_dlg_erf_too`, `without_a_mod_the_rim_beats_s_rim_beats_dlg_erf`.

## Amendment 6 (2026-12-13): KotOR II's `Override/` one folder deep, and cut template names

- **Status:** Accepted, KotOR II only (medium, unverified live). KotOR I is unchanged.
- **`Override/`.** KotOR II reads the files in `Override/` and in each folder directly inside it, and nothing deeper. `GameTraits::override_scope` is `DirScope::OneLevel`. A file in `Override/` itself beats one of the same name in a folder (the first one registered is kept, and the root is scanned first). Between two folders the order is not known; ours is RL16, as before. No profile has such a folder today; it matters for mods.
- **Template names.** A template name over 16 bytes in a module's object list is cut to its first 16. `GameTraits::long_template_names_are_cut`; each cut is a note of the load. Rule N3 stands everywhere else.
- **Already as the answer.** New Game's first module, an empty file hides a lower copy, a script that is not compiled does not run, the player's hook scripts, an empty entry of a trigger list is skipped, a table with data size 0.
- **Class order.** The same three classes as ours; the original's order on the screen is presentation and is not copied.
- **Archive order.** The answer also names a `patch.erf` and a `rims/global.rim` above the texture packs. Neither of our KotOR II installs has either, so `patch_erf` stays off for KotOR II.
- **Not built.** Steam Workshop folders as extra `Override/` folders, and `swkotor2.ini`'s `[Alias]`: Cotoroid's own mod manager is the way to add mods (ADR-0054).
- **Saves.** No change of protocol or schema.
- **Tests.** `directory::tests::one_level_scope_reads_the_direct_subfolders_and_no_deeper`, `k2_override_is_read_one_folder_deep`, `kotor_ii_cuts_a_template_name_over_16_bytes`.

## Amendment 7 (2026-12-27): loose MP3 files, and the types of a sound

Resource precedence changes only by ADR (rule 9). A type is added; the order of the layers is unchanged.

- **What was wrong.** KotOR II with its community patches has music and voices that exist only as `.mp3`: two tracks in `StreamMusic` and 21 voices in `StreamVoice`, each named by a conversation. The registry had no such type, so rule T3 skipped the files at the scan, and the lookup asked for WAV and BMU only. The tracks were silent, and the lines were silent and timed as if nobody had recorded them.
- **The type.** `mp3` is registered as 25014, the number xoreos gives it. No archive holds the type; the number only keys loose files.
- **The types of a sound** are looked up in one order, `ResourceType::AUDIO`: WAV, BMU, MP3. The first type that any layer holds is taken, so a WAV in the streams goes before an MP3 in Override. That is how WAV and BMU were looked up before, so nothing that was found resolves to another file. reone looks for the MP3 first; no name in an install we know has both and differs by it, but for one voice.
- **Who uses it.** The frontends' sound lookup (`AudioResources::resolve`), the length of a voice in the module load and in a restore, the length of a bark, and the content check.
- **Consequences.** The converter already took bare MPEG data and keeps it as it is (ADR-0032 decision 7). A line whose voice is found now lasts as long as the voice. A Cotoroid save of KotOR II pins the voice lengths of its conversations, so one made before this in a module that loads such a conversation no longer matches exactly and is offered to be brought forward (ADR-0031 amendment 26). A playtest recording pins what the start module's load read, so one that starts in such a module has to be made again. The load's read trace names an MP3 or BMU only when there is one: nothing changes for KotOR I.
- **Tests.** `precedence::a_loose_mp3_is_a_resource_of_its_own_type`; `session::a_sound_is_found_as_wav_then_bmu_then_mp3` (`cotoroid-frontend`); `dialogue::a_voice_that_is_only_an_mp3_times_the_line`.
