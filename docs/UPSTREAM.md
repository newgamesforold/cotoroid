<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Upstream reference projects

These are pinned reference projects: local checkouts that are not part of this repository and are never committed or vendored. Each row records the commit the checkout is at (`git -C <repo> rev-parse HEAD`) and the licence as stated by the project's own LICENSE, COPYING or package metadata at that commit.

Porting policy is AGENTS.md rule 5 and `docs/THIRD_PARTY.md`. Code may be ported only when the licence at the pinned commit is GPL-3.0-compatible. Each port keeps the original copyright notice and gets an entry in `docs/THIRD_PARTY.md`. Anything with an unknown or conflicting licence is marked "No" and is not ported.

| Project | Origin | Pinned commit | Commit date | Licence (verified) | Port allowed? | Intended use |
|---|---|---|---|---|---|---|
| xoreos | https://github.com/xoreos/xoreos | `6774724d5c05e09ce0d01e00b8b62f956ddcb74b` | 2026-09-05 | GPL-3.0-or-later | Yes | Format reference (KEY/BIF, ERF, GFF, TLK, 2DA, models, walkmeshes), NWScript VM design, engine structure |
| xoreos-tools | https://github.com/xoreos/xoreos-tools | `c8fa3c363d48c9a338f3a3bf13ac3979233ca8b9` | 2026-08-28 | GPL-3.0-or-later | Yes | Format conversion and inspection; cross-check oracle and source of format edge cases |
| reone | https://github.com/seedhartha/reone | `9417f636f2d13c7b2f359308525009f286d765c0` | 2025-04-06 | GPL-3.0-or-later | Yes | KotOR-focused runtime behaviour, scripting and module loading reference |
| KotOR.js | https://github.com/KobaltBlu/KotOR.js | `002dfe03b9a59ad2adda6404d9632fc78d5bedff` | 2026-09-13 | GPL-3.0 (no "or later" in package metadata) | Yes | Runtime architecture, module and area loading, action implementations |
| PyKotor (maintained: NSS compiler and format oracle) | https://github.com/OpenKotOR/PyKotor, with the engine-call fix of [#352](https://github.com/OpenKotOR/PyKotor/pull/352) and the forward-declaration fix of [#353](https://github.com/OpenKotOR/PyKotor/pull/353) merged on a local branch | `a1710587029c94d63d99897280b25eef4edee42f` (pinned by commit, not by branch; the upstream base is `ca61ce8d53f5442f73c109e8518cd9a838b2f37c` plus fix commits `714713be8` and `695c6c2a8` and their merge) | 2026-10-22 | LGPL-3.0-or-later | Yes (LGPL-3.0-or-later code may be conveyed under GPL-3.0-or-later) | Format oracle (`tooling/crosscheck/`) and NSS compiler for synthetic test scripts and probe scripts (`specs/probe-scripts.md`, `tooling/probe/`) |
| PyKotor (legacy pin) | https://github.com/NickHugi/PyKotor | `5b7fb9c63b22906fa6c64b410140aaedab5e5c60` | 2026-01-08 | Conflicting: root `LICENSE` is LGPL-3.0, package sub-licences are GPL-3.0, `pyproject` says LGPL-3.0-or-later | **No, licence unclear** | Retired. Not used by anything; the maintained row replaces it |
| KMRP (KOTOR Modern Restoration Patch) | https://github.com/RayesDiyab/KMRP-KOTOR-Modern-Restoration-Patch | `80f9277d5382977b9c1745124502ba6e9600c736` | 2026-11-01 | GPL-3.0 (README and `LICENSE`; no "or later" in source headers); bundled components MIT and MPL-2.0 | Code: yes. Assets: never (several are made from the game's files) | Reference for the original interface at any resolution, fonts, controller prompts, movies, the area map, high-frame-rate timing and particle emission, and the patcher's procedural smoke |
| kotorblender | https://github.com/OpenKotOR/kotorblender (maintained fork of `seedhartha/kotorblender`; contains its `master` at `afae04c9`, 2025-04-13, plus later commits) | `0aad2720519d01917f5f8c125627ea959c4abde2` | 2026-09-19 | GPL-2.0-or-later (file headers); `LICENSE` is the GPL-3 text | Yes (usable under GPL-3.0-or-later) | Blender MDL/MDX and walkmesh import and export for both games: reference for the KotOR II model layout and for round-tripping models |

Commit dates are committer dates (`git log -1 --format=%cI`).

## Notes

### xoreos

- Licence evidence: `COPYING` at the repository root is the GNU General Public License, version 3. Source headers (for example `src/aurora/2dafile.cpp`) state "either version 3 of the License, or (at your option) any later version". Result: GPL-3.0-or-later.
- The README has no archive or deprecation notice. Its KotOR support is partial.

### xoreos-tools

- Licence evidence: `COPYING` is the GPL-3 text; source headers use the same "version 3 ... any later version" wording. Result: GPL-3.0-or-later.

### reone

- Licence evidence: `COPYING` is the GPL-3 text; source headers (for example `include/reone/audio/clip.h`) use the "version 3 ... any later version" wording. Result: GPL-3.0-or-later.
- Stale: the last commit at the pin is from April 2025. Treat it as a reference for behaviour, not as a maintained upstream. Some effects and script routines are unfinished there; do not take a missing behaviour as evidence that the original lacks it.

### KotOR.js

- Licence evidence: `LICENSE.md` is the GPL-3 text and `package.json` declares `"license": "GPL-3.0"`. Per-file headers do not state the version, so whether it is GPL-3.0-only or -or-later is open. Porting is allowed either way, because both are GPL-3.0-compatible.
- Some constants in it are unsourced (for example timer lengths). Check them against other evidence before relying on them.

### PyKotor (legacy pin)

- Licence evidence conflicts: the root `LICENSE` is LGPL-3.0, the per-package licence files are GPL-3.0, `pyproject` files declare `LGPL-3.0-or-later`, and the source files carry no grant. Verdict: licence unclear, porting not allowed. Anything taken from it would have to be re-derived from public format documentation or synthetic tests.
- Its README says it is no longer maintained and points to the active project below. Cotoroid no longer uses it.

### PyKotor (maintained: OpenKotOR/PyKotor)

- The pin is the merge commit of a local branch that combines two fixes on top of upstream `ca61ce8d5`: the engine-call argument-order fix (#352) and the forward-declaration stub fix (#353). The commit is the pin; the branch name only says where it came from. Re-pin to the upstream merge commits once both pull requests are merged, and do not `git pull` in the meantime.
- Licence: `Libraries/PyKotor/LICENSE` is the GNU Lesser General Public License, version 3; the `pyproject.toml` files and the README say LGPL-3.0-or-later. These agree and the fixes change none of them. Result: conveyable under GPL-3.0-or-later; porting is allowed with the usual notice and `docs/THIRD_PARTY.md` entry.
- Run it from its own virtual environment (CPython 3.12, `pykotor` installed editable from the checkout's `Libraries/`; dependencies `defusedxml`, `kaitaistruct`, `ply`), through `uv run`. A run installs and downloads nothing.
- **The NSS compiler regression and its fix.** At `ca61ce8d5`, `compile_nss` emitted call arguments in source order, so an engine call such as a two-argument setter pushed its first argument first. The shipped scripts push the last argument first, and the Cotoroid VM aborts such a call with a type mismatch. Upstream issue [#351](https://github.com/OpenKotOR/PyKotor/issues/351), fix #352. Rerun the per-routine sweep and the synthetic call cases whenever the pin moves.
- **Known defects of the pinned compiler** (both pre-existing). They are why `specs/probe-scripts.md` limits probe scripts:
  1. Forward-declared functions: two or more prototypes miscompiled because stubs were found by value, not identity. Fixed in the pin (#353).
  2. When a `switch` runs its `default:` branch a stray stack cell is left, so locals declared earlier read off by one afterwards. Probe scripts use no `default:`.
- **Compiling.** Call `pykotor.resource.formats.ncs.ncs_auto.compile_nss(source, Game.K1, library_lookup=[<include dirs>])` and `bytes_ncs` from that environment. Probe scripts go through `tooling/probe/probe_check.py`, which also enforces the pin, the lint and the expected trace.
- Oracle use: the scripts in `tooling/crosscheck/` compare Cotoroid's format readers with PyKotor's. A known difference: PyKotor's DXT1 and DXT3 decoders swap palette entries 2 and 3, so DXT1 textures are checked against a standard S3TC reference instead of the oracle. PyKotor also collapses repeated struct labels in some GFF files to one field.
- Not exercised: HoloPatcher itself.

### KMRP

- Licence evidence: `LICENSE` is the GPL-3 text and the README's licence section says GPL-3.0; no source header says "or later". `THIRD_PARTY_NOTICES.md` lists bundled components under MIT and MPL-2.0, and assets made from the player's copy of the game. Those are game-derived and are never copied into Cotoroid (AGENTS.md rule 1).
- It is an engine patch for the original executable plus GUI layouts and a patcher application. Rule 4 of AGENTS.md (no decompiling, disassembling or reading disassembly) applies to anything in the checkout: use its layouts, code and documentation of behaviour, never material that describes the executable's code.

### kotorblender

- Licence evidence: `LICENSE` is the GPL-3 text, and every Python file in `io_scene_kotor` carries the Blender GPL block, "either version 2 of the License, or (at your option) any later version". Result: GPL-2.0-or-later, conveyable under GPL-3.0-or-later.
- KotOR II: its MDL reader and writer switch on the KotOR II function pointers; the trimesh header carries dirt and hologram fields before the padding. `cotoroid-formats` classifies KotOR II models (`mdl::Engine::K2Pc`); compare against this reader when parsing real KotOR II models. Nothing is ported.

## Frontend tooling

Binaries and crates used by the Godot frontend. Never committed.

| Tool | Version | Source | Integrity | Licence |
|---|---|---|---|---|
| Godot (standard, win64) | 4.8-stable (`4.8.stable.official.6b1d9928d`) | https://github.com/godotengine/godot/releases/download/4.8-stable/Godot_v4.8-stable_win64.exe.zip | SHA-512 `77434f7784af1cdec189904028a8ba1fe491c101d95eed480f9fe09d960eb33c06bd1115b03f5ad70a644315973b869296eb1cc9b8be45940b0acce4a0dd9b7a`, matches the release `SHA512-SUMS.txt` | MIT |
| Godot (standard, linux.x86_64) | 4.8-stable (`4.8.stable.official.6b1d9928d`) | https://github.com/godotengine/godot/releases/download/4.8-stable/Godot_v4.8-stable_linux.x86_64.zip | SHA-512 `3b56f9fe8f0ea24c9af9ed820d6f7897664aef4aa0fba5fa8cfc2ed6022782bba1a7a1ca69b940e680b0e942b3e154c651db1609c9eb9c96f31f2fad8352193b`, as listed in the release `SHA512-SUMS.txt` | MIT |
| gdext (`godot` crate) | 0.5.6, feature `api-4-7` (it has no `api-4-8`; 0.5.5 fails on Godot 4.8 when the editor loads the extension) | crates.io (pinned in `Cargo.lock`) | crates.io checksum in `Cargo.lock` | MPL-2.0 (all gdext crates) |

On Windows, use `Godot_v4.8-stable_win64_console.exe` when stdout is needed (tests, headless runs); on Linux, `Godot_v4.8-stable_linux.x86_64` (or `godot4` on `PATH`) writes stdout directly. The `api-4-7` feature runs on Godot 4.7 and later; the scripts need 4.8 (`compatibility_minimum = 4.8` in `frontends/godot/cotoroid.gdextension`). The tests that launch Godot take `GODOT_BIN` when it is set.

**At every Godot update** compare pictures before and after (the effects gallery, the interface gallery, the module screenshot scene) and run the window tests the merge gate skips: `cargo nextest run -p cotoroid-godot --run-ignored only -j1`. Two faults of 4.8 showed only there.

**Godot bugs we work around** (look again at every Godot update): a start-up crash, exit code `0xC06D007F` on Windows, which is a race inside Godot itself; the workaround is in the tests only.

## Updating a pin

Moving a pin is a deliberate change. It is not done by fetching or pulling a checkout in place.

1. Fetch the new commit without touching the working tree: `git -C <repo> fetch --filter=blob:none origin`. A fetch downloads data, so do it on purpose (AGENTS.md rule 10 applies to agents).
2. Move the checkout: `git -C <repo> checkout --detach <full-sha>`.
3. Re-verify the licence at that commit. Read the root LICENSE, COPYING or LICENSE.md, sample source headers for "any later version" and "either version 3", check sub-package licence files and `pyproject` or `package.json` metadata, and check the README for archive or maintenance notices.
4. Update this file: the pinned commit, commit date, licence, "Port allowed?" column and notes. Keep the table row and the notes consistent.
5. Commit with a message that names the project, the old and new short SHAs and the licence result. Run `cargo run -p cotoroid-cli -- leak-check` before committing.
6. If code was ported from the new commit, add or update its entry in `docs/THIRD_PARTY.md`.
