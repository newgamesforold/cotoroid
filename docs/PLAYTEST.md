<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Running and playtesting Cotoroid

How to build Cotoroid, run it in the Godot window against your own copy of the game, run the core headlessly, run the playtest bot, and report a problem.

Cotoroid needs your own, legitimately obtained KotOR I installation, optionally patched with a released K1CP. It never ships or reads game files from this repository, and it never writes to your install. Run every command from the repository root.

## 1. Build once

```text
cargo build --release -p cotoroid-cli
cargo build -p cotoroid-godot
godot --headless --path frontends/godot --import
```

- Use a Godot 4.8 standard build (see `docs/UPSTREAM.md`). On Windows, `Godot_v4.8-stable_win64_console.exe` prints the log to your terminal; the plain `.exe` does not.
- The first `--import` may end with a crash after it has written its files (`frontends/godot/README.md`, "Known issue"). Run it a second time.
- Close any running Godot before rebuilding `cotoroid-godot`: Windows locks the library while it is loaded.
- The Godot extension is built in debug here. Release builds of both crates are what the packages use (`docs/RELEASING.md`).

### Tell Cotoroid where your game is

Cotoroid finds your install through `config/local.paths.toml` (copy it from `config/local.paths.example.toml` and edit it; it is git-ignored), or through the environment variables `KOTOR_GAME_ROOT` (the active profile's install), `KOTOR_K1CP_ROOT` (a K1CP release folder) and `KOTOR_LAB_ROOT`. A command-line flag (`--game-root`, `--k1cp-root`, `--lab-root`, `--config`) wins over both.

The first-run setup commands find and check an install for you:

```text
cotoroid-cli setup scan       # look for installs (read only)
cotoroid-cli setup check <folder>
cotoroid-cli setup choose <folder>
cotoroid-cli setup status
cotoroid-cli doctor           # read-only health report: toolchain, configuration, content
```

Run `cotoroid-cli setup --help` for the rest (K1CP, saves). Content profiles are `k1-vanilla`, `k1-patched` and `k1-modded` for KotOR I; KotOR II is off unless enabled in the configuration (ADR-0064). Pass the one you want as `--profile <profile>`. Missing content never breaks `cargo test`; those tests skip.

### Build the asset cache

Cotoroid converts models and textures from your install into a glTF and image cache on your machine (ADR-0004). Nothing converted is ever committed. Build it once per profile, for a module or for everything:

```text
cotoroid-cli --profile k1-patched assets build --module <module>
cotoroid-cli --profile k1-patched assets build --all
cotoroid-cli --profile k1-patched assets build --dry-run --all     # count and list only
```

Rebuild after a Cotoroid update that changes the converter; a stale cache is detected and the build says so. The player options of section 2 (`--pc-class` and the others) also apply to `assets build`, because the player's body model is converted for them.

## 2. Play in the Godot window

```text
godot --path frontends/godot
```

This opens the main menu. To start straight in a module, pass arguments **after `--`**:

```text
godot --path frontends/godot res://scenes/module.tscn -- --profile=k1-patched --module=<module>
```

The arguments after `--` are read by the game, not by Godot. A start argument (`--module=`, `--content=`, `--load=`, `--from-save=`, `--from-cotoroid-save=`) skips the main menu.

**Player options** (the same names as on the CLI): `--pc-class=<class>[:<level>]` (repeatable), `--pc-gender=male|female`, `--pc-appearance=<row>`, `--pc-abilities=S,D,C,I,W,CH`, `--pc-skill=<row>:<ranks>` (repeatable), `--pc-power=<row>` (repeatable) with `--pc-force-points=<n>`. Without them you play the default player character. They conflict with starting from a save, which holds its own player.

**Saves.** Cotoroid saves are named, not placed: pass a bare name (`--quicksave=<name>`, `--load=<name>`) and the tooling reads or writes it in the configured Cotoroid saves folder. Do not build a save path yourself. F5 quick-saves and F9 quick-loads in the module scene. Start from one of your own original saves with `--from-save=<id or folder>`; the original is only read.

### Controls

These are the Modern defaults. Every key can be changed in game under pause menu > Settings > Controls, and a Classic preset uses the original game's keys.

| Key | What it does |
|---|---|
| W / S, A / D | Run forward and back, strafe left and right |
| Q / E | Turn the camera |
| Shift (hold) | Walk instead of run |
| Space | Tactical pause on and off; in a conversation, continue |
| Right mouse drag, wheel | Orbit and zoom the camera (the default Mouse look control system captures the cursor; Caps Lock shows it) |
| Left click on a creature, door or container | Walk up and act: talk, open, attack a hostile |
| 1-9, Enter / Space | Pick a dialogue reply, or continue |
| I | Inventory and equipment |
| K | Force powers |
| C | Character sheet |
| J | Journal |
| L | Message log |
| Tab | Switch the party leader |
| F5 / F9 | Quick-save / quick-load |
| Esc | Close the open panel; with nothing open, the pause menu (Resume, Save, Load, Settings, Quit). In a skippable conversation, press it twice to skip to the next reply menu |
| F1, Ctrl+1 to Ctrl+8 | Debug text and overlays (walkmesh, triggers, labels, paths, entity markers) |

The game also supports a gamepad; see `frontends/godot/README.md` for the full list of keys, settings and start arguments.

## 3. Headless runs (no window)

The core runs without Godot. A run prints a tick count and a determinism hash; the same build, content and command line always print the same hash.

```text
cotoroid-cli simulate --synthetic --ticks 1000 --seed 1     # built-in synthetic world; needs no install
cotoroid-cli --profile k1-patched module run <module> --ticks 3000
cotoroid-cli --profile k1-patched module run <module> --ticks 3000 --pc-class soldier:3 --pc-gender male
```

`module run` takes scripted commands at chosen ticks. `cotoroid-cli module run --help` lists them all: `--move`, `--steer`, `--interact`, `--attack`, `--take`, `--equip`, `--use-item`, `--cast`, `--security`, `--bash`, `--dialogue-choose`, `--set-leader`, the `--*-trace` options that print what happened, and `--save-at <tick>:<name>` with `--from-cotoroid-save <name>` to write a Cotoroid save and resume from it. A creature or object is named by index (`#N`) or by tag. Use `--from-save <id or folder>` to start from one of your original saves, and `cotoroid-cli saves --help` to scan and query them.

Use the hash to check a change: run the same command before and after, and a different hash means the simulation changed.

## 4. The playtest bot

An automated player drives the core through a scenario and reports where it gets stuck (ADR-0035). It sees the world only through the protocol, plays no better than a rule-based policy, and is deterministic. Use it to find softlocks and regressions, not to judge feel. It reads your content and writes its recordings under the playtest folder of your configured logs location, never into the repository.

```text
cotoroid-cli --profile k1-patched playtest run --name my-run --seed 1
cotoroid-cli --profile k1-patched playtest replay --name my-run
cotoroid-cli --profile k1-patched playtest replay --name my-run --events 1000..1400
cotoroid-cli --profile k1-patched playtest sweep --name my-sweep --seeds 1..40 --destination <module> --replay
cotoroid-cli playtest run --name synthetic-run --scenario synthetic --seed 1   # no install needed
```

- **`run`** plays until it reaches the destination module, the whole party is down, no progress is made for 3,600 ticks, or the tick limit (`--max-ticks`). `--scenario` is `endar-spire` (the default new-game preset) or `synthetic` (a content-free world with a passive policy). `--destination <module>` changes where it stops. It takes the player options of section 2 and, to start from a save, `--from-cotoroid-save <name>` or `--from-save <id>`. Exit code 0 means success, 1 a run that ended badly, 2 an error.
- **`replay`** checks that the recording fits this build and this content, plays the recorded commands without the policy and compares a digest at every checkpoint. `OK` means the run reproduces exactly; a mismatch names the first checkpoint interval that diverged. It refuses a recording made with another format or with other content.
- **`replay --events FROM..TO`** also prints the core events of those ticks while it verifies, one JSON line each. The output is derived from your game's content: keep it on your machine, and filter it before reading (movement events are numerous).
- **`sweep`** runs each seed of `--seeds A..B` and writes a summary with the outcome per seed, plus the replay verdict with `--replay`. `--jobs N` plays N seeds at once with the same results. `playtest compare A B` compares two sweeps seed by seed.
- A recording is a folder with `header.json`, `commands.jsonl`, `decisions.jsonl` (why each choice was made), `checks.jsonl` and `report.json`, and also `why.txt`, a one-page account of why a run ended. Read `why.txt` first. Names are ASCII letters, digits, `_` and `-`, and an existing name is never overwritten. Recordings can be large; delete the ones you no longer need.

Anything the bot produces is derived from your game content, like the cache. Do not commit it or post it.

## 5. Reporting a problem

Describe the behaviour in your own words. Include:

- what you did and what you expected, and what happened instead;
- the Cotoroid version or commit, the content profile (`k1-vanilla`, `k1-patched`, `k1-modded`, or the KotOR II ones), your platform and Godot version;
- for a headless run, the exact command line and the tick and hash it printed, or the name of a playtest recording and its outcome;
- where it happened, in plain words (a short module name is enough to find it).

**Never attach or paste shipped game content to an issue or pull request**, including extracted or converted files, cache files, dialogue text and table rows. Leave out playtest recordings and event dumps too. If a report needs the game's data, say which table or file and what you saw in general terms ("a value of zero where the other rows have a positive one"), not the data itself.

A fix needs a synthetic test: a hand-built fixture that shows the behaviour without any game file (AGENTS.md rules 1 and 3).
