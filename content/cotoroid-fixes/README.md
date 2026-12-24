<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Cotoroid Fixes

Content bugs fixed in content (ADR-0063), so engine code keeps only general rules (AGENTS.md rule 7). Each game has its own package (ADR-0064): `k1/` for KotOR I, `k2/` for KotOR II. A game's fixes apply only to that game's profiles.

In each package:

- `fixes.toml`: the fixes. A field fix names a module, a resource, a field, the value it must hold now (`expect`, the guard) and the value it gets (`set`). A script wrap names the module script, our pre-hook and the SHA-256 of the original it was written for.
- `scripts/`: pre-hook scripts of our own, compiled with `cotoroid-nsc` against the install's `nwscript.nss` when first asked for. A pre-hook does one corrective act and then runs the original script with `ExecuteScript`; it never copies or rewrites an original script.

The fixes are built into Cotoroid and apply in every profile of their game (KotOR I: k1-vanilla, k1-patched, k1-modded; KotOR II: k2-vanilla, k2-modded), after the community patch and the player's mods. `StackOptions::content_fixes` turns them off for comparison runs. The register of fixes is `specs/cotoroid-fixes.md`; KotOR II fixes take ids `K2FIX-001` on.
