# SPDX-License-Identifier: GPL-3.0-or-later
#
# Autosave (ADR-0057). Saving is the frontend's (ADR-0031 decision 8), so the policy lives here,
# not in the core. Three things ask for an autosave:
#   - entering an area (`ModuleChanged`; a load sends none, so a load never autosaves), except
#     going into a race track (an area that declares a minigame) or coming back from one: the
#     race is an outing from the area, not travel (amendment 1);
#   - the content's `DoSinglePlayerAutoSave` (`AutoSaveRequested`);
#   - the galaxy map opening, before travel (`GalaxyMapOpened`).
# A request is held until the area has settled: the module is built, the loading screen is gone,
# the arrival hooks have had their ticks, and no conversation, cutscene, movie, minigame, fight or
# other screen is up (the galaxy map itself is allowed for a travel request). Then the adapter's
# `autosave()` writes the next of three rotating files (`autosave 1..3`, oldest replaced). One
# request is kept: a newer one replaces it. The player can turn it off (settings `autosave/enabled`).
extends Node

const SETTINGS := preload("res://scripts/settings.gd")

## Ticks after the request before a save, so the arrival hooks queued for the next tick
## (OnModuleLoad, OnClientEnter, OnEnter) have run.
const SETTLE_TICKS := 2

var world
## The module scene (module.gd), asked whether the area has settled.
var scene

## The pending request: "" for none, else "area", "script" or "travel".
var _pending := ""
## The world tick the request was made at.
var _since := 0
## The current area is a race track (it declares a minigame; adapter `area_is_minigame`).
var _in_race := false
## Area entries not saved because they went into or came back from a race track (for smokes).
var skipped := 0
## Names written, newest last (for smokes and the log).
var written: Array[String] = []


func setup(w, module_scene) -> void:
	world = w
	scene = module_scene
	_in_race = world != null and world.area_is_minigame()
	if world != null and world.has_signal("step_events"):
		world.step_events.connect(_on_step_events, CONNECT_DEFERRED)


## Drops the pending request (a save was loaded: the restored state asked for nothing).
func reset() -> void:
	_pending = ""
	_in_race = world != null and world.area_is_minigame()


## The pending request ("" for none), for smokes.
func pending() -> String:
	return _pending


## Off in a headless run (smokes, tooling) unless `--autosave=1`, so tests never fill the saves
## folder; `--autosave=0` turns it off in a window. The setting decides otherwise.
var _flag := _autosave_flag()


static func _autosave_flag() -> int:
	for arg in OS.get_cmdline_user_args():
		if arg == "--autosave=1":
			return 1
		if arg == "--autosave=0":
			return 0
	return 0 if DisplayServer.get_name() == "headless" else -1


func _enabled() -> bool:
	if _flag >= 0:
		return _flag == 1
	return bool(SETTINGS.get_value(SETTINGS.AUTOSAVE))


func _on_step_events(events_json: String) -> void:
	var parsed: Variant = JSON.parse_string(events_json)
	if not parsed is Array:
		return
	for event in parsed:
		if not event is Dictionary or event.is_empty():
			continue
		var kind: String = event.keys()[0]
		match kind:
			"ModuleChanged":
				_area_entered()
			"AutoSaveRequested":
				_request("script")
			"GalaxyMapOpened":
				_request("travel")


## An area entry asks for a save, unless it goes into a race track or comes back from one (the
## module entered or the one left declares a minigame). Then nothing is saved and a request still
## waiting from before is dropped: it would be written on the way to or from the race.
func _area_entered() -> void:
	var racing: bool = world.area_is_minigame()
	var outing := racing or _in_race
	_in_race = racing
	if outing:
		_pending = ""
		skipped += 1
		print("autosave: none for %s (%s a race)" % [world.module_name(), "going to" if racing else "back from"])
		return
	_request("area")


func _request(reason: String) -> void:
	if not _enabled():
		return
	_pending = reason
	_since = world.tick()


func _process(_delta: float) -> void:
	if _pending.is_empty() or world == null or scene == null:
		return
	if not _enabled():
		_pending = ""
		return
	if _pending == "travel" and not world.galaxy_map_open() and world.tick() - _since >= SETTLE_TICKS:
		# The map closed (no travel, or the travel's own area request follows).
		_pending = ""
		return
	if not _settled():
		return
	var reason := _pending
	_pending = ""
	var name: String = world.autosave()
	if name.is_empty():
		# The adapter logged why (mid-step, minigame, a file error); the next request tries again.
		push_warning("autosave (%s) was not written: %s" % [reason, world.last_error()])
		# The player must know too: a run whose folder is gone (ADR-0067) saves nothing until it is back.
		if scene._combat_hud != null and String(world.last_error()).contains("folder of this run"):
			scene._combat_hud.show_notice("Autosave failed: this run's folder is missing. Try saving to see why.")
		return
	written.append(name)
	print("autosave: %s (%s) at tick %d" % [name, reason, world.tick()])
	if scene._combat_hud != null:
		scene._combat_hud.show_notice("Autosaved")


# Whether the area has settled enough for an autosave.
func _settled() -> bool:
	if not scene.loaded or scene._module_rebuilding or world.module_serial() != scene._module_serial:
		return false
	if world.tick() - _since < SETTLE_TICKS:
		return false
	if _veil_up():
		return false
	if world.dialogue_active() or world.camera_is_content() or world.movie_pending() or world.input_suspended():
		return false
	if world.player_dead() or world.game_ended():
		return false
	if scene._minigame != null and scene._minigame.active():
		return false
	if scene._combat_hud != null and scene._combat_hud.in_combat():
		return false
	if _pending == "travel":
		# The galaxy map is the screen the travel save is made under; nothing else may be up.
		return world.galaxy_map_open() and not scene._menu_open()
	return not scene._screen_over_world()


# Whether a loading screen still covers the world.
func _veil_up() -> bool:
	for veil in get_tree().get_nodes_in_group("loading_veil"):
		if veil.covering():
			return true
	return false
