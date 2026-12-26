# Cotoroid on Siloxide

This frontend shows the game with the [Siloxide](https://github.com/newgamesforold/Siloxide) engine. The rules are in
`cotoroid-core`; what both frontends share is in `cotoroid-frontend` (ADR-0070). The Godot frontend is still the one that is
packaged. [`docs/SILOXIDE_PORT.md`](../../docs/SILOXIDE_PORT.md) says what is here already and what is not.

It is not part of the main workspace, because Siloxide is a private repository. Run all commands in this folder:

```sh
cargo run --release -- --profile k1-vanilla                         # a new game
cargo run --release -- --profile k1-vanilla --module danm13         # one module
cargo run --release -- --module danm13 --picture danm13.png --after 3   # a picture, without a window
cargo test
```

The profile and its asset cache are set up as for the Godot frontend.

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
COTOROID_PICTURES=folder cargo test --test screens -- --ignored pictures      # what is over it
COTOROID_PICTURES=folder cargo test --test pages                              # pages with something on them
```

The folder has to exist. `tests/pages.rs` uses the modules of the core's own tests.
