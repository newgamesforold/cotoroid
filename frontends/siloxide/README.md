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
`target/tmp`, also with the next run, which saves some 4 seconds a test; `COTOROID_TEST_SHADERS=none` goes without it.

To look at what they show:

```sh
COTOROID_PICTURE=hall.png cargo test --test integration area:: -- --ignored   # an area
COTOROID_PICTURES=folder cargo test --test integration pages::                # pages with something on them
COTOROID_FX_PICTURES=folder cargo test --test integration fx_powers::         # Force powers, and the other fx_ tests
```

The folder has to exist. Many other files in `tests` write pictures in one of these ways.

## With an installed game

Three tools play the real games without a window, and write down what went wrong. They need a configuration with an installed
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
