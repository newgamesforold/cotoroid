<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0064: Two games, one engine: KotOR II joins as profiles of its own game

- **Title:** Every content profile belongs to one game. KotOR II gets its own profiles, paths, caches, saves, mod sets and Cotoroid Fixes, and the engine's differences between the games are data in one trait table.
- **Status:** Accepted (2026-12-10). Built: decisions 1 to 8. Decision 9 is built by amendment 1; decision 10 is a plan. Amendment 10 (2026-12-17) renames the KotOR I profiles.
- **Date:** 2026-12-10
- **Protocol:** Unchanged (v43). No save schema change: a save already records its profile, and the profile names the game.
- **Amends:** ADR-0007 (resource precedence: per-game rules, amendment below), ADR-0017 (configuration dimensions: the game follows the profile), ADR-0054 (mod sets per game), ADR-0061 (installer: one installer, both games), ADR-0063 (Cotoroid Fixes: one package per game). PLAN §1 (KotOR II is no longer a non-goal) and §7 (the K2 track).
- **Relates to:** AGENTS.md rules 1, 3, 7, 9 and 10; `specs/games.md` (the trait register).

## Context

KotOR I plays end to end on the K1CP profile. KotOR II runs on the same engine family with differences in data, a few engine rules and new systems (influence, crafting, Force forms, more companions). It is to get the same treatment (2026-12-10), with the structure ready before the game is installed.

A survey of the workspace (2026-12-10) found the simulation mostly game-neutral already:

- The engine-action registry is built at run time from the profile's own `nwscript.nss` and binds handlers by name, so KotOR II's extra routines show up as unbound rather than wrong.
- The MDL reader already reads KotOR II's longer mesh headers.
- Asset caches are keyed by profile name (`<cache_root>/<profile>/...`).
- The KotOR I assumptions sit in a few places: the profile list and config (`k1cp` everywhere), the resource stack (`patch.erf`, `streamwaves`, `_dlg.erf`, Override scope), install discovery (Steam 32370, `swkotor.exe`), the mod-set cache (one per checkout), Cotoroid Fixes (one recipe) and the frontend's title and first-run screens.

## Decision

1. **The game follows the profile.** `GameId { K1, K2 }` (`cotoroid-resources/src/game.rs`). Every `ProfileId` belongs to one game (`ProfileId::game`). There is no separate game setting that could disagree with the profile: choosing a KotOR II profile chooses KotOR II.
2. **Profile names.** KotOR I keeps `vanilla`, `k1cp` and `modded` (renamed `k1-vanilla`, `k1-patched` and `k1-modded` by amendment 10), unchanged, so every existing save, cache folder, config file and replay stays valid without a migration. KotOR II's are `k2-vanilla` and `k2-modded`. The community-patch profile for KotOR II (expected: TSLRCM) is added when the baseline is chosen (decision 9), not before.
3. **Engine differences are data.** `GameTraits` (`GameId::traits`) holds every difference the engine has to know. Engine code asks the traits and never tests the game id. Each trait cites its source in `specs/games.md`, and a provisional one is marked provisional. Differences in content (2DA columns, GFF fields, routines) are not traits: they are read from the content. A trait is an engine rule of one game, so it is allowed under rule 7. A rule shaped around one KotOR II module, script or object is still a bug.
4. **Resource precedence per game (ADR-0007 amendment).** The stack takes the game from the profile:
   - `patch.erf` is indexed for KotOR I only (`StackOptions::patch_erf` now means "as the game does").
   - A module's `X_dlg.erf` is a capsule for KotOR II only, below its RIMs. Whether a `.mod` replaces it is unknown.
   - The voice folder is `streamwaves` (KotOR I) or `streamvoice` (KotOR II).
   - `StackOptions::override_scope` is `Option`: `None` is the game's rule. KotOR II is top level only, provisionally.
   - The game-root layout check requires the game's voice folder (`check_game_root_layout_for`).
5. **Configuration (ADR-0017 amendment).** The top-level keys of `local.paths.toml` stay KotOR I's. KotOR II has a `[k2]` table: `vanilla_source`, `vanilla_reference`, `cotoroid_saves`, `playtest_logs`, `mods_root`, `mod_list`, `edition` and `new_game_module`. The defaults sit beside KotOR I's folders:
   - a source folder and a reference folder for the vanilla game, in a local folder outside the repository;
   - a `k2` folder inside the Cotoroid saves folder (the save list does not descend into it);
   - a bot-run log folder, `k2`;
   - `config/local.k2.mods.toml`.

   `ResolvedConfig` gains `game`, `k1` and `k2` (`GamePaths`). The flat per-game fields (`cotoroid_saves`, `playtest_logs`, `mods_root`, `mod_list`, `edition`, `new_game_module`) are the **active** game's, so every tool follows the profile. `KOTOR_GAME_ROOT` and `--game-root` reach the active profile's install only. The CLI's `--game k1|k2` picks the game's default profile (`k1cp`, `k2-vanilla`).
6. **Caches, saves and mod sets per game (ADR-0054 amendment).**
   - Asset, audio and script-registry caches are already keyed by profile name.
   - Mod sets live under `ResolvedConfig::mods_cache_root(game)`: `cache_root` for KotOR I as before, and `cache_root/k2` for KotOR II.
   - A save loads only on a profile of its own game (`profiles_compatible`). `modded` and `k2-modded` keep the mod-set leniency within their game.
   - A TSLPatcher mod's `LookupGameNumber` is enforced against the game it is applied to.
7. **Cotoroid Fixes per game (ADR-0063 amendment).** The package is `content/cotoroid-fixes/<game>/`. KotOR I's moved to `k1/` unchanged. KotOR II's `k2/fixes.toml` is empty. A game's recipe applies only to that game's profiles. KotOR II fix ids are `K2FIX-001` onward, and the register stays `specs/cotoroid-fixes.md`.
8. **Install discovery per game (ADR-0061 amendment).** `cotoroid-setup` finds, checks and identifies either game: per-game Steam and GOG ids, registry keys, folder names, executable and original-save folders. KotOR II's Steam app id 208580 and GOG product id 1421404581 are public store facts. Its registry keys, folder names and save folders are provisional. A stored KotOR II install is written to the `[k2]` table without touching KotOR I's keys.
9. **The KotOR II content baseline is a choice made later** (not built). KotOR II's usual community patch is TSLRCM (restored content and fixes), with M4-78EP an optional addition. Once the baseline is named, it becomes a profile like `k1cp` (an installed reference beside the vanilla one, identified by hashes in `config/install-identities.toml`), through an amendment to this ADR. Until then KotOR II runs on `k2-vanilla`, or on `k2-modded` with the patch applied as a mod set.
10. **Packaging and the frontend** (plan, not built). There is one installer and one executable. First-run setup offers each game it finds. The title screen gets a "switch game" entry that writes `content_profile`, and `--game` is accepted on the command line. A Start-menu shortcut per game is optional, and there is no separate launcher (ADR-0061 decision stands). Per-game title assets come from a per-game table: the title vistas, logo, startup movies and menu music, which today are KotOR I names in `frontends/godot`. This is phase K2-1 in PLAN §7.

## Consequences

- KotOR I is unchanged. Its profile names, paths, caches, saves, fixes and stack behave as before. The tests that pinned that behaviour still pass, with `override_scope` now an `Option` in two tests.
- KotOR II can be inventoried as soon as it is installed: put the pristine copy at `[k2].vanilla_source` and the working copy at `[k2].vanilla_reference`, then run `cotoroid-cli --game k2` with `doctor`, `manifest`, `formats scan`, `resources` and `ncs actions` (the inventory of phase K2-0).
- Content-level differences surface as data: unbound routines in the binder report, unknown GFF fields, new 2DA columns. Each becomes a research question or a modelled system in the K2 track, not a trait.
- Behaviour is not guessed. Every provisional trait is marked provisional, and K2 systems (influence, crafting, forms, puppets, DLG v2) are specified as their behaviour becomes known.

## Not done here

- A KotOR II community-patch profile (decision 9).
- The frontend's game switch and per-game title assets (decision 10).
- The original-save reader's KotOR II fields (tolerated as unknown today), and K2 systems.
- Any KotOR II content: none is available yet.

## Amendment 1 (2026-12-10): the `k2-patched` baseline, and KotOR II behind a switch

This ADR was accepted and KotOR II's content baseline named (decision 9); KotOR II stays switched off on a standard install until it is further along.

1. **The `k2-patched` profile.** KotOR II's community-patch profile is `k2-patched`: the Steam game with TSLRCM 1.8.6 (English) and K2CP 1.6.3 applied, in a reference folder (the `[k2].patched_reference` key). It is to KotOR II what `k1cp` is to KotOR I: the game's default profile, so `--game k2` picks it. `k2-vanilla` stays for comparison, and `k2-modded` is still vanilla plus the game's applied mod set. KotOR II's Steam edition is identified by marker hashes in `config/install-identities.toml` (`game = "k2"`: `chitin.key`, `swkotor2.exe`, `steam_api.dll`; KotOR II has no `32370_install.vdf`). Identifying an installed TSLRCM or K2CP from marker files, as setup does for K1CP, waits for K2-1. The name says "patched" rather than one patch because the baseline is two (TSLRCM and K2CP); the versions are recorded in the identities and in PLAN.
2. **KotOR II is off unless switched on.** `[k2] enabled = true` in `local.paths.toml`, or `COTOROID_K2=1`, turns it on. The default is off, and an installed copy has no key, so a standard install does not offer KotOR II. When it is off:
   - a KotOR II profile, from the config file, the environment, `--profile` or `--game k2`, is refused with an error that names the switch; nothing falls back to KotOR I silently;
   - first-run setup and `setup` do not look for, offer or store a KotOR II install;
   - tools that list profiles or games leave KotOR II out, and a KotOR II save is refused with the same error.

   The switch is a host option of the configuration, not a player setting: nothing saved changes and the protocol is unchanged (v43). A development checkout's own `local.paths.toml` turns it on for development. The switch goes when KotOR II is ready for players (at the earliest after K2-3), through a further amendment. Amendment 13 puts it in the Settings screen.

## Amendment 2 (2026-12-10): setup recognises TSLRCM and K2CP

`config/install-identities.toml` gains `[[patch]]` entries (`game`, `name`, `version`, `[[patch.files]]`), and `cotoroid-setup` reports TSLRCM and K2CP by version, as it reports K1CP. The markers are 8 hashes per patch:

- TSLRCM: `.mod` modules in `modules/` that it adds and K2CP leaves alone;
- K2CP: area models and items it adds to `override/`.

Shared tables such as 2DAs and `dialog.tlk` are avoided, because other mods often replace them. A KotOR II install with both patches at known versions (TSLRCM 1.8.6, K2CP 1.6.3) is stored as `k2-patched`, with its root in `[k2].patched_reference`. An install with only one patch, or either at an unknown version, is refused by `setup choose` with a message, and never stored as `k2-vanilla`. A KotOR II write keeps `[k2] enabled` and whichever root it does not set. In `install.toml` the stored profile gains the value `patched`, for a KotOR II record only. Saves and the protocol are unchanged (v43). This builds the identification that decision 8 and amendment 1 left to K2-1. The Godot first-run screen still discovers KotOR I only; offering KotOR II there, with the partly-patched message, is K2-1.

## Amendment 3 (2026-12-10): the game switch, `--game`, and KotOR II's title

This builds decision 10's frontend part.

- **First run.** When KotOR II is on, first-run setup adds a KotOR II step after KotOR I's. It finds, offers and stores a KotOR II install, and builds its asset cache after KotOR I's. A partly patched install shows the amendment 2 message and is not stored. A folder without `swkotor2.exe` is refused. The step can be skipped.
- **Game switch.** The title has a "Switch game" item when KotOR II is on and both games have a usable install. It writes the other game's profile to the top-level `content_profile` of the config file the title read (`cotoroid_setup::stored::set_content_profile`, which changes only that line), then reloads the title. The profile written is, in order: the configured profile if it belongs to that game, else the stored install's, else the game's default (`ProfileId::default_of`).
- **Command line.** `--game=k1|k2` is a user argument of the Godot app. It must agree with `--profile=` when both are given, and `--game=k2` is refused with the switch's error while KotOR II is off.
- **Per-game title assets.** Title text, menu music, start-up movies, logo, menu model and vista table (removed 2026-12-29) come from one table keyed by the game, and the game comes from the core (`CotoroidWorld.active_game`). KotOR II's entries are provisional picks by resource name. KotOR II has no title vistas yet. Movies seen are recorded per game.
- **Not done.** A lost KotOR II install is not re-found at start (the switch hides instead). A `--module=` start records movies seen under KotOR I.

## Amendment 4 (2026-12-10): creation classes are a trait

`GameTraits` gains `creation_class_labels` and `default_player_class_label` (`specs/games.md`). Both games list all their player classes as `playerclass` in `classes.2da`, KotOR II its prestige classes too, so the table alone cannot say which classes the creation screen offers. `ResourceManager::game()` gives the profile's game to the core's class table (`ClassTable::from_twoda_for`). KotOR I's values are unchanged (ADR-0044 amendment 1, ADR-0019 amendment 6). Nothing saved changes; protocol v43.

## Amendment 5 (2026-12-10): the world knows its game; absent speakers in KotOR II

The world holds the game of the profile it was loaded from (`World::game`, read again on load and restore, never saved; KotOR I for a synthetic world), so the core reads `GameTraits` where the engines differ. `GameTraits` gains `absent_speaker_passes_over`: KotOR I passes over a conversation link whose entry names a `Speaker` tag that matches no object (ADR-0018 amendments 22 and 26, unchanged); KotOR II speaks such a line from the conversation owner, provisionally, because some conversations open on lines by a speaker who is not in the area. Nothing saved changes; protocol v43.

## Amendment 6 (2026-12-16): mods folders per game, and what KotOR II's mods go over

The two games' mods do not share a folder; this is the layout.

1. **One mods folder per game, side by side:** `mods/k1` and `mods/k2`, under the data root of an installed copy and under the root folder of a development checkout. The Mods page suggests the active game's. A game's folder is never inside the other's, because every top-level folder in a mods folder is read as a mod. `mods_root`, `[k2].mods_root` and the mod lists stay as they are, and a player may still choose any folder.
2. **Installed copies move by themselves.** Until now KotOR I's mods were straight in `mods` and KotOR II's in `k2/mods`. The next setup write (`cotoroid_setup::mods_folders::separate_mods`) renames them into the new folders, overwrites nothing, and repoints the mod lists and `paths.toml`. Until then the old folders keep working.
3. **`k2-modded` goes over the patched install** (`GamePaths::mods_base`): `[k2].patched_reference` when that key is set (or the game root is given for it), else `vanilla_reference`. This replaces "vanilla plus the game's applied mod set" of decision 2 and amendment 1. KotOR I's community patch is a patcher archive and can be the first mod in the list; TSLRCM is an installer program and cannot, so over the vanilla install a KotOR II mod list would have lost the baseline. KotOR I is unchanged. An overlay names the base it was resolved over, so a set applied over the other install is refused, not misread. A configured patched folder that is gone is an error, never a silent step down to the vanilla one.
4. **A mod that looks made for the other game gets an "Other game?" badge** (`cotoroid_mods::game_hint`). It is a warning, not a refusal: nothing in a loose mod names its game. Module file names and the voice-over folder decide first, then the mod's name; signs of both games give no badge. `LookupGameNumber` does not count: some KotOR I mods carry 2 from a template.
5. **Loose voice-over files go to the game's own folder** (`GameTraits::voice_dir`). KotOR II's `streamvoice` was not recognised and its files went to `override`.

Saves and the protocol are unchanged.

## Amendment 7 (2026-12-16): a saves folder per game

KotOR I's saves get a folder of their own, as KotOR II's do, in a development checkout and in an installed copy.

1. **`k1` and `k2` side by side:** `k1` and `k2` folders inside the Cotoroid saves folder of a development checkout, `Saved Games\Cotoroid\k1` and `k2` in an installed copy (`${XDG_DATA_HOME}/cotoroid/saves/k1` and `k2` on Linux). This replaces decision 5's KotOR I default; KotOR II's folder is where it was. The keys `cotoroid_saves` and `[k2].cotoroid_saves` stay, and either may still name any folder.
2. **Installed copies move by themselves** (`cotoroid_setup::saves_folders::separate_saves`): at the next start, and before any setup write. Only save files move (`.cotsav` and the records beside them), nothing is overwritten, and `paths.toml` follows. If one file cannot be moved, those already moved go back and the old folder stays in use, so no save goes missing from the list; the log says why. A folder the player chose is left alone. The uninstaller's saves box still covers both games.
3. **A development checkout's saves are moved by hand.** The program never moves files of a development checkout.
4. **What says which game a save is.** The header's `profile`, as before: every profile belongs to one game (decision 2), and a save is refused on the other game's. There is no separate game field, and the folder decides nothing.
5. **The save list has no limit.** It showed the newest 500. The adapter lists them all and the menu builds rows as they are scrolled to.

The save format and the protocol are unchanged.

## Amendment 8 (2026-12-16): TSLRCM alone is enough, and Cotoroid helps to get the community patches

It was decided that a player installs TSLRCM with its own installer on their own game, that vanilla and TSLRCM are both supported, that the main menu recommends a patch that is missing, in both games, and that Cotoroid may download the patches for the player. It replaces amendment 2's refusal of an install with TSLRCM only, and `specs/installer.md` section 9's "no downloading of K1CP". ADR-0061 decision 7 (K1CP is applied by the mod manager) stands.

1. **`k2-patched` is KotOR II with TSLRCM, with or without K2CP, in any version.** K2CP may be in the folder or come through the mod list (`k2-modded`, over the TSLRCM folder by amendment 6). K2CP without TSLRCM is still refused: it needs TSLRCM. No profile is added, so saves with and without K2CP stay compatible as before.
2. **A patch that a store repair undid is noticed.** An edition in `config/install-identities.toml` may list `stock` files that its patch replaces (`dialog.tlk`). One that is the unpatched game's again while TSLRCM's modules are there means part of TSLRCM is gone; the title says to run its installer again, and nothing is recorded.
3. **The active game's folder is looked at each time the title opens** (`SetupCtl::patch_status`). When a patch came, went or changed version, the stored install follows (`StoredInstall::recheck`) and its `rebuild` flag is set until the converted files are built for the new content. Meanwhile New Game, Continue and Load wait and the card offers "Update game data". An applied mod set is applied again, since it goes over those files. A developer's configuration is read and never written.
4. **One notice at a time** on the main menu, on a card that stays beside the items and covers none of them (not a menu item): a problem, a patch applied twice (in the folder and in the list), the first missing patch (TSLRCM before K2CP), then a newer release. All but a problem can be turned off for good.
5. **The newest release is what the official page says.** Cotoroid holds the three page addresses on deadlystream.com and no version and no file address. `cotoroid_setup::releases` reads the version from the page's structured data and takes only links to that same page. A release of several files is its highest main archive plus the hotfixes newer than it; translations are left out. Once a day the title reads the pages of the patches the game has (setting "Check for community patch updates", on; never headless). Nothing is downloaded until the player asks. The request carries no data about the player.
6. **What arrives is checked:** its size, its kind, a zip's end record, and its SHA-256 against the releases Cotoroid was tested with (`[[download]]`). The site publishes no hashes, so a newer release is used and called untested.
7. **K1CP and K2CP** go into the mod list, in the old release's place (which is turned off and kept), and the Mods page applies them; "Play with mods" is turned on. **TSLRCM** is downloaded, and its installer is started with the folder filled in, on Windows, when the player chooses so. The player goes through it. Cotoroid itself still never writes to the game folder.
8. **No HTTP library is added.** Godot's `HTTPClient` does the transfer (`scripts/patch_download.gd`).

**Rejected:** unpacking TSLRCM's installer inside Cotoroid (a new dependency and our own rules for its variants, where the authors' installer does it); reading the Steam Workshop copy (its authors advise it only without other mods; it lives outside the game folder and is not read today).

**Known limit.** A vanilla save is refused on `k2-patched` as before. With a mod set applied over TSLRCM it is allowed with the warning of ADR-0054 decision 10, which does not say that the base changed.

Saves and the protocol are unchanged.

## Amendment 9 (2026-12-17): the community patches are linked, never downloaded

It was decided on 2026-12-17, for the public release, that Cotoroid never contacts the community patches' site. It replaces amendment 8's points 5 to 8 where they go online; points 1 to 4 stand, except the notice of a newer release.

1. **No request to deadlystream.com, ever.** The daily look at the release pages, the setting "Check for community patch updates", the download (`scripts/patch_download.gd`) and the reading of release pages and of what was downloaded (`cotoroid_setup::releases`) are removed. Cotoroid keeps the three page addresses only to open them in the player's browser.
2. **The notice of a newer release is gone,** since Cotoroid no longer learns of one. A problem, a patch applied twice, and a missing patch are still noticed, from the game folder and the mod list, as before.
3. **A missing patch:** the card's main button opens the mod's page in the browser. For K1CP and K2CP the player then picks the archive they downloaded, and it goes into the mod list and is applied as before (point 7). For TSLRCM the card shows the game folder to give its installer (with a button to copy it) and keeps "I have installed it"; Cotoroid no longer starts the installer. The first-run screen does the same for K1CP.
4. **Why.** No question of the site's terms for automated access, no traffic from Cotoroid to a third party, and nothing to break when the site changes its pages.

Saves and the protocol are unchanged.

## Amendment 10 (2026-12-17): the KotOR I profiles are named after their game

It was decided on 2026-12-17, for the public release, that both games' profiles read alike. KotOR II's profiles already carry their game (`k2-vanilla`, `k2-patched`, `k2-modded`); KotOR I's now do too.

1. **The new names.** `vanilla`, `k1cp` and `modded` become `k1-vanilla`, `k1-patched` and `k1-modded`. The profile list, the `--profile` option, the `content_profile` setting, cache folders and the profile a save records all use the new names. The community patch itself keeps the name K1CP (its releases, the `k1cp_release` setting, `KOTOR_K1CP_ROOT`).
2. **No alias.** The old names are not accepted anywhere: a command, a config file or a save that names one is refused like any unknown profile.
3. **Saves.** Saves converted to the public baseline carry the new names (ADR-0068, ADR-0055 amendment 8). Nothing else about a save changes.
4. **Folders.** The lab's cache folders and other per-profile folders are renamed once, outside the repository.

Earlier text in this ADR and in the others keeps the old names where it records what was true when it was written; read them with this amendment.

## Amendment 11 (2026-12-17): K1CP and K2CP are installed into the game folder too

ADR-0061 amendment 8 makes the three community patches alike: the player installs each with its own installer into the game folder, and the first-run screen waits for them on one Patches step before it builds anything. It replaces amendment 8 point 7 and amendment 9 point 3 for K1CP and K2CP: the main menu's card no longer takes an archive; it opens the mod's page, shows the game folder with Copy and keeps "I have installed it", as it did for TSLRCM. K2CP in the folder, over TSLRCM in the folder, is `k2-patched` (amendment 8 point 1). On Linux, K1CP and K2CP are applied by Cotoroid from their downloads instead (ADR-0061 amendments 11 and 12).

Saves and the protocol are unchanged.

## Amendment 12 (2026-12-17): KotOR II can be added after the first run

The KotOR II step existed only in the first-run screen, which comes back only when KotOR I's install is lost. A player who skipped KotOR II, or installed it later, had no way to add it, and nothing noticed it. It was decided that KotOR II can be added at any time while it is switched on (amendment 1 still keeps it off on a standard install).

1. **Who can add it.** `CotoroidSetup.k2_addable()` is true when KotOR II is on, the configuration in use is setup's own `paths.toml` (a developer's file is never written), KotOR I is set up and no KotOR II install is stored.
2. **Settings, then Game files** shows "KotOR II: Not set up" and **Add KotOR II** while it can be added.
3. **The main menu notices it.** Each time the title opens and KotOR II can be added, discovery looks for it (`k2_found()`; the folder check only, not the identification). When one is found and there is no patch notice or rebuild to show, the menu's card says "KotOR II found" with **Add KotOR II** and **Don't show again**, which is remembered in the patch memo under the key `k2-found`.
4. **The screen.** Both open the first-run screen on KotOR II alone (`first_run.gd` `add_k2_with`): the KotOR II step (Cancel leaves, nothing stored; no Skip), the Patches step for KotOR II only (`setup_patches_for("k2")`), its disk space and build (`space_k2()`, `start_build_k2()`), then a page that says to choose Switch game. KotOR I's steps, its mods and saves pages and the graphics preset are not shown. When a copy was stored the title reloads, so Switch game appears.
5. **KotOR I stays as it was.** Storing KotOR II keeps the active profile (a write of the `[k2]` table already kept it). A KotOR II whose patches changed while the Patches step showed keeps KotOR I's configured profile, so `k1-modded` is no longer turned into `k1-patched`.
6. **A KotOR II just chosen waits for its build.** `choose_k2` stores the install with its rebuild mark set; the first-run build or the add screen's build clears it (`built("k2")`). A player who chose "Build later" is asked to prepare KotOR II's game data by the main menu after switching to it, before New Game, Continue or Load.

Saves and the protocol are unchanged. Not done: a KotOR II install that is stored and then lost is still not found again at start (amendment 3).

## Amendment 13 (2026-12-24): KotOR II is turned on in setup or in Settings

Turning KotOR II on meant editing `paths.toml` by hand (amendment 1 point 2). It was decided that the player does it in the game, during the first-run setup or later. The switch itself stays, because KotOR II is still experimental and off by default; only the way to set it changes.

1. **In first-run setup.** The KotOR II step always shows, after KotOR I's folder is chosen, with **Turn on KotOR II**, off by default. Off, Continue goes on without KotOR II and nothing is searched for. Ticking it starts the search on the same page. This replaces amendment 1's "first-run setup does not offer KotOR II": it is offered, and looked for only once it is on. The step is left out only when the switch cannot be changed and is off (point 5).
2. **In Settings.** The Game files page of the Settings screen, reached from the main menu, has a "KotOR II (experimental)" part with **Turn on KotOR II**. It writes `[k2] enabled` in the configuration file the title read, and changes only that line (`cotoroid_setup::stored::set_k2_enabled`). A developer's own `local.paths.toml` is written too, as Switch game does (amendment 3). A file whose `[k2]` is written in a way it cannot change is left alone, with a message.
3. **What follows at once.** While KotOR II is on and not set up, **Add KotOR II** shows under the switch (amendment 12). Once it is set up, Switch game is on the main menu. No restart is needed.
4. **Turning it off** hides KotOR II again. Its install, saves and converted files stay, so turning it on brings it back as it was. While KotOR II is the configured game it cannot be turned off: the player switches to KotOR I first.
5. **`COTOROID_K2` still wins** over the file, for development and tests. The switch is then dimmed and says so.
6. **A KotOR II whose folder is gone** counts as not set up: the page names the folder and offers **Add KotOR II** again, and so does the main menu's card when it finds a copy (amendments 3 and 12 left this open). Its saves and converted files stay.
7. **When the experimental period ends,** the key, the environment variable, the refusal and this switch go together, through a further amendment. Everything else is reached through one test (`k2_enabled`).

Saves, the protocol and the configuration keys are unchanged. KotOR I still has to be set up first.
