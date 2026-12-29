# Cotoroid on Siloxide

This frontend shows the game with the [Siloxide](https://github.com/newgamesforold/Siloxide) engine. The rules are in
`cotoroid-core`; what both frontends share is in `cotoroid-frontend` (ADR-0070). The Godot frontend is still the one that is
packaged. [`docs/SILOXIDE_PORT.md`](../../docs/SILOXIDE_PORT.md) says what is here already and what is not.

It is not part of the main workspace, because Siloxide is a private repository. Run all commands in this folder:

```sh
cargo run --release                                                 # the title, or setup the first time
cargo run --release -- --profile k1-vanilla --module danm13         # one module
cargo run --release -- --module danm13 --picture danm13.png --after 3   # a picture, without a window
cargo test
```

Profiles, asset cache, saves and mods are those of the Godot frontend. Its own settings are in `siloxide.toml` beside them.

## Working on both at once

`Cargo.toml` names one commit of Siloxide. To use a checkout next to this repository instead, write this into
a file outside the repository, and name the file in each command, as in `cargo --config <file> run`:

```toml
[patch."https://github.com/newgamesforold/Siloxide"]
siloxide = { path = "<full path>/Siloxide/crates/siloxide" }
```

## Tests

The tests play small modules that they make themselves, without a window. They need a Vulkan driver; the one of Mesa that
draws on the processor is enough. All files in `tests` are modules of one test program, so that there is one link and not
thirty: a new file is added to `tests/integration.rs`, and `cargo test --test integration <file>::` runs one of them.

Four tests run at once (`.cargo/config.toml`), since each takes about 0.7 GB. They share a file of prepared shaders in
`target/tmp`, also with the next run, which saves a quarter of the time or more, and most when the graphics driver
has not kept them itself; `COTOROID_TEST_SHADERS=none` goes without it.

To look at what they show:

```sh
COTOROID_PICTURE=hall.png cargo test --test integration area:: -- --ignored   # an area
COTOROID_PICTURES=folder cargo test --test integration pages::                # pages with something on them
COTOROID_FX_PICTURES=folder cargo test --test integration fx_powers::         # Force powers, and the other fx_ tests
```

The folder has to exist. Many other files in `tests` write pictures in one of these ways.

## With an installed game

Four tools play the real games without a window, and write down what went wrong. They need a configuration with an installed
game and a filled asset cache (`--config`, see `config/local.paths.example.toml`). What they write comes from the game's
content, so their folder has to be outside the repository.

```sh
uv run ../../tooling/siloxide-tour.py --config <file> --profile k1-patched --out <folder>    # every area, each in a process of its own
cargo run --example tour -- --config <file> --profile k1-patched --module danm13 --pictures --out <folder>   # one area
cargo run --example tour -- --config <file> --profile k1-patched --replay <run> --out <folder>   # a run of `cotoroid-cli playtest run`
cargo run --example scenes -- --config <file> --profile k1-patched --scene begin --out <folder>  # one feature, with real keys
```

The scenes are `begin` (making a character and walking off), `pages`, `fight`, `minigame`, `save` and `travel`. Add
`--shaders <file>` to keep prepared shaders between runs, which saves a minute each time. A run recorded with seed 0 can also
be played by the Godot frontend (`smoke/run_replay.tscn`), to compare the pictures of both.

### Playing through the interface

`playtest` plays six things in each real game as a player does, with clicks, keys and gamepad buttons only: open a locked door
with Security or Bash, empty a container, answer someone in a conversation, fight with a power and an aimed grenade, disarm a
mine, and save and load. It plays each with mouse look, which is the default, with a gamepad and with the cursor, in windows of
three sizes. One command per game, from this folder:

```sh
cargo run --example playtest -- --profile k1-patched
cargo run --example playtest -- --profile k2-patched
```

It takes about two minutes per game once it is compiled. It says for each step and way of playing whether it passed, failed or
was not run, and why. It ends with 0 if all passed, 1 if something failed and 2 if something could not be tried. Without an
installed game it says `NOT RUN` and ends with 0. Pictures of each step, a log and `report.json` go to the lab's playtest logs, or to
`--out <folder>`. `--step door,mine` and `--style mouse-look` play less, `--limit` is the time that one step may take in
seconds, `--seed` changes the dice, and `--survey <module>,<module>` lists what there is to try in other areas. Your own saves
and settings are not touched: the game that it saves goes to a temporary folder.

The other parts of it take longer and are started by themselves. Of each, `--help` says what else can be chosen.

```sh
cargo run --example playtest -- --part sweep --profile k1-patched
```

**The aim sweep** goes through every area of a game. It puts the leader at up to four places from which a door, a container, a mine, or
someone to talk to or to fight can be used, points at it with all three ways of playing, and checks that the frontend selects it. Some of the
places are beside a door, before a wall or beside something else. Nothing is clicked. An independent look at the scene decides whether a
player could see the thing from there: if not, that is reported as `hidden`, with what hides it, and is no failure. Failures are grouped by
cause, with pictures of the first ones. It works on four areas at once (`--jobs`), takes an hour or two for a game, and goes on where it
stopped when it is started again, also after a crash; `--fresh` starts over. `--module 102per` does one area, usually in a minute or
two. The results are in `sweep/` in the folder of the profile: a file for each area, and `report.json`.

```sh
cargo run --example playtest -- --part settings --profile k1-patched
```

**Changed settings** plays the same six steps in twelve more ways: with every key on another one, with inverted look, with the smallest and the
largest interface, and with a player who changes from the mouse to the gamepad, or back, in the middle of each step. It takes about four
minutes for a game. `--change keys,inverted` plays only some of them. The settings are written to a temporary file. The results are in
`settings.json`.

```sh
cargo run --example playtest -- --part pages --profile k1-patched
```

**Pages and actions** plays fifteen more things in the three ways: using and wearing things, a level, a shop, the workbench, choosing who
comes along, leading and orders to companions, laying and recovering mines, stealth, the map of the galaxy, Pazaak, a race, a turret, and the
parts of a swoop bike. It takes about five minutes for a game. `--step shop,bench` plays only some. The results are in `pages.json`.
Some of it cannot be played yet and is reported as not run, so it ends with 2 even if nothing fails.
`--supplies <module>` says which things and companions an area can give, for choosing where a step is played.

```sh
cargo run --example playtest -- --part session --profile k1-patched
```

**One long game** plays 23 stops in one process and without a new game in between: things, a shop, orders, a fight, a conversation, a door, a
container, a workbench, a level, Pazaak, a race, walking out of an area on foot, and five saves and loads. The stops take turns with mouse
look, gamepad and cursor. Each time the party leaves an area, or a save is loaded, the player is in the middle of something, such as an aimed
grenade, an open menu or a held key, and on the other side nothing of that may be left. It takes about five minutes for a game. If a stop
fails, the next ones are still played. The results are in `session.json`.

## Speed next to the Godot frontend

```sh
cargo build --release -p cotoroid-godot && (cd frontends/siloxide && cargo build --release)   # from the repository's folder
uv run tooling/frontend-bench.py --config <file> --out <folder>
```

This shows the same areas in both frontends in turn, with the same preset, window and camera and without waiting for the
display, and compares the frames, the graphics card, the processor and the loading. It leaves out runs that measured something
else than they were asked for. `summary.md` in the folder also says where the time went. The settings of the player are not
touched. The beginning of [the script](../../tooling/frontend-bench.py) has the rest.

What it runs here is `cotoroid --bench-out <file>` (`src/bench.rs`). With `--bench-without ssao,msaa` and the like, that leaves parts out
of the picture, to see what each costs. In a profile, the parts of the area's own work are called
`area: rules`, which is the core, `area: actors` and so on.
