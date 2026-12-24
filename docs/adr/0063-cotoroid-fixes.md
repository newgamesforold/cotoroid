<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0063: Cotoroid Fixes, content bugs fixed in content

- **Title:** A built-in fix package corrects content bugs in content. The engine keeps only general rules, never a workaround shaped around one module, script or object.
- **Status:** Accepted (2026-11-29). Built: the mechanism and FIX-001, 2026-11-29.
- **Date:** 2026-11-29
- **Protocol:** Unchanged (v42). No save schema change.
- **Amended 2026-12-10 by ADR-0064 decision 7:** one package per game, `content/cotoroid-fixes/k1/` (this ADR's, moved unchanged) and `content/cotoroid-fixes/k2/`; a game's fixes apply only to its own profiles.
- **Relates to:** ADR-0007 (resource precedence, amendment 3 below), ADR-0054 (the mod manager), ADR-0025 amendment 20 (60 s corpses, the first rule freed by a fix), AGENTS.md rules 1, 3, 7 and 9.

## Context

Several engine and frontend changes were made to get one piece of content working. Corpses were removed 3 s after death because a door-like object in the party's ship waits for a dead creature's tag to stop resolving, and the 30 s look was then faked with a held copy of the body. A survey (2026-11-29) found more workarounds of this kind. In each case a content quirk was handled by a general-looking engine rule. The standard way to fix content bugs is a patch mod, and K1CP itself is one. Rule 1 (no game content in the repository) and rule 3 (keep it out of context) rule out committing edited game files.

## Decision

1. **The package.** `content/cotoroid-fixes/` holds `fixes.toml` (the recipe), `scripts/*.nss` (pre-hook scripts of our own) and a README. It is built into Cotoroid (`include_str!`), always on, and applied in **every profile**: k1-vanilla, k1-patched and k1-modded. It applies after K1CP and after the player's mods, because it patches whatever wins below it. The register is `specs/cotoroid-fixes.md`.
2. **What a fix may be.** A fix is one of two kinds.
   - **A script wrap.** One of our pre-hooks takes the place of a module script. It does one corrective act and then runs the original with `ExecuteScript`, and the original is served under an alias for that purpose.
   - **A field fix.** A root field of a GFF resource of a module is given a new value.

   A fix never copies or rewrites the text of an original script. The repository holds only the recipe, our scripts (a few lines each, naming tags and resrefs as facts) and SHA-256 hashes.
3. **Guards.** Every fix states what it was written for:
   - a wrap, the SHA-256 of the original script;
   - a field fix, the value the field must hold now.

   A target that is something else is left alone. That happens when another mod changed it or the target is not in the module, and a `FixSkipped` diagnostic among the module's notes records it.
4. **Where it applies (ADR-0007 amendment 3).** Fixes apply when a module is opened. A provider `cotoroid-fixes:<module>` stands in front of that module's capsules (layer 2) and serves the patched resources. The pre-hooks are compiled with `cotoroid-nsc` against the stack's own `nwscript.nss` the first time one is asked for. A provider `cotoroid-fixes` at the end of `Override/` (layer 1) also serves them by name. `resources trace` shows both providers as the winners.
5. **Reaching games under way.** An original save and a Cotoroid save both store an object's hooks by name, along with its other fields. So a field fix reaches only objects read from their template, such as a module entered for the first time. A script wrap reaches every game, because scripts are looked up by name whenever they run. Script wraps are therefore the preferred kind.
6. **Switch.** `StackOptions::content_fixes` (default `true`). The CLI turns it off when `COTOROID_NO_FIXES` is set, for comparison runs only. The Godot frontend has no switch.
7. **Rule 7, sharpened.** A content bug is fixed in Cotoroid Fixes, never with a content-shaped rule in engine code. An engine rule stays only if it is a general rule of the original engine, or one whose behaviour is settled.

## Note (2026-12-11): wraps and suspended continuations

A wrap of a script that queues `ActionDoCommand` or `DelayCommand` work used to make every save holding such work refuse to bring forward. Since ADR-0031 amendment 38 that work resumes in the original under its alias, so such a wrap reaches games under way as any other (FIX-006).

## FIX-001: a ramp that waits for a dead creature's tag to stop resolving

The ramp's `OnUsed` script (the same file in vanilla and K1CP 1.10.0) starts a conversation only once no object answers a given creature's tag. Nothing in the content destroys that creature after its scripted death. FIX-001 wraps that script with `cotfix_001`:
- if the creature with that tag is dead, the pre-hook destroys it and runs the original 0.2 s later;
- otherwise it runs the original at once.

`GetLastUsedBy` is kept on the ramp, so the delayed original still starts the conversation with whoever used it.

This frees the corpse rule: bodies now lie for 60 s as the real creature (ADR-0025 amendment 20).

## Consequences

- **Outcomes.** Outcomes change only where a fix applies. FIX-001 lets the ramp answer while the body still lies there, about 0.2 s later than the 3 s corpse rule allowed.
- **Cost.** The pre-hooks compile once per stack, when first needed. Field fixes re-encode one GFF per module opening.
- **Not built yet.** Fixes to 2DA, TLK or GIT data, and model patches. None is needed so far: a review of 2026-11-29 found the one suspected case is not a model fault.
- **Moved (2026-11-29).** One survey candidate became FIX-002. The review found the other candidates are general engine rules, or not content bugs. The content works in the original game, so they stay in the engine. Those close to general rules wait for a behaviour description.

## Amendment 1 (2026-12-06): a global script wrapped for one module

FIX-003 needs to wrap a placeable's `OnUsed` hook. It is a global script (in `scripts.bif`), not in the module's capsules, and other modules use it too. A wrap whose `script` the module's capsules do not hold now takes the original from the stack below the pre-hooks (`ScriptProvider::read_below`: Override, then the global archives). The guard is the same SHA-256 check, and both names (the pre-hook under the script's name, the original under its alias) are served by `cotoroid-fixes:<module>` in front of that module's capsules. Every other module keeps the global script. Test: `fixes::tests::a_global_script_is_wrapped_for_its_module_only_adr0063`.

**Saves.** A Cotoroid save pins each program by name and digest. On restore, a world takes a saved program from any module that still holds that exact digest, which is how scripts carried in by a companion are kept. So a save made before the wrap keeps the global script it pinned, and the wrap reaches only saves made after it. That is consistent with the decision on legacy saves (2026-11-27: no restore-time repairs). A wrap of a module's own script is brought forward as before.
