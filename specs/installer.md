<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Windows installer and first-run setup

- **Status:** Accepted with ADR-0061 (2026-11-23).
- **Scope:** how a released Cotoroid installs on Windows, finds and checks the player's KotOR I, applies K1CP, copes with mods already in the game folder, and updates.
- **Open facts:** the registry keys and store IDs were described on 2026-11-25 (medium confidence, unverified in a running game; ADR-0061 am. 4). The registry keys and store IDs below are the answered ones; the common folder names and the URLs stay provisional.

## 1. Pieces

| Piece | What it does |
|---|---|
| Inno Setup installer | `Cotoroid-<version>-Setup.exe` (ADR-0061 am. 2): per-user install into `%LOCALAPPDATA%\Programs\Cotoroid` by default, or for all users into Program Files; a Start-menu entry, an optional desktop shortcut. No game content. |
| `cotoroid-setup` (library, working name) | Discovery, checking, edition and K1CP identification, the stored install, cache build orchestration. Not a simulation crate; may use the Windows registry. |
| First-run screen (Godot) | The player-facing flow of §4, driving `cotoroid-setup` through the adapter. |
| `cotoroid-cli setup` | The same flow headless: `setup scan`, `setup check`, `setup identify`, `setup choose`, `setup status`. Used by tests and support. |
| Game files page (Godot Settings) | §6. |

## 2. Packaging and releases

- **Build:** the Godot export (Windows, the Forward+ renderer), `cotoroid_godot.dll`, `cotoroid-cli.exe`, the edition and K1CP hash manifest (§3.3), the mouths of the games' voices (`mouths.bin`, ADR-0071 am. 2). Release profile. C runtime linked statically (`-C target-feature=+crt-static`). The packager renames the folders of the building computer in the binaries and refuses to pack a file that still names one.
- **Signing:** every executable and the installer can be code-signed (Azure Trusted Signing or an OV certificate). The first public release is unsigned (ADR-0061 am. 6); unsigned builds raise a SmartScreen warning.
- **Publishing:** `tooling/package-windows.ps1` compiles `tooling/installer/cotoroid.iss` with Inno Setup, then (with `-Upload`) `gh release create --verify-tag` on the **public** source repository, from a clean checkout of it whose `HEAD` is the release tag. The release attaches the source archive of that tag (GPL source offer) and `SHA256SUMS.txt` (ADR-0061 am. 6).
- **Update feed:** the repository's GitHub releases, each with `SHA256SUMS.txt` signed by the offline release key (`SHA256SUMS.txt.sig`); see section 8 (ADR-0061 am. 7).
- **Requirements check at first launch:** Windows 10 or later, 64-bit, a Vulkan or Direct3D 12 GPU (Godot 4 Forward+). A missing GPU feature is a clear message, not a crash: Godot falls back from Vulkan to Direct3D 12, then to OpenGL 3 (`rendering/rendering_device/fallback_to_opengl3`, pinned on); the title sees a renderer other than Forward+ and shows a full-screen message (what is missing, what was found, update the driver from the GPU maker, use the dedicated GPU on a laptop, the minimum) with Quit, instead of the menu (ADR-0061 am. 3; `gpu_unsupported.gd`). `--gpu-check=off` skips it.

## 3. Finding and checking the game

### 3.1 Discovery order

1. **The stored install** (§5), if it still passes §3.2.
2. **Steam.** Steam's folder from `HKCU\Software\Valve\Steam\SteamPath` (else `HKLM\SOFTWARE\WOW6432Node\Valve\Steam\InstallPath`). Read `steamapps\libraryfolders.vdf` for every library; in each, `steamapps\appmanifest_<appid>.acf` gives `installdir` under `steamapps\common\`. KotOR I's app ID is 32370. The Steam uninstall key `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Steam App 32370`, value `InstallLocation`, is read too, after the manifests, and finds a game in a library the manifests did not name.
3. **GOG.** `HKLM\SOFTWARE\WOW6432Node\GOG.com\Games\<product id>` → `path`. The product id is `1207666283`; it is tried first and the other product subkeys are still scanned.
4. **Retail.** `HKLM\SOFTWARE\WOW6432Node\BioWare\SW\KOTOR` → `Path`, then the same key without `WOW6432Node`.
5. **Other stores:** none. There is no Windows edition on Amazon Games, the EA app or the Microsoft Store.
6. **Common folders:** `Program Files (x86)` and `Program Files` under the names those stores use, on every fixed drive. No full-disk search.
7. **Folder picker.** Accepts the game root or any folder inside it that holds `swkotor.exe` or `chitin.key`.

KotOR II's native Linux build, which Steam installs on Linux, keeps the game's files in a `steamassets` folder inside the install: that folder is the game root, found and picked like any other (ADR-0061 amendment 12).

The VDF and ACF parsers are text parsers and never panic on malformed input (proptest). The registry is read through a trait so tests use a fake.

### 3.2 Check

A candidate is a KotOR I install when it has `chitin.key`, every BIF that `chitin.key` names, `dialog.tlk`, and a `modules\` folder with at least one module. A missing `chitin.key` or BIF is an error (as in `specs/resources.md`); missing optional folders (`override\`, `lips\`, `texturepacks\`, `streammusic\`, movies) are not.

A KotOR II install passes the same check, and must be told from KotOR I, whose required files have the same names: by `swkotor2.exe`, or, with neither game's program there, by its `streamvoice` folder or the folder name `steamassets` (ADR-0061 amendment 12).

The check reads only the files it needs, and only to hash or parse them. It writes nothing anywhere near the install.

### 3.3 Identification

A manifest shipped with the engine lists, for each known edition (Steam, GOG, retail 1.03, and their languages) and each K1CP release, the SHA-256 of a small set of marker files. No content is in it.

- **Edition and language:** `chitin.key` and the executable's hash mark the edition; `dialog.tlk` gives the language ID but is not a marker, because K1CP and translations change it. The executable is hashed, never read further (hard rule 4).
- **K1CP in the game folder:** the hashes of a set of files K1CP installs into `override\` and the modules it builds. "Found, version x.y", "found, unknown version", or "not found".
- **Unknown edition:** allowed, with a note on the Game files page. The check in §3.2 is what decides whether Cotoroid runs.

The CLI's current edition inference (`edition` in `config/local.paths.example.toml`, from marker files) is the starting point.

### 3.4 Several installs

All candidates that pass §3.2 are listed with edition, language and K1CP state. The suggested one is: K1CP found, then the newest K1CP, then Steam, GOG, retail in that order. The player chooses.

## 4. First-run flow

Every page has a Quit button, and Escape (B on a controller) does the same. It asks first and says what quitting now means. A running build or import goes on until the answer; quitting stops it cleanly. A game folder already chosen is kept: the next launch opens the main menu, which asks for the build that is still to be done.

1. **Welcome**, requirements check (§2).
2. **Find the game** (§3). If nothing is found, the folder picker.
3. **KotOR II** (ADR-0064), marked experimental: a tick turns it on, off by default (amendment 13). Off, Continue goes on without it. On, it is found like KotOR I; optional. Skipped here, it can be added later from the Game files page or the main menu's "KotOR II found" card (ADR-0064 amendment 12), which open this screen on KotOR II alone: its step, its patches, its build.
4. **Patches** (ADR-0061 amendment 8), for each chosen game: K1CP; TSLRCM, then K2CP. Each is installed (with its version), installed at an unknown version, or missing. A patch turned on in the game's mod list counts as installed, whether setup put it there or the player did on the Mods page; the main menu's notice counts it the same way and looks again when the Mods page closes. A missing one offers "Get K1CP" (or the patch's own name), which opens its official page on Deadly Stream in the browser (Cotoroid never downloads it, ADR-0064 amendment 9), the game folder with a Copy button for the patch's own installer, and "I have installed it". On Linux the K1CP row, and the K2CP row once TSLRCM is in, offer "Add the download" instead of the folder steps: the player picks the release, and its hotfix if there is one, and Cotoroid applies it to its own copy before the build (ADR-0061 amendments 11 and 12); one already in the game folder is used as it is and no download is asked for. TSLRCM's installer runs under Wine there: the page says so, and the Copy button gives the folder as Wine names it (`Z:\...`). The folders are looked at again when the window gets the focus back and every few seconds while the page shows. K2CP is offered once TSLRCM is in. When every patch is in, the page says which are installed and that there is nothing to do, and shows neither the install instructions nor the Copy button. A folder that fails its patch check shows the problem and holds Continue. "Continue without" is allowed and says that installing a patch later builds the game data again; the main menu then recommends it until it is installed or the notice is turned off. Cotoroid never writes to the game folder, and takes a patch archive only as said for K1CP and K2CP on Linux.
5. **Mods in the game folder:** from §7.1's scan, how many files are in use and how many are skipped (unsupported types and files in subfolders); the player may open the breakdown of the skipped ones. No option to ignore them. The page is left out when the override folder is missing or empty.
6. **Original saves** (ADR-0061 am. 3): every save found for the install (§5.1), with name, area and time played, or the reason it cannot be read. "Import all" imports every one that can be; otherwise the ticked ones are imported: started exactly as `load_original_save` starts one (ADR-0021) and written by the native writer as Cotoroid saves named `KotOR <slot> <name>` in `cotoroid_saves`. The originals are only read; an existing name is never overwritten and shows as already imported. Skip is allowed. The page is left out when no save is found.
7. **Disk space and caches:** the estimate, the free space on the cache drive, then the build with progress and a cancel, KotOR I first, then KotOR II. KotOR I's build cannot be skipped: nothing can be played without it. Once it is done, KotOR II's may wait. A cancelled build stays on this page and continues where it stopped. While the active game has no converted files at all (the first build was not finished, or the cache folder was deleted), the main menu says so, keeps Continue, New Game and Load off and offers "Build now" (ADR-0061 amendment 10). A finished build clears its game's rebuild mark, and removes the converted files of the base the folder no longer has (ADR-0061 amendment 8 point 6).
8. **Graphics preset** from the GPU (ADR-0061 am. 3, `gpu_preset.gd`): the adapter Godot reports and a recommended preset of Low, Medium, High, Ultra; integrated, CPU and virtual adapters get Low, unknown types Medium, discrete High except a short list of older generations (Medium) and current top cards (Ultra). The player may pick another; it is stored as `graphics/preset` and applied. Then a summary (the game, its folder, the content profile, the patches and mods in the game folder (as files in use and skipped; the mods page names the installed patches as their source), the saved games as imported of found, the graphics preset) and the main menu.

## 5. Stored install and folders

| What | Where |
|---|---|
| Engine | `%LOCALAPPDATA%\Programs\Cotoroid\` per user, or `Program Files\Cotoroid\` for all users (the installer refuses a folder inside or containing the data or saves folders) |
| Settings, stored install, mod list | `%LOCALAPPDATA%\Cotoroid\config\` |
| Smoke flipbooks | `<engine>\fx-smoke\`, baked from no game content when the installer is packaged (ADR-0004 section 38); a set in the caches folder wins |
| Caches and mod overlay | `%LOCALAPPDATA%\Cotoroid\caches\` (moving it to another drive is not built; the uninstaller deletes only this folder) |
| Mod archives the player adds | `%LOCALAPPDATA%\Cotoroid\mods\k1\` and `mods\k2\` by default (one per game; setup moves mods kept straight in `mods\` or in `k2\mods\` there, ADR-0064 amendment 6), or a folder they choose (read only, as `mods_root` today) |
| Logs and crash dumps | `%LOCALAPPDATA%\Cotoroid\logs\` |
| Saves | `Saved Games\Cotoroid\k1\` and `k2\`, one per game (`FOLDERID_SavedGames`); KotOR I saves an older version kept straight in `Saved Games\Cotoroid\` move to `k1\` at the next start (ADR-0064 amendment 7). Inside, one folder per playthrough; saves from before that are sorted into them at the next start, and imports go to `<character> imported` (ADR-0067) |

The stored install records the path **and** how it was found (Steam app manifest in library N, GOG registry, retail registry, picked by hand), the edition, the language and the K1CP state. On launch it is checked against §3.2; if the check fails, discovery runs again from the same source first, so a moved Steam library is found without asking. The main menu also looks for the community patches in the active game's folder each time it opens, and asks for a rebuild of the converted files when they changed (ADR-0064 amendment 8).

A source checkout with its own `config/local.paths.toml` reads that file; one without it is set up and run exactly like the shipped build, from the stored install and the folders above (ADR-0061 amendment 9). Both resolve to the same `ResolvedConfig`. There is no built-in lab root: the `private/` folders under a lab apply only when a developer configures `lab_root`.

### 5.1 The original game's saves

Looked for, read only (the game reads `<install root>\saves` on every edition, and Steam's cloud copy is not a source): `<game folder>saves` (any case), and for a game under `Program Files` or `Program Files (x86)` the UAC VirtualStore mirror `%LOCALAPPDATA%VirtualStore<game folder without the drive>saves`. Each save folder is opened with `cotoroid-save` (`OriginalSave::open`, `SaveImage::read`); one that fails is listed with the reason and skipped. Imports go to `cotoroid_saves` as `.cotsav` files; nothing is written near the game folder.

## 6. Game files page

Install path and how it was found; edition and language; K1CP state; the mod list (the existing Mods page); cache size and location with Rebuild and Move; **Re-scan**; **the original game's saves** (a count, the unreadable ones with their reasons, "Import N new saves"); **Turn on KotOR II**, marked experimental, dimmed with the reason while it cannot be changed (ADR-0064 amendment 13); under it, while KotOR II is on, how to switch to it, what is missing, or **Add KotOR II** while it is not set up or its folder is gone (amendment 12); and **Files Cotoroid could not use**: type, resref, the layer it came from, the reason, and a Copy report button. The report holds names, types, sizes and hashes, never file contents.

## 7. Mods already in the game folder

### 7.1 Rule

Whatever the player has copied into the game folder is part of the base layer and wins as ADR-0007 says. Cotoroid never refuses to start because of a mod file. Each file is handled one by one:

- **Read and used:** normal.
- **A type the original game also ignores** (for example loose `.nss` source): ignored silently, counted.
- **A type Cotoroid does not read yet:** skipped, logged, listed on the Game files page.
- **A file that fails to parse:** the resource lookup treats it as failed for that layer and falls back to the next layer down (normally the vanilla file), logs it and lists it. Parsers never panic (AGENTS.md).

The setup's scan (§4 step 4) sorts every file in `override\` by extension into these groups so the player sees counts before playing. The original engine reads `override\` non-recursively: the top level and `override\textures` only; files in any other subfolder are ignored by the game and by Cotoroid (ADR-0007 am. 2). A loose name longer than 16 characters is shortened by the game and read whole by Cotoroid (decision); an unknown extension is ignored.

### 7.2 What to test

Each row becomes synthetic fixtures (hand-built, AGENTS.md hard rule 1) plus a conformance run over real mod builds kept outside the repository (§7.3).

| Area | Cases |
|---|---|
| Textures | 4K and 8K TGA and TPC (cache time, size, video memory); TGA RLE, 16-bit, greyscale, bottom-up and top-down; broken or unusual TXI; a TGA and a TPC of one resref in one folder; a TXI with no texture |
| Models | MDL/MDX written by MDLedit and KotorBlender; more nodes or bones than vanilla; missing or misnamed animations; a model with no MDX |
| Audio | MP3 data behind a WAV header; voice files with leading bytes before the header (the core times dialogue from WAV headers); replaced `streammusic\` and `streamwaves\` files |
| 2DA and GFF | text and binary 2DA; extra columns and rows; GFF with extra fields or KotOR II-only fields |
| Scripts | NCS calling engine actions we do not implement; output from different compilers; loose `.nss` ignored |
| Names | case-only duplicates; resrefs over 16 characters; files in `override\` subfolders; unknown extensions |
| Outside `override\` | replaced `.mod` modules; a translated `dialog.tlk`; replaced movies; replaced `lips\` |
| Executable patches | mods that need `swkotor.exe` patches (widescreen, resolution) cannot work; the Game files page names the known ones where a marker file allows it |
| Saves | a save made with a mod that was later removed |

### 7.3 Real mod builds

A developer's own mod folder (ADR-0054) is the first. One or two popular community mod builds, downloaded by hand into a folder outside the repository, are added as a conformance run: every file through its parser, counts of used, ignored, skipped and failed, compared against a recorded baseline. A new failure is a regression.

## 8. Updates and uninstall

- **Update:** running a newer installer over the old one replaces the engine in place (same `AppId`). Saves carry forward (ADR-0055). A converter version bump rebuilds caches on the next launch.
- **Update from the game (ADR-0061 am. 7):** an exported release build with **Automatic updates** on (`updates/auto`, the default; the first-run Ready page shows it ticked) asks GitHub for the release list at launch, at most once a day, while the menu is open. It takes the newest `v<semver>` release above its own version (pre-releases only with **Include test versions**), downloads the platform package, `SHA256SUMS.txt` and its `.sig` into `<data root>/updates`, and keeps the package only when the signature verifies against the key built in from `config/release-key.pub` and the package hash matches. The main menu then shows a card: "Install and restart", "Release notes", "Later". Windows: the installer runs `/SILENT /WAITPID=<game>`, waits for the game to exit, installs over the same folder and restarts the game. Linux: the tarball is unpacked beside the portable folder and swapped in (the old one is kept as `<folder>.old` until the next start). A failed check or download is logged and noted in the menu footer, never a card. With the setting off nothing is asked online.
- **Uninstall** removes the installed files and always deletes the rebuildable data: `caches`, `logs`, `saves-index`, `manifests` and the downloaded `updates` under `%LOCALAPPDATA%\Cotoroid`. After the confirmation it asks, with three unticked boxes, whether also to delete the saved games (`%USERPROFILE%\Saved Games\Cotoroid`), the settings and the stored install (`config`), and the added mods (`mods`); closing that window keeps all three. A silent uninstall keeps those three. The data folder is removed only when empty. The game folder is never touched.

## 9. Not included

- Steam integration of any kind (decision, 2026-11-23).
- Bundling K1CP or any mod. Downloading anything: Cotoroid only opens the official pages of K1CP, TSLRCM and K2CP in the browser (ADR-0064 amendment 9).
- Writing to the game folder.
- Patching or reading the game executable beyond a hash.
