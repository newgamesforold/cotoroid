<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Cotoroid Godot frontend

A thin presentation adapter for the authoritative Rust core (see
`docs/adr/0001-authoritative-rust-core.md`). Godot steps the core from
`_physics_process`, sends commands in, and draws the interpolated snapshots. It
never decides outcomes: every button, key and click in this frontend is a core
command that the core accepts or refuses, and every number on screen comes from
a core query or event. Timing (animation lengths, voice-over durations, combat
rounds) is the core's, never Godot playback.

The main scene is synthetic. `scenes/module.tscn` draws a real module from your
own installation through the asset cache (`cache_root` in
`config/local.paths.toml`, outside the repository). Nothing converted is stored
in this directory, and no game content is committed.

## Requirements

- Godot **4.8.x** stable, standard (non-.NET) build. The extension is compiled
  with gdext's `api-4-7` feature, the newest the pinned gdext has, which runs on
  4.8. `compatibility_minimum = 4.8`, because the scripts follow 4.8's rendering.
- The Rust toolchain from `rust-toolchain.toml`.

Godot is kept outside the repository: on `PATH`, named by `GODOT_BIN`, or,
with a configured lab, under `<lab>/tools/godot/<version>/`. On Windows, use
the `_console.exe` build when you want stdout (the plain `.exe` is a
GUI-subsystem program).

## Build and run

```text
cargo build -p cotoroid-godot                 # target/<profile>/cotoroid_godot.dll (Windows) or libcotoroid_godot.so (Linux)
godot --path frontends/godot --import         # once: registers the extension in .godot/
godot --path frontends/godot                  # the main menu, res://scenes/title.tscn
godot --path frontends/godot res://scenes/main.tscn   # the early click-to-move demo
```

`cotoroid.gdextension` points at `res://../../target/<profile>/...` (relative to
this directory, no absolute paths). The editor and a normal run use the `debug`
entry; the `release` entry is for exported release builds.

In `scenes/main.tscn`, left-click on the ground to send `move_to` for entity 0.
The yellow dot is where you asked; the red sphere is the entity at the position
the core reports.

**Windows DLL lock.** While a Godot process has the project open, Windows keeps
`cotoroid_godot.dll` locked and `cargo build` cannot replace it. Close the
editor or the game before rebuilding. The tests below start with a
`cargo build`, so close the editor before running them too.

**First import.** A first import of a fresh checkout may log a few `ERROR` lines
about the project font (`fonts/Saira.ttf`): it is asked for before it is
imported. They do not come back.

## Main menu

`res://scenes/title.tscn` (`scripts/title.gd`) is the project's main scene. Run
it with `godot --path frontends/godot`, optionally `-- --profile=k1cp
--config=<paths.toml>`.

- **Items:** Continue (only when a save this build can load exists), New Game
  (the profile's start module), Load (the save list, newest first, refused
  saves greyed with the reason; it never deletes), Settings, Quit. Up/Down move
  the focus and wrap, Enter/Space select, Esc steps back one page and does
  nothing on the first page. Input is ignored until the fade-in has ended.
- **Start:** Continue, New Game and a picked save write a request
  (`scripts/launch.gd`), fade out and change to `scenes/module.tscn`, which reads
  the request only when the command line names no start. If the start fails the
  module scene returns to the title and the core's message shows under the
  items. The pause menu's and the death screen's Quit offer Main menu, Quit to
  desktop or Cancel.
- **Start arguments skip the menu:** `--module=`, `--content=`, `--load=`,
  `--from-save=` or `--from-cotoroid-save=` after `--` change straight to
  `module.tscn`.
- **No install, profile or asset cache:** the menu still opens; Continue, New
  Game and Load are greyed and a line names the problem and `cotoroid-cli
  doctor`.
- **Look:** a modern screen in the original's layout. The logo and music come
  from the content through the cache (`CotoroidWorld.texture_path()`); the font
  is one constant, `FONT_PATH` in `title.gd` (Saira, `fonts/Saira.ttf`, SIL
  OFL). Colours come from the content's menu GUI file when it has a usable
  colour, else built-in defaults.
- **Backdrop:** the setting **Evolving menu backdrop** (`display/evolving_menu`,
  default on) draws a hand-picked shot of the newest loadable save's place from
  `data/title_shots.json` (`scripts/title_shots.gd`; a second `CotoroidWorld`
  that is never stepped). `--title-shot=<id>` shows one shot whatever the saves.
  `scenes/title_shot_picker.tscn` picks and saves shots;
  `scenes/title_shot_check.tscn -- --out=<dir>` renders every shot at several
  aspect ratios. When it is off, or no shot fits, the menu draws the content's
  own menu model, or a dark plain backdrop without it.
- **Screenshots** (windowed): `godot --path frontends/godot --resolution
  1920x1080 -w -- --profile=k1cp --screenshot=<png> [--shot-frames=150]
  [--shot-page=load|settings]` saves the window after N frames and quits. Keep
  the files outside the repository.
- **Window** (Settings, Graphics): borderless full screen (default) or
  windowed, applied at start-up in the title and module scenes, never in a
  headless run; `--resolution`, `-w` and `-f` still win.

## Smoke tests

Headless determinism check: runs exactly N ticks with the synthetic command
script and prints `ticks=<n> hash=<hex>`.

```text
godot --headless --fixed-fps 60 --path frontends/godot res://smoke/headless_smoke.tscn -- --ticks=1000 --seed=42
cargo run -p cotoroid-cli -- simulate --synthetic --ticks 1000 --seed 42   # same hash
```

The Rust test `crates/cotoroid-godot/tests/godot_smoke.rs` does this
automatically. It finds Godot via `GODOT_BIN`, a configured lab's
`tools/godot/`, or `PATH`; if none is found it prints `SKIPPED: Godot not found` and
passes. Tests that launch Godot are named `godot_*`; the quick nextest profile
skips them.

Other headless smokes, each with its arguments in the script header:

- `smoke/menus_smoke.tscn`: pause menu, death screen, message log against a
  stand-in world.
- `smoke/title_menu.tscn`: items, focus, input safety, pages, launch requests,
  backdrop kind.
- `smoke/cache_textures.tscn -- --fixture=<dir>`: both texture cache layouts
  through `scripts/cache_textures.gd`, the one loader every script uses.

A windowed screenshot test opens a window, so it is `#[ignore]`d:

```text
cargo test -p cotoroid-godot --test integration godot_smoke:: -- --ignored --nocapture
```

It writes a PNG into a logs folder outside the repository (override with
`COTOROID_SMOKE_PNG`). Screenshots are never committed.

## Module scene

Loads a module into the core and draws it (ADR-0010):

```text
cargo run -p cotoroid-cli -- --profile k1-patched assets build --module <resref>   # once per profile
cargo build -p cotoroid-godot
godot --path frontends/godot res://scenes/module.tscn -- --profile=k1-patched --module=<resref>
```

`CotoroidWorld.load_module(profile, module)` reads `config/local.paths.toml`
(searched upward from the project, or the `config_file` property) through
`cotoroid-resources`, loads the module into the core and reads the profile's
asset cache. `load_module_dir(content, cache, module)` does the same for loose
synthetic content. A missing install, module or cache leaves the scene empty
with the error in the HUD (`last_error()`); it never crashes. From a worktree,
pass `--config=<path-to-local.paths.toml>` when the ignored configuration lives
in another checkout.

- Rooms are placed from the layout; every entity with a converted model is
  drawn at its core position and facing; entities without a model are coloured
  markers; the camera follows the player.
- Particle emitters of the models (smoke, sparks) are drawn as unlit billboard
  particles from the converted parameters (`scripts/emitters.gd`, ADR-0004);
  `M` hides and shows single-sprite emitters, `--no-model-sprites` starts them
  hidden. Explosion, lightning and chunk emitters are counted, not drawn.
- **Left click** on a creature, door or placeable: the entity under the cursor
  is picked (a frontend ray test) and `Interact` is sent for the leader
  (ADR-0020): the core walks the leader up and acts, or rejects it (the HUD
  shows the last result). A halo is drawn on the hovered entity only when the
  core lists a click as an available affordance. With the debug toggle **Ctrl+5**
  on, a left click is the debug floor click and sends a `MoveIntent`. **Right
  drag** orbits, the **wheel** zooms.
- **Containers and the inventory** (ADR-0025): a container opens a panel with
  one button per item, **Take all**, **Close** (sends `CloseContainer`,
  ADR-0045) and a **Put in...** toggle. **I** opens the inventory (party strip,
  equipment slots, the shared pack with tabs, search and sort, an item card
  with its legal slots, **Equip to**, **Unequip** and **Use**). Selection is
  persistent and survives member, tab, sort and search changes. Logic:
  `scripts/inventory_logic.gd`; panels: `scripts/inventory_panel.gd`; smoke:
  `smoke/inventory_smoke.tscn`. The inventory holds the clock like every
  screen. Every button is a command (`take_item`, `take_all`, `equip_for`,
  `unequip_for`).
- **Player actions** (ADR-0030): **Use** on a usable item; **K** lists the
  leader's Force powers with **Cast**; a click on a locked door or container
  offers **Try to open**, **Security** and **Bash**, each greyed with the
  core's reason when it would be refused. Panels: `scripts/actions_panel.gd`;
  smoke: `smoke/module_actions.tscn`. Powers, Force points and skill ranks come
  from `--pc-power=ROW`, `--pc-force-points=N` and `--pc-skill=ROW:RANKS`, the
  text of the CLI's flags.
- **Attack modes, skills and the left hand** (ADR-0022, ADR-0042): a **Ctrl
  click** on a hostile creature opens a menu over it: **Attack**, one button per
  attack mode the leader has a rank in and whose kind fits the weapon in hand,
  and the skill buttons. The core decides which modes exist and fit
  (`attack_modes()`, `is_attackable(index)`). The inventory shows the left
  hand. Smoke: `smoke/actions_menu.tscn`. Headless words: `--mode-attack=` and
  `--use-skill=`, the action words of the CLI's flags of the same name.
- **Module transitions** (ADR-0023): the world gets the profile's module source,
  so a door or trigger that leads elsewhere changes the core's module; the
  scene frees its rooms, entities and overlays and builds them again from the
  new module (`module.gd` `_follow_module_change`). Converted models for the new
  module must be in the asset cache (`assets build --module <next>`).
- **Overlays:** Ctrl+1 walkmesh faces (green walkable, red non-walkable, yellow
  degenerate), Ctrl+2 trigger and encounter polygons, Ctrl+3 entity labels,
  Ctrl+4 the current path.

### Player character options

The module scene takes the same options as `cotoroid-cli module run`
(ADR-0019): `--pc-class=<ROW|LABEL[:LEVEL]>` (repeatable, at most 3),
`--pc-gender=<male|female|N>`, `--pc-appearance=<ROW>` and
`--pc-abilities=S,D,C,I,W,CH`. They are user args (after `--`) of
`scenes/module.tscn` and of every smoke scene that loads a module, and the
`pc_class`, `pc_gender`, `pc_appearance` and `pc_abilities` properties of
`CotoroidWorld`. Rust parses them with the same `PlayerSpec::from_args` the CLI
uses and prints the same `run header: player spec {...}` line, so the same
options give the same `ticks=<n> hash=<hex>`. A bad value, or a class the
profile lacks, fails the load: the smoke exits 3, the windowed scene shows the
error in the HUD.

With no options the player is the default (ADR-0019): a female human scout,
found by the `scout` label in the class table, with the body character
creation offers for that gender. `--pc-class` or `--pc-gender` alone gets the
body for that class and gender; `--pc-appearance` overrides it. A profile
without a `scout` row falls back to its first player class and prints a
`run header: note:` line. The player's body and head must be in the asset cache
(`assets build --module <resref>`, with the same `--pc-*` flags for another
player).

### Matching the CLI headlessly

`smoke/module_smoke.tscn` drives a real module with scheduled command words and
prints `ticks=<n> hash=<hex>`; the hash must equal `cotoroid-cli module run`
with the same words. The words are what the CLI prints (`interact words`,
`take words`, `equip words`, `reply words`, `party-select words`, `action
words`); `--fixed-fps 60` makes a headless run as fast as the machine.

```text
godot --headless --fixed-fps 60 --path frontends/godot res://smoke/module_smoke.tscn -- --profile=k1-patched --module=<resref> --ticks=6000 --move=1:<x>,<y>,<z>
cargo run -p cotoroid-cli -- --profile k1-patched module run <resref> --ticks 6000 --move 1:<x>,<y>,<z>   # same hash
```

Word notes:

- Entity words are `N` (a frontend entity index that exists at load) or `#N` (a
  handle with index N and generation 0, for an entity a script makes later).
  The core refuses a handle that names nothing at its tick.
- `--reply=T:NODE:IDX` is sent by the leader of tick T, as the CLI's
  `--dialogue-choose` driver does.
- `--level-up=auto` is the CLI's `--level-up auto` policy (a run setting).
- `--buy=`, `--sell=`, `--close-store=`, `--cast=`, `--lock=`, `--bash=`,
  `--security=`, `--use-item=`, `--take=`, `--equip=`, `--set-leader=`,
  `--party-select=TICK:SLOTS` and `--galaxy-pick=TICK:PLANET|cancel` are the
  CLI's words of the same names. Command ids follow the CLI's order (moves,
  steers, interacts, attacks, takes, equips, set-leaders, party-selects, then
  replies), so compare against the CLI's scripted form (`--party-select
  <tick>:<slots>`), not `--party-select auto`, which numbers its command after
  the others.
- `--run-script=T:SCRIPT[:INDEX]` and `--load-script=` run a loaded script at
  core tick T with entity INDEX (the player when absent) as `OBJECT_SELF`
  (test-only).
- `--force-xp=T:AMOUNT` gives the player experience at tick T (test-only).

Other module smokes: `smoke/module_items.tscn` (presses the real Take all,
Equip and door buttons), `smoke/module_heads.tscn` (counts creature heads
attached at the body's head hook; the default player must have one) and
`smoke/module_pause.tscn`. The Rust test
`godot_headless_synthetic_module_click_to_move_matches_core` writes a synthetic
module and GLBs into a temporary directory, clicks through the stepper's pick
and checks the arrival point and the hash against a pure-Rust run.

### Party selection screen

ADR-0027. While a script's `ShowPartySelectionGUI` has the core's play context
at `PartySelection`, `scripts/party_panel.gd` shows a check box per slot of
`Query::PartySelection` (forced and non-selectable slots are marked), a counter,
**Confirm** (`ChooseParty`) and **Cancel** (`CancelPartySelection`, only while
no slot is forced). Esc does not close the panel and no world key or click is
used while it is open. The core validates both commands. Smoke:
`smoke/party_screen_frames.tscn`.

The windowed scene holds the core's clock while a screen is open
(`CotoroidWorld.set_hold_clock_for_screens(true)`, ADR-0013): the stepper then
drives the core with `World::apply` instead of `World::step`, so no time passes
and the answer is applied at the current tick. The flag is off by default;
`module.gd` turns it on only when the display server is not headless
(`--hold-clock=0|1` overrides), so a headless run never pauses and stays equal
to the CLI hash.

### Galaxy map

ADR-0040. While a script's `ShowGalaxyMap` has the play context at `GalaxyMap`,
`scripts/galaxy_map_panel.gd` draws a star chart from `Query::GalaxyMap`:
planets the content made available stand on a drawn galaxy as their own models
where the content's layout places them; locked ones are dimmed and cannot be
highlighted; the current one is marked. A dashed course runs to the highlighted
planet and a card shows its name, state and description. **Travel** (or Enter
on the highlighted tile) sends `ChoosePlanet`; **Cancel** or Esc sends
`CancelGalaxyMap`. The panel decides nothing: a refusal comes back as the
core's words with the map still open. If a pick starts a new module the scene
follows it as for any module change.

GDScript calls live in `crates/cotoroid-godot/src/world/galaxy_map_api.rs`
(glue only; the logic is in `stepper/galaxy_map.rs`): `galaxy_map_open()`,
`galaxy_map_serial()`, `galaxy_map_view()`, `galaxy_map_layout()`,
`choose_planet(planet)`, `cancel_galaxy_map()`, `galaxy_map_result(id)` and the
scheduled forms `schedule_galaxy_pick(tick, planet)` and
`schedule_galaxy_cancel(tick)`. Smoke: `smoke/module_galaxy_map.tscn` on a
hand-built module (`crates/cotoroid-godot/tests/galaxy_fixture`, no game
content). Tests: `cargo test -p cotoroid-godot --test integration
godot_smoke::godot_headless_synthetic_galaxy` and, without a Godot process,
`--test integration galaxy_map_adapters::`.

### Objects made at run time

A script's `CreateObject` (ADR-0012) announces the entity with
`CoreEvent::ObjectCreated`. The stepper gives it the next entity index
(`stepper/created.rs`), so `entity_count` grows and `module.gd` builds a node
in `_sync_new_entities`; the per-index calls (`entity_tag`, `entity_model`,
`entity_head`, `entity_kind`) read its descriptor through
`Stepper::entity_descriptor`.

## Conversation and flyby cameras

While the core says content owns the camera (`CotoroidWorld.camera_is_content()`),
`scripts/content_camera.gd` places the scene's `Camera3D` from the conversation's
camera directive (ADR-0029, `specs/presentation.md`): an area static camera, a
clip of the conversation's camera model (the model's camera hook node is the
camera, and its clip is seeked to the core's time), or a shot around the speaker
and the listener. A cinematic conversation also draws black bars, a node with
no text shows no panel, and the debug dots are hidden. The orbit camera comes
back when the conversation ends. Camera models are converted by `assets build
--module <resref>` along with the module.

The placement maths is engine-free Rust (`crates/cotoroid-frontend/src/camera.rs`,
unit-tested); the scene only moves the camera. Headless check, which also prints
the hash that must equal `cotoroid-cli module run`:

```text
godot --headless --fixed-fps 60 --path frontends/godot res://smoke/content_camera.tscn -- --profile=k1-patched --module=<resref> --ticks=2400 --expect=animated --expect=static --expect=speakers
```

It prints one `shot:` line per directive, then a summary line, and exits
non-zero when a frame's camera is not where the directive puts it, when an
animated shot never moved the camera, or when an `--expect=<kind>` was not seen.
For windowed screenshots add `--shot=<tick>:<png>` (repeatable) and `--hud=off`;
write them outside the repository, with a Windows path on Windows (Godot cannot
write to a Git Bash `/c/...` path).

## Layout and coordinates

- Core: integer millimetres, X/Y ground plane, Z up.
- Godot: metres, X/Z ground plane, Y up. Core `(x, y, z)` maps to Godot
  `(x, z, -y)`.
- Facing: the core's binary angle (65,536 per turn, counter-clockwise about up)
  is the same angle as a yaw about Godot +Y (`entity_yaw()` returns radians).
- The single definition of this mapping (and of the fixed-step accumulator) is
  the module docs of `crates/cotoroid-frontend/src/stepper.rs`.

`physics_ticks_per_second` in `project.godot` must equal
`cotoroid_core::TICK_RATE_HZ`; a test checks this.

## Combat HUD for mouse and keyboard

ADR-0047. `scripts/combat_hud.gd` (a `CanvasLayer`, built on the first frame by
`module.gd`) draws the combat interface. It is presentation only: the numbers
are the adapter's queries (`combat_status`, `attack_preview`, `quickbar`,
`attack_modes`, `leader_powers`) and every action is a command the core accepts
or refuses. The logic lives in small files so `module.gd` only wires them:
`combat_commands.gd` (which queue mode a click or key asks for), `combat_bar.gd`
(bar and quick-item layouts), `combat_targets.gd` (visible hostiles, nearest to
the camera first), `combat_pause.gd` (auto-pause), `combat_markers.gd` (target
rings and step icons) and `bar_picker.gd`.

- **Party frames (top left):** name, health, Force points, the current action
  and the orders queued behind it, for every member. A click takes control
  (`set_leader`).
- **Target panel (top centre):** the hovered, selected (F) or current target,
  its health, hit chance and damage range (`attack_preview`; setting
  `combat/show_odds`). The breakdown shows while **Alt** (`show_hit_terms`) is
  held.
- **Queue strip (above the bar):** the round clock, what the leader is doing now
  (1), then the queued orders (2 to 5; a click removes one) and the attack the
  leader returns to. A chip gives the reason an order failed or was dropped.
- **Action bar:** Attack, the attack modes (greyed when the weapon does not
  fit), then the Force powers in the core's order. An **Edit** button (key
  `open_bar_picker`, default Y) opens the bar picker: assign by dragging a card
  onto a slot, by clicking a card then a slot, or by pointing at a card and
  pressing the slot's key; right-click clears. Layouts are a frontend
  preference in `user://action_bars.cfg`, not in saves; a missing or corrupt
  file means the automatic layout. Keys 1 to 0 are `action_bar_1..10`.
- **Quick items (bottom right):** one slot per group the core names in
  `quickbar()` (healing V, stims B, grenades G, shields H, others with no key),
  each showing its default item: the player's choice, else the first in stock.
  A slot offers only what the leader's body can use (droid or living). The mines
  of the pack (`mines()`) have a slot too, with no key: pressing it lays one
  where the leader stands (`lay_mine`), as "Lay it here" on the inventory page
  does.
- **Visible:** party frames and quick items whenever the world is in play; the
  bar, strip and target panel fade out when no party member is in combat.
  Everything hides in a conversation or cutscene, with a menu or panel open and
  when the player is dead.

**Commands.** A plain left click on a hostile is Attack with Replace;
**Shift+click** queues the attack as an order that lasts until its target is
dead (ADR-0047). A feat or power sent from the bar is an order
(`QueueMode::Order`); a friendly item is free (`QueueMode::Free`: at once, once
a round in combat); a thrown item is aimed first (`combat_area.gd`) and is an
order. A bar key with a hovered, selected or attacked hostile acts on it at
once; with none it arms the slot and the next click is the target, Esc cancels.
**F / Shift+F** select the next and previous visible hostile, **Enter** attacks
the target, **Backspace** removes the last order, **Shift+Backspace** all of
them.

**Auto-pause (frontend only).** `combat_pause.gd` drains `take_combat_notices()`
each frame. An enemy sighted at the start of an encounter calls the existing
`set_tactical_pause(true)` once. Five more triggers are off by default (a failed
order, a member low, the target dead, nothing queued, every round).
It fires only where the clock can be held (windowed scenes), never in a headless
bot or smoke run. Settings, **Combat...** page (`combat/*` rows of
`settings.gd`).

Smokes: `smoke/combat_hud.tscn`, `smoke/combat_pause.tscn`,
`smoke/bar_picker.tscn`.

## Control systems: Mouse look and Cursor

Two separate choices on the **Controls** page: the **Control system** section
(how the mouse works in the world, `settings.gd` `controls/` rows) and, below
it, the **Key presets** (Modern, Classic). They combine freely.

- **Mouse look** (default; `scripts/control_style.gd`): the cursor is captured
  and the mouse turns the camera. Sliders for mouse sensitivity and gamepad
  look speed (0 to 100, 50 is the base speed), and invert vertical look. A
  reticle marks the screen centre. The **soft target** (`scripts/soft_target.gd`)
  is the hover: the halo, name, HP bar and the HUD's key target follow it, and
  the left button sends the same click as Cursor. It never picks something the
  leader or a party member hides from the camera. It is chosen in this order: a
  target locked with F / Shift+F; then what the centre ray hits; then the
  best-scoring entity with an affordance inside a cone. **Caps Lock** shows the
  cursor. Any menu, panel, conversation, cutscene, tutorial window or minigame
  frees the cursor by itself.
- **Cursor:** the free cursor and right-button orbit.
- **Gamepad** (`scripts/gamepad.gd`, in-world only): uses the soft target in
  either system. The left stick holds the movement actions and the right stick
  looks. Other buttons press the bound key of a key-map action
  (`KEYMAP.key_event`), so a rebind moves the pad too. The wheel (left trigger
  held, right stick) has a line of powers in each part and stealth as the last
  one, for a leader who can sneak; it opens for that alone as well. In a race and
  at a turret Start opens the pause menu, B does nothing, and either stick aims a
  turret. The full layout is in the file header.

Tests: `godot_headless_soft_target_and_control_style` and the play run of
`godot_headless_controls_page_rebind_conflicts_presets_and_settings_file`.

## Keys

Every binding is a named action in one key map, `scripts/keymap.gd`, installed
into Godot's `InputMap`. No screen names a key: a screen asks
`KEYMAP.pressed(event, KEYMAP.OPEN_JOURNAL)` and shows `KEYMAP.label(...)`.
Movement is the same: `module.gd` asks `KEYMAP.movement_action(event)` and tells
the Rust adapter the action by name (`CotoroidWorld.input_action("move_forward",
true)`, `crates/cotoroid-frontend/src/input.rs` `ACTION_NAMES`); the adapter holds
which actions are down and turns them into a `Steer`. It knows no key. The
defaults are the **Modern** keys; the original's keys are the **Classic**
preset.

### The Controls page

Pause menu, **Settings**, **Controls...** (`scripts/controls_page.gd` is the
wiring, `scripts/controls_screen.gd` the layout, the rules are `keymap.gd`'s,
the file is `settings.gd`'s). Every action is a row with its label and two
binding slots; an **x** beside a slot clears it.

- **Rebinding.** Click a slot, press the new key: it is bound at once and
  written. Esc cancels the capture. Ctrl, Shift and Alt with a key are accepted
  where the action allows them (`KEYMAP.allows_modifiers`); movement and
  conversation keys take a single key.
- **Clashes.** A key already bound to another action in the same context is not
  taken at once: the row offers **Swap**, **Clear** the other action, or
  **Cancel**. The contexts are the world and the conversation, so Space being
  both the tactical pause and "skip the line" is not a clash.
- **Reserved keys.** Esc cannot be assigned: the pause menu and the cutscene
  skip stay on it, and those two rows are fixed.
- **Presets.** Modern (the default), Classic and Reset to defaults. A preset
  applies at once and discards the changes made on top of the previous one.
  Classic is `KEYMAP.CLASSIC`, a list of changes over Modern.
- **Persistence.** `user://settings.cfg` (Godot's `ConfigFile`;
  `%APPDATA%\Cotoroid\settings.cfg` on Windows or
  `~/.local/share/Cotoroid/settings.cfg` on Linux for exported builds;
  `scripts/user_folder.gd`) gets a `[keys]` section only when the keys differ
  from Modern: `preset` is the preset name and every other entry is an action
  that differs from that preset, as a list of up to two key names:

  ```ini
  [keys]
  preset="classic"
  open_map=["N"]
  open_log=["J", "Ctrl+O"]
  ```

  A missing file gives Modern. A broken entry is dropped and the action keeps
  the preset's key; the Controls page lists what was dropped. A failed write is
  shown on the page and the keys hold for the run.
- **Headless runs.** A headless run without `--settings=<file>` neither reads
  nor writes `user://settings.cfg`, so your real bindings never leak into a
  test.
- **API:** `KEYMAP.table()`, `assign(action, slot, binding)`, `resolve(...,
  "swap" | "clear")`, `clear_slot`, `conflicts_for`, `all_conflicts`,
  `validate_binding`, `changes()`, `configure(preset, changes)`,
  `use_preset(name)`, `current_preset()`, `binding_text` / `parse_binding`.

Smokes: `smoke/controls_smoke.tscn` (`--mode=logic|play|restart`) and
`smoke/keymap_smoke.tscn`.

### Modern defaults

| Key | Action (name in the key map) |
|---|---|
| W, S | move forward, back (`move_forward`, `move_back`) |
| A, D | strafe left, right (`strafe_left`, `strafe_right`) |
| Q, E | rotate the camera left, right (`camera_rotate_left`, `camera_rotate_right`) |
| Shift (held) | walk; run is the default (`walk`) |
| Space | tactical pause, on and off (`tactical_pause`): the clock stands still and queued commands are applied without time; a headless run never pauses. In a conversation Space (and Enter) skip the line or continue (`dialogue_continue`) |
| Tab | take control of the next party member (`next_party_member`) |
| Esc | closes the open panel, else opens the pause menu (`close_panel`) |
| R | with a container open: take everything and close it (`loot_take_all`) |
| I | inventory (`open_inventory`) |
| C | character sheet (`open_character`) |
| J | journal (`open_journal`) |
| K | abilities, the leader's power list (`open_abilities`) |
| L | message log (`open_log`) |
| M | reserved: map (`open_map`) |
| P | party screen (`open_party`; N in Classic, where P is the character sheet): one card per party member with the 3D model, name, level, points and stance buttons |
| U | KotOR II: the leader's Force forms (`open_forms`) |
| 1 to 9, 0 | the action bar's slots 1 to 10 (`action_bar_1`..`action_bar_10`). In a conversation 1 to 9 answer replies (`dialogue_reply_1`..`9`) instead |
| F, Shift+F | next and previous visible enemy (`next_target`, `prev_target`) |
| Enter | attack the selected target (`attack_target`) |
| Backspace, Shift+Backspace | remove the last queued order, clear all of them (`clear_last_order`, `clear_all_orders`) |
| V, B, G, H | quick items by group: healing, stims, grenades (aimed), shields (`quick_item_1`, `quick_item_2`, `quick_throw`, `quick_shield`); Shift arms a friendly one for another member |
| Z | stealth mode on or off (`toggle_stealth`) |
| Y | the action-bar picker (`open_bar_picker`) |
| X | keep the action bar visible out of combat (`pin_action_bar`, not saved) |
| Alt (held) | the reasons for the hit chance (`show_hit_terms`) |
| H | in a conversation: the history (`dialogue_history`) |
| F5, F9 | quick-save, quick-load (`quick_save`, `quick_load`) |
| F12 | free (screenshots) |
| Esc (twice) | in a conversation whose current line can be skipped: skip the cutscene (`skip_cutscene`) |
| Space | in a swoop race: shift gear (`minigame_fire`; A on a gamepad); A / D or Left / Right steer |
| W, Up | in a KotOR II swoop race: jump (`minigame_jump`) |

Mouse: left click on an entity interacts or attacks, right drag orbits the
camera, the wheel zooms (Cursor system).

### Debug toggles

| Key | Toggle |
|---|---|
| F1 | debug text (off by default; `--hud=1` starts with it showing) |
| F2 | glow, fade and light tracks |
| F3 | swaying danglymeshes |
| F6 | the fade drawing |
| F7 | lighting mode modern/classic |
| F8 | lighting effects level |
| F10 | surface materials |
| Ctrl+1 | walkmesh |
| Ctrl+2 | trigger polygons |
| Ctrl+3 | entity labels |
| Ctrl+4 | planned path (off at start) |
| Ctrl+5 | floor click-to-move |
| Ctrl+6 | markers for entities without a model |
| Ctrl+7 | floating damage numbers |
| Ctrl+8 | emitter sprites of single-sprite emitters |

Nothing in `scripts/` outside `keymap.gd` names a `KEY_*`.

### Classic preset

The original's defaults, applied by the Classic button on the Controls page.
Everything the original's table does not name keeps the Modern key.

| Key | Action |
|---|---|
| W S, Z C, A D, B (held) | forward and back, strafe, rotate the camera, walk |
| Tab | take control of the next party member |
| P | character sheet |
| L | journal |
| J | message log |
| I | inventory |
| K | skills, feats and powers (Modern's K is the power list) |
| F4, F5 | quick-save, quick-load |
| T | second quick item (B is the walk key here) |
| G | stealth mode on or off |
| Q | quick grenade (G is the stealth key here) |
| N | party screen |
| Esc | closes the open panel, else the pause menu |

The Rust side still has the Classic movement table (`CLASSIC_BINDINGS`,
`ClassicKeyboard::key_event`) for that preset; the Modern path uses action
names.

## Conversations, cutscenes, movies and Settings

**Skipping a cutscene** (`scripts/cutscene_skip.gd`, action `skip_cutscene`).
While a conversation line is being spoken and the core would accept a
`SkipNode` for it (`CotoroidWorld.dialogue_can_skip()`: the conversation's
`Skippable` flag, or any spoken line when "Allow skipping every cutscene" is
on), the first Esc shows a prompt for 2 seconds; a second Esc inside the
window sends `SkipNode` for each line in turn until a reply menu is shown, the
conversation ends or the core refuses. Every skipped node's script still runs
in the core, so the world ends as after pressing Space on each line. While a
skip is under way every input except Esc is ignored. A conversation that
cannot be skipped shows nothing and Esc keeps its other meaning: the pause
menu. Smoke: `smoke/cutscene_skip.tscn`.

**Conversation screens** (`scripts/dialogue_panel.gd`,
`scripts/terminal_panel.gd`). A cinematic conversation shows a panel at the
bottom: the speaker's name (`CotoroidWorld.dialogue_speaker_name()`), the
spoken line, and the replies as rows, with a check tag as a badge and a reply
with nothing left down its branch in grey (ADR-0046). A computer conversation
opens the terminal screen instead: a monospace font, a phosphor tint, typed-out
text (any key or click shows it all) and numbered reply rows. A reply is
answered by its number, a click, or Up/Down then Enter. Space or Enter with no
row focused skips the line or continues a single reply. H (`dialogue_history`)
or the wheel over the panel shows the history. Replies ignore input for a moment
after they appear (Settings: reply safety delay). Headless checks:
`godot_headless_synthetic_conversation_panel` and
`godot_headless_synthetic_terminal_panel` in
`crates/cotoroid-godot/tests/godot_smoke.rs`.

**Movies** (`PlayMovie`, `QueueMovie`, `PlayMovieQueue`, and the movies of
`StartNewModule`) reach the frontend as presentation events
(`PresentationChange::Movie`, `MovieQueued`, `MovieQueuePlayed`). The core
blocks nothing on them (`IsMoviePlaying` answers FALSE, ADR-0029); the frontend
holds the world instead. `stepper/movies.rs` keeps the list still to show, and
with `set_hold_clock_for_screens` on the clock stands still while it is not
empty. `module.gd` polls `CotoroidWorld.movie_pending()` each frame and
`scripts/movie_screen.gd` plays the movie with `CotoroidMovie`, then calls
`movie_done()`. The picture is fitted in a centred 16:9 area at the movie's own
aspect on black. Esc, Space, Enter or a click skip a skippable one. The sound
plays on the `Voice` bus while music, ambience and the world's sounds are
paused. **Settings, Graphics, Movie upscaling** (`graphics/movie_upscaling`):
Sharp (default), Smooth or Off, in `shaders/movie.gdshader`. A headless run
drops pending movies at once (`--movies=1` plays them). Smoke:
`smoke/movie_screen.tscn`.

**Settings** (`scripts/settings.gd`, `scripts/settings_screen.gd`). The pause
menu has a **Settings** button. The page draws every row of `settings.gd`'s
`TABLE`, writes the Godot `ConfigFile` at `user://settings.cfg` when a setting
changes and reads it at start-up; a missing or corrupt file, or a value of the
wrong type, gives the defaults and stops nothing. `--settings=<file>` names
another file (the smokes use it). **Allow skipping every cutscene**
(`cutscenes/skip_all`, default off) is a host option of the core
(`World::set_skip_policy`, ADR-0018; not in a snapshot, a hash or a save): the
adapter keeps it in `CotoroidWorld.set_skip_every_cutscene` and applies it to
every world it installs. The CLI and the playtest bot never set it. The
**Controls...** and **Graphics...** buttons open their pages. A player setting
that the core needs is a field of `World.settings`, never a bare `World`
field.

## Saves

In the module scene, **F5** writes a native quicksave and **F9** restores it
(Modern defaults; the original's Classic preset is F4 and F5). Cotoroid saves
are named, not placed: pass a bare name (`--quicksave=<name>`,
`--load=<name>`, `--from-cotoroid-save <name>`) and the tooling reads or writes
`<name>.cotsav` in the configured `cotoroid_saves` folder, one subfolder per
game. A save made by the game itself in a run folder (ADR-0067) is named
`"run/name"`. The frontend never builds a save path; a path is refused, and so
is a Git Bash `/c/...` path. Writes inside the protected original-save trees
are refused.

`--load=<name>` starts the module scene from a native save and
`--from-save=<id>` from an indexed original save (a unique hash prefix of at
least eight hexadecimal digits, or a folder). Both use `--profile=<p>` and
optionally `--config=<file>`. A save start conflicts with `--module`,
`--content` and `--pc-*`; the save supplies its module and player. A failed load
leaves the current world intact. Quickload rebuilds the scene and panels and
reasserts held input on the next physics frame.

## Pause menu, named saves, death screen, message log

The player's screens use one interface kit (`scripts/ui_kit.gd`,
`specs/ui-design-language.md`). See every screen at three window sizes with
`godot --path frontends/godot res://smoke/ui_gallery.tscn -- --out=<dir>`
(never write the shots into the repo).

**`--level-up=auto`** (a user arg of `scenes/module.tscn`): the core's
automatic level-up policy is on, as the CLI's `--level-up auto`. Every pending
level of the player is taken at the end of its tick. `module.gd` sets it after
the load and again after every restore.

**Pause menu** (`scripts/pause_menu.gd`). Escape opens it when no panel took the
key: an open panel closes first (the inventory, the container, a store, a locked
object's choices or an armed target take Esc in their own
`_unhandled_key_input`, which runs before `module.gd`'s `_unhandled_input`).
Entries: Resume, Save, Load, Settings (with Controls... and Graphics... pages),
Quit. Esc steps back one page and closes the menu from the first. In a
skippable cutscene Esc is the skip prompt first.

- **Save** asks for a bare name: letters, digits, spaces, `-` and `_`, at most
  64 characters, no folder, drive, dot or extension, and not a Windows device
  name. The adapter checks it (`CotoroidWorld.save_name_problem`,
  `session_save::save_name`) and the tooling writes the file. An existing name
  asks Overwrite or Cancel. The core's refusal is shown in the core's words.
- **Load** lists the saves of the folder newest first, one line each (name,
  module, area, tick, time) read from the save's header alone
  (`session_save::list_saves`; no payload is decoded, nothing is restored). A
  save the build would refuse is greyed with the core's own reason (another
  protocol version, another content profile). A file that is not a readable
  save is listed as unreadable with the reason and is never loadable. Digest and
  content-fingerprint checks happen only when the save is loaded. A load is by
  the listed file name (`CotoroidWorld.load_saved`; a path is refused) and on
  success rebuilds the scene as after F5; a failed load leaves the running
  world intact and the menu open with the reason. A search box over the list
  filters by name, area and date.
- **Quit** asks first.

**Death screen** (`scripts/death_screen.gd`). Shown while the player character
is dead (`CotoroidWorld.player_dead()` is the core's `Query::CharacterStatus`).
It only offers actions: **Load last save**, **Load...** and **Quit**. It never
changes the core's state.

**Message log** (`scripts/message_log.gd`, key **L**). A scrollable panel, oldest
line first. It is the HUD combat text extended, not a second log:
`stepper/combat_log.rs` keeps one buffer, and `message_log()` returns up to 400
lines: commands the core refused, experience and levels, items moved, credits,
journal changes and lock attempts. L, Esc or Close shut it. It does not open
while another panel is open or during a conversation.

**How the world is held.** `CotoroidWorld.set_inventory_open(true)` makes
`Stepper::clock_is_held()` true when `set_hold_clock_for_screens` is on (the
windowed scene turns it on; a headless run does not unless `--hold-clock=1`), so
`advance` runs no tick and applies queued commands at the current tick. The
pause menu, the death screen and the message log each set it on opening and
clear it on closing, and they never overlap. Opening one also releases every
held key (`input_release_all`). A restore starts a new stepper, so
`_after_restore` rebuilds the screens and applies the flags again.

Adapter (`crates/cotoroid-godot`): `session_save.rs`, `world/save_api.rs`,
`world/combat_api.rs` and `stepper/combat_log.rs`. Tests without Godot: the save
listing over synthetic saves (names, order, header fields, refusal reasons,
malformed files, every truncation read without a panic) and the message log.
Headless Godot:

```text
godot --headless --path frontends/godot res://smoke/menus_smoke.tscn
godot --headless --fixed-fps 60 --path frontends/godot res://smoke/module_pause.tscn -- --content=<dir> --cache=<dir> --module=<resref> --hold-clock=1 --level-up=auto
```

## Level-up wizard, character sheet, journal

Screens of plain `Control` nodes; ADR-0038 has the queries. Every screen reads
core queries and sends core commands. The data wiring (the world calls, the
`Draft` class of `level_up_screen.gd` that keeps the counts) is apart from the
layout.

**Keys.** **C** opens the character sheet, **J** the journal (P and L are the
Classic preset). Each closes on its own key or Esc. A screen opens only when none
is open, no panel is up and no conversation, party screen or store is going.
Esc keeps its priority: an open screen closes first, then the next Esc opens the
pause menu. Opening one holds the clock like every panel.

**Trying it.** `--force-xp=TICK:AMOUNT` (a user arg of `scenes/module.tscn`,
repeatable, test-only) gives the player experience at that tick so a level is
pending without a fight. Leave `--level-up=auto` off, or the policy takes the
level first. Conversations keep the screens shut until they end.

**New classes are hidden.** The class step lists only the classes the character
holds. `Query::LevelUpOptions` also lists every class a character could add,
and the core accepts one; `--level-up-new-classes` (test-only) lists them too.

**Character sheet** (`scripts/character_sheet.gd`). The core's derived sheet
(`CotoroidWorld.character_sheet` is `Query::CharacterSheet`): name, classes,
levels, experience, hit and Force points, defence, attacks, saves, abilities,
skills, feats, powers, alignment. A member selector lists the party. **Level
up** is enabled while the selected character has a level pending. A "Level up
available" button appears at the top right of the play view while any living
member has a level pending and nothing else is open.

**Level-up wizard** (`scripts/level_up_screen.gd`).
`CotoroidWorld.level_up_options(actor)` is `Query::LevelUpOptions`, built from
the checks `LevelUp` validates with. The steps appear only when they have
something to choose: class, ability point, skills, feats, powers, then the
summary. Back and Next walk them; Esc or Cancel sends nothing. **Auto-fill the
rest** sends `LevelUpChoices { fill_automatic: true, .. }` with the picks so
far; **Confirm** sends the picks as made. Either calls
`CotoroidWorld.level_up(...)`, which queues `CoreCommand::LevelUp`; the answer
is `level_up_result(id)`. A refusal is shown on the page and nothing is applied
locally. The query takes only the actor, so a feat whose prerequisite is a pick
made in the same level is offered from the next level (ADR-0038). The wizard
keeps its own counts so that it never sends a pick the options rule out.

**Journal** (`scripts/journal_panel.gd`). `CotoroidWorld.journal_text` is
`Query::JournalText`: each quest's name and the text of the entry its state
names. Quests still going come first, the finished ones after a "Finished" line.

Adapter: `stepper/player_screens.rs` and `world/player_screens_api.rs`. Tests
without Godot: `crates/cotoroid-godot/tests/player_screen_adapters.rs`.
Headless Godot: `smoke/screens_smoke.tscn` (stand-in world) and
`smoke/module_screens.tscn` (the real scene; with `--content` a synthetic module
in `crates/cotoroid-godot/tests/screens_fixture`).

## Store panel

ADR-0037 and `specs/stores.md` have the contract; the panel is
`scripts/store_panel.gd`. It shows exactly while the core has a store open and
no conversation is active: the store's tag, the party's credits, **For sale**
rows with the price of one unit and a **Buy** button, **Your pack** rows with
what the store pays and **Sell** / **Sell all**, and **Close** (also Esc).

Every button is a command (`buy_item`, `sell_item`, `close_store`) and the
message line shows the core's own words, refusals included. The panel works out
no price and no balance. The windowed scene holds the clock while a store is
shown; that is a frontend choice, the core does not pause the party. The core
closes the store on a module change and the panel goes with it.

Adapter: `stepper/store.rs` and `world/store_api.rs`. Tests:
`crates/cotoroid-godot/tests/store_adapters.rs`.

## Item names

The inventory, container panel and store panel name an item by the text the core
resolved from the profile's talk table (ADR-0025). The item's description is the
row's tooltip. When the core gives no name the row falls back to the script
tag, then `base N`. The frontend resolves nothing. Every item row
(`container_items`, `inventory_items`, `equipment_items`, `store_stock`,
`store_pack`) has `name`, `description`, `identified`, `name_ref` and
`description_ref` besides `item`, `base_item`, `stack`, `tag`, `equip_slots` and
`usable`. Tests: `crates/cotoroid-godot/tests/item_text_adapters.rs` and
`crates/cotoroid-core/tests/item_text.rs`.

## Graphics settings

Pause menu, **Settings**, **Graphics...** (`scripts/settings_screen.gd`
`fill_graphics` is the layout, `pause_menu.gd` the wiring,
`scripts/settings_graphics.gd` the rows and presets, `scripts/settings_fps.gd`
the counter). The rows are in `settings.gd`'s `TABLE`: a `[graphics]` section of
`user://settings.cfg`, written once any graphics row differs from its default. A
value that is not one of a drop-down's options, or of the wrong type, gives
that row's default. The defaults are High and use Godot's renderer fully; the
page exists so a slower PC can turn things down.

Every option applies **live** and again at every module start.
`SETTINGS.apply(world)` puts only what changed to work: the root viewport, the
shadow filter, vsync, the frame cap, the window mode and the FPS counter, and,
through the module's `AreaLighting` node (`apply_graphics`), the lighting mode,
effects level, surface cap, actor probes, emitter sprites and dangly meshes.

| Option | Choices (default) | Applied through |
|---|---|---|
| Preset | Low, Medium, High (default), Ultra, Custom | fills the eight quality rows below |
| Lighting | modern (default), classic | `AreaLighting.mode` (F7) |
| Effects level | off, low, fast, full (default), ultra | `AreaLighting.fx` (F8) |
| Anti-aliasing | off, FXAA, MSAA 2x (default), MSAA 4x, TAA | `Viewport.screen_space_aa` / `msaa_3d` / `use_taa` |
| Render scale | 50, 60, 70, 75, 80, 90, 100 % (default) | `Viewport.scaling_3d_scale` |
| Upscaler (below 100 %) | bilinear (default), FSR 2 | `Viewport.scaling_3d_mode`; FSR 2 needs a rendering device, else bilinear |
| VSync | on (default) | `DisplayServer.window_set_vsync_mode` |
| Frame cap | off (default), 30, 60, 120, 144 | `Engine.max_fps` |
| Window mode | windowed, borderless fullscreen, exclusive fullscreen | `DisplayServer.window_set_mode` |
| Shadow map size | 2048, 4096 (default), 8192 | `Viewport.positional_shadow_atlas_size` |
| Shadow softness | hard, very low, low (default), medium, high, ultra | `RenderingServer.positional_soft_shadow_filter_set_quality` |
| Ambient probes on creatures | on (default) | `AreaLighting.probes_on` |
| Surface effects | auto (default), off, 1 to 4 | `AreaLighting.surface_cap` (F10) |
| Emitter sprites | on (default) | `EMITTERS.set_sprites_visible` (Ctrl+8) |
| Swaying hair and cloth | on (default) | the module's `Dangly.set_enabled` (F3) |
| Show FPS | off (default) | a corner label, apart from the F1 text |

Presets set the first eight quality rows (effects, probes, surfaces, anti-aliasing,
render scale, upscaler, shadow map, shadow softness); the lighting mode, vsync,
frame cap, window mode, sprites, dangly and FPS counter are the player's own.

| | Effects | Probes | Surfaces | AA | Render scale | Upscaler | Shadow map | Shadow softness |
|---|---|---|---|---|---|---|---|---|
| Low | low | off | 1 | off | 75 % | FSR 2 | 2048 | hard |
| Medium | fast | on | 2 | FXAA | 100 % | bilinear | 2048 | low |
| High | full | on | auto | MSAA 2x | 100 % | bilinear | 4096 | low |
| Ultra | ultra | on | auto | MSAA 4x | 100 % | FSR 2 | 8192 | medium |

Changing a quality row by hand names the preset the rows now equal, or Custom.
**The command line wins**: `--lighting=`, `--lighting-fx=`,
`--lighting-probes=`, `--surfaces=`, `--no-model-sprites` and `--dangly=` fix
their option whatever the file says, and so do the engine's `--disable-vsync`,
`--max-fps` / `--fixed-fps` and window flags. A headless run applies the
viewport options but not vsync, the frame cap or the window mode.

Smoke: `smoke/graphics_settings.tscn` and the Graphics page in
`smoke/menus_smoke.tscn`.

## Area lighting

`scripts/area_lighting.gd` (with `shaders/room_lightmap.gdshader` and
`scripts/lightmap_probes.gd`) lights the area. It does not imitate the old
engines' shading; the content data is the input and Godot's Forward+ renderer
shows it. Presentation only.

- Rooms are shown by their baked lightmaps (emission = diffuse x lightmap), so
  the tonemapper, glow and fog treat baked light as light. Lightmapped meshes sit
  on visual layer 2, actors and everything else on layer 1.
- Creatures, placeables and doors take the area's ambient colour, a fill light
  that lights only layer 1, and the model light nodes the content marks as
  lighting moving objects (`OmniLight3D`; the nearest 10/20/32 at once, fewer
  with shadows). A cache converted before the colour and radius were stored
  gives no lights and loses nothing else.
- `lightmap_probes.gd` gives each of the nearest creatures an ambient colour
  from rays cast around it onto the room's camera collision: the lightmap texel
  where each ray lands is the light that surface gives off, and a ray that lands
  on nothing counts as the area's ambient. The result is never below the area's
  ambient, is smoothed over time, and is refreshed a few creatures per pass so
  no frame hitches. `combine`, `floor_of` and `rays` are pure and checked in
  `smoke/area_lighting.gd`.
- The Environment: AgX tonemapping, glow, SSAO (full and ultra), SSIL and
  volumetric fog where the area has fog (ultra), the area's linear fog as depth
  fog. Models marked as unfogged take no fog.
- Switches: `--lighting=modern|classic` (F7) and
  `--lighting-fx=off|low|fast|full|ultra` (F8). Classic is unshaded diffuse x
  lightmap with the area's ambient and fog, for comparing. `--lighting-probes=0`
  turns the actor probes off. Test aids: `--lighting-ambient=r,g,b` and
  `--lighting-fog=near,far,r,g,b` override what the core reports.
- The HUD shows one line of counts, the same as `AreaLighting.text()`.
- Headless check: `crates/cotoroid-godot/tests/area_lighting_smoke.rs` runs
  `smoke/area_lighting.tscn` (synthetic scenes). A windowed look (not a test) is
  `smoke/lighting_shot.tscn` (`--at=creature:<n>`, `--at=clickable:<n>`,
  `--at=index:<n>`, `--cam=dx,dy,dz`, `--hover=on`, `--pick=on`,
  `--bench=<frames>` prints render GPU and CPU ms).

## Surface materials

`scripts/surface_materials.gd` (with `shaders/surface.gdshader` and
`shaders/area_sky.gdshader`, wired in by `area_lighting.gd`) draws what the
content says about a surface: environment maps, bump maps, cycling and scrolling
textures, water, self-illumination. Presentation only. The converter writes the
bitmap's TXI as material `extras.kotor.surface` and the model's UV animation and
self-illumination on the mesh node (ADR-0004); the core gives the area's default
environment map.

- A material with a feature becomes a `ShaderMaterial` of `surface.gdshader`, in
  a variant with only the features it has. A material with none keeps its old
  material, so a cache without the data renders as before.
- Env maps: the six cube faces become a mipmapped `Cubemap` and are added as
  reflection masked by the diffuse texture's alpha. A material whose TXI names
  an env map the cache lacks, and water, use Godot's own reflection with the
  area's default env map.
- Bump: a height map becomes a normal map when loaded, a normal map is used as
  is. The tangent frame comes from screen derivatives, so meshes need no
  tangents.
- Cycle textures and UV animation run in the shader from `TIME`;
  self-illumination adds diffuse x colour to the emission.
- Water: two scrolling ripple layers, fresnel, opacity, the sky reflection and,
  from `full`, a refracted look at what is behind.
- Level: `--surfaces=0|1` (F10), `--surfaces-env-gain=<n>`. Surface level 0 is
  off, 1 classic, 2 fast, 3 full, 4 ultra (screen-space reflections).
- The HUD has a second line of counts (`AreaLighting.surfaces_text()`).
- Headless check: `crates/cotoroid-godot/tests/surface_materials_smoke.rs` runs
  `smoke/surface_materials.tscn`. A headless run has no renderer and does not
  compile shaders, so shader errors show only in a windowed run such as
  `smoke/surface_look.tscn`.

## Armour bodies

`scripts/armour_bodies.gd` shows the armour a creature wears: its body model and
body texture. Presentation only; the core answers `entity_body_model(i)` and
`entity_body_texture(i)` on `CotoroidWorld` (an empty string means the
descriptor's own).

- Build: an entity that already wears armour at load is built with the right
  body at once. A body model the cache lacks falls back to the descriptor's.
- Swap: every frame, for creatures and the player, the two answers are compared
  with what is shown. A change swaps the body in place: the entity node and
  transform stay; the head, its mask and the weapons are moved to the new body's
  hooks rather than rebuilt; the body's current clip carries over when the new
  model has it. The head is found as the child of the old head hook that the
  body model did not bring (`ArmourBodies.mark_body` tags the hook's own
  children; `head_on` returns the untagged one).
- Texture: `textures/<resref>` beside the cache's `models/` folder replaces the
  albedo of every textured surface of the body model, not of the head, weapons
  or mask. Each entity gets its own copies of the materials it changes.
- `--bodies=0|1` (default 1): 0 shows every creature with its descriptor's model
  and textures, for comparing.
- Headless check: `crates/cotoroid-godot/tests/armour_bodies_smoke.rs` runs
  `smoke/armour_bodies.tscn` (a stand-in module with synthetic models; every swap
  must leave the head in the tree, visible, on the new hook).

## Swaying and glowing

`scripts/dangly.gd` (the spring), `scripts/mesh_fx.gd` (materials, tracks),
`shaders/model_fx.gdshader` and `shaders/model_fx.gdshaderinc` make danglymeshes
sway and play the glow, fade and light tracks of the clips. Presentation only.

- **Danglymeshes** (hair, robes, cloth, banners, plants). The converter writes
  each vertex's constraint (0 pinned, 1 free); Godot's glTF importer puts it in
  `CUSTOM0`, and the node's `extras.kotor.mesh.dangly` (`displacement`,
  `tightness`, `period`) comes along as node meta.
- **The spring.** Each frame `Dangly.update` takes the world position of the
  free end of every swaying mesh, differences it into a velocity and an
  acceleration, and runs a damped spring on the offset: the mesh trails behind a
  moving parent, swings back and settles. The offset is set as the instance
  uniform `fx_sway` and the shader moves each vertex by it times its weight, plus
  a small flutter. Per mesh: a few vector operations, no per-vertex CPU work.
  Meshes farther than 40 m or hidden stand still; the springs stop while the
  clock is held; a teleport resets the spring. The mapping from `tightness` and
  `period` to the spring constants is provisional.
- **Gain.** The content's `displacement` is small; `--dangly-gain=<n>` scales it
  (default 3).
- **Materials.** A swaying or tracked mesh whose material is a plain
  `StandardMaterial3D` gets a `ShaderMaterial` of `model_fx.gdshader` that does
  what the importer's material does for what the converter writes, plus the
  vertex displacement. A material that is already one of ours keeps its object
  and has its shader replaced by the same code with `#define FX` in front.
- **Mesh tracks.** `read_tracks` takes each clip's `selfillumcolor` and `alpha`
  tracks and the light tracks; `module.gd` drives them with the emitters each
  frame. Glow adds diffuse x colour to the emission. A fading opaque material is
  drawn through a blended twin only while its alpha is below 1.
- **Light tracks.** The `OmniLight3D` for a light node follows colour, radius and
  multiplier through `AreaLighting.set_light_track`.
- Switches: `--dangly=0|1` (F3), `--dangly-gain=<n>`, `--tracks=0|1` (F2).
- Headless check: `crates/cotoroid-godot/tests/mesh_fx_smoke.rs` runs
  `smoke/mesh_fx.tscn` (a synthetic glTF built in code). A headless run does not
  compile shaders: `smoke/mesh_fx_look.tscn` is the windowed look, and a
  `SHADER ERROR` in its log is a failure.
- **Room loops.** A room model's looping clips play all at once from the moment
  the room is built (`scripts/room_loops.gd`, started by `module.gd`), with
  their glow, fade, light and emitter tracks; they freeze while the clock is
  held. `--room-loops=0` leaves rooms still. Test: `tests/room_loops_smoke.rs`.
- **Hover halo and click box.** A hovered entity the core offers a click on gets
  a halo: creatures and placeables a gold outline around their own meshes
  (`shaders/pick_halo_mask.gdshader` then `shaders/pick_halo.gdshader`), doors a
  soft glow (`shaders/pick_halo_glow.gdshader`). Picking tests each pickable
  entity against a box around its posed shape (`scripts/pick_halo.gd`), and
  `module.gd` drops anything behind a room wall or closed door. Test:
  `crates/cotoroid-godot/tests/pick_halo_smoke.rs`.
- Limits: the free end is one point per mesh; the spring does not know about
  collisions or the body.

## Animation, staging, lip sync and combat reactions

The animation state machine that plays model clips follows ADR-0010, and
ADR-0036 makes the core's authoritative elapsed time the timing source for
seeking and freezing. Conversation staging (which actors play which clips, and
the camera restore) is ADR-0033 and `docs/ACTOR_STAGING.md`. Lip sync is
ADR-0034, and defender reactions and paired melee are ADR-0036. The protocol
version is `PROTOCOL_VERSION` in `crates/cotoroid-protocol`.

## Audio playback

The module scene plays dialogue voices, music, area ambience, sound objects and
scripted `PlaySound` resources (ADR-0032). Audio is resolved through the profile
resource stack and prepared on first use under `<cache_root>/<profile>/audio/`.
No bulk voice-library conversion is needed. The cache keeps source hashes and
provider provenance separately from model assets.

PCM and Microsoft IMA ADPCM become standard PCM WAVs; MP3 payloads keep their
compression. Unsupported or missing resources remain silent with one diagnostic
per resource per module session. Music, Voice, SFX and Ambient have separate
buses; Master has a limiter. Pass `--mute` to the module scene for automated
runs.

Voice playback never advances simulation time. Natural line endings retain the
audio tail; skip, replacement, abort and module replacement stop the old voice.
Sound-object random choices and repeats use a separate deterministic frontend
schedule. The pause policy keeps music and area ambience playing while held
world-time sounds pause.

Native save restore restarts persistent playback from the restored logical
switches and track selections. Exact audio offsets and random-sequence
continuation are not saved. Footsteps, new combat effects, creature soundsets,
UI and movie audio are deferred.

The synthetic event/player and bus-capture smoke generates its WAV fixtures in a
temporary directory; no game content is needed:

```text
cargo test -p cotoroid-godot --offline --test integration audio_smoke:: -- --nocapture
```

Set `COTOROID_AUDIO_DRIVER` to choose a driver. Windows defaults to WASAPI for
this test; other platforms use their default driver. A Dummy driver explicitly
skips mixed-sample verification while retaining the event/player assertions.

**Modern effects** (`scripts/modern_fx.gd`): the effects level sets a tier that
scripts and shaders read; the Graphics setting *Modern effects* off or
`--classic-fx` draws the original effects. `--no-modern-particles` and
`--lighting-room-probes=0` switch off single parts for comparing.

## Module load time

- **Model prefetch** (`scripts/model_prefetch.gd`, `creature_model.gd` `parse`
  and `finish`): before the scene is built, `module.gd` asks the core which
  models the rooms and entities will use and parses their GLBs on worker
  threads, with the clip libraries their copies will need. `load_template` then
  takes the finished model. A model nobody prefetched is parsed when asked for.
  With a loading screen up the frames go on meanwhile (the world node's physics
  is switched off for the wait, so the core's clock does not run). `--prefetch=0`
  switches it off and `--prefetch=1` on. It is off when headless by default: the
  dummy renderer's resource tables are not safe to fill from several threads.
- **Clip copies** (`creature_model.gd` `copy_of`): the clips of a copy are made
  with `Animation.copy_track` (the key times keep their 64 bits) and by the
  worker threads. This is on headless too.
- **Timing a load:** `smoke/load_profile.tscn`, with the module smoke's
  `--profile=<p> --module=<m>` and `--frames=<n>`, prints the time of each phase
  (`scripts/load_profile.gd`), the longest stretch with no frame and the frames
  after the load; `--signature` and `--dump-signature=<file>` write a text of
  the built scene to compare two builds. Run it windowed (`--resolution
  1280x720 --start-veil=1`) for the numbers a player sees.
- The Rust test `model_prefetch_smoke.rs` runs `smoke/model_prefetch.tscn` on
  synthetic glTF files.
