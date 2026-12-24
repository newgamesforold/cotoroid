# SPDX-License-Identifier: GPL-3.0-or-later
#
# The title scene: the main menu. The project's main
# scene (`run/main_scene`); the old click-to-move demo stays at res://scenes/main.tscn. Any
# start argument after `--` (`--module`, `--content`, `--load`, `--from-save`,
# `--from-cotoroid-save`) skips it and changes straight to scenes/module.tscn, so the tooling,
# the smokes and the playtest bot start as they always did (launch.gd).
#
# Items, in order: Continue (only when a save the build can load exists; its subtitle is that
# save, and it starts focused), New Game (the character creator, scenes/character_creation.tscn,
# opened as a full-screen layer over the menu with this scene's world and sounds; its
# Play starts the profile's start module, `new_game_module()`, with the player it made; when the
# world cannot answer the creator, New Game starts the default player as before), Load (the
# save list; greyed "No saves yet" when empty; it never deletes), Settings (the Settings screen with no world),
# Movies (the movies seen so far, sorted, to replay; "No movies seen yet." when none; movies_seen.gd), Quit. A start is a request for
# module.gd (`LAUNCH.request_new` / `request_load`): the scene fades out with the music, then
# changes; the module scene starts the game and, if that fails, returns here with the core's
# message (LAUNCH.notice), shown under the items.
#
# * Start-up movies (setting `display/startup_movies`: First launch only, Every launch, Never; `--startup-movies=0|1`
#   forces; a headless run plays none unless forced): played over black, before the backdrop and the
#   music start, each skippable. The skip is consumed and its key-up too (movie_screen.gd), and the
#   menu arms only when its fade has ended and no confirming key is down, so nothing leaks through.
# * Keys: Up/Down move the focus and wrap, Enter/Space select, Esc steps back one page and
#   does nothing on the first page (it never quits). The mouse moves the focus by hovering.
#   Input is ignored until the fade-in has ended and the confirming keys of the launch are up
#   (a key that skipped something must not press an item).
# * With no install, profile or asset cache the menu still opens: Continue, New Game and Load
#   are greyed and a line names the problem and `cotoroid-cli doctor`.
# * Look: a column of bars right of centre over a soft dark gradient: cut-cornered translucent
#   bars in the kit's cyan, the focused one lit with a glow, a ~120 ms slide. Item text is the
#   kit's STEEL, the focused item TEXT. The kit's font and unit (ui_kit.gd); no colour comes
#   from the content. Pages (Load, Settings) are framed panels on the right. Footer: version and
#   profile bottom left, key hints bottom right.
# * Sound: the content's GUI sounds on hover and select, the menu music (the game's, game_assets.gd) looped on
#   the Music bus; both only with an open profile.
# * Backdrop (title_backdrop.gd): with the feature flag `settings.gd evolving_menu_feature`
#   (off for now) and the setting `display/evolving_menu` on (the default) and
#   a loadable newest save, the hand-picked shot of that save's planet or place (a vista, from
#   the shot table, title_shots.gd); else, or when that cannot be drawn, the original's menu
#   scene; else a dark plain one. Never stepping a core. A shot may put the menu column on the
#   left (`menu` "left"); the camera keeps the shot's subject beside the column at any window
#   shape. `--title-shot=<id>` shows that shot whatever the saves (title_shot_check.gd).
#
# Test hooks (smoke/title_menu.gd): `use_cmdline` false skips the command line, `change_scene`
# false stops the scene changes, `assume_usable` skips the profile check, and
# `new_game_override`, `evolving_content_dir`/`evolving_cache_dir` stand in for an install,
# `shot_table_path` for the shot table;
# `updater_force` runs the self-updater in a non-export run and `updater_fetch` replaces its HTTP calls
# (smoke/updater.gd; scripts/updater.gd), `update_card()` is the card of a downloaded update;
# `world_override` is a stand-in world (smoke/character_creation.gd), `setup_override` a stand-in
# setup that opens the first-run screen (smoke/first_run.gd); with it, `k2_found_offered()` says whether
# the card offers a KotOR II found here and `add_k2()` opens the screen on KotOR II alone. `--open=creation` (or
# `--open=creation/<section>`) opens the creator at once, for screenshots with `--screenshot=`.
extends Node

const LAUNCH := preload("res://scripts/launch.gd")
const THREADED_LOAD := preload("res://scripts/threaded_load.gd")
const POWER_REGISTRY := preload("res://scripts/fx_redesign/fx_registry.gd")
const FRAME_PROBE := preload("res://scripts/frame_probe.gd")
const KEYMAP := preload("res://scripts/keymap.gd")
const UI := preload("res://scripts/ui_kit.gd")
const CACHE_TEXTURES := preload("res://scripts/cache_textures.gd")
const UPDATER := preload("res://scripts/updater.gd")
const FX_CACHES := preload("res://scripts/fx_caches.gd")
const SAVE_LOAD := preload("res://scripts/save_load.gd")
const SAVE_MANAGE := preload("res://scripts/save_manage.gd")
const SAVE_FORWARD := preload("res://scripts/save_forward.gd")
const SETTINGS := preload("res://scripts/settings.gd")
const SETTINGS_SCREEN := preload("res://scripts/settings_screen.gd")
const CONTROLS_PAGE := preload("res://scripts/controls_page.gd")
const BACKDROP := preload("res://scripts/title_backdrop.gd")
const TITLE_SHOTS := preload("res://scripts/title_shots.gd")
const MOVIE_SCREEN := preload("res://scripts/movie_screen.gd")
const MOVIES_SEEN := preload("res://scripts/movies_seen.gd")
## The widest the card about a patch gets, in units.
const CARD_WIDTH := 22.0
const PATCH_PAGE := preload("res://scripts/patch_page.gd")
const MODS_PAGE := preload("res://scripts/mods_page.gd")
const FIRST_RUN := preload("res://scripts/first_run.gd")
const GPU_PRESET := preload("res://scripts/gpu_preset.gd")
const GPU_UNSUPPORTED := preload("res://scripts/gpu_unsupported.gd")
const GAME_FILES_PAGE := preload("res://scripts/game_files_page.gd")
const CREATION_SCENE := preload("res://scenes/character_creation.tscn")
const GAME_ASSETS := preload("res://scripts/game_assets.gd")

## guisounds.2da row labels for hover and select (provisional).
const SOUND_HOVER := "Entered_Default"
const SOUND_SELECT := "Clicked_Default"
const FALLBACK_VERSION := "dev"

# The pages that are the Settings workspace's; Load is a modal.
## The Movies item and page list resrefs as labels until the owner says what the original shows
## 
const WORKSPACE_PAGES := ["settings", "controls", "graphics", "audio", "combat", "mods", "gamefiles"]
## The Load modal's width and its list's least height, in units.
const MODAL_WIDTH := 44.0
const LIST_HEIGHT := 15.0
## An item's bar and the gap under it, in units.
const ROW_HEIGHT := 3.1
const ROW_GAP := 0.75
const FADE_OUT := 0.45
## The bars and the gaps between them give way to the logo down to this share of their size when
## the window has no room for both at full size; only then does the logo shrink.
const MIN_ROW_SCALE := 0.72
## A logo pixel fainter than this is empty (a texture without an alpha test of its own).
const LOGO_ALPHA := 0.25
const SLIDE := 0.12

const BACKGROUND := Color(0.0, 0.0, 0.0)

## Draws a texture with the original's alpha test (shaders/alpha_cut.gdshader).
const ALPHA_CUT_SHADER := preload("res://shaders/alpha_cut.gdshader")
## The scrim behind the logo and the bars over the evolving backdrop: black, strongest in
## the middle of the column, fading to nothing at its sides, top and bottom.
const SCRIM_SHADER := """
shader_type canvas_item;
uniform float strength = 0.78;
void fragment() {
	vec2 d = (UV - vec2(0.5, 0.4)) * vec2(1.9, 1.35);
	COLOR = vec4(0.0, 0.0, 0.0, strength * (1.0 - smoothstep(0.45, 1.0, length(d))));
}
"""

## The soft edge of the picture: the menu model is a 4:3 scene, so on a wider window it fades to
## black at the sides (distance from the centre, in window heights) and at the top and bottom.
const EDGE_SHADER := "shader_type canvas_item;
uniform float half_width = 640.0;
uniform float fade = 200.0;
void fragment() {
	vec2 size = 1.0 / SCREEN_PIXEL_SIZE;
	vec2 p = UV * size;
	float side = smoothstep(half_width - fade, half_width, abs(p.x - size.x * 0.5));
	float top = 1.0 - smoothstep(0.0, size.y * 0.14, p.y);
	float bottom = smoothstep(size.y * 0.5, size.y * 0.9, p.y) * 0.7;
	COLOR = vec4(0.0, 0.0, 0.0, max(side, max(top, bottom)));
}
"

signal started(kind: String)
signal quit_requested

@export var profile := ""
@export var config_path := ""
## Seconds of fade from black before input is taken.
@export var fade_in := 0.3

var use_cmdline := true
# The scene is changing to the game's (`_go`), not quitting.
var _to_game := false
var change_scene := true
var assume_usable := false
var new_game_override := ""
var evolving_content_dir := ""
var evolving_cache_dir := ""
## The shot table (title_shots.gd; empty = the game's own, game_assets.gd) and a shot to show whatever the saves (`--title-shot=<id>`).
var shot_table_path := ""
var shot_override := ""
## A PNG path for the logo instead of the cache's (the smoke's synthetic one).
var logo_path_override := ""
## A stand-in for the CotoroidWorld (a Node with the same calls); the smokes' hook.
var world_override: Node = null
## The character creator's random seed (Randomise, the dice, the first name); -1 leaves it to the
## creator (`--creation-seed=` or a random one). The smokes' hook, so a run is reproducible.
var creation_seed_override := -1
## A stand-in for the CotoroidSetup (smoke/first_run.gd): when set, the first-run screen is asked
## for even with `use_cmdline` off.
var setup_override: Object = null
## The self-updater (updater.gd): `updater_force` starts it in a run that is not an export,
## `updater_fetch` replaces its HTTP calls (a Callable, see updater.gd), `updater_api` the CotoroidUpdate.
var updater_force := false
var updater_fetch := Callable()
var updater_api: Object = null
## Replaces `CotoroidUpdate.install()` (a Callable returning its result) so a smoke never starts an installer.
var updater_install := Callable()
## `--startup-movies=1` plays the start-up movies even headless or after the first launch, `=0`
## never; -1 (absent) follows the setting. Also the smokes' hook, with `startup_list_override`
## naming other movies than the game's start-up list (game_assets.gd).
var startup_movies_force := -1
var startup_list_override := PackedStringArray()
## `--sith-lord=N`: the title's Sith Lord instead of the saves' record, for
## screenshots and the smoke.
const NO_SITH_LORD := -1000
var sith_lord_override := NO_SITH_LORD
## `--open=creation[/<section>]`: the creator opens once the menu is built.
var _open_arg := ""
## The character creator while it is open (a CanvasLayer over the menu), else null.
var creator: Node = null
## `--screenshot=<png>`: save the window after `--shot-frames=<n>` frames and quit.
var _shot_path := ""
var _shot_frames := 150
var _shot_page := ""

# A CotoroidWorld used for the profile calls and the save list only (never has a module).
var world
var backdrop: Node3D

var _profile_id := ""
## The game of the profile in use ("k1", "k2"; "" while no profile is open) and its title assets
## (game_assets.gd).
var _game := ""
var _assets: Dictionary = GAME_ASSETS.for_game("")
## `--game=` text, and why it was refused (KotOR II off, an unknown game, a clashing `--profile=`).
var _game_arg := ""
var _game_error := ""
## The game switch ({} when it is not offered: KotOR II off, or a game not installed), and the
## setup object it asks (a CotoroidSetup or a stand-in).
var _switch := {}
var _setup_obj: Object = null
## (ADR-0031 amendment 26) A load that came back because its content differs: {file, check}.
var _pending_choice: Dictionary = {}
var _usable := false
var _problem := ""
var _rows: Array = []
var _newest := {}
var _items: Array = []
var _focus := -1
var _page := ""
var _armed := false
## The first-run screen is up: its own buttons get every key and click (`_input` would swallow
## them, since the menu is not armed yet).
var _first_run_open := false
var _fade_done := false
var _busy := false
var _backdrop_world: Node = null
## The menu column is on the left (the vista's shot says so).
var _menu_left := false
var _backdrop_dirty := false
# The kit's tokens: the item text, the accent bar, the focused item.
var _text := UI.STEEL
var _accent := UI.CYAN
var _highlight := UI.TEXT
var _notice := ""

var _ui: CanvasLayer
var _logo: Control
var _scrim: ColorRect
var _edge: ColorRect
var _column: VBoxContainer
var _stack_width := 400.0
var _row_scale := 1.0
## Where the picture in the logo's square texture ends, as a share of its height: the items start
## below it. Measured from the texture, since games and mods draw logos of different heights.
var _logo_foot := 0.72
var _message: Label
var _footer_left: Label
var _footer_right: Label
var _modal_root: Control
var _modal_body: VBoxContainer
var _work: Dictionary
var _page_body: VBoxContainer
var _page_message: Label
var _page_list: VBoxContainer
# The Load page's level: a run's saves, or the run list (save_load.gd start_view). The main menu
# always starts at the run list when there are several runs; `_load_keep` holds the level over a
# rebuild of the page (after a rename or delete).
var _load_view: Dictionary = {"in": true, "run": "", "up": false}
var _load_keep := false
var _fade: ColorRect
var _music: AudioStreamPlayer
var _sound: AudioStreamPlayer
var _streams := {}
var _controls: CONTROLS_PAGE
var _graphics_refresh := Callable()
var _pending_version := FALLBACK_VERSION
# The community patches (ADR-0064 amendment 9): CotoroidSetup `patch_status()` ({} when it is not
# asked), the open page about them, and whether the Mods page applies for one now.
var _patch := {}
# The mods changed on the Mods page: the patches are asked about again once it closes.
var _patch_stale := false
var patch_page: Node = null
var _patch_apply := false
# KotOR II found on this machine but not set up (ADR-0064 amendment 12): CotoroidSetup `k2_found()`
# ({} when it was not asked). The card offers to add it when there is no patch notice to show.
var _k2_found := {}
# The card on the menu screen that says so, and its buttons.
var _card: Control = null
var _card_buttons: Array = []
# The card of a downloaded update (it stacks above the patch card) and its buttons, what is ready
# (`{version, notes, page_url}`), whether Later was pressed this launch, why the last check failed.
var _update_card: Control = null
var _update_buttons: Array = []
var _update_ready := {}
var _update_later := false
var _update_problem := ""
var updater: Node = null
var _update_note: Label = null
# The movie layer (start-up movies and the Movies page), created when first needed.
var _movie_screen: CanvasLayer = null
var _movie_buttons := {}
var _movie_return := ""
# The mod manager (a CotoroidMods or a stand-in), the Mods page while it is open, the last model of
# the mods folder, whether the start-up rescan still runs, and whether an apply runs (it greys New
# Game and Load). `mods_override` is the smokes' hook; without it the real class is used for a real
# launch only.
var mods: Object = null
var mods_override: Object = null
var mods_page: Node = null
var _game_files: RefCounted = null
var _mods_model := {}
var _mods_startup := false
var _mods_status: Label
var _mods_meter: Control
var _mods_status_text := ""
var _mods_busy := false
var _profile_explicit := false
var _base_profile := ""


func _ready() -> void:
	if use_cmdline:
		# The frame bench in an export (--bench-out=, scripts/frame_probe.gd); a no-op without it.
		FRAME_PROBE.ensure(get_tree())
		_parse_args()
		if LAUNCH.start_args_given():
			# A start argument: no menu, the module scene starts as it always did.
			get_tree().change_scene_to_file.call_deferred(LAUNCH.MODULE_SCENE)
			return
		SETTINGS.parse_args(OS.get_cmdline_user_args())
		MOVIES_SEEN.parse_args(OS.get_cmdline_user_args())
	SETTINGS.load_file()
	SETTINGS.apply_keys()
	# Before the saved graphics settings are put to work: on the Compatibility renderer only the message shows.
	if use_cmdline and not _gpu_ok():
		return
	# The audio volumes, and the window mode and the rest of the graphics (not in a headless run).
	SETTINGS.apply(null)
	if (use_cmdline and config_path == "") or setup_override != null:
		await _first_run_if_needed()
	_resolve_game()
	_read_patch()
	_read_k2_found()
	_switch = _read_switch()
	_notice = LAUNCH.take_notice()
	_pending_choice = LAUNCH.take_choice()
	if not _pending_choice.is_empty():
		# The modal says why; the notice would repeat the refusal.
		_notice = ""
	_mods_setup()
	world = world_override if world_override != null else ClassDB.instantiate("CotoroidWorld")
	world.config_file = config_path
	world.set_physics_process(false)
	world.name = "ProfileWorld"
	add_child(world)
	_probe()
	# Start-up movies come first, over a black screen; the backdrop and the music wait for them.
	if _startup_due():
		await _play_startup()
	backdrop = BACKDROP.new()
	backdrop.menu_model = menu_scene()
	backdrop.menu_hidden = _assets["menu_hidden"]
	add_child(backdrop)
	backdrop.setup(BACKGROUND)
	_choose_backdrop()
	_build_ui()
	_start_music()
	get_viewport().size_changed.connect(_on_resized)
	_begin_fade()
	_preload_module_scene()
	_start_updater()
	if _shot_page != "":
		open_page(_shot_page)
	elif patch_rebuild():
		# Nothing can be played before the converted files fit the game folder again.
		open_page("patch")
	if _open_arg.begins_with("creation"):
		open_creation(_open_arg.get_slice("/", 1) if "/" in _open_arg else "")


# The graphics check: false (and the unsupported screen shown, nothing else built) when the renderer is not
# Forward+ (gpu_preset.gd). `--gpu-check=off` skips it for developers; a headless run always passes.
func _gpu_ok() -> bool:
	var info: Dictionary = GPU_PRESET.detect()
	print("gpu: method=%s driver=%s adapter=%s" % [info["method"], info["driver"], info["adapter"]])
	if "--gpu-check=off" in OS.get_cmdline_user_args() or GPU_PRESET.supported(info):
		return true
	var layer := CanvasLayer.new()
	layer.layer = 40
	add_child(layer)
	var screen: Control = GPU_UNSUPPORTED.new()
	layer.add_child(screen)
	screen.setup_with(info)
	return false


# The first-run setup (first_run.gd), before anything else and only when the setup says it is
# needed: no developer configuration, no installed one, or the stored game folder is gone and was
# not found again. Returns when the player leaves it; the world then reads the setup's paths.toml.
func _first_run_if_needed() -> void:
	var setup: Object = setup_override
	if setup == null:
		if not ClassDB.class_exists("CotoroidSetup"):
			return
		setup = ClassDB.instantiate("CotoroidSetup")
	if not bool(setup.needs_setup()):
		return
	var layer := CanvasLayer.new()
	layer.name = "FirstRunLayer"
	layer.layer = 30
	add_child(layer)
	var screen: Control = FIRST_RUN.new()
	layer.add_child(screen)
	var mods_object: Object = null
	if setup_override == null and ClassDB.class_exists("CotoroidMods"):
		mods_object = ClassDB.instantiate("CotoroidMods")
	_first_run_open = true
	screen.setup_with(setup, mods_object)
	await screen.finished
	_first_run_open = false
	layer.queue_free()
	var file := String(setup.paths_file())
	if file != "":
		config_path = file


func _exit_tree() -> void:
	if updater != null and is_instance_valid(updater):
		updater.stop()
	# Leaving the menu (a new game, quitting) stops a scan of the mods folder that is still going.
	if _mods_startup and mods != null:
		mods.cancel()
	# The game scene takes what was loaded ahead for it; a quit must not leave it to the shutdown.
	if not _to_game:
		POWER_REGISTRY.release_prepared()
	# The vista's world is freed with the scene; nothing else outlives it.
	_backdrop_world = null
	FX_CACHES.release()


func _parse_args() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--profile="):
			profile = arg.get_slice("=", 1)
		elif arg.begins_with("--game="):
			_game_arg = arg.substr(7)
		elif arg.begins_with("--config="):
			config_path = arg.substr(9)
		elif arg.begins_with("--screenshot="):
			_shot_path = arg.substr(13)
		elif arg.begins_with("--shot-page="):
			_shot_page = arg.substr(12)
		elif arg.begins_with("--shot-frames="):
			_shot_frames = int(arg.substr(14))
		elif arg.begins_with("--open="):
			_open_arg = arg.substr(7)
		elif arg.begins_with("--sith-lord="):
			sith_lord_override = int(arg.substr(12))
		elif arg.begins_with("--title-shot="):
			shot_override = arg.substr(13)
		elif arg == "--startup-movies=0" or arg == "--startup-movies=1":
			startup_movies_force = int(arg.substr(17))


# ---- what the content allows ----

# Opens the profile (config, resource stack, asset cache) and lists the saves.
func _probe() -> void:
	_usable = false
	_problem = ""
	if assume_usable:
		_usable = true
	elif _game_error != "":
		_problem = _game_error
	elif world == null or not world.has_method("open_profile"):
		_problem = "This build of the extension cannot open a content profile."
	elif world.open_profile(profile):
		_usable = true
	else:
		_problem = String(world.last_error()).get_slice("\n", 0)
	_profile_id = profile
	if world.has_method("active_profile"):
		var id := String(world.active_profile())
		if id != "":
			_profile_id = id
	_game = GAME_ASSETS.game_of(world)
	_assets = GAME_ASSETS.for_game(_game)
	_accent = _assets["accent"]
	_text = _assets["text"]
	MOVIES_SEEN.set_game(_game)
	if _game_error != "":
		# Refused: no saves of the configured game under a game the player did not get.
		_profile_id = ""
		_items = _make_items()
		return
	_reload_saves()


# Reads the saves again: the Load page's rows, the newest one Continue would load, and the items.
func _reload_saves() -> void:
	_rows = []
	_newest = {}
	var listed: Array = world.list_saves(_profile_id)
	for row in listed:
		_rows.append(row)
	_newest = SAVE_LOAD.newest_loadable(_rows)
	_items = _make_items()


func _new_game_module() -> String:
	if new_game_override != "":
		return new_game_override
	if world != null and world.has_method("new_game_module"):
		return String(world.new_game_module())
	return ""


# The items in order, as data.
func _make_items() -> Array:
	var items: Array = []
	var play := _usable and not _mods_busy and not patch_rebuild()
	if not _newest.is_empty():
		items.append({"id": "continue", "label": "Continue", "sub": SAVE_LOAD.describe(_newest), "enabled": play})
	items.append({"id": "new", "label": "New Game", "sub": "", "enabled": play and _new_game_module() != ""})
	items.append({
		"id": "load", "label": "Load", "sub": "" if not _rows.is_empty() else "No saves yet",
		"enabled": play and not _rows.is_empty(),
	})
	items.append({"id": "settings", "label": "Settings", "sub": "", "enabled": true})
	items.append({"id": "mods", "label": "Mods", "sub": _mods_sub(), "enabled": true})
	items.append({"id": "movies", "label": "Movies", "sub": "", "enabled": _usable})
	if not _switch.is_empty():
		items.append({"id": "switch_game", "label": "Switch game", "sub": String(_switch.get("other_title", "")), "enabled": not _mods_busy})
	items.append({"id": "quit", "label": "Quit", "sub": "", "enabled": true})
	return items



# ---- the game (ADR-0064 decision 10) ----

# The setup object the game calls go to: the smokes' stand-in, else a CotoroidSetup reading the
# configuration file this scene's world reads.
func _setup() -> Object:
	if _setup_obj == null:
		_setup_obj = setup_override if setup_override != null else GAME_ASSETS.new_setup(config_path)
		if setup_override != null and config_path != "" and _setup_obj.has_method("use_config_file"):
			_setup_obj.use_config_file(config_path)
	return _setup_obj


# `--game=` (or a switch made earlier in this run, over a `--profile=`/`--game=` that would undo
# it) becomes `profile`. A refusal is kept for _probe, which shows it; nothing falls back.
func _resolve_game() -> void:
	if LAUNCH.switched_profile != "" and (profile != "" or _game_arg != ""):
		profile = LAUNCH.switched_profile
		_game_arg = ""
	if _game_arg == "":
		return
	var made: Dictionary = GAME_ASSETS.resolve_arg(_game_arg, profile, _setup())
	if made.has("error"):
		_game_error = String(made["error"])
		printerr("cotoroid: ", _game_error)
		return
	profile = String(made["profile"])


# The switch to the other game, when it is offered: KotOR II on and both games installed.
func _read_switch() -> Dictionary:
	var setup := _setup()
	if setup == null or not setup.has_method("game_switch"):
		return {}
	var info: Dictionary = setup.game_switch()
	if not bool(info.get("available", false)):
		if String(info.get("reason", "")) != "":
			print("game switch not offered: ", info["reason"])
		return {}
	return info


## The scene behind the menu: the game's scene for the title's Sith Lord,
## sampled when the title is made, from the record the last save wrote (`--sith-lord=N` in
## its place); a value without a scene, or none at all, gives the first.
func menu_scene() -> String:
	var scenes: Array = _assets.get("menu_scenes", [])
	if scenes.is_empty():
		return String(_assets["menu_model"])
	var value := sith_lord_override
	if value == NO_SITH_LORD and _usable and world != null and world.has_method("title_sith_lord"):
		value = int(world.title_sith_lord(_profile_id))
	return String(scenes[value]) if value >= 0 and value < scenes.size() else String(scenes[0])


## The switch the title offers ({} when none).
func game_switch() -> Dictionary:
	return _switch


## The game the title is for ("k1", "k2", "" with no profile open).
func game() -> String:
	return _game


## The game switch: writes the other game's profile as `content_profile`, then the title reloads
## into that game (its own saves, mods, music, logo and start-up movies).
func switch_game() -> void:
	_switch_game()


func _switch_game() -> void:
	if _switch.is_empty() or _busy:
		return
	var made: Dictionary = _setup().switch_game(String(_switch.get("other", "")))
	if made.has("error"):
		_notice = String(made["error"])
		_refresh_message()
		return
	LAUNCH.switched_profile = String(made["profile"])
	_busy = true
	started.emit("switch_game")
	if change_scene:
		get_tree().reload_current_scene.call_deferred()


# ---- the community patches (ADR-0064 amendment 9) ----

# Asks the setup what the active game has of its patches. A real launch or a stand-in only; a game
# named on the command line that is not the configured one is left alone.
func _read_patch() -> void:
	_patch = {}
	_patch_stale = false
	if not use_cmdline and setup_override == null:
		return
	var setup := _setup()
	if setup == null or not setup.has_method("patch_status"):
		return
	var status: Dictionary = setup.patch_status()
	if status.has("error"):
		print("community patches not checked: ", status["error"])
		return
	if profile != "" and setup.has_method("game_of_profile") and String(setup.game_of_profile(profile)) != String(status.get("game", "")):
		return
	_patch = status


## The notice about a patch ({} when there is none).
func patch_notice() -> Dictionary:
	var n: Variant = _patch.get("notice")
	return n if n is Dictionary else {}


## True while the converted files do not fit the game folder (a patch came or went).
func patch_rebuild() -> bool:
	return bool(_patch.get("rebuild", false))


## True while the game has no converted files at all: the first build was not finished, or the cache
## folder was deleted. It has to be built before anything can be played.
func game_data_unbuilt() -> bool:
	return patch_rebuild() and bool(_patch.get("unbuilt", false))


# The card's "Build now": the page that shows the build, with the build started.
func _build_game_data() -> void:
	if _busy or not _armed:
		return
	open_page("patch")
	if patch_page != null:
		patch_page.start_build()


# ---- adding KotOR II after the first run (ADR-0064 amendment 12) ----

# Asks the setup whether a KotOR II that is not set up is installed here. A real launch or a
# stand-in only, like the patches; the setup answers at once while KotOR II is off or set up.
func _read_k2_found() -> void:
	_k2_found = {}
	if not use_cmdline and setup_override == null:
		return
	var setup := _setup()
	if setup == null or not setup.has_method("k2_found"):
		return
	_k2_found = setup.k2_found()
	if not bool(_k2_found.get("offer", false)) and String(_k2_found.get("reason", "")) != "":
		print("KotOR II not offered: ", _k2_found["reason"])


## Whether the card offers to add a KotOR II found on this machine.
func k2_found_offered() -> bool:
	return bool(_k2_found.get("offer", false))


## Opens the first-run screen on KotOR II alone (the card, the Game files page). When a copy was
## stored the title reloads, so Switch game shows; a Cancel leaves everything as it was.
func add_k2() -> void:
	if _busy or _first_run_open:
		return
	var setup := _setup()
	if setup == null or not setup.has_method("k2_addable") or not bool(setup.k2_addable()):
		return
	var layer := CanvasLayer.new()
	layer.name = "AddGameLayer"
	layer.layer = 30
	add_child(layer)
	var screen: Control = FIRST_RUN.new()
	layer.add_child(screen)
	_first_run_open = true
	screen.add_k2_with(setup)
	await screen.finished
	_first_run_open = false
	layer.queue_free()
	if bool(setup.install_k2().get("chosen", false)):
		_reload_title()
	else:
		_apply_focus(false)


# KotOR II was turned on or off on the Game files page: Switch game and the card follow at once.
# The menu is hidden behind the page, which keeps the focus; closing the page shows it.
func _on_k2_changed() -> void:
	_read_k2_found()
	_switch = _read_switch()
	_items = _make_items()
	_build_column()


func _dismiss_k2_card() -> void:
	if _busy or not _armed:
		return
	var made: Dictionary = _setup().dismiss_k2_found()
	if made.has("error"):
		_notice = String(made["error"])
		_refresh_message()
		return
	_k2_found = {}
	_build_patch_card()
	_apply_focus(false)


# The card: it stays on the menu screen, in the part beside the items, for as long as there is
# something to say. The pages hide it with the items.
func _build_patch_card() -> void:
	var held := card_focused()
	if _card != null:
		_ui.remove_child(_card)
		_card.queue_free()
		_card = null
	_build_update_card()
	_card_buttons = _update_buttons.duplicate()
	var n := patch_notice()
	# With nothing to say about the patches, the card may offer a KotOR II found on this machine.
	var k2 := n.is_empty() and not patch_rebuild() and k2_found_offered()
	if n.is_empty() and not patch_rebuild() and not k2:
		_place_patch_card()
		return
	var made: Array = UI.card()
	_card = made[0]
	_card.name = "PatchCard"
	var body: VBoxContainer = made[1]
	var heading := "Your game files changed" if patch_rebuild() else String(n.get("heading", ""))
	var words := "Cotoroid has to update its game data before you play." if patch_rebuild() else String(n.get("short", ""))
	var unbuilt := game_data_unbuilt()
	if unbuilt:
		heading = "Game data not built yet"
		words = "Cotoroid has to build its game data once before you can play."
	if k2:
		heading = "KotOR II found"
		words = "Knights of the Old Republic II is installed on this computer. Add it to play both games from Cotoroid."
	var title := UI.text(heading, "name", UI.GOLD, true)
	title.name = "Heading"
	UI.min_size(title, 8.0)
	body.add_child(title)
	var line := UI.text(words, "small", Color(0, 0, 0, 0), true)
	line.name = "Short"
	UI.min_size(line, 8.0)
	body.add_child(line)
	var row := HFlowContainer.new()
	row.add_theme_constant_override("h_separation", int(UI.u * 0.5))
	row.add_theme_constant_override("v_separation", int(UI.u * 0.4))
	body.add_child(row)
	var label := "Add KotOR II" if k2 else ("Update game data" if patch_rebuild() else String(n["label"]))
	if unbuilt:
		label = "Build now"
	var go := UI.primary(label, _build_game_data if unbuilt else activate.bind("add_k2" if k2 else "patch"), _mods_busy)
	go.name = "card_open"
	row.add_child(go)
	_card_buttons.append(go)
	if k2 or (not patch_rebuild() and String(n["key"]) != ""):
		var off := UI.button("Don't show again", _dismiss_k2_card if k2 else _dismiss_card)
		off.name = "card_dismiss"
		row.add_child(off)
		_card_buttons.append(off)
	for b: Button in _card_buttons.slice(_update_buttons.size()):
		b.focus_entered.connect(_apply_focus.bind(false))
		b.focus_exited.connect(_apply_focus.bind(false))
	_ui.add_child(_card)
	# Under the pages and the modal, which come after the items.
	_ui.move_child(_card, _column.get_index() + 1)
	UI.adopt(_card)
	_card.visible = _page == ""
	_place_patch_card()
	if held and _card.visible and not go.disabled:
		go.grab_focus()


# In the foot of the free part beside the items (their side moves with the backdrop), never over them.
func _place_patch_card() -> void:
	if _card == null and _update_card == null:
		return
	var vp := _vp()
	var col := TITLE_SHOTS.menu_column(vp, _menu_left)
	var edge := vp.x * 0.025
	var gap := UI.u * 1.5
	var room := (vp.x - edge - col.y if _menu_left else col.x - edge) - gap
	var width := minf(UI.u * CARD_WIDTH, room)
	for c: Control in [_card, _update_card]:
		if c != null:
			c.custom_minimum_size = Vector2(width, 0.0)
			c.reset_size()
	# Wrapped text knows its height only once it has its width.
	_settle_patch_card.call_deferred(edge, width)


func _settle_patch_card(edge: float, width: float) -> void:
	var vp := _vp()
	var x := vp.x - edge - width if _menu_left else edge
	var y := vp.y * 0.93
	# The patch card keeps the foot; the update card stacks above it.
	for c: Control in [_card, _update_card]:
		if c == null or not is_instance_valid(c):
			continue
		c.reset_size()
		y -= c.size.y
		c.position = Vector2(x, y)
		y -= UI.u * 0.5


## The card about a patch, or null (the smokes).
func patch_card() -> Control:
	return _card


## True while the keyboard or the pad is on the card.
func card_focused() -> bool:
	var holder := get_viewport().gui_get_focus_owner() if is_inside_tree() else null
	if holder == null:
		return false
	for c: Control in [_card, _update_card]:
		if c != null and is_instance_valid(c) and c.is_ancestor_of(holder):
			return true
	return false


# Left and right go between the items and the card's buttons; up and down go back to the items.
# True when the event was used.
func _card_nav(event: InputEvent) -> bool:
	if _card_buttons.is_empty() or _page != "" or creator != null:
		return false
	if not ((_card != null and _card.visible) or (_update_card != null and _update_card.visible)):
		return false
	if card_focused() and event.is_action_pressed(&"ui_accept"):
		# Pressed here: a button lets the key through, and the item behind would take it too.
		var pressed := get_viewport().gui_get_focus_owner() as Button
		if pressed != null and not pressed.disabled:
			pressed.pressed.emit()
		return true
	var step := 0
	if event.is_action_pressed(&"ui_right"):
		step = 1
	elif event.is_action_pressed(&"ui_left"):
		step = -1
	elif card_focused() and (event.is_action_pressed(&"ui_up") or event.is_action_pressed(&"ui_down") or event.is_action_pressed(&"ui_cancel")):
		get_viewport().gui_release_focus()
		return true
	if step == 0:
		return false
	if card_focused():
		var at := _card_buttons.find(get_viewport().gui_get_focus_owner()) + step
		if at >= 0 and at < _card_buttons.size():
			(_card_buttons[at] as Button).grab_focus()
		else:
			get_viewport().gui_release_focus()
	elif not (_card_buttons[0] as Button).disabled:
		(_card_buttons[0 if step > 0 else _card_buttons.size() - 1] as Button).grab_focus()
	return true


# ---- the self-update (updater.gd, ADR-0061 amendment 7) ----

# Starts the updater: an exported build with the setting on, or a smoke that forces it. Never for a
# start-argument launch (that returns before the menu) and never with the setting off.
func _start_updater() -> void:
	if not use_cmdline and not updater_force:
		return
	if not updater_force and not OS.has_feature("template"):
		return
	if not bool(SETTINGS.get_value(SETTINGS.UPDATES_AUTO)):
		return
	var api: Object = updater_api
	if api == null:
		if not ClassDB.class_exists("CotoroidUpdate"):
			return
		api = ClassDB.instantiate("CotoroidUpdate")
	var can: Dictionary = api.available()
	if not bool(can.get("ok", false)):
		print("updates: not checked (", can.get("reason", "not available"), ")")
		return
	updater = UPDATER.new()
	updater.name = "Updater"
	updater.api = api
	updater.fetch = updater_fetch
	updater.install_fn = updater_install
	updater.prereleases = bool(SETTINGS.get_value(SETTINGS.UPDATES_PRERELEASES))
	updater.ready_changed.connect(_on_update_ready)
	updater.failed.connect(_on_update_failed)
	add_child(updater)
	updater.start()


func _on_update_ready(info: Dictionary) -> void:
	_update_problem = ""
	_update_ready = info
	_update_later = false
	_update_note = null
	if _column != null:
		_build_patch_card()
		_apply_focus(false)
		_update_footer()


func _on_update_failed(problem: String) -> void:
	# A failed check is not shown as a card; the footer says so and the log has the reason.
	_update_problem = problem
	_update_footer()


## The card of a downloaded update, or null (the smokes).
func update_card() -> Control:
	return _update_card


## Why the last update check failed ("" when it did not).
func update_problem() -> String:
	return _update_problem


# The update card: "Cotoroid X is ready" with Install and restart, Release notes and Later. It sits
# above the patch card, in the same part of the screen, and its buttons come first in `_card_buttons`.
func _build_update_card() -> void:
	if _update_card != null:
		_ui.remove_child(_update_card)
		_update_card.queue_free()
		_update_card = null
	_update_buttons = []
	if _update_ready.is_empty() or _update_later:
		return
	var made: Array = UI.card()
	_update_card = made[0]
	_update_card.name = "UpdateCard"
	var body: VBoxContainer = made[1]
	var title := UI.text("Cotoroid %s is ready" % String(_update_ready.get("version", "")), "name", UI.GOLD, true)
	title.name = "Heading"
	UI.min_size(title, 8.0)
	body.add_child(title)
	var line := UI.text("Installs in about a minute and restarts the game. Your saves and settings are kept.", "small", Color(0, 0, 0, 0), true)
	line.name = "Short"
	UI.min_size(line, 8.0)
	body.add_child(line)
	_update_note = UI.text("", "small", UI.WARN, true)
	_update_note.name = "Problem"
	_update_note.visible = false
	UI.min_size(_update_note, 8.0)
	body.add_child(_update_note)
	var row := HFlowContainer.new()
	row.add_theme_constant_override("h_separation", int(UI.u * 0.5))
	row.add_theme_constant_override("v_separation", int(UI.u * 0.4))
	body.add_child(row)
	var go := UI.primary("Install and restart", install_update)
	go.name = "update_install"
	row.add_child(go)
	_update_buttons.append(go)
	if String(_update_ready.get("page_url", "")) != "":
		var notes := UI.button("Release notes", _open_update_notes)
		notes.name = "update_notes"
		row.add_child(notes)
		_update_buttons.append(notes)
	var later := UI.button("Later", _update_later_pressed)
	later.name = "update_later"
	row.add_child(later)
	_update_buttons.append(later)
	for b: Button in _update_buttons:
		b.focus_entered.connect(_apply_focus.bind(false))
		b.focus_exited.connect(_apply_focus.bind(false))
	_ui.add_child(_update_card)
	_ui.move_child(_update_card, _column.get_index() + 1)
	UI.adopt(_update_card)
	_update_card.visible = _page == ""


## The release notes page of the waiting update, in the browser (the smokes replace `open_url`).
var open_url: Callable = func(url: String) -> void: OS.shell_open(url)


func _open_update_notes() -> void:
	open_url.call(String(_update_ready.get("page_url", "")))


## Later: the card goes away for this launch (the update stays downloaded for the next).
func _update_later_pressed() -> void:
	_update_later = true
	_build_patch_card()
	_apply_focus(false)
	_update_footer()


## Installs the waiting update: on success the game quits (the installer waits for this process);
## on a refusal the card says why and nothing changed. Returns the result for the smokes.
func install_update() -> Dictionary:
	if _busy or not _armed or updater == null:
		return {"error": "not now"}
	var result: Dictionary = updater.install()
	if result.has("error"):
		print("updates: the install did not start: ", result["error"])
		if _update_note != null and is_instance_valid(_update_note):
			_update_note.text = "The update could not be installed: %s" % String(result["error"])
			_update_note.visible = true
			_place_patch_card()
	elif change_scene:
		_busy = true
		get_tree().quit()
	return result


func _dismiss_card() -> void:
	if _busy or not _armed:
		return
	var made: Dictionary = _setup().dismiss_patch_notice(String(patch_notice().get("key", "")))
	if made.has("error"):
		_notice = String(made["error"])
		_refresh_message()
		return
	_read_patch()
	_build_patch_card()
	_apply_focus(false)


func _fill_patch() -> void:
	UI.min_size(_modal_body.get_parent(), MODAL_WIDTH)
	patch_page = PATCH_PAGE.new()
	_page_body.add_child(patch_page)
	patch_page.closed.connect(close_pages)
	patch_page.reload.connect(_reload_title)
	patch_page.dismissed.connect(_on_patch_dismissed)
	patch_page.mods_wanted.connect(_open_mods_for_patch)
	patch_page.setup(_setup(), _patch, mod_set_in_use, mods_scan_running)


func _on_patch_dismissed() -> void:
	_read_patch()
	close_pages()
	_after_mods_change()


## Whether a game started now would play the applied mod set.
func mod_set_in_use() -> bool:
	return profile == "k1-modded" or profile == "k2-modded"


# The patch is in the mod list (or the game under the mods changed): the Mods page applies it.
func _open_mods_for_patch(apply_now: bool) -> void:
	open_page("mods")
	if apply_now and mods_page != null:
		_patch_apply = true
		mods_page.apply_when_ready()


# That apply ended. A good one is what the player asked for, so it is played with from now on.
func _patch_applied() -> void:
	_patch_apply = false
	if mods_page == null or not mods_page.last_apply_ok():
		return
	SETTINGS.set_value(SETTINGS.USE_MODS, true)
	if patch_rebuild():
		_setup().rebuild_done()
	_read_patch()


func _reload_title() -> void:
	_busy = true
	started.emit("reload")
	if change_scene:
		get_tree().reload_current_scene.call_deferred()


# ---- the backdrop ----

# Picks the backdrop: the shot of the newest save's planet (setting on), else the menu scene,
# else plain.
func _choose_backdrop() -> void:
	_drop_backdrop_world()
	var done := false
	var shot := backdrop_shot()
	if not shot.is_empty():
		done = _try_vista(shot)
	if not done and _usable:
		done = backdrop.show_menu_scene(world)
	_menu_left = done and backdrop_kind() == BACKDROP.KIND_VISTA and String(shot.get("menu", "right")) == "left"
	_backdrop_dirty = false


## The shot the backdrop shows ({} for none): `shot_override`, else the newest save's.
func backdrop_shot() -> Dictionary:
	if not _usable:
		return {}
	var shots := TITLE_SHOTS.load_table(shot_table_path if shot_table_path != "" else String(_assets["shot_table"]))
	if shot_override != "":
		return TITLE_SHOTS.by_id(shot_override, shots)
	if not SETTINGS.evolving_menu_on() or _newest.is_empty():
		return {}
	return TITLE_SHOTS.find(String(_newest.get("module", "")), shots)


# A second CotoroidWorld that loads the shot's module and is never stepped.
func _try_vista(shot: Dictionary) -> bool:
	var second: Node = ClassDB.instantiate("CotoroidWorld")
	if second == null:
		return false
	second.set_physics_process(false)
	second.config_file = config_path
	second.name = "BackdropWorld"
	add_child(second)
	var module := String(shot.get("module", ""))
	var loaded: bool
	if evolving_content_dir != "":
		loaded = second.load_module_dir(evolving_content_dir, evolving_cache_dir, module)
	else:
		loaded = second.load_module(_profile_id, module)
	if not loaded or not backdrop.show_vista(second, shot):
		remove_child(second)
		second.queue_free()
		return false
	_backdrop_world = second
	return true


func _drop_backdrop_world() -> void:
	if _backdrop_world != null and is_instance_valid(_backdrop_world):
		remove_child(_backdrop_world)
		_backdrop_world.queue_free()
	_backdrop_world = null


## True when the menu column is on the left (the vista's shot asks for it).
func menu_on_left() -> bool:
	return _menu_left


## "vista", "menu_scene" or "plain".
func backdrop_kind() -> String:
	return backdrop.kind if backdrop != null else BACKDROP.KIND_PLAIN


# ---- sound ----

# A playable stream for a content resource, or null. The one place that asks the adapter.
func _stream_for(resref: String) -> AudioStream:
	if resref == "" or world == null or not world.has_method("sound_stream"):
		return null
	if not _streams.has(resref):
		_streams[resref] = world.sound_stream(resref)
	return _streams[resref]


func _gui_stream(label: String) -> AudioStream:
	if not _usable or world == null or not world.has_method("gui_sound"):
		return null
	return _stream_for(String(world.gui_sound(label)))


func _play_ui(label: String) -> void:
	var stream := _gui_stream(label)
	if stream == null:
		return
	if _sound == null:
		_sound = AudioStreamPlayer.new()
		_sound.bus = "SFX"
		add_child(_sound)
	_sound.stream = stream
	_sound.play()


func _start_music() -> void:
	if not _usable:
		return
	var stream := _stream_for(String(_assets["menu_music"]))
	if stream == null:
		return
	stream = stream.duplicate() as AudioStream
	if stream is AudioStreamMP3:
		(stream as AudioStreamMP3).loop = true
	elif stream is AudioStreamWAV:
		var wav := stream as AudioStreamWAV
		var bytes_per_sample := 2 if wav.format == AudioStreamWAV.FORMAT_16_BITS else 1
		wav.loop_begin = 0
		wav.loop_end = int(wav.data.size() / (bytes_per_sample * (2 if wav.stereo else 1)))
		wav.loop_mode = AudioStreamWAV.LOOP_FORWARD
	_music = AudioStreamPlayer.new()
	_music.name = "Music"
	_music.bus = "Music"
	_music.stream = stream
	_music.volume_db = -60.0
	add_child(_music)
	_music.play()
	create_tween().tween_property(_music, "volume_db", 0.0, maxf(fade_in, 0.05) * 3.0)


# ---- the screen ----

func _vp() -> Vector2:
	return get_viewport().get_visible_rect().size


# ---- bars ----

# The look of an item bar: a translucent tint of the accent in a cut-cornered frame; `lit` is
# the focused one (brighter, with a glow).
func _bar_style(lit: bool) -> StyleBox:
	var cut := UI.u * 0.45
	if lit:
		return UI.box(Color(_accent, 0.34), Color(_accent, 0.95), 1.5, cut, 0, Color(_accent, 0.3))
	return UI.box(Color(_accent.darkened(0.78), 0.5), Color(_accent, 0.38), 1.0, cut, 0)


# ---- building ----

func _build_ui() -> void:
	_ui = CanvasLayer.new()
	_ui.name = "UI"
	_ui.layer = 10
	add_child(_ui)
	_edge = ColorRect.new()
	_edge.name = "Edge"
	_edge.set_anchors_preset(Control.PRESET_FULL_RECT)
	_edge.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var shader := Shader.new()
	shader.code = EDGE_SHADER
	var material := ShaderMaterial.new()
	material.shader = shader
	_edge.material = material
	_ui.add_child(_edge)
	# A soft dark pool behind the logo and the bars, shown over the evolving backdrop only:
	# a lit area is far brighter than the menu scene and competes with the title.
	_scrim = ColorRect.new()
	_scrim.name = "Scrim"
	_scrim.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var scrim_shader := Shader.new()
	scrim_shader.code = SCRIM_SHADER
	var scrim_material := ShaderMaterial.new()
	scrim_material.shader = scrim_shader
	_scrim.material = scrim_material
	_ui.add_child(_scrim)
	_column = VBoxContainer.new()
	_column.name = "Column"
	_ui.add_child(_column)
	_build_logo()
	_message = Label.new()
	_message.name = "Message"
	_message.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_message.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_ui.add_child(_message)
	# The start-up scan of the mods folder: a small line and a thin bar above the footer. The menu
	# does not wait for it.
	_mods_status = Label.new()
	_mods_status.name = "ModsStatus"
	_mods_status.visible = false
	_ui.add_child(_mods_status)
	_mods_meter = UI.meter(0.0, UI.CYAN)
	_mods_meter.name = "ModsMeter"
	_mods_meter.visible = false
	_ui.add_child(_mods_meter)
	_footer_left = Label.new()
	_footer_left.name = "FooterLeft"
	_ui.add_child(_footer_left)
	_footer_right = Label.new()
	_footer_right.name = "FooterRight"
	_footer_right.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	_ui.add_child(_footer_right)
	if UI.pad_node() != null:
		UI.pad_node().device_changed.connect(func(_pad: bool) -> void: _update_footer())
	_build_patch_card()
	_build_page_panel()
	_fade = ColorRect.new()
	_fade.name = "Fade"
	_fade.color = Color(0.0, 0.0, 0.0, 1.0)
	_fade.set_anchors_preset(Control.PRESET_FULL_RECT)
	_fade.mouse_filter = Control.MOUSE_FILTER_STOP
	var top := CanvasLayer.new()
	top.layer = 100
	add_child(top)
	top.add_child(_fade)
	_layout()
	if _focus < 0 or _focus >= _items.size() or not _items[_focus]["enabled"]:
		_focus = _first_enabled()
	_apply_focus(false)
	_update_footer()


# The game's logo: the content's texture (aspect kept, linear filtering), else the title as
# text. Never "Cotoroid": that name is the footer's.
func _build_logo() -> void:
	var path := logo_path_override
	if path == "" and _usable and world != null and world.has_method("texture_path"):
		path = String(world.texture_path(String(_assets["logo_texture"])))
	var logo_texture: Texture2D = CACHE_TEXTURES.texture(path, true, true) if path != "" else null
	if logo_texture != null:
		var rect := TextureRect.new()
		rect.texture = logo_texture
		rect.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		rect.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
		rect.texture_filter = CanvasItem.TEXTURE_FILTER_LINEAR_WITH_MIPMAPS
		# The original draws the texture with an alpha test (the threshold the cache recorded
		# from the TPC): faint pixels are cut, not blended, so its drop shadow stays crisp.
		# The cut is softened across a narrow band so the scaled edge stays smooth.
		var cut := -1.0
		if world != null and world.has_method("texture_alpha_test") and logo_path_override == "":
			cut = float(world.texture_alpha_test(String(_assets["logo_texture"])))
		if cut > 0.0:
			var material := ShaderMaterial.new()
			material.shader = ALPHA_CUT_SHADER
			material.set_shader_parameter("threshold", cut)
			rect.material = material
		_logo_foot = _picture_foot(CACHE_TEXTURES.image(path, true), cut if cut > 0.0 else LOGO_ALPHA)
		_logo = rect
	else:
		var text := Label.new()
		text.text = String(_assets["title"]).to_upper()
		text.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
		text.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
		text.vertical_alignment = VERTICAL_ALIGNMENT_BOTTOM
		_logo = text
	_logo.name = "Logo"
	_logo.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_ui.add_child(_logo)


# The lowest row of `image` with a pixel the logo shows (alpha over `cut`), as a share of its
# height; the default for a picture that cannot be read.
func _picture_foot(image: Image, cut: float) -> float:
	if image == null or image.is_empty():
		return _logo_foot
	var small := image.duplicate() as Image
	small.resize(mini(small.get_width(), 128), mini(small.get_height(), 256), Image.INTERPOLATE_BILINEAR)
	for y in range(small.get_height() - 1, -1, -1):
		for x in small.get_width():
			if small.get_pixel(x, y).a > cut:
				return float(y + 1) / small.get_height()
	return _logo_foot


# Sizes and positions follow the window's height, so the menu scales with the display. The
# logo and the bars stack in one column right of centre (the original's composition: the
# figure left, the title and the bars right), or mirrored left of centre for a vista whose
# shot asks for it. The column's edges are title_shots.gd `menu_column`'s, which the vista's
# camera frames around.
func _layout() -> void:
	var vp := _vp()
	UI.u = UI.current_unit(get_viewport())
	var edges := TITLE_SHOTS.menu_column(vp, _menu_left)
	_stack_width = edges.y - edges.x
	var centre := (edges.x + edges.y) * 0.5
	var left := edges.x
	if backdrop != null:
		backdrop.set_free_area(TITLE_SHOTS.free_area(vp, _menu_left))
	var logo_size := minf(vp.y * 0.48, _stack_width * 0.8)
	_logo.position = Vector2(centre - logo_size * 0.5, vp.y * 0.05)
	_logo.size = Vector2(logo_size, logo_size)
	if _logo is Label:
		UI.as_role(_logo as Label, String(_assets["title"]), "title", _highlight, true)
		_logo.size = Vector2(_stack_width, logo_size * 0.7)
		_logo.position.x = left
	_column.position = Vector2(left, _column_top(logo_size))
	# The scrim covers the column's height and spills past its sides; the shader fades it out.
	_scrim.visible = backdrop_kind() == BACKDROP.KIND_VISTA
	# The soft 4:3 edge belongs to the menu scene; a vista fills the window.
	_edge.visible = backdrop_kind() != BACKDROP.KIND_VISTA
	_scrim.position = Vector2(left - _stack_width * 0.35, 0.0)
	_scrim.size = Vector2(_stack_width * 1.7, vp.y)
	(_edge.material as ShaderMaterial).set_shader_parameter("half_width", vp.y * 0.6)
	(_edge.material as ShaderMaterial).set_shader_parameter("fade", vp.y * 0.2)
	_column.custom_minimum_size = Vector2(_stack_width, 0.0)
	_column.add_theme_constant_override("separation", 0)
	_row_scale = 1.0
	_build_column()
	var line := UI.u * 0.85
	# With many items, or at a large unit, the stack would run past the window's foot: the bars
	# close up first, then the logo gives way, never the items.
	var foot := vp.y * 0.93 - line * 2.4
	var col_h := _column.get_combined_minimum_size().y
	var bars := _items.size() * UI.u * (ROW_HEIGHT + ROW_GAP)
	var over := _column_top(logo_size) + col_h - foot
	if over > 0.0:
		_row_scale = clampf(1.0 - over / bars, MIN_ROW_SCALE, 1.0)
		_build_column()
		col_h = _column.get_combined_minimum_size().y
	var max_logo := (foot - col_h - _column_top(0.0)) / _logo_foot
	if logo_size > max_logo:
		logo_size = maxf(max_logo, vp.y * 0.1)
		_logo.position = Vector2(centre - logo_size * 0.5, vp.y * 0.05)
		_logo.size = Vector2(logo_size, logo_size)
		if _logo is Label:
			_logo.size = Vector2(_stack_width, logo_size * 0.7)
			_logo.position.x = left
		_column.position = Vector2(left, _column_top(logo_size))
	# Under the items when there are many (the Mods item made seven), else at a fixed height.
	_message.position = Vector2(left, maxf(vp.y * 0.8, _column.position.y + _column.get_combined_minimum_size().y + UI.u * 0.5))
	_message.custom_minimum_size = Vector2(_stack_width, 0.0)
	_message.size = Vector2(_stack_width, line * 2.0)
	UI.as_role(_message, _message.text, "small", UI.ERROR, true)
	_mods_status.position = Vector2(left, vp.y - vp.y * 0.045 - line * 3.0)
	_mods_status.custom_minimum_size = Vector2(_stack_width, 0.0)
	_mods_status.size = Vector2(_stack_width, line)
	UI.as_role(_mods_status, _mods_status.text, "small", UI.CYAN, false)
	_mods_meter.custom_minimum_size = Vector2(_stack_width * 0.7, UI.u * 0.18)
	_mods_meter.size = Vector2(_stack_width * 0.7, UI.u * 0.18)
	_mods_meter.position = Vector2(left, vp.y - vp.y * 0.045 - line * 1.8)
	_footer_left.position = Vector2(vp.x * 0.025, vp.y - vp.y * 0.045)
	UI.as_role(_footer_left, _footer_left.text, "small")
	_footer_right.position = Vector2(vp.x * 0.5, vp.y - vp.y * 0.045)
	_footer_right.size = Vector2(vp.x * 0.475, vp.y * 0.04)
	UI.as_role(_footer_right, _footer_right.text, "small")
	_refresh_message()


# Where the items start under a logo of `logo_size`: below its picture, with a little air.
func _column_top(logo_size: float) -> float:
	return _vp().y * 0.05 + logo_size * _logo_foot + UI.u * 0.6


func _on_resized() -> void:
	if _column != null:
		_layout()
		_build_patch_card()
		_apply_focus(false)


func _begin_fade() -> void:
	_fade_done = false
	if fade_in <= 0.0:
		_fade.color.a = 0.0
		_fade.mouse_filter = Control.MOUSE_FILTER_IGNORE
		_fade_done = true
		return
	var tween := create_tween()
	tween.tween_property(_fade, "color:a", 0.0, fade_in)
	tween.tween_callback(func() -> void:
		_fade.mouse_filter = Control.MOUSE_FILTER_IGNORE
		_fade_done = true)


# Input is taken once the fade has ended and the keys that confirmed things on the way here are
# up: a held Enter must not press an item (the "key-up has been seen" rule).
func _process(_delta: float) -> void:
	if _shot_path != "":
		_shot_frames -= 1
		if _shot_frames <= 0:
			var image := get_viewport().get_texture().get_image()
			print("title screenshot: %s err=%d size=%s" % [_shot_path, image.save_png(_shot_path), image.get_size()])
			_shot_path = ""
			get_tree().quit()
	_poll_mods_startup()
	# Once the game scene is in, its power families (a start waits for none of them).
	if change_scene and ResourceLoader.load_threaded_get_status(LAUNCH.MODULE_SCENE) == ResourceLoader.THREAD_LOAD_LOADED:
		POWER_REGISTRY.prepare_step()
	if _armed or not _fade_done:
		return
	if Input.is_key_pressed(KEY_ENTER) or Input.is_key_pressed(KEY_KP_ENTER) \
			or Input.is_key_pressed(KEY_SPACE) or Input.is_key_pressed(KEY_ESCAPE) \
			or Input.is_mouse_button_pressed(MOUSE_BUTTON_LEFT):
		return
	_armed = true
	_open_pending_choice()


# (ADR-0031 amendment 26) A load the module scene could not restore exactly because the save's
# content differs came back with the choice to make: the modal asks it here, once the title takes
# input.
func _open_pending_choice() -> void:
	if _pending_choice.is_empty():
		return
	var choice := _pending_choice
	_pending_choice = {}
	var file := String(choice["file"])
	SAVE_FORWARD.open_for(self, choice["check"], func(mode: String) -> void: _start("load", file, {}, mode), world)


func is_armed() -> bool:
	return _armed


# ---- the column ----

func _build_column() -> void:
	UI.clear(_column)
	for i in _items.size():
		_column.add_child(_make_row(i))


# One item: a translucent bar with its label in tracked capitals; focus lights the bar (a
# second, brighter bar with a glow fades in) and nudges the row. A subtitle (the save of
# Continue) sits under the bar.
func _make_row(i: int) -> Control:
	var item: Dictionary = _items[i]
	var height := UI.u * ROW_HEIGHT * _row_scale
	var gap := UI.u * ROW_GAP * _row_scale
	var sub_height := UI.u * 1.6 if String(item["sub"]) != "" else 0.0
	var nudge := UI.u * 0.5
	var row := Control.new()
	row.name = "Row_%s" % item["id"]
	row.custom_minimum_size = Vector2(_stack_width, height + sub_height + gap)
	var content := Control.new()
	content.name = "Content"
	content.mouse_filter = Control.MOUSE_FILTER_IGNORE
	content.position = Vector2.ZERO
	content.size = Vector2(_stack_width - nudge, height + sub_height)
	row.add_child(content)
	var bar := Panel.new()
	bar.name = "Bar"
	bar.add_theme_stylebox_override("panel", _bar_style(false))
	bar.size = Vector2(_stack_width - nudge, height)
	bar.mouse_filter = Control.MOUSE_FILTER_IGNORE
	content.add_child(bar)
	var lit := Panel.new()
	lit.name = "Lit"
	lit.add_theme_stylebox_override("panel", _bar_style(true))
	lit.size = bar.size
	lit.mouse_filter = Control.MOUSE_FILTER_IGNORE
	lit.modulate.a = 0.0
	content.add_child(lit)
	var title := Label.new()
	title.name = "Title"
	title.size = bar.size
	title.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	title.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	UI.as_role(title, String(item["label"]).to_upper(), "name", _text)
	title.mouse_filter = Control.MOUSE_FILTER_IGNORE
	content.add_child(title)
	if sub_height > 0.0:
		var sub := Label.new()
		sub.name = "Sub"
		sub.position = Vector2(0.0, height + UI.u * 0.2)
		sub.size = Vector2(bar.size.x, sub_height)
		sub.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
		sub.clip_text = true
		UI.as_role(sub, String(item["sub"]), "small", _text)
		sub.mouse_filter = Control.MOUSE_FILTER_IGNORE
		content.add_child(sub)
	# An invisible button on top takes the mouse (hover moves the focus, a click selects).
	var button := Button.new()
	button.name = "Button"
	button.flat = true
	button.focus_mode = Control.FOCUS_NONE
	button.position = Vector2.ZERO
	button.size = Vector2(_stack_width, height + sub_height)
	for state in ["normal", "hover", "pressed", "hover_pressed", "focus", "disabled"]:
		button.add_theme_stylebox_override(state, StyleBoxEmpty.new())
	button.mouse_entered.connect(_on_hover.bind(i))
	button.pressed.connect(_on_pressed.bind(i))
	row.add_child(button)
	return row


func _row(i: int) -> Control:
	return _column.get_child(i) as Control


# Colours, lit bar and nudge of every item for the current focus (animated when `animate`).
func _apply_focus(animate: bool) -> void:
	var nudge := UI.u * 0.5
	var on_card := card_focused()
	for i in _items.size():
		var row := _row(i)
		var content := row.get_node("Content") as Control
		var focused := i == _focus and _page == "" and not on_card
		var item: Dictionary = _items[i]
		var colour := _highlight if focused else (_text if item["enabled"] else Color(_text, 0.32))
		(content.get_node("Title") as Label).add_theme_color_override("font_color", colour)
		var sub := content.get_node_or_null("Sub") as Label
		if sub != null:
			sub.add_theme_color_override("font_color", Color(colour, 0.7 if item["enabled"] else 0.35))
		var bar := content.get_node("Bar") as Panel
		bar.modulate.a = 1.0 if item["enabled"] else 0.45
		var lit := content.get_node("Lit") as Panel
		var x := nudge if focused else 0.0
		var alpha := 1.0 if focused else 0.0
		if animate:
			var tween := create_tween().set_parallel(true)
			tween.tween_property(content, "position:x", x, SLIDE)
			tween.tween_property(lit, "modulate:a", alpha, SLIDE)
		else:
			content.position.x = x
			lit.modulate.a = alpha
	_update_footer()


func _first_enabled() -> int:
	for i in _items.size():
		if _items[i]["enabled"]:
			return i
	return 0


func _move_focus(step: int) -> void:
	if _items.is_empty():
		return
	var i := _focus
	for n in _items.size():
		i = posmod(i + step, _items.size())
		if _items[i]["enabled"]:
			_set_focus(i)
			return


func _set_focus(i: int) -> void:
	if card_focused():
		get_viewport().gui_release_focus()
	if i == _focus or i < 0 or i >= _items.size() or not _items[i]["enabled"]:
		return
	_focus = i
	_apply_focus(true)
	_play_ui(SOUND_HOVER)


func _on_hover(i: int) -> void:
	if _armed and _page == "" and not _busy and creator == null:
		_set_focus(i)


func _on_pressed(i: int) -> void:
	if _armed and _page == "" and not _busy and creator == null and _items[i]["enabled"]:
		_focus = i
		_apply_focus(false)
		_activate(String(_items[i]["id"]))


func _refresh_message() -> void:
	var lines: Array = []
	if _notice != "":
		lines.append(_notice)
	if _problem != "" and not game_data_unbuilt():
		lines.append("%s Run 'cotoroid-cli doctor' to see what is missing." % _problem)
	var mods_line := _mods_note()
	if mods_line != "":
		lines.append(mods_line)
	_message.text = "\n".join(lines)
	_message.add_theme_color_override("font_color", UI.ERROR)


func _version() -> String:
	var v := String(ProjectSettings.get_setting("application/config/version", ""))
	return v if v != "" else FALLBACK_VERSION


func _update_footer() -> void:
	if _footer_left == null:
		return
	_footer_left.text = "Cotoroid %s  |  %s" % [_version(), _profile_id if _profile_id != "" else "no profile"]
	if _update_problem != "":
		_footer_left.text += "  |  update check failed"
	var hints := ["%s  Move" % KEYMAP.nav_hint(&"ui_updown")]
	if _page == "":
		if not _card_buttons.is_empty():
			hints.append("%s  %s" % [KEYMAP.nav_hint(&"ui_leftright"), "Menu" if card_focused() else "Notice"])
		if card_focused():
			hints.append("%s  Select" % KEYMAP.nav_hint(&"ui_accept"))
		elif _focus >= 0 and _focus < _items.size() and _items[_focus]["enabled"]:
			hints.append("%s  %s" % [KEYMAP.nav_hint(&"ui_accept"), _items[_focus]["label"]])
	else:
		hints.append("%s  Select" % KEYMAP.nav_hint(&"ui_accept"))
		hints.append("%s  Back" % KEYMAP.hint(KEYMAP.CLOSE_PANEL))
	_footer_right.text = "    ".join(hints)


# ---- activating an item ----

## What an item does (the buttons, Enter and the smoke all come here).
func activate(id: String) -> void:
	if _busy or not _armed:
		return
	_play_ui(SOUND_SELECT)
	match id:
		"continue":
			if not _newest.is_empty():
				_load_checked(String(_newest["file"]))
		"new":
			if creation_available():
				open_creation()
			else:
				_start("new", "")
		"load":
			open_page("load")
		"settings":
			open_page("settings")
		"mods":
			open_page("mods")
		"patch":
			open_page("patch")
		"movies":
			open_page("movies")
		"switch_game":
			_switch_game()
		"add_k2":
			add_k2()
		"quit":
			quit_requested.emit()
			if change_scene:
				get_tree().quit()


func _activate(id: String) -> void:
	activate(id)


# Starts a game: the request for module.gd, then the scene and the music fade out and the
# scene changes. A failed start comes back here with the core's message.
func _start(kind: String, file: String, player := {}, mode := "") -> void:
	var module := ""
	if kind == "new":
		module = _new_game_module()
		if module == "":
			_notice = "This profile names no module to start in."
			_refresh_message()
			return
		LAUNCH.request_new(_profile_id, module, player)
	else:
		LAUNCH.request_load(_profile_id, file, mode)
		# The restore starts now, while the menu fades and the scene changes; the game scene's world goes
		# on with it (module.gd). Only where that scene restores on a worker (threaded_load.gd).
		if change_scene and THREADED_LOAD.usable(world) and world.has_method("load_saved_ahead"):
			world.load_saved_ahead(_profile_id, file, mode)
	_busy = true
	started.emit(kind)
	_preload_module_scene()
	var tween := create_tween().set_parallel(true)
	_fade.mouse_filter = Control.MOUSE_FILTER_STOP
	tween.tween_property(_fade, "color:a", 1.0, FADE_OUT)
	if _music != null:
		tween.tween_property(_music, "volume_db", -60.0, FADE_OUT)
	tween.chain().tween_callback(_go)


# The module scene and its scripts load on a worker while the menu is up (loaded at the scene change
# they froze the screen for about a second). Asked again by a start, which is harmless.
func _preload_module_scene() -> void:
	if change_scene:
		ResourceLoader.load_threaded_request(LAUNCH.MODULE_SCENE)


func _go() -> void:
	if change_scene:
		# A start within a second or so of the menu: frames go on until the worker is done.
		while ResourceLoader.load_threaded_get_status(LAUNCH.MODULE_SCENE) == ResourceLoader.THREAD_LOAD_IN_PROGRESS:
			await get_tree().process_frame
		_to_game = true
		var scene := ResourceLoader.load_threaded_get(LAUNCH.MODULE_SCENE) as PackedScene
		if scene != null:
			get_tree().change_scene_to_packed(scene)
		else:
			get_tree().change_scene_to_file(LAUNCH.MODULE_SCENE)


# ---- movies ----

# Whether the start-up movies play now (the policy is movies_seen.gd `startup_due`).
func _startup_due() -> bool:
	if not _usable:
		return false
	MOVIES_SEEN.ensure()
	return MOVIES_SEEN.startup_due(String(SETTINGS.get_value(SETTINGS.STARTUP_MOVIES)), MOVIES_SEEN.startup_seen,
		MOVIES_SEEN.startup_run, DisplayServer.get_name() == "headless", startup_movies_force)


# Plays the start-up movies, each skippable. The "first launch" flag is set once one has shown.
func _play_startup() -> void:
	MOVIES_SEEN.startup_run = true
	var screen := _movies()
	var list := startup_list_override if not startup_list_override.is_empty() else PackedStringArray(_assets["startup_movies"])
	screen.play(list, true)
	if screen.is_playing():
		await screen.finished
	if screen.shown > 0:
		MOVIES_SEEN.mark_startup_seen()


# The movie layer; it stays for the life of the scene so that it can swallow the key-up of a skip.
func _movies() -> CanvasLayer:
	if _movie_screen == null:
		_movie_screen = MOVIE_SCREEN.new()
		_movie_screen.config_file = config_path
		_movie_screen.profile = profile
		_movie_screen.started.connect(_on_movie_started)
		_movie_screen.finished.connect(_on_movie_finished)
		add_child(_movie_screen)
	return _movie_screen


func _on_movie_started() -> void:
	if _music != null:
		_music.stream_paused = true


func _on_movie_finished() -> void:
	if _music != null:
		_music.stream_paused = false
	if _page == "movies" and _movie_buttons.has(_movie_return):
		Callable(UI, "focus").bind(_movie_buttons[_movie_return]).call_deferred()


## Plays one movie from the Movies page (skippable); the page is shown again after it.
func play_movie(resref: String) -> void:
	if _busy or not _armed or (_movie_screen != null and _movie_screen.is_playing()):
		return
	_movie_return = resref
	_movies().play(PackedStringArray([resref]), true)


## The movie layer, for the smokes (null until a movie was played).
func movie_layer() -> CanvasLayer:
	return _movie_screen


# ---- the character creator ----

## Whether New Game can open the creator: a usable profile, a start module, and a world that
## answers the creation query.
func creation_available() -> bool:
	if not _usable or world == null or not world.has_method("creation_view") or _new_game_module() == "":
		return false
	return bool(world.creation_view({}).get("ok", false))


## Opens the character creator over the menu (New Game); `section` opens its editor there.
## The menu music carries on; the backdrop stays behind the creator's own stage.
func open_creation(section := "") -> void:
	if creator != null or _busy:
		return
	if not creation_available():
		_notice = "Character creation is not available with this install."
		_refresh_message()
		return
	creator = CREATION_SCENE.instantiate()
	creator.host(world, Callable(self, "_play_ui"), _profile_id, _new_game_module())
	if creation_seed_override >= 0:
		creator.creation_seed = creation_seed_override
	creator.closed.connect(_on_creation_closed)
	creator.play_requested.connect(_on_creation_play)
	add_child(creator)
	if section != "":
		creator.open_section(section)
	_ui.visible = false


func _on_creation_closed() -> void:
	if creator != null:
		remove_child(creator)
		creator.queue_free()
	creator = null
	_ui.visible = true
	_apply_focus(false)


# The creator's Play: the title's own start, with the player the creator made.
func _on_creation_play(player: Dictionary) -> void:
	_start("new", "", player)


# ---- pages ----

# The pages of the Settings workspace, as the page list needs them.
func _settings_pages() -> Dictionary:
	return {
		"general": open_page.bind("settings"), "graphics": open_page.bind("graphics"),
		"audio": open_page.bind("audio"), "combat": open_page.bind("combat"),
		"controls": open_page.bind("controls"), "gamefiles": open_page.bind("gamefiles"),
	}


# Load is a modal over the menu's picture (a dimmed backdrop and one framed panel, as the pause
# menu's); Settings and its pages are a workspace (the kit's grid backdrop, the pages down the left).
func _build_page_panel() -> void:
	var made: Array = UI.modal(1.0)
	_modal_root = made[0]
	_modal_body = made[1]
	_modal_root.name = "Page"
	_modal_root.visible = false
	UI.min_size(_modal_body.get_parent(), MODAL_WIDTH)
	_ui.add_child(_modal_root)
	_work = UI.workspace("Settings", close_pages)
	_work["root"].name = "Workspace"
	_work["root"].visible = false
	_ui.add_child(_work["root"])
	UI.key_hints(_work["hints"], [[KEYMAP.label(KEYMAP.CLOSE_PANEL), "Back"]])
	_page_body = _modal_body


func page() -> String:
	return _page


## Opens a sub-page: "load", "settings", "graphics", "audio", "combat" or "controls".
func open_page(name: String) -> void:
	var was_main := _page == ""
	if name == "load" and not _load_keep:
		_load_view = SAVE_LOAD.start_view(_rows)
	_page = name
	_controls = null
	_page_list = null
	_graphics_refresh = Callable()
	_drop_mods_page()
	_work["title"].text = "MODS" if name == "mods" else "SETTINGS"
	UI.clear(_modal_body)
	UI.clear(_work["body"])
	var in_workspace := WORKSPACE_PAGES.has(name)
	_page_body = _work["body"] if in_workspace else _modal_body
	match name:
		"load":
			_fill_load()
		"movies":
			_fill_movies()
		"settings":
			_fill_settings()
		"graphics":
			_fill_graphics()
		"audio":
			_fill_audio()
		"combat":
			_fill_combat()
		"controls":
			_fill_controls()
		"mods":
			_fill_mods()
		"gamefiles":
			_fill_game_files()
		"patch":
			_fill_patch()
	if in_workspace:
		_page_message = _work["message"]
		_page_message.text = ""
	else:
		_page_message = UI.text("", "small", UI.OK, true)
		UI.min_size(_page_message, 10.0)
		_page_message.visible = false
		_page_body.add_child(_page_message)
	_column.visible = false
	if _card != null:
		_card.visible = false
	if _update_card != null:
		_update_card.visible = false
	_logo.visible = false
	_message.visible = false
	_modal_root.visible = not in_workspace
	_work["root"].visible = in_workspace
	if was_main:
		var shown: Control = _work["root"] if in_workspace else _modal_root
		shown.modulate.a = 0.0
		create_tween().tween_property(shown, "modulate:a", 1.0, SLIDE)
	_apply_focus(false)
	if name != "load":
		_focus_page.call_deferred()


# A page that did not take the focus itself (the settings pages, the mods and game-files pages, the
# movies) gets it on its first control, so the pad and the keyboard can move at once. A text field is
# not first: the pad keyboard would open over the page.
func _focus_page() -> void:
	if _page == "" or _page == "load":
		return
	var root: Control = _work["root"] if WORKSPACE_PAGES.has(_page) else _modal_root
	var holder := get_viewport().gui_get_focus_owner()
	if holder != null and root.is_ancestor_of(holder):
		return
	var first := _first_focusable(root)
	if first != null:
		first.grab_focus()


func _first_focusable(node: Node) -> Control:
	for child in node.get_children():
		if child is Control:
			var c := child as Control
			if c.visible and c.focus_mode == Control.FOCUS_ALL and not (c is LineEdit) and not (c is BaseButton and (c as BaseButton).disabled):
				return c
		var found := _first_focusable(child)
		if found != null:
			return found
	return null


## Back to the first page; the item that opened the page keeps the focus.
func close_pages() -> void:
	# An apply in progress keeps the Mods page open (Cancel stops it).
	if mods_page != null and is_instance_valid(mods_page) and mods_page.is_busy():
		return
	# So does a download or a build on the page about a patch.
	if _page == "patch" and patch_page != null and is_instance_valid(patch_page) and patch_page.is_busy():
		return
	_drop_mods_page()
	_page = ""
	_controls = null
	_modal_root.visible = false
	_work["root"].visible = false
	_column.visible = true
	get_viewport().gui_release_focus()
	_build_patch_card()
	_logo.visible = true
	_message.visible = true
	# The evolving setting may have changed on the Settings page; the column may change side.
	if _backdrop_dirty:
		_choose_backdrop()
		_layout()
	_apply_focus(false)


func _fill_load() -> void:
	UI.min_size(_modal_body.get_parent(), MODAL_WIDTH)
	_page_body.add_child(UI.text("Load", "title"))
	_page_body.add_child(UI.rule())
	var in_run: bool = _load_view["in"]
	var shown: Array = SAVE_LOAD.view_rows(_rows, _load_view)
	var words := "Newest first. A save this build cannot load is dimmed, with the reason."
	if not in_run:
		words = "Your runs, newest first. Choose one to see its saves."
	elif _load_view["up"]:
		words = "%s. %s" % [SAVE_LOAD.run_heading(str(_load_view["run"])), words]
	var note := UI.text(words, "small", Color(0, 0, 0, 0), true)
	UI.min_size(note, 10.0)
	_page_body.add_child(note)
	var scroll := ScrollContainer.new()
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	scroll.follow_focus = true
	UI.min_size(scroll, 0.0, LIST_HEIGHT)
	_page_list = VBoxContainer.new()
	_page_list.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.gap(_page_list, 0.25)
	scroll.add_child(_page_list)
	_page_body.add_child(scroll)
	# Back steps from a run's saves to the run list, and from there leaves the page (`_back`).
	var back := UI.button("Back", _back)
	back.name = "back"
	back.alignment = HORIZONTAL_ALIGNMENT_CENTER
	_page_body.add_child(back)
	var search: LineEdit = null
	if in_run:
		SAVE_LOAD.fill_list(_page_list, shown, _on_pick, "", false, _manager())
		search = SAVE_LOAD.search_box(_page_list, shown, _on_pick, _back, Callable(), _manager())
	else:
		SAVE_LOAD.fill_runs(_page_list, SAVE_LOAD.runs(_rows), _on_pick_run, _run_manager())
	# The search box, so the player can just type; with no saves, Back.
	# A pad starts on the first row (the search box would open the pad keyboard at once).
	var start: Control = search if search != null and not PadInput.is_pad() else back
	if PadInput.is_pad() or not in_run:
		for row_button in _page_list.get_children():
			if row_button is Button and not (row_button as Button).disabled:
				start = row_button
				break
	Callable(UI, "focus").bind(start).call_deferred()


# The Load page's Rename and Delete (save_manage.gd); none when the world cannot do it.
func _manager() -> Callable:
	return _on_manage if SAVE_MANAGE.available(world) else Callable()


# The run list's Rename and Delete: only when the world can do them to runs too.
func _run_manager() -> Callable:
	return _on_manage if SAVE_MANAGE.available_runs(world) else Callable()


func _on_manage(action: String, row: Dictionary) -> void:
	if _busy or not _armed:
		return
	SAVE_MANAGE.open(self, world, _profile_id, action, row, _after_manage)


# A save was deleted or renamed: the saves are read again, the items follow (Continue may name
# another save or go; Load greys when none is left), and the Load page is built again.
func _after_manage(message: String) -> void:
	_reload_saves()
	_build_column()
	_focus = 0
	for i in _items.size():
		if _items[i]["id"] == "load":
			_focus = i
	# The page stays on its level unless a run ran out of saves (or only one is left).
	_load_view = SAVE_LOAD.settle_view(_load_view, _rows)
	_load_keep = true
	open_page("load")
	_load_keep = false
	if _page_message != null:
		_page_message.text = message
		_page_message.visible = true


# A run was picked on the Load page: its saves are shown, and Back returns to the run list.
func _on_pick_run(run: String) -> void:
	if _busy or not _armed:
		return
	_load_view = {"in": true, "run": run, "up": true}
	_load_keep = true
	open_page("load")
	_load_keep = false


# A save was picked on the Load page: a failed start returns here with the core's message.
func _on_pick(file: String) -> void:
	if _busy or not _armed:
		return
	_play_ui(SOUND_SELECT)
	_load_checked(file)


# A save made with other content asks first (save_forward.gd, ADR-0031 amendment 26): bring it
# forward, load it on its own content, or cancel. One that fits loads at once.
func _load_checked(file: String) -> void:
	SAVE_FORWARD.check_then(self, world, _profile_id, file, func(mode: String) -> void: _start("load", file, {}, mode))


# The Movies page: the movies seen so far, sorted, one button each (the resref until the original's name is known
# for it); an empty list says so.
func _fill_movies() -> void:
	UI.min_size(_modal_body.get_parent(), MODAL_WIDTH)
	_page_body.add_child(UI.text("Movies", "title"))
	_page_body.add_child(UI.rule())
	var note := UI.text("The movies you have seen. Choose one to play it; a key or a click skips it.", "small", Color(0, 0, 0, 0), true)
	UI.min_size(note, 10.0)
	_page_body.add_child(note)
	var scroll := ScrollContainer.new()
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	scroll.follow_focus = true
	UI.min_size(scroll, 0.0, LIST_HEIGHT)
	_page_list = VBoxContainer.new()
	_page_list.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.gap(_page_list, 0.25)
	scroll.add_child(_page_list)
	_page_body.add_child(scroll)
	var back := UI.button("Back", close_pages)
	back.name = "back"
	back.alignment = HORIZONTAL_ALIGNMENT_CENTER
	_page_body.add_child(back)
	_movie_buttons = {}
	var first: Control = null
	var seen := MOVIES_SEEN.list()
	if seen.is_empty():
		_page_list.add_child(UI.empty("No movies seen yet."))
	for resref in seen:
		var button := UI.button(resref, play_movie.bind(resref))
		button.name = "movie_%s" % resref
		_page_list.add_child(button)
		_movie_buttons[resref] = button
		if first == null:
			first = button
	Callable(UI, "focus").bind(first if first != null else back).call_deferred()


func _fill_settings() -> void:
	var first := SETTINGS_SCREEN.fill(
		_page_body, SETTINGS.table(), Callable(SETTINGS, "get_value"), _on_setting_changed,
		open_page.bind("controls"), close_pages, open_page.bind("graphics"), open_page.bind("audio"), open_page.bind("combat"),
		open_page.bind("gamefiles")
	)
	Callable(UI, "focus").bind(first).call_deferred()


func _fill_combat() -> void:
	var first: Control = SETTINGS_SCREEN.fill_combat(
		_page_body, SETTINGS.table(), Callable(SETTINGS, "get_value"), _on_setting_changed, open_page.bind("settings"), _settings_pages()
	)
	Callable(UI, "focus").bind(first).call_deferred()


func _fill_graphics() -> void:
	var made: Dictionary = SETTINGS_SCREEN.fill_graphics(
		_page_body, SETTINGS.table(), Callable(SETTINGS, "get_value"), _on_setting_changed, open_page.bind("settings"), _settings_pages()
	)
	_graphics_refresh = made["refresh"]
	Callable(UI, "focus").bind(made["first"]).call_deferred()


func _fill_audio() -> void:
	var first: Control = SETTINGS_SCREEN.fill_audio(
		_page_body, SETTINGS.table(), Callable(SETTINGS, "get_value"), _on_setting_changed, open_page.bind("settings"), _settings_pages()
	)
	Callable(UI, "focus").bind(first).call_deferred()


# The Game files page (game_files_page.gd), in the workspace. Without the adapter it says so.
func _fill_game_files() -> void:
	if not ClassDB.class_exists("CotoroidSetup"):
		_page_body.add_child(UI.text("This build of the extension cannot describe the game files.", "body", UI.WARN, true))
		return
	_game_files = GAME_FILES_PAGE.new()
	_game_files.add_k2 = add_k2
	_game_files.k2_changed = _on_k2_changed
	# A setup of its own, so the page shows what is stored now, on the file this scene reads.
	var files: Object = setup_override if setup_override != null else GAME_ASSETS.new_setup(config_path)
	var first: Control = _game_files.build(_page_body, files, open_page.bind("settings"), _settings_pages())
	Callable(UI, "focus").bind(first).call_deferred()


func _fill_controls() -> void:
	_controls = CONTROLS_PAGE.new()
	var first: Control = _controls.build(_page_body, open_page.bind("settings"), _settings_pages())
	Callable(UI, "focus").bind(first).call_deferred()


# A setting changed on a Settings page: write the file, put it to work (no world is needed;
# the rows for the core are applied when the module scene creates its world).
func _on_setting_changed(key: String, value: Variant) -> void:
	var problem: String = SETTINGS.set_value(key, value)
	SETTINGS.apply(null)
	if key == SETTINGS.EVOLVING_MENU:
		_backdrop_dirty = true
	if key == SETTINGS.USE_MODS:
		_after_mods_change()
	if _graphics_refresh.is_valid():
		_graphics_refresh.call()
	if _page_message != null:
		_page_message.text = problem if problem != "" else "Saved."
		_page_message.add_theme_color_override("font_color", UI.ERROR if problem != "" else UI.OK)


# ---- mods ----

# Creates the mod manager for a real launch (or takes the smokes' stand-in), decides the content
# profile (the applied mod set when "Play with mods" is on and its assets are built) and starts the
# rescan of the mods folder in the background (the menu does not wait for it: a status line shows its count).
func _mods_setup() -> void:
	mods = mods_override
	if mods == null and use_cmdline and ClassDB.class_exists("CotoroidMods"):
		mods = ClassDB.instantiate("CotoroidMods")
	if mods == null:
		return
	mods.config_file = config_path
	_profile_explicit = profile != ""
	_base_profile = profile
	profile = _wanted_profile()
	_mods_startup = bool(mods.start_refresh())


# The profile to open: the one given or configured, or the game's modded profile when the switch is on and a set is
# applied with its assets built.
func _wanted_profile() -> String:
	if _profile_explicit or mods == null or not bool(SETTINGS.get_value(SETTINGS.USE_MODS)):
		return _base_profile
	var ready: Dictionary = mods.modded_ready()
	return String(ready.get("profile", "k1-modded")) if bool(ready.get("ready", false)) else _base_profile


# True while the start-up rescan runs (the menu is already usable); shows its count on the status
# line and takes its model when it ends. Until then the Mods item says it is checking: the scan
# decides only whether the applied set is stale, which neither New Game nor Load depends on.
func _poll_mods_startup() -> bool:
	if not _mods_startup:
		return false
	var p: Dictionary = mods.poll()
	if String(p["state"]) == "running":
		_show_mods_scan(p)
		return true
	_mods_startup = false
	_show_mods_scan({})
	if String(p["state"]) == "done" and p["result"] is Dictionary:
		_mods_model = p["result"]
	_after_mods_change()
	return false


func _show_mods_scan(p: Dictionary) -> void:
	if _mods_status == null:
		return
	if p.is_empty():
		_mods_status_text = ""
	else:
		var total := int(p.get("total", 0))
		_mods_status_text = "Checking mods... (%d of %d)" % [int(p.get("index", 0)), total] if total > 0 else "Checking mods..."
		var fraction := float(p.get("fraction", -1.0))
		UI.set_meter(_mods_meter, maxf(fraction, 0.0))
	_mods_status.text = _mods_status_text
	var show := _mods_status_text != "" and _page == ""
	_mods_status.visible = show
	_mods_meter.visible = show


func _mods_sub() -> String:
	if _mods_startup:
		return "Checking"
	return "Apply needed" if bool(_mods_model.get("stale", false)) else ""


## True while the start-up scan of the mods folder still runs (the smokes watch it).
func mods_scan_running() -> bool:
	return _mods_startup


## The status line of that scan ("" when none is showing).
func mods_status_text() -> String:
	return _mods_status.text if _mods_status != null and _mods_status.visible else ""



# The note about the switch: on, but nothing usable is applied.
func _mods_note() -> String:
	if mods == null or _profile_explicit or not bool(SETTINGS.get_value(SETTINGS.USE_MODS)):
		return ""
	if profile == "k1-modded" or profile == "k2-modded":
		return ""
	return "Play with mods is on, but no mod set is applied with its assets built: using the %s content." % (_profile_id if _profile_id != "" else "configured")


# The mods, the switch or the applied set changed: reopen the profile if it should be another one,
# and bring the items, the notes and the footer up to date.
func _after_mods_change() -> void:
	if world == null:
		return
	var wanted := _wanted_profile()
	if wanted != profile:
		profile = wanted
		_probe()
		_backdrop_dirty = true
	else:
		_items = _make_items()
	if _column != null:
		_build_column()
		_build_patch_card()
		_apply_focus(false)
		_refresh_message()
		_update_footer()


func _drop_mods_page() -> void:
	if mods_page != null and is_instance_valid(mods_page):
		mods_page.queue_free()
	mods_page = null
	if _patch_stale:
		_read_patch()


# The Mods page, in the workspace. Without the adapter it says so.
func _fill_mods() -> void:
	if mods == null:
		_page_body.add_child(UI.text("This build of the extension cannot manage mods.", "body", UI.WARN, true))
		return
	mods_page = MODS_PAGE.new()
	_page_body.add_child(mods_page)
	mods_page.state_changed.connect(_on_mods_state_changed)
	mods_page.busy_changed.connect(_on_mods_busy)
	mods_page.play_with_mods_changed.connect(_after_mods_change)
	mods_page.setup(mods, _mods_model, _work["message"])


func _on_mods_state_changed() -> void:
	if mods_page != null:
		_mods_model = mods_page.model
	# A patch may have come into the mod list, or left it.
	_patch_stale = true
	_after_mods_change()


func _on_mods_busy(busy: bool) -> void:
	_mods_busy = busy
	if not busy and _patch_apply:
		_patch_applied()
	_after_mods_change()


# ---- input ----

# Until armed, every key and mouse press is swallowed (it must not reach an item), except while
# the first-run screen is up: that runs before the menu exists and needs them all.
func _input(event: InputEvent) -> void:
	if _first_run_open:
		return
	if _busy or not _armed:
		if event is InputEventKey or event is InputEventMouseButton:
			get_viewport().set_input_as_handled()
		return
	if _controls != null and _controls.handle_input(event):
		get_viewport().set_input_as_handled()
	elif _card_nav(event):
		# Before the buttons see it: they would take the arrows for themselves.
		get_viewport().set_input_as_handled()


func _unhandled_input(event: InputEvent) -> void:
	if _busy or not _armed or creator != null:
		return
	if event is InputEventJoypadButton:
		_pad_nav(event)
		return
	if not (event is InputEventKey):
		return
	var key := event as InputEventKey
	if not key.pressed or key.echo:
		return
	if KEYMAP.matches(key, KEYMAP.CLOSE_PANEL):
		_back()
		get_viewport().set_input_as_handled()
	elif _page == "":
		if key.keycode == KEY_DOWN:
			_move_focus(1)
		elif key.keycode == KEY_UP:
			_move_focus(-1)
		elif key.keycode == KEY_ENTER or key.keycode == KEY_KP_ENTER or key.keycode == KEY_SPACE:
			if _focus >= 0 and _items[_focus]["enabled"]:
				activate(String(_items[_focus]["id"]))
		else:
			return
		get_viewport().set_input_as_handled()


# The pad: D-pad up/down move, A activates, B goes back (the ui_* actions, so the keys work the same).
func _pad_nav(event: InputEvent) -> void:
	if event.is_action_pressed(&"ui_cancel"):
		_back()
	elif _page != "":
		return
	elif event.is_action_pressed(&"ui_down", true):
		_move_focus(1)
	elif event.is_action_pressed(&"ui_up", true):
		_move_focus(-1)
	elif event.is_action_pressed(&"ui_accept"):
		if _focus >= 0 and _items[_focus]["enabled"]:
			activate(String(_items[_focus]["id"]))
	else:
		return
	get_viewport().set_input_as_handled()


# Esc: one page back, and nothing on the first page.
func _back() -> void:
	match _page:
		"":
			return
		"controls":
			if not _controls.cancel():
				open_page("settings")
		"graphics", "audio", "combat":
			open_page("settings")
		"load":
			if _load_view["in"] and _load_view["up"]:
				_load_view = {"in": false, "run": "", "up": false}
				_load_keep = true
				open_page("load")
				_load_keep = false
			else:
				close_pages()
		_:
			close_pages()


# ---- what the smoke looks at ----

func item_ids() -> PackedStringArray:
	var ids := PackedStringArray()
	for item in _items:
		ids.append(item["id"])
	return ids


func focused_id() -> String:
	return String(_items[_focus]["id"]) if _focus >= 0 and _focus < _items.size() else ""


func item_enabled(id: String) -> bool:
	for item in _items:
		if item["id"] == id:
			return item["enabled"]
	return false


func item_sub(id: String) -> String:
	for item in _items:
		if item["id"] == id:
			return String(item["sub"])
	return ""


func problem() -> String:
	return _problem


func message_text() -> String:
	return _message.text if _message != null else ""


func has_logo_texture() -> bool:
	return _logo is TextureRect


func logo_clear() -> bool:
	return _column.position.y >= _logo.position.y + _logo.size.y * _logo_foot


func logo_text() -> String:
	return (_logo as Label).text if _logo is Label else ""


## The save file the Continue item loads ("" without one).
func continue_file() -> String:
	return String(_newest.get("file", ""))
