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

`Cargo.toml` names one commit of Siloxide. To use a checkout next to this repository instead, add this to
`frontends/siloxide/.cargo/config.toml`, and do not commit it:

```toml
[patch."https://github.com/newgamesforold/Siloxide"]
siloxide = { path = "../../../Siloxide/crates/siloxide" }
```

## Tests

The tests play small modules that they make themselves, without a window. They need a Vulkan driver; the one of Mesa that
draws on the processor is enough. To look at what they show:

```sh
COTOROID_PICTURE=hall.png cargo test --test area -- --ignored picture         # an area
COTOROID_PICTURES=folder cargo test --test pages                              # pages with something on them
COTOROID_FX_PICTURES=folder cargo test --test fx_powers                       # Force powers, and the other fx_ tests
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
