<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Cotoroid

![Cotoroid](site/img/banner.png)

**Play KOTOR on a new engine.** Cotoroid runs KOTOR from your own copy of the game, with better lighting, a new interface, modern controls and smarter companions. KOTOR II runs on the same engine and is experimental, under active development. Cotoroid is free, open source (GPL-3.0-or-later) and contains no game data: you need the original game to play.

**[Download for Windows or Linux](https://github.com/newgamesforold/cotoroid/releases)** · [Change log](CHANGELOG.md) · [Report a bug](https://github.com/newgamesforold/cotoroid/issues)

![HK-47, the player and Juhani on a palm-lined beach, lightsabers drawn, with ruined towers across the sea](site/img/beach.webp)

| ![Force Lightning in a fight on Tatooine](site/img/fight.webp) | ![A lightsaber fight in the Shadowlands of Kashyyyk](site/img/shadowlands.webp) | ![The inventory](site/img/inventory.webp) |
|---|---|---|

*Taken in Cotoroid with community mods installed, including the Ultimate High Resolution texture packs and Ultimate Character Overhaul.*

**[Watch the trailer](https://www.youtube.com/watch?v=96a4eviJuzM)**

## What you get

- **Better lighting and effects.** Real-time lights, glow and new effects for sabers, blasters, explosions and the Force.
- **A new interface**, redesigned from the ground up. Sharp at 4K, at home on ultrawide, and you choose the size.
- **A new combat interface.** Keep your favourite attacks and powers on an action bar, queue up to four moves and see them numbered over your targets, and aim grenades before you throw. Your hit chance and damage show before you strike.
- **Modern controls.** Mouse look and select, like Mass Effect: look at an enemy, a door or a person to target them, and click to act. There's full controller support, every key can be changed, and you can switch back to a mouse cursor if you prefer.
- **Smarter companions** that pick the attack that will do the most. Enemies can have the same brains if you want a challenge.
- **Your old saves.** Import them from the original game and pick up where you left off.
- **A built-in mod manager.** Drop your downloads into the mods folder as they are: `.zip`, `.7z` or `.rar`, with no unpacking and no installers to run. If a mod comes with options, you pick the ones you want from a list. Drag mods to change their order, see where two of them clash and which one wins, and read their readmes without leaving the game. Your KOTOR folder is never changed, so you can switch any mod off again.
- **Plenty of small QoL things:** replies you've already explored are greyed out, combat hints warn when an attack would be wasted, and the game autosaves, pauses when enemies appear and keeps each playthrough's saves apart.

## Status

**KOTOR is ready to play.** You might run into small bugs. If you do, please tell us: choose **Report a problem** in the pause menu, or [open an issue](https://github.com/newgamesforold/cotoroid/issues). Every report helps.

**KOTOR II is experimental and under active development.** It is off until you [turn it on](#turn-on-kotor-ii), during setup or later.

## What you need

- **Your own legitimately obtained copy** of KOTOR I (Steam, GOG or retail, Windows edition) and, if you want it, KOTOR II (the Windows edition, or the Linux version Steam installs on Linux). Cotoroid reads the installation and never changes it.
- **Optional community patches**, which Cotoroid recommends and treats as the baseline when present:
  - KOTOR I: the KOTOR 1 Community Patch (K1CP);
  - KOTOR II: The Sith Lords Restored Content Mod (TSLRCM) and the KOTOR 2 Community Patch (K2CP).
  Cotoroid does not download or bundle them; its main menu links to their pages.
  On Windows, run each patch's own installer on your game folder. On Linux, Cotoroid applies K1CP and K2CP for you: download them, then pick the files during setup. TSLRCM still needs its Windows installer there: see [TSLRCM on Linux](#tslrcm-on-linux).
  If your game is already patched, Cotoroid finds that and uses it as it is.
- **Windows 10/11 or Linux (x86-64)**. Most gaming PCs and laptops from the last ten years will run it, and Cotoroid tells you if yours can't (the graphics card and its driver must support Vulkan).

## Install a release

Releases are published on the project's GitHub page, `https://github.com/newgamesforold/cotoroid/releases`. Each release has a Windows installer and a Linux tarball.

- **Windows:** run the installer. Windows may show "Windows protected your PC", because the installer isn't code-signed and few people have run it yet. Choose **More info → Run anyway**.
- **Linux:** unpack the tarball and run `./cotoroid` (or `install-desktop.sh` to add a menu entry).

On first start, Cotoroid looks for your game installation, checks it, and builds its converted-asset cache. Nothing from the game is copied into the program's folder.

### Turn on KOTOR II

KOTOR II is still experimental, so it is off until you turn it on. The first-run setup asks, after you choose your KOTOR I folder: tick **Turn on KotOR II** and pick your copy.

To do it later:

1. On the main menu, open **Settings → Game files** and tick **Turn on KotOR II**.
2. Choose **Add KotOR II**, which appears below it.

Either way, Cotoroid then helps you install TSLRCM and K2CP.

The main menu then has **Switch game**. To turn KOTOR II off again, switch to KOTOR I and clear the tick. Your KOTOR II saves stay where they are.

### TSLRCM on Linux

TSLRCM comes as a Windows installer, so on Linux you run it with Wine or [Protontricks](https://github.com/Matoking/protontricks). Do this when setup shows the community patches:

1. Choose **Get TSLRCM** and download the installer.
2. Choose **Copy KotOR path**. It copies your KOTOR II folder the way Windows programs write it, starting with `Z:\`.
3. Run the installer (use the name of the file you downloaded), with Wine:

   ```
   wine ~/Downloads/tslrcm2022.exe
   ```

   or with Protontricks. This uses KOTOR I's Proton (32370 is its number on Steam), because Steam's Linux version of KOTOR II has none; start KOTOR I from Steam once before.

   ```
   protontricks-launch --appid 32370 ~/Downloads/tslrcm2022.exe
   ```

4. When it asks where to install, paste the folder. Cotoroid notices when it has finished.
5. For K2CP, download it and choose **Add the download**. There is no installer to run.

If Protontricks came as a Flatpak, it only sees the folders you allow it: give it your downloads folder and your Steam library. Cotoroid doesn't use a TSLRCM from the Steam Workshop.

## How it is built

- The **simulation is a headless Rust core**: rules, combat, scripts (NCS), dialogue, resources and saves. It steps at a fixed tick, `step(commands) -> (events, snapshot)`, and is deterministic.
- The **frontend is Godot 4** via godot-rust/gdext: a thin presentation layer that sends commands and draws snapshots, with no gameplay authority.
- Gameplay aims to be faithful to the original games with the community patches applied, plus **Cotoroid Fixes**: content bugs fixed in content (ADR-0063). Changes that alter outcomes are player settings, never a separate mode.

## Build from source

Requirements:

- Rust, the version pinned by `rust-toolchain.toml` (install with [rustup](https://rustup.rs); it picks the pinned toolchain up by itself);
- [Godot 4.8](https://godotengine.org/download/archive/) standard build (not .NET), for the game window;
- on Windows, the MSVC build tools; on Linux, a C toolchain, the Vulkan loader, and `bsdtar` for mods that come as `.7z` or `.rar` (the release packages have their own).

```
git clone https://github.com/newgamesforold/cotoroid.git
cd cotoroid
cargo build -p cotoroid-cli -p cotoroid-godot
```

Run the game:

```
godot --path frontends/godot --import    # once per fresh checkout
godot --path frontends/godot
```

A build from source is set up exactly like an installed copy: the first start finds your game, checks it and builds the converted files. Its settings, caches, logs and saves go in the same per-user folders as a release's (`%LOCALAPPDATA%\Cotoroid` and `Saved Games\Cotoroid` on Windows, the XDG folders on Linux), never in or next to the checkout. Without the game window, the same setup is `cargo run -p cotoroid-cli -- setup scan`, then `setup choose <game folder>`; `cotoroid-cli doctor` reports what it found. Every command has `--help`.

To keep installs, caches and saves somewhere of your own instead, write `config/local.paths.toml` (git-ignored; start from `config/local.paths.example.toml`) with a `lab_root` and the game folders; paths in it are relative to `lab_root`. The file replaces the per-user setup for this checkout and its worktrees, and the tests that need a real install read it (they skip without it). `KOTOR_LAB_ROOT`, `KOTOR_GAME_ROOT` and `KOTOR_K1CP_ROOT`, or `--lab-root`, `--game-root` and `--k1cp-root`, override it.

On Windows, close Godot before rebuilding: it keeps `cotoroid_godot.dll` locked. More notes are in [frontends/godot/README.md](frontends/godot/README.md).

## Tests and quality gates

```
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo nextest run --workspace --profile quick   # the tests that need no game and no Godot
cargo run -p cotoroid-cli -- leak-check
```

The gate before a merge is `tooling/merge-gate.sh` (it adds the Godot and game-install tests your changes call for, or every test with `--full`, `cargo deny check` and the `cargo hakari` checks; its logs go to `target/merge-gate/`). Tests write only to temporary folders and `target/`. Tests that need a game install run only when `config/local.paths.toml` names one, and those that need Godot only when `GODOT_BIN` or `PATH` has it; otherwise they print `SKIPPED` and pass. They never use the per-user setup of an installed copy. [CONTRIBUTING.md](CONTRIBUTING.md) has the details.

Parser fuzz targets live in `fuzz/` (cargo-fuzz, nightly): `cargo +nightly fuzz run gff`.

## No shipped game content

The repository holds nothing that ships with the games. Test fixtures are synthetic and built by hand. `cotoroid-cli leak-check` helps enforce this; install the pre-commit hook with `git config core.hooksPath tooling`.

## Layout

| Path | What it is |
|---|---|
| `crates/cotoroid-formats` | Readers and writers for the original formats (KEY/BIF, ERF/RIM/MOD, GFF, 2DA, TLK, walkmeshes, NCS, MDL/MDX, TPC/TGA, WAV headers, LIP, SSF…). |
| `crates/cotoroid-resources` | Games and content profiles, resource precedence, paths configuration. |
| `crates/cotoroid-ncs` | NCS virtual machine and engine-action registry. |
| `crates/cotoroid-rules` | Table-driven D20 rules. |
| `crates/cotoroid-core` | The simulation: world, scheduler, movement and pathing, combat, dialogue, party, AI. |
| `crates/cotoroid-save` | Cotoroid's save format and the reader for original saves. |
| `crates/cotoroid-protocol` | Frontend-neutral commands, events and snapshots. |
| `crates/cotoroid-assets` | Converts models and textures into a glTF + image cache. |
| `crates/cotoroid-setup`, `cotoroid-mods` | First-run setup and the mod manager. |
| `crates/cotoroid-godot`, `frontends/godot/` | The Godot extension and project. |
| `apps/cotoroid-cli` | Command-line tools: `doctor`, `setup`, `inspect`, `module`, `saves`, `leak-check` and more. |
| `content/cotoroid-fixes/` | Cotoroid Fixes, as recipes and original scripts. |
| `docs/adr/`, `specs/` | Architecture decisions and specifications. |
| `docs/kb/` | The knowledge base: how the original games behave. |

## Documentation

- [docs/PLAN.md](docs/PLAN.md): goals, architecture and roadmap.
- [docs/COMPATIBILITY.md](docs/COMPATIBILITY.md): what Cotoroid supports, by subsystem; [CHANGELOG.md](CHANGELOG.md): changes by release.
- [docs/kb/](docs/kb/README.md): the knowledge base.
- [docs/adr/](docs/adr/) and [specs/](specs/): decisions and specifications.
- [docs/UI_PRINCIPLES.md](docs/UI_PRINCIPLES.md): what a good screen must achieve, with the research behind them in [docs/UI_RESEARCH.md](docs/UI_RESEARCH.md).
- [docs/PLAYTEST.md](docs/PLAYTEST.md): running and playtesting.
- [docs/RELEASING.md](docs/RELEASING.md): building the packages.
- [docs/UPSTREAM.md](docs/UPSTREAM.md) and [docs/THIRD_PARTY.md](docs/THIRD_PARTY.md): reference projects and ported code.
- [CONTRIBUTING.md](CONTRIBUTING.md) and [AGENTS.md](AGENTS.md): how to contribute, for people and coding agents.

## Not affiliated

Cotoroid is an independent fan project. It is **not affiliated with, endorsed by or sponsored by** Lucasfilm, Disney, BioWare, Obsidian, Aspyr or Electronic Arts. *Star Wars* and *Knights of the Old Republic* are trademarks of their respective owners and are used here only to say which game Cotoroid needs. Cotoroid ships no game assets, logos or artwork from the games.

## Licence

Cotoroid is licensed under **GPL-3.0-or-later**; see [LICENSE](LICENSE). Every source file carries an SPDX header. Code ported from reference engines keeps its copyright notice and is listed in [docs/THIRD_PARTY.md](docs/THIRD_PARTY.md). Fonts in the Godot project carry their own licences next to them.
