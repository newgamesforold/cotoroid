<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0054: Mod manager and the `k1-modded` profile

- **Title:** Mods are read from a user-chosen folder in a managed order, their installers are replayed onto a virtual copy of the vanilla install, and the result is a third content profile, `k1-modded`.
- **Status:** Accepted (2026-11-10). Decisions 1 to 5 are built in phase M1. Decisions 6 to 11 are the contract for phases M2 to M4. Amendment 1 (2026-11-20) builds phase M5.
- **Date:** 2026-11-10
- **Amended 2026-12-10 by ADR-0064 decision 6:** one mod set per game. KotOR II's profile is `k2-modded`, its sets are cached under `cache_root/k2/mods`, its mod list is `config/local.k2.mods.toml`, and a TSLPatcher `LookupGameNumber` is enforced.
- **Amended 2026-12-16 by ADR-0064 amendment 6:** one mods folder per game (`mods/k1`, `mods/k2`), `k2-modded` goes over the patched install, and a mod that looks made for the other game gets a warning.
- **Protocol:** Unchanged (v39). No command, event or snapshot changes shape.
- **Save schema:** Unchanged by M1. M3 adds the profile name and mod-set fingerprint to save metadata, additively (decision 10).
- **Amends:**
  - ADR-0007 decision 9: adds the overlay providers of decision 8, without changing the layer order.
  - ADR-0004: adds the mod-set fingerprint as a fingerprint input.
  - ADR-0017: `k1-modded` becomes a real profile value.
- **Sources:**
  - Patch semantics (M2): PyKotor's `tslpatcher` package, LGPL-3.0, at commit `a17105870`. LGPL-3.0 code may be ported into this GPL-3.0-or-later project (rule 5). Each port gets a `docs/THIRD_PARTY.md` entry when it is made.

## Context

Today K1CP is installed physically by HoloPatcher into a reference install, and the runtime reads that folder (`docs/PLAN.md` Layer H). Nothing else can be modded without copying and patching a game folder by hand.

The goals:
- to point Cotoroid at a folder of downloaded mods (archives or folders);
- to have each mod's installer applied without running it and without a sandbox copy;
- to reorder, enable and disable mods in the manager;
- to have changes to the folder picked up whenever the manager looks.

The first target is a folder of 9 mods, K1CP among them, starting from **vanilla**. Converter v19 (ADR-0004 §24) already made large texture packs affordable.

## Decision

### Phase M1: the mod list

1. **The mods folder.**
   - **Location:** chosen in Cotoroid (`cotoroid mods folder <path>`, from M4 the Mods page) and stored as an absolute path in the mod list. The configuration key `mods_root` in `config/local.paths.toml` is the fallback. When neither is set, every mod command says so, and the Mods page asks for a folder first. **Release default:** a build exported for release suggests a `mods/<game>` folder next to the executable (a development checkout suggests `<lab_root>/mods/<game>`), pre-fills the folder picker with it, and creates it only when the player confirms.
   - **Read-only:** Cotoroid never writes into it. It is the user's folder and may sit outside the lab.
   - **What counts as a mod:** each top-level `.zip`, `.7z` or `.rar` file, and each top-level directory. Other files are ignored and listed.

2. **Identity and order.**
   - **Identity:** a mod is identified by its SHA-256. Plain folders are hashed over a sorted listing of relative path, size and file hash. Name, size and modification time are kept to spot changes cheaply. A scan cache at `<cache_root>/mods/scan-cache.json` means only entries whose size or time changed are hashed again.
   - **Default order:** by name, lower-cased and compared by code point, so number prefixes order mods.
   - **The mod list:** the user's order, enabled flags and options live there. The key is `mod_list`, defaulting to `cotoroid/config/local.mods.toml` relative to `lab_root`: shared by worktrees and git-ignored. It is written only by explicit edit commands (and, from M4, the Mods page), never by a scan.

3. **Refresh and reconciling.** The folder is rescanned whenever the manager is asked for status:
   - `mods scan` and `mods status` in the CLI;
   - from M4, when the Mods page opens, on its Refresh button, and at start-up.

   Reconciling a scan against the mod list is a pure, deterministic function:

   | Folder | Result |
   |---|---|
   | New entry | Inserted at its name-order place among its listed neighbours, enabled with default options. It stays disabled, marked *Needs choice*, when an exclusive option has no default. |
   | Entry gone | Kept in the list, marked *Missing*, out of the active set. Putting it back restores its place and options. |
   | Same name, new bytes | *Updated*. Options still offered are kept; dropped ones are reported. |
   | Same bytes, new name | *Renamed*. Keeps its place and options. |

4. **Archives.**
   - **The tool:** every archive is read through the system libarchive tool (`%SystemRoot%\System32\tar.exe` on Windows, which is bsdtar). This keeps RAR support free of the unRAR licence and adds no crate.
   - **Where:** each archive is extracted once into `<cache_root>/mods/extract/<sha256>/`. Extraction goes through a `.partial` directory and an atomic rename, and an existing extraction is reused.
   - **Untrusted input:** the archive is listed first. Absolute paths, drive letters, `..` and NUL are refused, and entry count and total size are capped. Links in the result are refused.
   - **Nothing from a mod is ever executed.** `INSTALL.exe` is ignored.

5. **Recognition.** A mod is classified from its tree, after stripping single wrapper folders.

   | Kind | Detected by | Options |
   |---|---|---|
   | **Patcher, several options** | `tslpatchdata/namespaces.ini` | Each namespace is an option, applied in the listed order. The default is the first namespace only. |
   | **Patcher, one option** | `tslpatchdata/changes.ini` | — |
   | **Loose files** | everything else with game file types | Grouped by folder (an `Override` folder, if present, holds the content). Folders that share any file name form an *exclusive* choice, with no default. Folders with disjoint names are *independent* checkboxes, on by default. |
   | **Unknown** | nothing usable | Refused with a reason, never skipped silently. |

   **Destinations** follow the file type: `dialog.tlk` goes to the game root, `.wav` under `streamwaves` to the streams, `.mod`/`.rim`/`.erf` to `modules`, and everything else to Override.

   **Readmes** are listed and shown, never interpreted. Install steps that exist only in a readme are expressed by the user as options, or (M2) in a recipe file next to the archive, `<archive>.cotoroid.toml`. No mod is special-cased in code (rule 7 in spirit).

### Phases M2 to M4: applying mods

6. **The base is vanilla.**
   - The `k1-modded` profile starts from `vanilla_reference`, and K1CP is an ordinary mod in the list.
   - The `k1-vanilla` and `k1-patched` profiles, and every existing save are unaffected.

7. **The virtual install.**
   - **What it is:** the base folder, read-only, plus a copy-on-write overlay of path → content-addressed blob. Its paths are game-folder paths: `override/…`, `modules/<m>.mod` held as an entry list, `dialog.tlk`, `streamwaves/…`.
   - **Order:** enabled mods apply strictly in list order. Within one mod, operations follow HoloPatcher's order: InstallList, TLK, 2DA, GFF, CompileList, HACKList, SSF. (TSLPatcher's own documentation puts TLK first; HoloPatcher made the reference install, so its order is the one reproduced.)
   - **Reads:** every read sees all earlier writes. That reproduces the order-dependent results of a real install: `File#` skipping an existing file, `Replace#` overwriting, `2DAMEMORY`/`StrRef` tokens, and patches inside a `.mod` an earlier mod installed.
   - **Blobs** live under `<cache_root>/mods/blobs/`. Unchanged files point into the extraction cache.
   - **Cache:** the resolved index is cached per mod-set fingerprint, at `<cache_root>/mods/resolved/<fp>/`.

8. **Resource precedence** (amends ADR-0007).
   - **The rule:** the overlay adds no layer and changes no order.
     - Overlay Override files join layer 1.
     - An overlay `modules/<m>.mod` takes part in the existing `.mod`-versus-RIM rule of layer 2, exactly as an installed file would.
     - Overlay streams join layer 7.
   - **Why:** the game sees a modded folder through the same ten layers as an installed one, which is the faithfulness requirement.
   - **Implementation:** `ProfileSource` and `LayerStackBuilder` read through the virtual install instead of `std::fs` on the install root.
   - **Decision 4 still holds:** `dialog.tlk` stays outside the stack. The three places that read it straight from the install root move to one profile accessor that sees the overlay.

9. **Shadowing: the later mod wins.**
   - **The problem:** two rules of the game let an earlier mod hide a later one.
     - It takes a `.tpc` before a `.tga` of the same name in Override.
     - It takes Override before the module, so an earlier mod's loose file hides a later mod's fix written into a `.mod`. K1CP's installer warns about this case (`!OverrideType`).

     Mod lists tell users to delete the older file by hand in both cases.
   - **Default:** **the later mod wins**, and every drop is reported.
     - When a later mod writes a texture of another type under the same name, the earlier one is dropped from the overlay.
     - When a later mod writes a resource into a module, an earlier mod's copy of it in Override is dropped. Added 2026-11-10; patcher version 4.
     - Files of the base install are never dropped, and neither is a file the writing mod wrote itself.
   - **Strict mode:** a per-mod `strict_shadowing` switch keeps the game's own rules.
   - **Status:** this is a deliberate deviation from installing by hand. It applies only in the `k1-modded` profile.

10. **Fingerprints.**
    - **The mod-set fingerprint** is a SHA-256 over:
      - the base install digest;
      - the ordered *enabled* mods as (archive SHA-256, chosen options, `strict_shadowing`, recipe hash);
      - the patcher version.

      Names do not count, so renaming a file changes nothing.
    - **Asset cache:** it becomes the `ContentDigest` of the asset cache fingerprint (ADR-0004), so each mod set has its own asset cache and switching back is free.
    - **Saves:**
      - The save content fingerprint is unchanged in kind: it already digests what the world reads.
      - Save metadata gains the profile name and mod-set fingerprint, additively.
      - A save from another mod set loads with a warning naming the difference. It is never refused only for that.
      - *Note (2026-11-10, ADR-0031 amendment 26):* the header check alone (ADR-0031 amendment 25) did not keep this promise: the restore still refused a save whose talk table, scripts, conversations or tables differed. Amendment 26 keeps it. Such a save is brought forward onto the current content once the player confirms (CLI: `--bring-forward`). It is refused only where saved state points into what changed: a conversation in progress, a suspended script, another `nwscript.nss`, or a missing party template. It can instead be loaded on its own profile and mod set while that content is still resolved and cached.
    - **Simulation:** no simulation hash moves for the existing profiles.

11. **When mods change.**
    - **Where:** only at the title screen, never with a game loaded.
    - **Staleness:** changing the list, the options or the folder makes the applied set stale. The game keeps running the last applied set until the user applies again. Applying keeps the extracted files the set needs, so a vanished archive does not break it.
    - **What applying does:** it resolves the virtual install, then runs `assets build` for the new fingerprint with progress shown.

## Consequences

- New crate `cotoroid-mods`, which is not a simulation crate.
- New configuration keys `mods_root` and `mod_list`.
- New CLI group `cotoroid mods`: `scan`, `status`, `move`, `enable`, `disable`, `option`. M2 adds `plan`, `apply` and `diff`.
- The first acceptance test of M2 is an oracle: vanilla plus K1CP 1.10.0 plus the 1.10.1 hotfix must match a reference install that HoloPatcher produced. GFF, 2DA and TLK files are compared by value; everything else byte for byte.
- `CompileList` (an NSS compiler) and `HACKList` are phase M5. *Superseded by amendment 1 (2026-11-20):* both now run.
- `docs/PLAN.md` line 23 ("no mod-profile work exists") and the Phase 5 row on mod profiles are superseded by this ADR's phases.

## Amendment 1 (2026-11-20): phase M5, `[CompileList]` and `[HACKList]`

- **Compiler.** `[CompileList]` scripts compile with the new crate `cotoroid-nsc` (NSS → NCS, a port of PyKotor's compiler). The original `nwnnsscomp.exe` some mods ship is never run.
- **Order.** HoloPatcher's: InstallList, TLK, 2DA, GFF, CompileList, HACKList, SSF. TSLPatcher ran CompileList after HACKList.
- **Tokens.** Just before the first compile of a namespace, every top-level `.nss` of the mod folder has its `#2DAMEMORY<n>#` and `#StrRef<n>#` tokens replaced (`_prepare_compilelist`). An undefined token is an error.
- **Includes.** First hit wins:
  1. the mod's prepared scripts;
  2. the virtual install's Override (earlier mods, and the base install's own Override);
  3. the base install's KEY/BIF.

  PyKotor's built-in compiler sees only the first; the original compiler, run in a real install, also saw the others.
- **`nwscript.nss`.** It resolves the same way, so a mod's own copy wins for its compiles. It is **not** installed to Override. HoloPatcher appends it to the install list only after that list has run, so it never lands there either (`patcher.py` lines 471-480 and 571-577).
- **Output.** The output is the script name with `.ncs` unless `!SaveAs` / `!Filename` says otherwise. An existing file is skipped unless the entry is `Replace#`.
- **Failures.** A script that fails to compile is a logged error, as in HoloPatcher: the rest of the mod applies, and the mod's status is `Errors`. A strict apply refuses it like any mod with errors. The `NeedsM5` status is gone.
- **HACKList.** It writes big-endian values at byte offsets: `u8` / `u16` / `u32` literals (default `u16`), `StrRef#` and `2DAMEMORY#` as signed 32-bit. An offset past the end of the file is an error. PyKotor would grow the file instead.
- **Patcher version.** 4 → 5: mod sets with these lists now apply differently.
- **Oracle.** `cotoroid ncs compile-check` compiles every `.nss` that a mod ships beside its `.ncs` and compares the two.

## Amendment 2 (2026-12-30): required files

- **What it is.** `Required` / `Required#` in `[Settings]` names Override files that must exist before the mod applies; `RequiredMsg` / `RequiredMsg#` is what to say when one does not. TSLPatcher's readme (3.1.7, 3.1.8) makes both optional, and the message only text for a missing file.
- **A message without a file** is a warning: there is nothing to check. HoloPatcher refuses the whole mod when the two counts differ, which mods made for TSLPatcher run into; Cotoroid deliberately does not follow it there. A blank `Required` names no file.
- **A file without a message** is checked all the same, with a message of our own.
- **Pairing** is by number (`Required1` with `RequiredMsg1`), not by position as in HoloPatcher, so a stray message never ends up on another file.
- **Patcher version.** 5 → 6: a set applied in part without such a mod now includes it.

## Amendment 3 (2026-12-30): row caps are KotOR I's

- **Decision.** HoloPatcher refuses a patch that leaves `placeables.2da` or `upcrystals.2da` with more than 256 rows, or `upgrade.2da` with more than 32, in KotOR I only. So does Cotoroid now (`GameTraits::twoda_row_caps`). The first port applied the caps to both games, and every KotOR II mod that added a row to one of these tables was refused.
- **Why KotOR II has none.** Its own `placeables.2da` and `upgrade.2da`, with the community patches, already hold more than 360 rows each.
- **Patcher version.** Covered by 6, which was not released before.

## Amendment 4 (2026-12-30): negative language numbers

- **Decision.** A text with a negative language number (`DescIdentified(lang-1)`, or `lang-1` in an added field) is read as `lang0`, English, with a warning. When the mod gives `lang0` for the same field too, that text wins. Anything else that is not a language number stays an error.
- **HoloPatcher** takes -1 for English too, but stores the text as number 1, the female form, because of how it divides a negative number. Cotoroid stores 0, so that every character sees it.
- **Patcher version.** Covered by 6.

## Alternatives considered

- **Run the installers into a copy of the game.** Rejected:
  - it needs a full game copy per mod set;
  - it runs untrusted executables;
  - it loses the per-mod view needed for reordering and conflicts.

  HoloPatcher on a scratch copy stays useful as an optional second oracle, with the user's approval.
- **A separate pre-launch program.** Rejected: Cotoroid is already its own launcher, and the title screen is the one point where no world is loaded.
- **A new top layer for mods.** Rejected:
  - layering is not how installers work, because they patch files in place inside modules and the TLK;
  - a separate layer would change which resource wins in ways the original never shows.
- **Pure-Rust archive crates.** Rejected for `.rar`/`.7z`: there is no permissively licensed RAR decoder, and libarchive ships with Windows (`%SystemRoot%\System32\tar.exe`).
- **Amendment (2026-12-04): Built-in `.zip` extraction.** On Linux, `/usr/bin/tar` is usually GNU tar rather than libarchive `bsdtar`. To keep `.zip` mods (and synthetic `.zip` tests) working out of the box on every platform with no external binary, `cotoroid-mods::archive::extract_archive_with` extracts `.zip` archives in pure Rust via the existing `zip` + `flate2` workspace crates with full untrusted-input parity (entry-name traversal checks, Unix symlink mode rejection, entry-count and streaming byte-size caps, `audit_tree`, progress reporting, and cancellation). `bsdtar` (`find_tar()`) is probed lazily only when extracting `.7z` or `.rar` archives. When it is missing, only those mods are refused, and the Mods page says how to install it on the player's system (`cotoroid-mods::unpacker`).
- **Amendment (2026-12-23): the Linux package ships `bsdtar`.** Many distributions do not install it. `tooling/build-bsdtar.sh` builds it unchanged from a pinned libarchive release with the compression libraries linked in, and the package carries it as `tools/bsdtar`, with its licence. `find_tar()` tries that copy before `PATH`; a build from source uses the system's. Rejected: detecting `7z`, `unrar` and similar tools, because each lists, names and unpacks files its own way and the checks on untrusted archives would be needed once per tool, and because some distributions build 7-Zip without RAR; bundling `unrar`, whose licence is not GPL-compatible.
