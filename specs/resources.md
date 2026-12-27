# Resource precedence contract (KotOR I)

- **Status:** Draft for implementation. Normative once ADR-0007 is merged; the ADR summarises this file and this file is the detailed source.
- **Date:** 2026-10-21
- **Scope:** how a `(resref, type)` pair is resolved to bytes for **KotOR I** (Steam/GOG layout), for the two content profiles `k1-vanilla` and `k1-patched`. KotOR II behaviour is noted only where it explains a disagreement between references.
- **Consumers:** `cotoroid-formats` (resource type registry, resref type), `cotoroid-resources` (`ResourceManager`, providers, `trace`).

This spec contains no game content. Install observations below are counts and file names of containers only; nothing was opened (AGENTS.md rules 1 and 3).

## 0. Sources and how to read the citations

| Tag | Project | Pinned commit | Licence use |
|---|---|---|---|
| **X** | xoreos | `6774724d` | study / port allowed |
| **R** | reone | `9417f636` | study / port allowed |
| **J** | KotOR.js | `002dfe03` | study / port allowed |
| **P** | PyKotor | `5b7fb9c6` | **oracle only**: behaviour read, no code copied |

Rule ids in this file are `T`, `N`, `RL` and `O` (type, name, rule, open item) so they are not confused with the reference tags `X`, `R`, `J`, `P`. Paths are relative to each repo root. Line numbers are at the pinned commit and may be off by a few lines after a pin move; the function names are the stable anchor.

How each reference expresses precedence (needed to compare them):

- **X** gives every indexed source a numeric priority (higher wins). All resources with the same hash (lowercased `name.ext`) sit in one list, stably sorted by priority; the lookup returns the **last** element (`src/aurora/resman.cpp`, `ResourceManager::addResource` L946-977 sorts with `std::list::sort`, which is stable; `ResourceManager::getRes(uint64_t)` L1009-1015 returns `back()`). Therefore **at equal priority the source indexed last wins**.
- **R** keeps a stack of containers. Every `add*` call does `push_front`, and `find` returns the first container that has the id (`src/libs/resource/resources.cpp`, `Resources::addKEY/addERF/addRIM/addFolder` L30-60, `Resources::find` L69-77). So **the container added last wins**. Inside one container the ids are put in a map with `insert`, so **the first entry of a duplicate wins**.
- **J** has no single resolver. `ResourceLoader.getCache` checks scope caches in the order override, module, global, then an untyped cache (`src/loaders/ResourceLoader.ts` L203-225); `loadResource` then falls back to the KEY table, then to the module archives (L136-175). Textures and audio have their own loaders (`src/loaders/TPCLoader.ts`, `src/audio/AudioLoader.ts`).
- **P** (oracle) searches an ordered list of `SearchLocation`s and `resources()` takes the **first** hit; inside one list a dict comprehension makes the **last** duplicate win (`Libraries/PyKotor/src/pykotor/extract/installation.py`, `Installation.locations` L1338-1470, `Installation.resources` L1202-1275).

Evidence classes used in this document:

- **AGREED**: three or four references agree.
- **MAJORITY**: two references agree, one or two differ or are silent. A proposed default is given.
- **ORACLE**: only P (or a single reference) says it.
- **OPEN**: the references conflict or are silent; a deciding synthetic test and, where possible, a content probe is given.

A synthetic test cannot reveal what the original engine does; it pins what **Cotoroid** does, so a regression is caught and so the choice is visible. Content probes (counts over the real install, run locally in T1) are the only evidence that can overturn a proposed default. Original-game probes on an experimental install (PLAN §6, item 5) are the last resort.

## 1. Observations from KotOR I installs (names and counts only)

Two installs were examined: a vanilla one and a K1CP-patched one. Nothing was opened; this section uses directory listings and file manifests.

| Item | k1-vanilla | k1-patched |
|---|---|---|
| `chitin.key` present | yes | yes |
| Files in `data/` (BIFs) | 26 | 26 |
| `patch.erf` present (bytes) | yes (7,243,543) | yes (7,243,543, same size) |
| `Override/` files | 0 | 561 |
| `Override/` subdirectories | 0 | 0 |
| `Override/` file extensions | none | 2da 10, dlg 11, jrl 1, lip 1, lyt 5, mdl 159, mdx 159, ncs 54, pwk 1, ssf 7, tga 19, tpc 83, txi 3, utc 26, uti 4, vis 10, wok 8 |
| Override stems with uppercase letters | n/a | 83 of 561 files; no two files differ only by case |
| Override stems longer than 16 characters | n/a | 0 (longest is exactly 16) |
| Override stems with characters outside `[a-z0-9_]` (after lowercasing) | n/a | 0 |
| Override files with a `.rim`/`.mod`/`.erf` extension | n/a | 0 |
| Override files with both `.tga` and `.tpc` for one stem | n/a | 0 |
| `modules/` files | 234 (all `.rim`) | 328 (234 `.rim`, 94 `.mod`) |
| Module names (distinct bases) | 117 | 117 |
| Per module | `X.rim` + `X_s.rim` | `X.rim` + `X_s.rim` for all 117; **plus `X.mod` for 94 of them** |
| `modules/*_dlg.erf`, `*_a.rim`, `*_adx.rim` | 0 | 0 |
| `modules/` file names containing an uppercase letter | 42 | 49 (the 42 plus 7 `.mod`) |
| `rims/` files | 12 (all `.rim`): `chargen`, `chargendx`, `global`, `globaldx`, `legal`, `legaldx`, `mainmenu`, `mainmenudx`, `miniglobal`, `miniglobaldx`, `subglobal`, `subglobaldx` | same |
| `lips/` files | 123 (all `.mod`): 117 named `<module>_loc.mod`, plus `global.mod`, `legal.mod`, `localization.mod`, `mainmenu.mod`, `miniglobal.mod`, `subglobal.mod` | same |
| `TexturePacks/` | `swpc_tex_gui.erf`, `swpc_tex_tpa.erf`, `swpc_tex_tpb.erf`, `swpc_tex_tpc.erf` (sizes 111.6 MB, 399.6 MB, 116.0 MB, 45.1 MB) | same sizes |
| `streamwaves/` | 13,799 `.wav` in 649 subdirectories (81 at depth 1, 568 at depth 2) plus 489 files at the top level | 13,811 `.wav`, same directory shape |
| `streamsounds/` | 970 `.wav`, no subdirectories | 974 `.wav` |
| `streammusic/` | 119 `.wav` | 119 `.wav` |
| `movies/` | 61 `.bik` | 61 `.bik` |
| Stream and movie stems: collisions (case-insensitive) across `streamwaves` + `streamsounds` + `streammusic` | 0 | 0 |
| Stream, movie, lips, modules, rims, TexturePacks stems with characters outside `[a-z0-9_]` | 0 | 0 |
| `swkotor.ini` texture setting | `Texture Quality=2` under `[Graphics Options]` | same |

What K1CP changes, from the file manifests of both installs (added 671, removed 0, changed 21):

- added: 561 Override files, 94 `modules/*.mod`, 12 `streamwaves` `.wav`, 4 `streamsounds` `.wav` (561 + 94 + 12 + 4 = 671);
- changed in place: `dialog.tlk`, 1 `streamsounds` file, 19 `streamwaves` files (1 + 1 + 19 = 21 outside `saves/`);
- **not touched**: `chitin.key`, every BIF, `patch.erf`, every `.rim`, every texture pack, `lips/`, `movies/`, `streammusic/`.

Consequences used below:

- K1CP delivers content through exactly four mechanisms: Override files, module `.mod` files (**alongside** unchanged `.rim`/`_s.rim`), loose `.wav` replacement, and `dialog.tlk`. The resolver must make all four work for both profiles with one rule set; the profile only changes the install root.
- The unchanged `.rim` files next to 94 K1CP `.mod` files means K1CP relies on **`.mod` taking priority over the `.rim` pair** (see RL6, O3).
- No K1CP Override file has an archive extension; no Override subdirectory exists. Subfolder behaviour (O2, settled: top level and `textures` only) cannot change any result for either profile today.

## 2. Resource type registry (ids for KotOR I)

Sources: X `src/aurora/types.h` (`FileType` enum, L57-209); J `src/resource/ResourceTypes.ts`; P `Libraries/PyKotor/src/pykotor/resource/type.py`; R `include/reone/resource/types.h` (`ResType`, a subset). Container signatures (`KEY `, `BIFF`, `ERF `, `MOD `, `SAV `, `RIM `) are separate from resource type ids.

**Rule T1 (AGREED, X/J/P; R differs on one id).** The id ↔ extension table below is the registry. Unknown ids are kept as `Unknown(u16)` and are never dropped or renumbered. Extension matching for loose files is ASCII case-insensitive.

**Rule T2 (DECIDED by 3 of 4 references).** `2011` is `mod` (a module archive) and `2057` is `sav` (a save archive). R names `2057` `Mod` and has no `2011` entry (`ResType::Mod = 2057`, `include/reone/resource/types.h` L71-72), which is a naming error relative to X (`kFileTypeMOD = 2011`, `kFileTypeSAV = 2057`), J (`"mod": 2011`, `"sav": 2057`) and P (`MOD = ResourceTuple(2011, "mod", ...)`, `SAV = ResourceTuple(2057, "sav", ...)`). Cotoroid follows X/J/P. Archive types appear as resource ids only for files such as `modules/*.mod` named in directory listings; capsules are recognised by **file extension in a known directory**, not by a type id inside a KEY.

**Rule T3.** For a loose file, `stem` is the file name without its last extension, `ext` lowercased selects the type. A file whose extension is not in the registry is ignored (X: `kFileTypeNone`; R: `ResType::Invalid`; J: filtered when `ResourceTypes[ext]` is undefined; agreement).

Types KotOR I content uses, per the references. "Seen" means the extension occurs in the K1CP `Override/` listing above; other rows are listed by X, J and P with the same id but are **not verified** against the install here (probe P-TYPES in section 7.2 produces the real histogram).

| Id | Ext | Seen | Id | Ext | Seen |
|---|---|---|---|---|---|
| 0 | res | | 2038 | fac | |
| 1 | bmp | | 2040 | ute | |
| 3 | tga | yes | 2042 | utd | |
| 4 | wav | | 2044 | utp | |
| 6 | plt | | 2045 | dft (dtf) | |
| 7 | ini | | 2046 | gic | |
| 8 | bmu | | 2047 | gui | |
| 10 | txt | | 2051 | utm | |
| 2002 | mdl | yes | 2052 | dwk | |
| 2009 | nss | | 2053 | pwk | yes |
| 2010 | ncs | yes | 2056 | jrl | yes |
| 2011 | mod | | 2057 | sav | |
| 2012 | are | | 2058 | utw | |
| 2013 | set | | 2060 | ssf | yes |
| 2014 | ifo | | 2063 | bik | |
| 2015 | bic | | 2064 | ndb | |
| 2016 | wok | yes | 2065 | ptm | |
| 2017 | 2da | yes | 2066 | ptt | |
| 2018 | tlk | | 3000 | lyt | yes |
| 2022 | txi | yes | 3001 | vis | yes |
| 2023 | git | | 3002 | rim | |
| 2024 | bti | | 3003 | pth | |
| 2025 | uti | yes | 3004 | lip | yes |
| 2026 | btc | | 3006 | txb | |
| 2027 | utc | yes | 3007 | tpc | yes |
| 2029 | dlg | yes | 3008 | mdx | yes |
| 2030 | itp | | 9997 | erf | |
| 2032 | utt | | 9998 | bif | |
| 2033 | dds | | 9999 | key | |
| 2035 | uts | | | | |
| 2036 | ltr | | | | |
| 2037 | gff | | | | |

Notes:

- `2045` has two names (`dft`, `dtf`) in X and J; the registry stores one canonical extension (`dft`) and accepts `dtf` on input.
- `3005` (`bwm`) is listed by X, J and P but KotOR I walkmeshes are `wok`/`dwk`/`pwk`; keep the id registered, do not assume it occurs.
- X additionally normalises some alias ids to a base type at index time (`ResourceManager::normalizeType`, `src/aurora/resman.cpp` L859-886: `qst2`->`qst`, `mdx2`->`mdx`, `txb2`->`txb`, and so on). KotOR I content does not use those ids; Cotoroid does **not** alias on read and keeps ids exact.
- `mp3` is registered as `25014`, X's number for a type "only found as plain files" (`src/aurora/types.h`). It never comes from an archive. The patched KotOR II has loose files of it in `StreamMusic` and `StreamVoice`; KotOR I has none.
- Engine-private ids in R (`0x1000` mp3, `0x1001` glsl, `0x2000` cursor) are not file ids and are not registered.

## 3. Resref rules

**Rule N1 (AGREED).** A resref is at most **16 bytes**. KEY, ERF and RIM key tables store it as a fixed 16-byte field, null-padded, with no terminator when the name is exactly 16 bytes (X `src/aurora/keyfile.cpp` `KEYFile::readResList`: `readStringFixed(key, ..., 16)`; J `src/resource/KEYObject.ts` L72-76: `readChars(16)`; R `include/reone/resource/resref.h`: `kMaxResRefLength = 16`).

**Rule N2 (AGREED).** Matching is case-insensitive. All four references lowercase before comparing: X hashes the lowercased `name.ext` (`ResourceManager::getHash`, L888-894) and lowercases archive names (`findArchive` L275-290); R lowercases in the `ResRef` constructor and uses `findFileIgnoreCase` for paths (`src/libs/system/fileutil.cpp`); J lowercases resrefs when filling and querying caches (`toLocaleLowerCase`); P uses `CaseInsensitiveDict` and `CaseAwarePath`. Cotoroid normalises with **ASCII-only lowercase** (bytes `A`-`Z` only) at the load boundary, never locale-aware lowercasing. J's `toLocaleLowerCase` is locale-dependent and is not copied.

**Rule N3 (decided here; amended 2026-11-25, ADR-0007 am. 2).** `ResRef::new` and `ResRef::from_bytes` reject names longer than 16 bytes (error, no truncation): every resref read from or written to a 16-byte field (GFF ResRef fields, KEY, ERF, RIM, saves) keeps the 16-byte rule. A loose file or a lookup by full file name may be longer: `ResRef::new_loose` and `ResourceKey::parse` accept stems of up to 64 bytes (`MAX_LOOSE_NAME_LEN`, a storage limit), and the directory provider indexes such a file under its **full lowercased name**. The original game truncates a long loose name to 16 bytes; Cotoroid neither truncates nor skips it, so the name never collides with a 16-byte one (a 17-byte name is a different key from its first 16 bytes) and is found only by a lookup that gives the full name. A stem over 64 bytes is skipped with a `StemTooLong` diagnostic. A key longer than 16 bytes never matches an archive entry. One exception: KotOR II cuts a template name in a module's object list to its first 16 bytes (ADR-0007 am. 6).

**Rule N4 (decided here).** No character-set validation is applied to resrefs read from containers; any byte except NUL is accepted, because X and J do not validate and archives carry names we do not control. Observed names in both installs are `[a-z0-9_]` after lowercasing (section 1); a diagnostic counter for names outside that set is reported by `formats scan --profile`, but such a name is never rejected.

**Rule N5.** Identity of a resource is the pair `(resref_lowercase, type_id)`. The same resref with different types is two resources.

## 4. Rules

Each rule has a claim, sources and an agreement note. "Layer" numbers refer to the precedence table in section 7.

### RL1. Override folder

**Claim.** `Override/` (located case-insensitively under the game root) is indexed as loose files. Every file whose extension is a known type is a candidate at the Override layer. It is the highest layer for every type except the module capsule layer, where references disagree (O1).

**Sources.**
- X: `src/engines/kotor/kotor.cpp`, `KotOREngine::initResources` L285: `indexOptionalDirectory("override", 0, 0, 500)`. Optional directory, found case-insensitively (`FilePath::findSubDirectory(_baseDir, dir, true)`, `src/aurora/resman.cpp` L467-471, L497). Depth argument is `0` (no recursion; `FileList::addDirectory` in `src/common/filelist.cpp` L103-130 recurses only when depth != 0).
- R: `src/libs/resource/director.cpp`, `ResourceDirector::loadGlobalResources` L157-160 `findFileIgnoreCase(_gamePath, "override")` then `addFolder`. `FolderResourceContainer::loadDirectory` (`src/libs/resource/container/folder.cpp` L28-50) **recurses into subdirectories**.
- J: `src/apps/game/GameInitializer.ts`, `GameInitializer.LoadOverride` L344-366: `readdir('Override', {recursive: false})`, files cached in the `override` scope under the lowercased stem. `ResourceLoader.getCache` checks the override scope first.
- P: `Installation.load_override` L417-460: for K1 (`is_k1`) every nested directory is added (`safe_rglob("*")`), for K2 only the top level. `SearchLocation.OVERRIDE` is first in every default order.

**Agreement.** Override above chitin, patch.erf and texture packs: AGREED (X 500 > 499 > 400 > 10; R pushed after all of those; J override scope first; P first). Subfolder recursion: split (X no, R yes, J no, P yes for K1 only), **settled** (top level and `textures` only, O2).

### RL2. Module capsules and "the currently loaded module"

**Claim.** The simulation has at most one *current module* at a time, named by its resref (for example the module the script `StartNewModule` or an area transition targets). Resources of the module layer are the capsules of that module only. When the module changes, the previous module's capsules are removed and the new module's are added; global layers do not change.

**Sources.**
- X: `src/engines/kotorbase/module.cpp`, `Module::loadResources` L225-252 adds per-module archives into the list `_resources`, and `Module::unloadResources` (reverse order deindex) is called from `Module::unload`. Textures are handled separately (`unloadTexturePack`), so a module change does not drop the texture pack.
- R: `ResourceDirector::onModuleLoad` L74-83 calls `_resources.clearLocal()` and `loadModuleResources(name)`; containers added with `local = true` are the module's.
- J: `Module.GetModuleArchives` (`src/module/Module.ts` L757-830) builds the archive array and `ResourceLoader.InitModuleCache(archives)` replaces the module scope.
- P: `Module.__init__` takes one root per module object; not a runtime concept.

**Agreement.** AGREED. The module name is matched case-insensitively and compared as a resref (module file stems are at most 16 bytes in the install; they include names such as a mixed-case `M12ab`).

**Decision.** `ResourceManager::set_module(Option<ResRef>)` replaces the module layer atomically. The set of valid module names is the union of the stems of `modules/*.mod` and of `modules/*.rim` excluding stems ending `_s` (R `ResourceDirector::moduleNames` L87-99). `None` means no module loaded (main menu, character generation before a module).

### RL3. Module capsule set: `.mod`, `.rim`, `_s.rim`, `_dlg.erf`

**Claim.** For module `X` the capsules are looked up in `modules/` by case-insensitive file name:

1. `X.mod` (ERF container, signature `MOD `);
2. `X_s.rim` (RIM);
3. `X.rim` (RIM);
4. `X_dlg.erf`: **KotOR II only**. Not loaded for KotOR I.
5. `X_a.rim`, `X_adx.rim`: Xbox only. Not loaded.

If `X.mod` exists it **replaces** items 2 and 3 (RL6/O3). If it does not exist, at least `X.rim` must exist; `X_s.rim` is optional (an absent `_s.rim` is not an error but is reported).

**Sources.**
- `_dlg.erf` K2 only: X `Module::loadResources` L240-244 comment "Dialogs, KotOR2 only"; R `loadModuleResources` L204-209 under `_gameId == GameID::TSL`; J `GetModuleArchives` L817-822 under `GameKey == TSL`; P `KModuleType.K2_DLG` and `find_capsules`/`Module.__init__` load it only when `is_k2()` (`pykotor/common/module.py` L73-77, L268-292). AGREED. In KotOR I dialogs live in `X_s.rim` (P `KModuleType.contains`, DLG branch for K1 returns `self is self.DATA`, `module.py` L90-105). Install: 0 `_dlg.erf` files in both profiles (section 1).
- `_a.rim`/`_adx.rim` Xbox only: X `Module::loadResources` L246-251 comments "Xbox only". Install: 0 such files.
- X loads `X.erf`/`X_s.erf` in preference to `.rim`/`_s.rim` and **never looks for `.mod`** at the pinned commit (`indexOptionalArchive(_module + ".erf", 1000)` L231-233 and the `_s` variant L236-238; its comment says the original game prefers ERFs over RIMs). X is therefore silent on `.mod`.
- R loads **all present** of `X.rim`, `X_s.rim`, `X.mod`, in that order, each `push_front`, so `.mod` > `_s.rim` > `.rim` (`loadModuleResources` L173-203). Layered, not replacing.
- J loads `[X.mod, X.rim, X_s.rim]` (or the saved-game variant), all present, and `searchModuleArchives` takes the first archive that has the resource (`ResourceLoader.ts` L277-298). Layered, with `.mod` > `.rim` > `_s.rim`.
- P: `Module.__init__` (L255-292) uses `.mod` if the file exists and sets `dot_mod`; otherwise the `.rim`/`_s.rim` pair. `lookup_main_capsule`/`lookup_data_capsule`/`lookup_dlg_capsule` return the `.mod` capsule when `dot_mod` is true. The enum comment describes `.mod` as the community-standard override, which takes priority over the others. Replacing, not layered.

**Answered for KotOR II (medium confidence).** First: a readable `X.mod` is the base ahead of `X.rim` and replaces the stock `.rim`, `_s.rim` **and** `_dlg.erf` as the module's capsule set; a key missing from the MOD does not fall back to the stock companions. Second: with no MOD, the module-local priority is base `.rim`, then `_s.rim`, then `_dlg.erf` (first holding the name and type wins). KotOR I has no `_dlg.erf`; its order stays RL4's. Recorded in ADR-0007 amendment 5; trait `module_rim_before_s_rim` (`specs/games.md`). Tests: `a_mod_replaces_the_dlg_erf_too`, `without_a_mod_the_rim_beats_s_rim_beats_dlg_erf`.

**Agreement.** `.mod` highest among module capsules: AGREED (R, J, P; X silent). Whether `.rim`/`_s.rim` remain visible underneath a `.mod`: split (R, J layered; P replacing): **OPEN O3** (proposed default: replacing).

### RL4. Order inside the module layer

Highest first for KotOR I: `X.mod` (if present); otherwise `X_s.rim`, then `X.rim`.

Sources: X gives `X` priority 1000, `X_s` 1001 (so `_s` wins; `module.cpp` L232, L237); R gives `_s.rim` above `.rim` (added after); J gives `.rim` above `_s.rim`. MAJORITY for `_s.rim` > `.rim` (X, R). By design the two RIMs should be disjoint (the main RIM carries the module identity data and the `_s` RIM the rest, P `KModuleType.contains`, `module.py` L90-120), in which case the order is unobservable: **OPEN O11** (probe P-RIMDISJOINT).

### RL5. Module-scoped lip-sync archives: `lips/`

**Claim.** `lips/` holds ERF containers with signature `MOD ` that carry LIP data. For the current module `X`, `lips/X_loc.mod` is added as a capsule just below the module layer. A small set of non-module files (`lips/global.mod`, `lips/localization.mod`, and possibly the other four, O9) are global.

**Sources.**
- R: `loadModuleResources` L196-202 adds `<module>_loc.mod` with `local = true`; `loadGlobalResources` L143-151 adds `global.mod` and `localization.mod` (`g_globalLipFiles`, L63).
- J: `Module.GetModuleLips(resRef)` `lips/<resRef>_loc.mod` and `GetModuleLipsLoc()` `lips/localization.mod` (`Module.ts` L717-742); `GetModuleArchives` appends them after the module capsules (L801-812). J does not load `global.mod`.
- P: `Installation.load_lips` L366-370, `SearchLocation.LIPS`; not in the default search order.
- X: indexes the `lips` directory (`kotor.cpp` L217: `indexMandatoryDirectory("lips", 0, 0, 3)`) but only registers the files as known archives; nothing ever indexes them. X has no lip-sync; silent.

**Agreement.** Per-module `_loc.mod`: R, J agree. Global set: R `{global, localization}`, J `{localization}`: **OPEN O9**. Position relative to module capsules and Override: R puts lips above Override and module (added last); J puts them below the module capsules; P and J have Override first. Types are expected to be disjoint (LIP only), so the position is observable only through the single K1CP Override `.lip`; proposed default places lips below Override and below the module capsules.

Install: all 117 module names have a `<module>_loc.mod`; 6 further `.mod` files exist (`global`, `legal`, `localization`, `mainmenu`, `miniglobal`, `subglobal`).

### RL6. `.mod` vs `.rim` + `_s.rim` when both exist

**Claim (proposed default, MAJORITY with OPEN O3).** When `modules/X.mod` exists, the module layer is `{X.mod}` only. `X.rim` and `X_s.rim` are not consulted, even for resources missing from the `.mod`. Rationale: P (explicit, documented), the K1CP install itself (94 `.mod` files added next to untouched `.rim`/`_s.rim`; if the originals were still layered the installer would not need to create a full `.mod` copy), and widespread community practice (the `.mod` is how a module is replaced). R and J layer instead. Because K1CP `.mod` files are expected to be supersets of the original pair, both interpretations give the same bytes for every resource the game actually asks for; the difference only appears for a `.mod` that lacks a key present in the RIMs.

**What decides it.** Content probe P-MODSUPER (section 7.2): for each of the 94 K1CP `.mod` files, compare its key set `(resref, type)` with `X.rim ∪ X_s.rim`. If every `.mod` is a superset of its pair, the two readings are indistinguishable on the reference content and the proposed default stands without risk; any missing-key count above 0 means a targeted probe on an experimental install is required before the replace reading may be called decided.

### RL7. `patch.erf` (KotOR I only)

**Claim.** `patch.erf` in the game root is an ERF indexed for KotOR I (not KotOR II). It sits **above chitin** and the texture packs, **below Override** and the module layer.

**Sources.**
- X: `kotor.cpp` L284 `indexOptionalArchive("patch.erf", 499)` in the KotOR I engine only; the KotOR II engine has no such line (`src/engines/kotor2/kotor2.cpp` L240-245 index Override only).
- R: `loadGlobalResources` L153-156 adds `patch.erf` immediately before Override (and after the stream directories), so it is above everything except Override, the module layer and the EXE.
- J: no occurrence of `patch.erf` anywhere in `src/` at the pinned commit (silent: the patch content is not read).
- P: loaded for K1 only (`Installation.reload_all` L206-209 "K1 only patch.erf file"), but its position is **after** chitin in `SearchLocation.CHITIN` (`check_list(self._chitin) or check_list(self._patch_erf)`, L1452 and three further places), so chitin wins a collision. This looks like an oversight: the purpose of the file is to replace chitin content, and the result is that no `patch.erf` resource that also exists in chitin is ever returned by P.

**Agreement.** MAJORITY (X, R) for patch above chitin; P disagrees; J silent: **OPEN O4**, but the proposed default (patch above chitin) is the only reading under which the file has any effect, and the file is unchanged by K1CP (identical size in both installs), so the profile result does not depend on it.

Probe P-PATCHKEYS (section 7.2): count the `(resref, type)` keys of `patch.erf` that also exist in chitin. If 0, the order is unobservable.

### RL8. Texture packs

**Claim.**
- `TexturePacks/swpc_tex_gui.erf` is always indexed (GUI textures).
- Exactly **one** of `swpc_tex_tpa.erf`, `swpc_tex_tpb.erf`, `swpc_tex_tpc.erf` is indexed, selected by the texture-quality setting: High = `tpa`, Medium = `tpb`, Low = `tpc`. Numeric settings `2`, `1`, `0` map to the same names. The default is High (`tpa`); a stock `swkotor.ini` has `Texture Quality=2`. This selection is a **Cotoroid profile option** (`texture_quality`, default High), not read from `swkotor.ini` at runtime.
- The quality pack sits **above chitin** and **above the GUI pack**; both sit below patch.erf and Override.
- Changing the quality swaps only that layer; no other layer changes.

**Sources.**
- X: `kotor.cpp` L250 `indexMandatoryArchive("swpc_tex_gui.erf", 60)`; `kotorbase/module.cpp` L317-345: `texturePacks[3] = {"swpc_tex_tpc.erf" /*Worst*/, "swpc_tex_tpb.erf" /*Medium*/, "swpc_tex_tpa.erf" /*Best*/}`, indexed by the `texturepack` config (0..2, default 2, `kotor.cpp` L476, L504) at priority **400** via `indexOptionalArchive(texturePacks[level], 400, &_textures)`. The directory itself is indexed at 6 so the files are known archives.
- R: `loadGlobalResources` L109-123: GUI pack added first, then the one pack chosen by `_graphicsOpt.textureQuality` (`kTexQualityToTexPack`: High -> `tpa`, Medium -> `tpb`, Low -> `tpc`, L65-68); default `TextureQuality::High` (`include/reone/graphics/options.h` L38). Both come after the KEY.
- J: `TPCLoader.findTPC` (`src/loaders/TPCLoader.ts` L27-56): GUI pack first, then `tpa` (quality 2, default), `tpb` (1), `tpc` (0), then the KEY. `TextureLoaderState.TextureQuality = 2` by default. All four pack files are loaded into memory by `GameInitializer.LoadTexturePacks` (L284-313), but only one is consulted.
- P: `SearchLocation.TEXTURES_TPA/TPB/TPC/GUI`; the default order for `textures()` is Override, custom, `TEXTURES_TPA`, `CHITIN` (L1527-1533); the docstring lists "normal texture pack" before "GUI texture pack".

**Agreement.** One quality pack selected by setting, mapping 2/1/0 to `tpa`/`tpb`/`tpc`, default High: AGREED. Quality pack above chitin: AGREED. Quality pack vs GUI pack: X, R, P put the quality pack first; J puts the GUI pack first: **OPEN O6** (proposed default: quality pack above GUI pack, MAJORITY 3 of 4).

**Other types in packs.** X and R index every entry of the pack regardless of type; J reads only `tpc` entries from them. If the packs contain TXI (texture-info) entries, X/R would serve them from the pack and J would not. **OPEN O13**; probe P-PACKTYPES (type histogram of each pack; counts only). Default: serve every type from the pack (X/R), because a TXI that belongs to a pack TPC must come from the same pack.

**Textures vs other types.** Textures are looked up as `tpc` or `tga` (K1 has no DDS in use; `dds`, `txb`, `plt` are not requested by the simulation core). The generic lookup is `(resref, type)`. A convenience `open_texture(resref)` tries `tpc` and `tga` across **all layers in precedence order**: the first layer containing either type wins; if one layer holds both, `tpc` wins. X's `getRes(name, types)` does exactly this for images: it takes the highest-priority hit over the type list and, on equal priority, the earlier type in its list (`ResourceManager::getRes` L1017-1037; image type order DDS, TPC, TXB, TGA, ...). J's `fetchOverride` and `TPCLoader` look up `tpc` only and do not consider `tga` in the packs; P tries TPC and TGA (`texture_types = [TPC, TGA]`). A layer-first, then `tpc`-before-`tga` rule is MAJORITY (X, P); the "same layer, both types" case is **OPEN O7**. K1CP Override has 19 `.tga` and 83 `.tpc` but no stem with both (section 1), so the install cannot decide it.

### RL9. Global RIMs: `rims/`

**Claim (OPEN O8).** `rims/` contains global RIM capsules (main menu, legal screens, character generation, global resources). References disagree on whether they are loaded at runtime and which:

- X loads **ten of the twelve** as global archives at priority 50-59 (`kotor.cpp` L231-240): `mainmenu`, `mainmenudx`, `legal`, `legaldx`, `global`, `subglobaldx`, `miniglobaldx`, `globaldx`, `chargen`, `chargendx`. It does **not** load `subglobal.rim` or `miniglobal.rim`. Each is mandatory; the archives are located by file name among the known archives of `rims/` and `modules/`.
- R does not load `rims/` at all (no reference to a `rims` directory or to these names in `src/libs/resource/director.cpp`).
- J loads `rims/*.rim` into `RIMManager.RIMs` (`GameInitializer.LoadRIMs`, `RIMManager.Load`, `src/managers/RIMManager.ts` L23-60) but nothing in the game path queries them: `ResourceLoader.searchModules` (the only reader, L305-315) has no callers. They are used only by the Forge editor.
- P: `Installation.load_rims` exists but the call in `reload_all` is commented out with a note that K1 does not use the RIMs folder (L184-186).

So one reference (X) says 10 RIMs are loaded; two (R, J) do not use them in play; P asserts they are unused. The base claim that the game does not need them for anything R/J/P can run (they run the main menu without them) suggests the RIMs overlap resources that also exist elsewhere (chitin), or only matter to the original front end. Decide with probes, not by vote:

- Probe P-RIMS: for each of the 12 `rims/*.rim`, type histogram and the count of its `(resref, type)` keys that also exist in chitin (`gui.bif` etc.) and in each other. If every key is also in chitin with the same size, the layer is unobservable; if there are keys unique to the RIMs, they are needed by the main menu / chargen and the resolver must include them.
- Proposed default until then: **include the ten RIMs X lists**, at a layer between chitin and the GUI texture pack, in X's order; include the other two (`miniglobal.rim`, `subglobal.rim`) **only if** P-RIMS shows they hold keys absent from everything else. Absence of the layer must not make `formats scan --profile` fail.

### RL10. Stream directories and movies

**Claim.** `streamwaves/` (voice-over), `streamsounds/` (sound effects), `streammusic/` (music) are looked up **by resref and type `wav`** (then `bmu`, then `mp3`: ADR-0007 amendment 7), recursively through subdirectories, as loose files. `movies/` holds `.bik` files looked up by name. All are case-insensitive.

**Sources.**
- X: `kotor.cpp` L254-260: `streamsounds` (priority 100), `streamwaves` (101), `streammusic` (102), `movies` (103), all with depth `-1` (unlimited recursion). Files are ordinary resources keyed by stem and type, so a `.wav` in any subfolder is found by `(stem, wav)`; movies are found as `bik`.
- R: `loadGlobalResources` L122-141: `streammusic`, `streamsounds`, then `streamwaves` (K1) or `streamvoice` (TSL) added with `addFolder` (recursive). Movies are **not** in the resource stack: `Movies::doGet` (`src/libs/resource/provider/movies.cpp`) resolves `movies/<name>.bik` by path, case-insensitively.
- J: `GameInitializer.LoadGameAudioResources` (L316-342) walks `streammusic`, `streamsounds`, `streamwaves` with `recursive: true`, registering `(wav, lowercased stem)`; `AudioLoader.loadWavFromGamePaths` (`src/audio/AudioLoader.ts` L75-100) searches `streamsounds`, `streamwaves`, `streamvoice`, then Override, by `<resref>.wav` in the **top level** of each directory. Movies are not handled by the resource layer in the files examined.
- P: `load_streammusic/streamsounds/streamwaves` recursive (`_quicker_load_resources`), `SearchLocation.MUSIC/SOUND/VOICE`.

**Agreement.** Streams recursive: AGREED (X, R, J, P). By resref+type: AGREED (X, R; J registers the same). Movies by path vs resource: split (X resource, R path): the sample content has 61 flat `.bik` files; Cotoroid exposes them as `(stem, bik)` from a loose-directory provider that **never loads file bytes into memory**; `open()` returns a path handle for BIK. The order among streams and their position relative to chitin is next.

**Streams vs chitin (O10).** X puts the stream directories above chitin (100-103 vs 10); R puts them above the KEY as well (added after); J consults the KEY first for `wav` (`AudioLoader.LoadSound`, L28-60) and only then loose files. MAJORITY (X, R) for loose above chitin. Probe P-WAVDUP: count `(stem, wav)` keys that exist both as loose files (streamwaves/streamsounds/streammusic) and in chitin (`sounds.bif`, others). If 0 the order is unobservable.

**Duplicates inside stream trees.** The same stem in two subdirectories: none occurs in either install (section 1). Rule RL16 (deterministic duplicate handling) applies.

**Order among stream directories** is unobservable when stems are disjoint (confirmed: 0 collisions across the three). Use X's order (movies > music > waves > sounds).

### RL11. Chitin: `chitin.key` and BIFs

**Claim.** `chitin.key` (KEY V1) names the BIFs and lists every `(resref, type)` with a resource id `(bif_index << 20) | resource_index`. Every BIF named in the KEY is opened and every KEY entry resolves to a BIF entry. BIF files are located relative to the game root (backslashes in the KEY converted to `/`, matched case-insensitively). BIFs in `data/` that are not named by the KEY (the install has 26 files in `data/`, including `_newbif.bif` and `legacy.bif`) are ignored. The KEY is the lowest content layer.

**Sources.**
- X: `src/aurora/keyfile.cpp` `KEYFile::readBIFList/readResList` (path normalisation `replaceAll('\\','/')`; `bifIndex = id >> 20`, `resIndex = id & 0xFFFFF`); `src/aurora/biffile.cpp` `BIFFile::mergeKEY` L99-124 (**the BIF's type wins** over the KEY's if they disagree, with a warning); `ResourceManager::openKEYBIFs` L367-400 (a BIF named by the KEY but missing is an error, "BIF not found"); `ResourceManager::indexKEY` L402-410. Priority 10 (`kotor.cpp` L225).
- R: `src/libs/resource/container/keybif.cpp` `KeyBifResourceContainer::init`, BIFs located with `getFileIgnoreCase`.
- J: `src/resource/KEYObject.ts`: `getBIFIndex = resId >> 20`, resource index mask `0x3FFF` (L138-145). The 14-bit mask differs from X's 20-bit mask; X's 20-bit mask (`0xFFFFF`) is used here. J does not use its mask for reading (it looks the BIF resource up by id), so the two do not conflict in practice. The KEY reader confirms the split with synthetic data.
- P: `Chitin(key_path=...)`.

**Duplicate keys (O5).** When one `(resref, type)` appears more than once in the KEY, X keeps the **last** by index order (BIF index ascending, then key-table order inside the BIF, `mergeKEY` iterates `getResources()` in key-table order and each is appended; last in the list wins at equal priority); J keeps the **last** in key-table order (`_keyByRefType.set` overwrites, L90); R keeps the **first** (`insert` per BIF in ascending index order, `keybif.cpp` L37-61). P: last in its list (inferred from its dict comprehension). MAJORITY for last wins (X, J, P). **OPEN O5**, probe P-KEYDUP (count of duplicate `(resref, type)` keys in `chitin.key`; expected 0). Proposed default: last wins, and `trace` lists the earlier duplicates as shadowed.

**Types.** Chitin holds any type. The KEY gives the type id; BIF type is trusted on disagreement (X).

### RL12. `dialog.tlk`

`dialog.tlk` (and `dialogf.tlk` where present) is a talk table, loaded by path from the game root. It is **not** a resource container and does not take part in precedence. The resolver does not index it; `cotoroid-formats`/`cotoroid-resources` expose it through a separate `TalkTable` provider (X `TalkMan.addTable("dialog", "dialogf", ...)`, `kotor.cpp` L290-294). K1CP changes the file in place (section 1); the profile root selects which file is read. Every reader goes through one profile accessor, `ContentProfile::talk_table_bytes`, which for `k1-modded` reads the overlay's `dialog.tlk` before the base install's (section 7.3).

### RL13. Case-insensitivity and the filesystem

**Claim (AGREED).** All name matching is ASCII case-insensitive: directory names (`Override`, `TexturePacks`, `streamwaves`), file names (`M12ab.mod` for module `m12ab`), resrefs and extensions. The install is on a case-insensitive filesystem (Windows), but the resolver must not depend on that: each provider builds its own lowercase index at open time. If two directory entries fold to the same name (impossible on Windows, possible elsewhere) the diagnostic and rule RL16 apply.

Sources: X `FilePath::findSubDirectory(..., true)` and `ResourceManager::findArchive` lowercases; R `findFileIgnoreCase`; J lowercases stems; P `CaseAwarePath`/`CaseInsensitiveDict`.

### RL14. Root-directory files and the executable

X indexes loose files in the game root at priority 1 (`registerDataBase`, `src/aurora/resman.cpp` L237-258) and `swkotor.exe` (cursor resources) at 154; R adds the EXE as the highest-priority container. These are out of scope: the executable is not read (AGENTS.md rule 4 forbids decompilation/disassembly; reading its resource section is deferred to its own decision) and root-level loose files are not resources. Cursors/icons are a frontend concern.

### RL15. Duplicates inside one container

If one ERF/RIM contains the same `(resref, type)` twice: X keeps the last listed (equal priority, insertion order); R keeps the first. MAJORITY is not available (two references, they disagree): **OPEN O15**. Proposed default: last in key-list order wins, consistent with RL11. Probe P-CAPDUP: count intra-capsule duplicate keys over every ERF/RIM in the install (expected 0).

### RL16. Duplicates inside one directory tree

Two files that fold to the same `(stem, type)` in one loose directory (Override, stream trees): deterministic order, not an error. Resolution: the shallower relative path wins; at equal depth the lexicographically greater lowercased relative path wins; the rest are shadowed and shown by `trace`. Neither X (filesystem order) nor R (`directory_iterator` order, first wins) specify an order; both are non-deterministic across platforms. Not observable in either install (section 1).

### RL17. Provenance and trace

For every successful lookup `ResourceManager` returns the winning provider, container-relative path, offset and size, and the ordered list of shadowed candidates. `trace(resref, type)` returns **all** candidates in precedence order with layer, provider id, container name, entry index, offset, size and (when requested) a content hash; it never returns content. Provider ids are stable strings: `override`, `module:<name>.mod`, `module:<name>_s.rim`, `module:<name>.rim`, `lips:<file>`, `patch.erf`, `texturepack:<file>`, `stream:<dir>`, `movies`, `rims:<file>`, `chitin:<bif>`.

## 5. Open items

The items observable only on an experimental install of the original game are `O1`, `O2`, `O3`, `O4` and `O10`; the others are unobservable on the reference content and are decided by tests.

Each OPEN item gives the competing claims, a proposed default (used by the implementation until the probe or a new ADR changes it), the deciding synthetic test (pins the default; test names are for `crates/cotoroid-resources/tests/precedence.rs`) and, where possible, a content probe (section 7.2).

### O1. Override above or below the current module's capsules

**T1 result (2026-10-22, section 11):** P-OVRMOD found **0** K1CP Override keys in any vanilla module capsule and 0 in K1CP's own `.mod` files, so the reference content gives no evidence either way. Default unchanged. Still open for an experimental-install probe.

- **Claims.** Module capsules above Override: X (module 1000 vs Override 500, `module.cpp` L232-244, `kotor.cpp` L285) and R (module containers pushed after everything, `loadModuleResources`). Override above module capsules: J (`getCache` scope order override, module, global) and P (default `locations` order puts `OVERRIDE` before `CUSTOM_MODULES` and `MODULES`).
- **Proposed default.** **Override above the module layer.** Reasons: it is the order the community describes (a file in Override replaces the same file anywhere else); K1CP ships 561 Override files whose types include module-scoped data (`wok` 8, `lyt` 5, `vis` 10, `pwk` 1, `dlg` 11, `utc` 26, `uti` 4, `ncs` 54); and K1CP ships its module changes (anything in `are`/`git`/`ifo`) as `.mod` files rather than Override: its Override contains none of those three types. A K1CP Override file shadowed by a module capsule would be dead weight.
- **Caveat.** Whether a type such as `are`/`git`/`ifo` is ever read through the layered lookup at all (instead of directly from the module capsule) is unknown. If the original reads them directly from the capsule, Override never affects them; the default would then only differ for types that K1CP's Override does not contain, so the K1CP result is unaffected either way. The resolver exposes `layer_policy` per type class only if a probe shows it is needed.
- **Deciding synthetic tests.** `override_beats_module_mod`: Override has `a.utc` = bytes `O`; `modules/m01.mod` has `a.utc` = `M`; set module `m01`; expect `O`, `shadowed = [module:m01.mod]`. Same fixture with `m01.rim` and `m01_s.rim` only. `override_beats_module_for_every_type_class`: repeat with `ifo`/`are`/`git` (documents that the default applies to them too).
- **Content probe.** P-OVRMOD (section 7.2): for every K1CP Override `(resref, type)`, list the vanilla modules whose `X.rim ∪ X_s.rim` contain the same key. A non-empty intersection is strong evidence for Override > module (K1CP was authored against the original executable); an empty one proves nothing. If still undecided, a targeted probe on `installs\experimental\` per PLAN §6, item 5.

### O2. Override subfolders

**SETTLED (2026-11-25, ADR-0007 am. 2; medium confidence, not verified in the running game).** The game scans `Override/` **non-recursively**: the top level and `Override/textures` take part; files in any other subfolder (and in a folder below `textures`) are ignored. The profile option is `override_scope` (`DirScope`: `TopLevel`, `TopLevelAndTextures` (the default), `Recursive`); `Recursive` stays only so the choice can be reversed without a code change. A top-level file beats a `textures` file of the same key (RL16, shallower path wins). Tests: `override_subfolder_file_is_ignored_unless_scope_is_recursive`, `override_textures_folder_is_read_and_top_level_beats_it`, `directory::tests::textures_scope_reads_top_level_and_textures_only`.

**KotOR II** reads the folders directly inside `Override/` as well, whatever their name, and nothing deeper (`DirScope::OneLevel`, ADR-0007 am. 6).

*History.* **T1 result (2026-10-22, section 11):** Neither install has an Override subdirectory; unobservable. The earlier default (`override_recurse = true`) is replaced.

- **Claims.** Searched: R (recursive `FolderResourceContainer`), P (K1 only). Not searched: X (depth 0), J (`recursive: false`).
- *Superseded proposal.* The Override provider took a profile flag `override_recurse` that defaulted to **true for KotOR I** (P is the only reference that distinguishes the games, and states K1 recurses; R recurses for both), with duplicate handling per RL16. Neither install has an Override subdirectory, so the default is unobservable today; the flag exists so the choice can be reversed without a code change (but changing the default needs an ADR).
- **Deciding synthetic tests.** `override_subfolder_file_is_ignored_unless_scope_is_recursive`: `Override/sub/x.2da` only; expect not found by default, found with `Recursive`. `override_root_beats_textures_duplicate`: `Override/x.2da` = `R`, `Override/textures/x.2da` = `S`; expect `R`.
- **Probe.** Original-game probe only (experimental install).

### O3. `.mod` replaces or layers over `.rim` + `_s.rim`

**T1 result (2026-10-22, section 11):** P-MODSUPER: 93 of the 94 K1CP `.mod` are supersets of their rim pair; **one module's `.mod` lacks one `ncs` that no other layer holds**. Not contradicted, not proven unobservable. Default (replace) unchanged; an experimental-install probe on that one script would settle it.

**Follow-up (2026-10-22): the missing script is orphaned, so O3 is unobservable on the reference content.**
- **The missing key** is a 113-byte script whose name ends in `-`. In both profiles it is held only by that module's `_s.rim`.
- **It is a packaging omission, not a K1CP patch decision.**
  - K1CP ships that module's `.mod` prebuilt in its installer data: the installer copies it, then adds two `cp_*` scripts.
  - The shipped file already lacks this one key. Every key it shares with vanilla's rim pair is byte-identical.
  - Neither `changes.ini`, the K1CP sources nor the installer log mention the script.
  - Other trailing-`-` and 16-character names survive in the other `.mod` files, so this is not a naming bug.
- **Nothing references it.** A raw-byte search of every resource in both profiles found no hit:
  - Scope: about 87k resources across Override, `patch.erf`, chitin, all capsules and lips.
  - Targets: the resref, its unhyphenated sibling, and fragments of its name.
  - This covers GFF ResRef/CExoString fields, NCS string constants and 2DA cells.
  - A control resref was found by the same method.
  - The whole family of scripts with that name prefix is unreferenced in vanilla too.
- **Conclusion:**
  - Neither the replace nor the layered reading can make the game ask for it.
  - Default (replace) unchanged; no experimental-install probe is needed for this module.
  - Caveat: a script name hard-coded in the original executable cannot be excluded (AGENTS.md rule 4).
  - Any future content where a `.mod` lacks a **referenced** key reopens O3.

- **Claims.** Replace: P. Layered (`.mod` first, then the RIMs): R, J. X: not supported at the pinned commit.
- **Proposed default.** Replace (RL6).
- **Deciding synthetic tests.** `mod_replaces_rim_pair`: `m01.rim` has `a.utc` and `b.utc`; `m01_s.rim` has `c.ncs`; `m01.mod` has only `a.utc`. Expect `a.utc` from the `.mod`; `b.utc` and `c.ncs` **not found** at the module layer (found only if a lower layer has them). `mod_absent_uses_rim_pair`: remove the `.mod`; `a.utc` comes from `m01.rim`, `c.ncs` from `m01_s.rim`.
- **Content probe.** P-MODSUPER.

### O4. `patch.erf` vs chitin

**T1 result (2026-10-22, section 11):** P-PATCHKEYS: 11 `patch.erf` keys also exist in chitin and 8 of them differ in size, so the order is observable; patch-above-chitin is the only reading under which those 8 updates take effect. Default unchanged (supporting evidence, not proof).

- **Claims.** Above chitin: X, R. Below chitin: P. Silent: J.
- **Proposed default.** Above chitin.
- **Deciding synthetic test.** `patch_erf_beats_chitin`, `override_beats_patch_erf`, `patch_erf_not_indexed_for_k2_profile` (the flag is derived from the game id; KotOR II is out of scope but the flag is typed).
- **Probe.** P-PATCHKEYS.

### O5. KEY duplicate winner

**T1 result (2026-10-22, section 11):** P-KEYDUP: 0 duplicate keys in `chitin.key` (25,836 entries). Unobservable on the reference content.

- **Claims.** Last wins: X, J (and P). First wins: R.
- **Proposed default.** Last wins; earlier duplicates listed as shadowed.
- **Deciding synthetic tests.** `key_duplicate_across_bifs_last_wins` (BIF 0 and BIF 1 both contain `x.2da` through the KEY; expect BIF 1), `key_duplicate_within_bif_last_key_entry_wins`.
- **Probe.** P-KEYDUP.

### O6. GUI texture pack vs quality pack

**T1 result (2026-10-22, section 11):** P-TEXOVERLAP: the GUI pack shares no key with any quality pack. Unobservable on the reference content.

- **Claims.** Quality pack above GUI: X, R, P. GUI above quality pack: J.
- **Proposed default.** Quality above GUI.
- **Deciding synthetic test.** `quality_pack_beats_gui_pack`.
- **Probe.** P-TEXOVERLAP (key overlap `gui` vs each of `tpa`, `tpb`, `tpc`, and each vs the texture entries in chitin).

### O7. Same stem as `.tpc` and `.tga` in one layer

**T1 result (2026-10-22, section 11):** No stem exists as both `tpc` and `tga` in one layer (checked for Override in section 1; no pack holds a `tga`). Unobservable.

- **Claims.** X returns the earlier type in its image list (DDS, TPC, TXB, TGA); P tries TPC then TGA; J reads only TPC for packs and Override textures use `.tpc` (`fetchOverride`).
- **Proposed default.** Layer first, then `tpc` before `tga`.
- **Deciding synthetic tests.** `texture_tpc_beats_tga_in_same_layer`, `texture_tga_in_higher_layer_beats_tpc_in_lower_layer`.
- **Probe.** None available (0 overlapping stems); original-game probe only.

### O8. Which `rims/` files are active

**T1 result (2026-10-22, section 11):** P-RIMS: every rim key is in chitin with the same size; `legal`, `legaldx`, `subglobal`, `subglobaldx` are empty; `miniglobal` is a subset of `global`. 13 2DAs of `global.rim` differ from chitin in bytes only by NUL versus TAB separators. Default unchanged (ten files, the other two excluded; neither holds a unique key).

See RL9. Default: ten X-listed RIMs between GUI pack and chitin, the other two only if P-RIMS shows unique keys. Deciding synthetic tests: `rims_dir_provider_is_below_gui_pack_above_chitin`, `rims_missing_dir_is_not_an_error`.

### O9. Which `lips/*.mod` are global

**T1 result (2026-10-22, section 11):** P-LIPKEYS: only `localization.mod` of the six global archives is non-empty; copies shared by several lip archives are byte-identical. K1CP `.mod` files hold 6 lips that differ from the lip archives, and the default (module above lips) is the order under which K1CP's versions win. Default unchanged.

- **Claims.** R: `global.mod`, `localization.mod`. J: `localization.mod` only. X: none (no lip-sync). Install: six non-module `.mod` files.
- **Proposed default.** Load all six non-module lips archives as one global lips layer (a superset of R and J), plus `<module>_loc.mod` for the current module. If LIP keys are disjoint across all 123 archives the choice is unobservable and loading the superset is safe.
- **Deciding synthetic tests.** `lips_module_loc_mod_follows_current_module`, `lips_global_archives_always_present`, `lips_module_swap_removes_old_loc`.
- **Probe.** P-LIPKEYS (type histogram per `lips/*.mod`, and cross-archive duplicate keys).

### O10. Loose stream WAVs vs chitin WAVs

**T1 result (2026-10-22, section 11):** P-WAVDUP: 797 `streamsounds` keys also exist in chitin and none has the same size (790 differ by exactly 470 bytes), so the order is observable at byte level. Default unchanged; confirmation needs an experimental-install probe.

- **Claims.** Loose above chitin: X, R. Chitin first: J.
- **Proposed default.** Loose above chitin.
- **Deciding synthetic test.** `stream_wav_beats_chitin_wav`.
- **Probe.** P-WAVDUP.

### O11. `X.rim` vs `X_s.rim` overlap order

**T1 result (2026-10-22, section 11):** P-RIMDISJOINT: 0 overlapping keys in all 117 modules. Unobservable on the reference content.

- **Claims.** `_s` above main: X, R. Main above `_s`: J.
- **Proposed default.** `_s.rim` above `.rim`.
- **Deciding synthetic test.** `module_s_rim_beats_main_rim`.
- **Probe.** P-RIMDISJOINT.

### O12. Resref longer than 16 in a loose file name

Decided by rule N3 as amended (2026-11-25): indexed under the full lowercased name, up to 64 bytes; longer is skipped with a diagnostic. Tests `loose_file_stem_over_16_is_indexed_under_its_full_name`, `directory::tests::long_stem_is_indexed_whole_up_to_the_limit`.

### O13. Non-texture entries in packs and patch.erf

**T1 result (2026-10-22, section 11):** P-PACKTYPES: the GUI pack holds one `txi`; the quality packs hold only `tpc`; `patch.erf` holds `gui`, `2da`, `mdl`, `mdx` and `tpc`. Default (serve every type) unchanged.

- Default: all types are served from their archive (X, R). Tests `pack_serves_txi_entry`, `patch_erf_serves_any_type`. Probe P-PACKTYPES.

### O15. Duplicates inside one ERF/RIM

**T1 result (2026-10-22, section 11):** P-CAPDUP: 0 duplicate keys in any container. Unobservable on the reference content.

- **Claims.** Last wins: X. First wins: R.
- **Proposed default.** Last wins.
- **Deciding synthetic test.** `capsule_duplicate_key_last_wins`.
- **Probe.** P-CAPDUP.

## 6. What providers return

Provider kinds, matching the `ResourceProvider` trait as specified (`id()`, `kind()`, `list()`, `open(resref, type)`):

| Kind | Used for | Index | `open` |
|---|---|---|---|
| `Directory` | `Override`, `streamwaves`, `streamsounds`, `streammusic`, `movies` | lowercase `(stem, type)` map built at open; recursive per flag | reads the file |
| `KeyBif` | `chitin.key` + BIFs | KEY table; BIF resource table read lazily | seeks into the BIF; the whole BIF is never loaded |
| `Erf` | `.mod`, `patch.erf`, `swpc_tex_*.erf`, `lips/*.mod` | key list | offset + size read |
| `Rim` | `.rim` | resource list | offset + size read |

A provider's `list()` is deterministic: sorted by `(type id, resref)`.

## 7. Contract summary

### 7.1 Precedence (highest first)

The manager holds the following layers and searches them top to bottom; the first hit wins. Within a layer, members are searched in the order shown.

| # | Layer | Members, highest first | Status |
|---|---|---|---|
| 1 | **Override** | files in `Override/` and `Override/textures` (`override_scope`); duplicates by RL16 | Layer above chitin/patch/packs AGREED; scope settled (O2); vs module layer OPEN O1 (default: above) |
| 2 | **Current module** | `modules/<m>.mod` if present, else `<m>_s.rim`, then `<m>.rim` | `.mod` first AGREED; replace-vs-layer OPEN O3 (default replace); `_s`>main OPEN O11 |
| 3 | **Module lips** | `lips/<m>_loc.mod` | MAJORITY (R, J); position unobservable (disjoint types) |
| 4 | **Global lips** | `lips/localization.mod` only (ADR-0007 amendment 4; the other five are empty) | closed (ADR-0007 amendment 4) |
| 5 | **patch.erf** | `patch.erf` | MAJORITY (X, R); OPEN O4 |
| 6 | **Quality texture pack** | `swpc_tex_tpa|tpb|tpc.erf` per `texture_quality` (default High = tpa) | AGREED |
| 7 | **Loose streams** | `movies`, `streammusic`, `streamwaves`, `streamsounds` (recursive) | MAJORITY vs chitin (O10); order among them unobservable |
| 8 | **GUI texture pack** | `swpc_tex_gui.erf` | quality-over-GUI OPEN O6 |
| 9 | **Global RIMs** | `rims/*.rim` as decided by O8 | OPEN O8 |
| 10 | **Chitin** | BIFs in KEY BIF-index order; last KEY entry wins | OPEN O5 (default last wins) |

Rules that hold at every layer:

- Identity is `(resref_ascii_lowercase, type_id)`; names are matched case-insensitively (N2, N5).
- Module change replaces layers 2 and 3 atomically (RL2). Quality change replaces layer 6 only (RL8).
- `trace` returns every candidate from every layer in this order, including shadowed ones (RL17).
- `dialog.tlk` is not part of the stack (RL12). `swkotor.exe` and root loose files are not part of the stack (RL14).
- `X_dlg.erf`, `X_a.rim`, `X_adx.rim` and `live1.key` are not indexed for KotOR I.
- A missing optional directory or archive (Override, patch.erf, rims, lips, a texture pack) is not an error; a missing `chitin.key`, a BIF named by the KEY, or `X.rim` when no `X.mod` exists is.
- The profile (`k1-vanilla`, `k1-patched` or `k1-modded`) selects the install root and, for `k1-modded`, the overlay of section 7.3. There is no profile-specific precedence.

### 7.2 Deciding tests the implementation must include

Synthetic, built in tempdirs with `cotoroid-formats` writers (ERF and RIM) and hand-built KEY/BIF fixtures; contents are tiny marker byte strings. File: `crates/cotoroid-resources/tests/precedence.rs` unless noted.

Core:

1. `override_beats_chitin`, `override_beats_patch_erf`, `override_beats_texture_pack`, `override_beats_streams`.
2. `override_beats_module_mod` and `override_beats_module_rim_pair` (O1).
3. `override_names_are_case_insensitive` (`Override/FOO.2DA` found by `foo` + `2da`; ASCII-only folding; a non-ASCII name is not folded).
4. `override_subfolder_file_is_ignored_unless_scope_is_recursive`, `override_textures_folder_is_read_and_top_level_beats_it`, `override_root_beats_textures_duplicate` (O2).
5. `mod_replaces_rim_pair`, `mod_absent_uses_rim_pair`, `module_s_rim_beats_main_rim`, `module_without_s_rim_is_ok_with_report`, `module_with_neither_mod_nor_rim_is_an_error`.
6. `module_dlg_erf_ignored_for_k1`, `module_a_and_adx_rim_ignored`.
7. `module_change_replaces_module_layer_only` (set module `m01`, then `m02`; `m01`-only resources vanish, chitin/Override/pack resources unchanged).
8. `module_names_are_union_of_mod_and_rim_stems` (excluding `_s` stems; case-insensitive).
9. `patch_erf_beats_chitin`, `patch_erf_below_module`, `patch_erf_absent_is_ok`.
10. `texture_quality_selects_exactly_one_pack` (High, Medium, Low -> only that pack indexed), `quality_pack_beats_chitin`, `quality_pack_beats_gui_pack` (O6), `texture_pack_swap_keeps_other_layers`, `texture_tpc_beats_tga_in_same_layer`, `texture_tga_in_higher_layer_beats_tpc_in_lower_layer` (O7).
11. `pack_serves_txi_entry`, `patch_erf_serves_any_type` (O13).
12. `lips_module_loc_mod_follows_current_module`, `lips_global_archives_always_present`, `lips_module_swap_removes_old_loc`, `lips_below_override_and_module` (O9).
13. `stream_dirs_found_recursively_by_stem_and_wav_type`, `stream_wav_beats_chitin_wav` (O10), `movies_exposed_as_bik_without_reading_bytes`.
14. `rims_dir_provider_is_below_gui_pack_above_chitin`, `rims_missing_dir_is_not_an_error` (O8).
15. `key_duplicate_across_bifs_last_wins`, `key_duplicate_within_bif_last_key_entry_wins`, `key_type_disagreeing_with_bif_trusts_bif`, `key_names_missing_bif_is_an_error`, `bifs_not_named_by_key_are_ignored`, `bif_path_backslashes_and_case_resolve` (O5, RL11).
16. `capsule_duplicate_key_last_wins` (O15), `directory_duplicate_shallower_path_wins` (RL16).
17. `resref_longer_than_16_is_rejected_for_fixed_fields_and_accepted_for_loose_names`, `loose_file_stem_over_16_is_indexed_under_its_full_name`, `resref_is_ascii_lowercased_only`.
18. `trace_lists_every_candidate_in_precedence_order_with_sizes_and_never_content`, `resolved_reports_shadowed_providers` (RL17).
19. `list_order_is_deterministic` (BTreeMap/sorted listings; no HashMap).
20. `profile_changes_only_the_install_root` (the same fixture tree under two profile ids gives identical precedence).
21. `unknown_type_ids_are_kept` (in `cotoroid-formats`: `Unknown(u16)` round trip for a KEY/ERF entry), `type_2011_is_mod_and_2057_is_sav` (T2).

Content probes for the local T1 run (counts only, never committed; each is a `resources` or `formats scan --profile` report mode):

| Probe | Counts | Decides |
|---|---|---|
| P-OVRMOD | K1CP Override keys that also exist in vanilla module capsules (per module count) | O1 |
| P-MODSUPER | for each of the 94 K1CP `.mod`: keys missing vs `rim ∪ _s.rim` | O3 |
| P-RIMDISJOINT | per module: key overlap between `X.rim` and `X_s.rim` | O11 |
| P-KEYDUP | duplicate `(resref, type)` keys in `chitin.key` | O5 |
| P-CAPDUP | duplicate keys inside each ERF/RIM | O15 |
| P-PATCHKEYS | keys of `patch.erf` also in chitin; type histogram of `patch.erf` | O4, O13 |
| P-TEXOVERLAP / P-PACKTYPES | key overlap `gui`/`tpa`/`tpb`/`tpc`/`textures.bif`; type histograms per pack | O6, O13 |
| P-RIMS | per `rims/*.rim`: type histogram, keys shared with chitin and with each other | O8 |
| P-LIPKEYS | per `lips/*.mod`: type histogram; cross-archive duplicate keys | O9 |
| P-WAVDUP | `(stem, wav)` present both loose and in chitin | O10 |
| P-TYPES | histogram of type ids across chitin and every capsule; list of ids not in the registry | T1 |

### 7.3 The `k1-modded` profile: a virtual install (ADR-0054, ADR-0007 amendment of 2026-11-10)

`k1-modded` reads `vanilla_reference` (`k2-modded`: `[k2].patched_reference` when that key is set, else `[k2].vanilla_reference`, ADR-0064 amendment 6) through the overlay of the mod set last applied by `cotoroid mods apply`: the base folder, read-only, plus a copy-on-write map of game-folder paths that the mods' installers would have written. The overlay adds **no layer and no order**; the stack of 7.1 is built over the virtual install exactly as over an installed folder.

**Which set.** `<cache_root>/mods/resolved/APPLIED` names the applied set's fingerprint; its overlay is `<cache_root>/mods/resolved/<first 16 hex digits>/index.json`, its new bytes are blobs in `<cache_root>/mods/blobs/<xx>/<sha256>`. The profile reads that set, never the mod list, so editing the list without applying changes nothing. No `APPLIED`, a missing or invalid index, an index for another set, or one resolved over another base folder are errors that name `cotoroid mods apply`; `k1-modded` never silently falls back to vanilla.

**The overlay schema** (`cotoroid_resources::overlay::OverlayIndex`, version 1; written by `cotoroid-mods`, which depends on `cotoroid-resources`, never the reverse):

| Field | Meaning |
|---|---|
| `version` | 1; any other is refused |
| `fingerprint` | the mod-set fingerprint, lowercase SHA-256 |
| `base_root`, `base_digest` | the base install the set was resolved over, and its digest |
| `files` | normalised game path (lowercase, `/`, no `..`, drive or NUL) → node, sorted |

A node is `file` (one `content`), `capsule` (a capsule as an entry list: `kind` `erf`/`mod`/`sav`/`hak`/`rim`, ERF header values, and `entries` of lowercase resref, type id and `content`; only at a `.mod`/`.erf`/`.rim`/`.sav` path) or `deleted` (the path is gone, such as an earlier mod's texture dropped by format shadowing, ADR-0054 decision 9). A `content` is a byte range (`offset`, `len`, optional `sha256`) of a `source`: `base` (a game path of the base install, located case-insensitively), `external` (an absolute path, the extraction cache) or `blob` (a SHA-256). The index is untrusted input: it is size-capped (256 MiB) and validated on load (paths normalised, ranges without overflow, blob names, capsule nodes only at capsule paths, entry names that are resrefs, counts), and nothing panics on it (proptest).

**How the layers see it.**

| Layer | Virtual install |
|---|---|
| 1 Override | the base `Override/` files, minus every path the overlay holds a node for, plus the overlay's `override/…` files, under the same recursion and RL16 rules |
| 2 Current module | `modules/` lists the base files with the overlay applied, so an overlay `modules/<m>.mod` takes part in the `.mod`-versus-RIM rule (RL3, RL6) exactly as an installed file; an overlay `deleted` removes a base capsule |
| 3, 4 Lips | `lips/` likewise |
| 5 patch.erf | the overlay's `patch.erf` when it has one |
| 6, 8 Texture packs | `texturepacks/` likewise |
| 7 Loose streams | as layer 1, for `movies`, `streammusic`, `streamwaves` and `streamsounds`, also when the base has no such folder |
| 9 Global RIMs | `rims/` likewise |
| 10 Chitin | the base install only; an overlay that changes `chitin.key` or `data/` is refused |

A capsule the overlay holds as an entry list is served by `OverlayCapsuleProvider` with the provider id the installed file would have (`module:<m>.mod`); each entry is read by its own range wherever it lives, so a module K1CP patched reads its untouched entries in place from the base RIMs. A capsule that is a whole file goes through the `ArchiveOpener` like any other. Reads are lazy everywhere (offset and size; no archive is loaded whole). `trace` shows the same ids; an overlay capsule entry's location names its source (`entry #n @offset+len in base modules/x.rim`). Overlay files where no layer reads (a readme at the root) are listed as `OverlayUnread` diagnostics.

With no mod set (`k1-vanilla`, `k1-patched`) every path is the one it always was; `an_empty_overlay_traces_exactly_like_the_base_install` (`tests/modded_overlay.rs`) checks that an empty overlay gives the base install's `trace` and bytes for every key.

## 8. Probe reference

The probes in 7.2 are read-only analyses over the two installs, implemented as report modes of `cotoroid-cli resources`/`formats scan`. They print counts and resource keys' *aggregates* only (no content, no strings, no dialogue). Where a probe output disagrees with a proposed default, the default is changed only by a new ADR (AGENTS.md rule 9), and the affected rule in this file is updated in the same commit.

## 9. Summary of disagreements between references

| Topic | X | R | J | P | Proposed |
|---|---|---|---|---|---|
| Override vs module capsules | module above | module above | Override above | Override above | Override above (O1) |
| Override subfolders | no | yes | no | K1 yes | top level and `textures` only (O2) |
| `.mod` for K1 modules | not supported | layered, top | layered, top | replaces pair | replace (O3) |
| `_s.rim` vs `.rim` | `_s` above | `_s` above | `.rim` above | n/a | `_s` above (O11) |
| `patch.erf` vs chitin | patch above | patch above | not loaded | chitin above | patch above (O4) |
| KEY duplicates | last | first | last | last | last (O5) |
| GUI vs quality pack | quality | quality | GUI | quality | quality (O6) |
| Streams vs chitin | streams | streams | chitin | n/a | streams (O10) |
| `rims/` | 10 loaded | not loaded | loaded, unused | unused | by probe (O8) |
| Global lips | none | global + localization | localization | n/a | all six (O9) |
| Movies | resource | by path | n/a | n/a | resource, no bytes |
| id 2057 | sav | named `Mod` | sav | sav | sav (T2) |
| Resref >16 | n/a | truncate | n/a | n/a | fixed fields reject; loose names kept whole up to 64 bytes (N3) |
| Intra-capsule duplicates | last | first | n/a | n/a | last (O15) |

## 10. Implementation status of the deciding tests

Added when the engine-side resolver landed in `cotoroid-resources` (part 1). This section does not change the contract. "Decided by test" means the default is pinned by a synthetic test: it fixes what Cotoroid does and makes the choice visible; it is not evidence about the original engine (section 0). Tests live in `crates/cotoroid-resources/tests/precedence.rs` unless a unit-test module is named. Archives in those tests are stood in for by a line-based fake opener, so the provider-level rules are pinned there; the byte-level archive rules (KEY, BIF, ERF, RIM) and the end-to-end chain are pinned in `crates/cotoroid-resources/tests/real_archives.rs`, which runs the real `FormatsArchiveOpener` over synthetic KEY/BIF/ERF/MOD/RIM files written with the `cotoroid-formats` writers (second table below).

| Rule | Decided by test |
|---|---|
| RL1, layer order of Override | `override_beats_chitin`, `override_beats_patch_erf`, `override_beats_texture_pack`, `override_beats_streams` |
| O1 Override vs module | `override_beats_module_mod`, `override_beats_module_rim_pair`, `override_beats_module_for_every_type_class` |
| O2 Override subfolders; RL16 | `override_subfolder_file_is_ignored_unless_scope_is_recursive`, `override_root_beats_textures_duplicate`, `directory_duplicate_shallower_path_wins` (also `directory::tests::duplicates_resolve_shallow_first_then_greater_path`) |
| RL13, N2 case-insensitivity | `override_names_are_case_insensitive`, `module_file_names_are_case_insensitive` |
| O3 `.mod` replaces the pair; RL3 | `mod_replaces_rim_pair`, `mod_absent_uses_rim_pair`, `module_with_neither_mod_nor_rim_is_an_error`, `module_without_s_rim_is_ok_with_report` |
| O11 `_s.rim` above `.rim` | `module_s_rim_beats_main_rim` |
| KotOR II module capsule order | `a_mod_replaces_the_dlg_erf_too`, `without_a_mod_the_rim_beats_s_rim_beats_dlg_erf` |
| RL3 K2/Xbox capsules ignored | `module_dlg_erf_ignored_for_k1`, `module_a_and_adx_rim_ignored` |
| RL2 module switch replaces layers 2 and 3 only | `module_change_replaces_module_layer_only`, `set_module_rejects_providers_in_the_wrong_layer_without_changing_anything` |
| RL2 module names | `module_names_are_union_of_mod_and_rim_stems` |
| O4, RL7 `patch.erf` | `patch_erf_beats_chitin`, `patch_erf_below_module`, `patch_erf_absent_is_ok`, `patch_erf_not_indexed_for_k2_profile` |
| RL8, O6 texture packs | `texture_quality_selects_exactly_one_pack`, `quality_pack_beats_chitin`, `quality_pack_beats_gui_pack`, `texture_pack_swap_keeps_other_layers` |
| O7 `tpc` vs `tga` | `texture_tpc_beats_tga_in_same_layer`, `texture_tga_in_higher_layer_beats_tpc_in_lower_layer` |
| O13 | `pack_serves_txi_entry`, `patch_erf_serves_any_type` |
| O9, RL5 lips | `lips_module_loc_mod_follows_current_module`, `lips_global_archives_always_present`, `lips_module_swap_removes_old_loc`, `lips_below_override_and_module` |
| O10, RL10 streams and movies | `stream_dirs_found_recursively_by_stem_and_wav_type`, `stream_wav_beats_chitin_wav`, `movies_exposed_as_bik_without_reading_bytes` |
| O8, RL9 `rims/` | `rims_dir_provider_is_below_gui_pack_above_chitin`, `rims_missing_dir_is_not_an_error`, `rims_default_set_is_the_ten_x_files_and_all_twelve_on_request` |
| O5 KEY duplicates (provider level) | `key_duplicate_across_bifs_last_wins`, `key_duplicate_within_bif_last_key_entry_wins` |
| O15 capsule duplicates | `capsule_duplicate_key_last_wins`, `archive::tests::duplicates_last_wins_and_bad_names_are_skipped` |
| N1 to N3 resrefs | `resref_longer_than_16_is_rejected_for_fixed_fields_and_accepted_for_loose_names`, `loose_file_stem_over_16_is_indexed_under_its_full_name`, `resref_is_ascii_lowercased_only` (unit tests in `resref.rs`) |
| T1, T2 type registry | `restype::tests::type_2011_is_mod_and_2057_is_sav`, `restype::tests::unknown_type_ids_are_kept`, `archive::tests::maps_raw_ids_reads_ranges_and_keeps_unknown_ids` |
| RL17 trace and provenance | `trace_lists_every_candidate_in_precedence_order_with_sizes_and_never_content`, `resolved_reports_shadowed_providers`, proptest `resolve_is_the_first_non_empty_candidate_of_trace` |
| Determinism | `list_order_is_deterministic`, `directory_listing_is_independent_of_creation_order` |
| Profile does not alter precedence | `profile_changes_only_the_install_root` |
| RL11 missing `chitin.key` | `chitin_key_missing_is_an_error_only_with_an_opener`, `archive_layers_are_skipped_with_a_report_when_there_is_no_opener` |

Where the registry lives: the type registry and the resref type are in `cotoroid-resources` (`restype`, `resref`), not in `cotoroid-formats`; the archive readers expose raw `u16` ids and lowercased resref strings and the archive providers map them. So the two tests that section 7.2 item 21 assigns to `cotoroid-formats` are in `cotoroid-resources` instead.

Byte-level tests, decided in `tests/real_archives.rs` (no longer open):

| Rule | Decided by test |
|---|---|
| RL11 KEY entry type vs BIF row type: the BIF wins, a `KeyTypeMismatch` note is recorded | `key_type_disagreeing_with_bif_trusts_bif` |
| RL11 a BIF named by the KEY but absent is an error | `key_names_missing_bif_is_an_error` |
| RL11 BIFs in `data/` not named by the KEY are never opened | `bifs_not_named_by_key_are_ignored` |
| RL11 KEY path: `\` becomes `/`, each component matched ASCII-case-insensitively; provider id is the lowercased normalised path | `bif_path_backslashes_and_case_resolve` |
| RL11 a KEY path cannot leave the game root (`..` is unresolvable, so the BIF is "missing") | `bif_path_cannot_leave_the_game_root` |
| RL11 a KEY entry pointing at a BIF index or row that does not exist is an error | `key_entry_pointing_nowhere_is_an_error` |
| O5 duplicate across BIFs: the higher BIF index wins, the earlier one stays visible to `trace`; it follows BIF index, not key-table position (X) | `key_duplicate_across_bifs_last_wins`, `key_duplicate_across_bifs_follows_bif_index_not_key_table_order` |
| O5 duplicate inside one BIF: the last key-table entry wins | `key_duplicate_within_bif_last_key_entry_wins` |
| O15 duplicate inside one ERF/RIM: the last entry wins | `capsule_duplicate_key_last_wins` |
| T1 unknown type ids survive KEY/ERF/RIM readers and the resolver | `unknown_type_ids_survive_the_real_archives` |
| N2 archive names are lowercased and matched case-insensitively | `archive_names_are_lowercased_and_matched_case_insensitively` |
| RL3, O3, O11 with real MOD and RIM files | `module_mod_replaces_rim_pair_with_real_archives` |
| RL2, RL8 module switch and quality switch with real archives; a failed switch changes nothing | `module_switch_and_texture_quality_switch_with_real_archives` |
| Missing `chitin.key`, corrupt KEY/ERF, truncated BIF: errors, never panics | `missing_chitin_key_is_an_error_and_corrupt_containers_are_not_panics` |
| Opening reads headers and tables only, never entry bytes | `opening_a_profile_does_not_read_entry_bytes` |
| Section 7.1 end to end: resource `rN` exists in layer N and every layer below; the trace of each is exactly the layers from N down, with the higher BIF first; the decoy `.rim` pair under an existing `.mod` and the unselected quality pack stay invisible; mixed-case directory and file names, backslash KEY paths | `full_precedence_chain_through_the_real_opener` |
| Profile id plays no role (real archives) | `profile_changes_only_the_install_root` |
| Listing and counts are deterministic | `listing_is_deterministic_across_openings` |

The content probes of section 7.2 (P-*) were run on the reference installs on 2026-10-22; results and their bearing on the open items are in section 11.

## 11. Content probe results (T1, 2026-10-22)

Run with `cotoroid-cli resources probe` over a vanilla and a K1CP install (read-only; counts only; the report is not committed). The two installs agree on every probe except where K1CP adds content (`.mod` files, Override, a few `streamwaves`/`streamsounds` files). **No result contradicts a proposed default, so no rule changed.** Results that make a rule observable on the reference content, or that leave a risk, are marked.

| Probe | Result (both installs unless stated) | Bearing |
|---|---|---|
| P-TYPES | 38 distinct type ids over chitin (29 of them) and every capsule; **0 ids outside the registry** | T1 holds: the registry covers all reference content |
| P-KEYDUP | `chitin.key`: 26 BIFs, 25,836 entries, 25,836 distinct keys, **0 duplicates** | O5 is unobservable on the reference content; pinned by test only |
| P-CAPDUP | **0** duplicate keys in any container: 123 `lips/*.mod`, 117 `X.rim`, 117 `X_s.rim`, 94 K1CP `.mod`, `patch.erf`, 12 `rims/*.rim`, 4 texture packs | O15 is unobservable; pinned by test only |
| P-PATCHKEYS | `patch.erf` (identical in both): 97 entries (tpc 84, gui 7, 2da 4, mdl 1, mdx 1). **11 keys also in chitin** (gui 5, 2da 4, mdl 1, mdx 1), **only 3 with equal size**. Its 84 `tpc` entries include 75 that also exist in the quality pack (`resources provenance`: 3,294 pack keys, 3,219 reach the top) | **O4 is observable and the default is the only reading under which the file does anything**: 8 chitin keys differ from the patch copy. This is supporting evidence for patch above chitin, not proof about the original engine. Patch above the quality pack is observable for 75 textures |
| P-PACKTYPES / P-TEXOVERLAP | GUI pack: 1,571 entries (tpc 1,570, txi 1). `tpa`, `tpb`, `tpc`: 3,294 tpc each, **the same 3,294 keys**, 574 to 582 of them with equal size between packs. **No pack key exists in chitin; the GUI pack shares no key with any quality pack** | O6 unobservable (no overlap). O13: only the GUI pack carries a non-texture entry (one `txi`); `patch.erf` carries `gui`, `2da`, `mdl`, `mdx` |
| P-RIMS | 12 `rims/*.rim`: `global` 949 (wav 246, ncs 246, mdl 168, 2da 153, ssf 105, uti 31), `globaldx` 180 mdx, `chargen` 30 mdl, `chargendx` 30 mdx, `mainmenu` 1, `mainmenudx` 2, `miniglobal` 704 (a subset of `global`), `miniglobaldx` 40 (a subset of `globaldx`); **`legal`, `legaldx`, `subglobal`, `subglobaldx` have 0 entries**. **Every key of every rim exists in chitin with the same size; 0 keys are unique to the rims.** Bytes are identical except **13 2DAs in `global.rim` (and the same 13 in `miniglobal.rim`)**, which use NUL instead of TAB between column names and row labels; their parsed models equal the chitin copies (checked on one by canonical JSON, all 13 parse) | O8: the default (ten files, `miniglobal`/`subglobal` excluded) stands; neither extra file holds a unique key. The layer is unobservable by key and, after parsing, by value. See also the 2DA reader fix below |
| P-LIPKEYS | Only `lips/localization.mod` is non-empty among the six non-module archives (2,596 lip); `global`, `legal`, `mainmenu`, `miniglobal`, `subglobal` have 0 entries. The 117 `<module>_loc.mod` hold 15,610. 12,910 distinct keys; 1,647 keys occur in 2+ archives and **all copies are byte-identical**; none is in chitin or Override. **K1CP only:** its `.mod` capsules hold 22 lip keys that also exist in lip archives, 16 byte-identical and **6 different** | O9: order among lip archives is unobservable; loading all six is harmless (five are empty). **The 6 differing lips make module above lips observable**: with the default (layer 2 above layer 3) K1CP's updated lips win, which is plainly what K1CP intends. This supports the default over R's order (lips above the module) |
| P-WAVDUP | `streamwaves` 13,799 (K1CP 13,811) and `streammusic` 118 loose keys: **0** in chitin. `streamsounds` 970 (K1CP 974): **797 also in chitin, none with equal size**; 790 of them (K1CP: 789) are exactly 470 bytes larger loose than in chitin, 5 are 482 larger, and 2 others differ (one loose file 10,202 bytes larger, one chitin copy 130,000 bytes larger) | **O10 is observable for 797 sound effects** at byte level (the loose file is a different wrapping of the same sound, judging by the constant delta; not verified). The default (loose above chitin: X and R) stands; only an experimental-install probe can confirm |
| P-RIMDISJOINT | **0 overlapping keys** between `X.rim` and `X_s.rim` in all 117 modules | O11 unobservable; pinned by test only |
| P-MODSUPER (K1CP) | 94 `.mod`, each with a full rim pair. **93 are supersets of `X.rim` union `X_s.rim`. One is not: one module's `.mod` lacks 1 `ncs` of the pair, and that key exists in no other layer.** 342 keys exist only in a `.mod` (ncs 256, utp 13, utc 12, dlg 11, utt 10, utd 8, lip 27, uts 2, utw 2, uti 1); of 19,525 common keys 852 differ in size (ncs 513, dlg 194, utc 69, git 41, utp 18, utd 11, utt 5, are 1) | Under the replace default that script cannot be found; under the layered reading it could be. **Follow-up: the script is referenced by no resource in either profile, so O3 is unobservable on the reference content** (see O3). Default stays; no probe needed |
| P-OVRMOD | 561 K1CP Override keys (mdl 159, mdx 159, tpc 83, ncs 54, utc 26, tga 19, dlg 11, 2da 10, vis 10, wok 8, ssf 7, lyt 5, uti 4, txi 3, pwk 1, jrl 1, lip 1). **Intersection with the vanilla `X.rim`/`X_s.rim` keys of all 117 modules: 0. With K1CP's own `.mod` keys: 0.** In chitin: 408 (equal size 108); in `patch.erf`: 17; in a texture pack: 43; in nothing else: 110 | O1: the intersection is empty, so **the K1CP reference content gives no evidence either way** (as predicted in O1). Override above chitin, patch and packs is exercised by K1CP content (408, 17 and 43 keys) |

### 11.1 Provenance (which layer wins)

`cotoroid-cli resources provenance --all-modules`, with the module current in turn (counts of distinct keys; module keys are summed over the 117 modules):

| Winning layer | vanilla global | vanilla module keys | K1CP global | K1CP module keys |
|---|---|---|---|---|
| 1 Override | 0 | 0 | 561 | 0 |
| 2 current module | n/a | 20,575 | n/a | 20,916 |
| 3 module lips | n/a | 15,610 | n/a | 15,604 |
| 4 global lips | 2,596 | 0 | 2,596 | 0 |
| 5 `patch.erf` | 97 | 0 | 80 | 0 |
| 6 quality pack | 3,219 | 0 | 3,193 | 0 |
| 7 loose streams | 14,948 | 0 | 14,964 | 0 |
| 8 GUI pack | 1,571 | 0 | 1,570 | 0 |
| 9 global rims | 1,190 | 0 | 1,162 | 0 |
| 10 chitin | 23,838 | 0 | 23,459 | 0 |

K1CP: 94 of 117 modules resolve through a `.mod`. No module key resolves to Override (consistent with P-OVRMOD). Of the 561 Override keys, 110 shadow nothing, 379 shadow chitin, 28 a global rim, 26 the quality pack, 17 `patch.erf`, 1 the GUI pack. The 6 fewer module-lips keys in K1CP (15,604 against 15,610) are the 6 lips that a K1CP `.mod` supplies itself.

### 11.2 Corrections to earlier sections found by the run

- Section 1: one `streammusic` file has a 17-byte stem (the other stream stems are within 16). Rule N3 as first written skipped it with a `StemTooLong` note, in both installs. Since 2026-11-25 (N3 amended) it is indexed under its full name, and a lookup that gives the full name finds it.
- The `rims/global.rim` 2DAs use NUL separators in the binary header (see P-RIMS). `cotoroid-formats` now reads TAB or NUL there, as xoreos does (`specs/formats/2da.md`); before that fix the T1 run failed on 13 of 376 2DAs.
