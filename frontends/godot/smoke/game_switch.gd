# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the game switch and the per-game title assets (ADR-0064 decision 10, K2-1).
# No game files: the Rust test (godot_game_switch_smoke_passes) writes two throw-away config
# files, one whose active profile is KotOR I's and one KotOR II's, with KotOR II switched on.
# The setup object is a stand-in (the real one is tested in Rust: setup_ctl/games.rs); the world
# is the real CotoroidWorld reading the config, so the game id comes from the core.
# One `game_switch: name=value` line per observation.
#   godot --headless --path frontends/godot res://smoke/game_switch.tscn -- --cfg-k1=<toml> \
#     --cfg-k2=<toml> --movies-file=<file>
extends Node

const TITLE := preload("res://scripts/title.gd")
const LAUNCH := preload("res://scripts/launch.gd")
const SETTINGS := preload("res://scripts/settings.gd")
const GAME_ASSETS := preload("res://scripts/game_assets.gd")
const MOVIES_SEEN := preload("res://scripts/movies_seen.gd")

var _args := {}
var _failures := 0


class FakeSetup:
	extends RefCounted
	var offer := {}
	var refuse_k2 := ""
	var switched_to := ""
	var config_used := ""
	var _error := ""

	func needs_setup() -> bool:
		return false

	func paths_file() -> String:
		return ""

	func use_config_file(path: String) -> void:
		config_used = path

	func game_switch() -> Dictionary:
		return offer

	func switch_game(game: String) -> Dictionary:
		switched_to = game
		return {"game": game, "profile": "k1-patched" if game == "k1" else "k2-patched"}

	func profile_for_game(game: String) -> String:
		if game == "k2" and refuse_k2 != "":
			_error = refuse_k2
			return ""
		if game != "k1" and game != "k2":
			_error = "unknown game `%s`" % game
			return ""
		return "k1-patched" if game == "k1" else "k2-patched"

	func game_of_profile(profile: String) -> String:
		return "k2" if profile.begins_with("k2-") else ("k1" if profile != "" else "")

	func last_error() -> String:
		return _error


func _say(name: String, value: Variant) -> void:
	print("game_switch: %s=%s" % [name, value])


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		push_error("game_switch: " + what)


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--") and "=" in arg:
			_args[arg.get_slice("=", 0).substr(2)] = arg.substr(arg.find("=") + 1)
	SETTINGS.parse_args(OS.get_cmdline_user_args())
	_run.call_deferred()


func _title(config: String, setup: Object, game_arg := "", profile := "", usable := true) -> Node:
	var title := TITLE.new()
	title.use_cmdline = false
	title.change_scene = false
	title.assume_usable = usable
	title.config_path = config
	title.profile = profile
	title.fade_in = 0.05
	title.setup_override = setup
	title._game_arg = game_arg
	add_child(title)
	return title


func _armed(title: Node) -> void:
	for i in 600:
		if title.is_armed():
			return
		await get_tree().process_frame


func _free(title: Node) -> void:
	title.queue_free()
	await get_tree().process_frame
	await get_tree().process_frame


func _items(title: Node) -> String:
	var ids: Array = []
	for item in title._items:
		ids.append(String(item["id"]))
	return ",".join(ids)


func _run() -> void:
	SETTINGS.load_file()
	_table()
	_arguments()
	_movies()
	await _kotor_one()
	await _kotor_two()
	await _refused()
	get_tree().quit(1 if _failures > 0 else 0)


# One table, two games; an unknown game gets KotOR I's.
func _table() -> void:
	var k1 := GAME_ASSETS.for_game("k1")
	var k2 := GAME_ASSETS.for_game("k2")
	for key in ["title", "menu_music", "startup_movies", "logo_texture", "menu_model", "menu_scenes", "menu_hidden", "accent", "text", "shot_table"]:
		_check(k1.has(key) and k2.has(key), "both games have %s" % key)
	_say("table_differs", k1["logo_texture"] != k2["logo_texture"] and k1["menu_music"] != k2["menu_music"])
	_say("k2_logo", k2["logo_texture"])
	_say("k2_movies", ",".join(PackedStringArray(k2["startup_movies"])))
	_say("k2_shots", "none" if k2["shot_table"] == "" else k2["shot_table"])
	_say("unknown_is_k1", GAME_ASSETS.for_game("") == k1 and GAME_ASSETS.for_game("k3") == k1)


# `--game=`: the setup's profile, its refusals, and a clash with `--profile=`.
func _arguments() -> void:
	var setup := FakeSetup.new()
	_say("arg_k1", GAME_ASSETS.resolve_arg("k1", "", setup))
	_say("arg_k2", GAME_ASSETS.resolve_arg("k2", "", setup))
	_say("arg_k2_same_profile", GAME_ASSETS.resolve_arg("k2", "k2-modded", setup))
	_say("arg_clash", GAME_ASSETS.resolve_arg("k2", "k1-patched", setup).has("error"))
	setup.refuse_k2 = "KotOR II is not enabled in this build's configuration"
	var off := GAME_ASSETS.resolve_arg("k2", "", setup)
	_say("arg_off", String(off.get("error", "")))
	_say("arg_unknown", String(GAME_ASSETS.resolve_arg("k3", "", setup).get("error", "")))
	_say("arg_no_setup", String(GAME_ASSETS.resolve_arg("k2", "", null).get("error", "")))


# The seen-movies file keeps one section per game.
func _movies() -> void:
	MOVIES_SEEN.path = _args["movies-file"]
	MOVIES_SEEN.reset()
	MOVIES_SEEN.set_game("k1")
	MOVIES_SEEN.add("legal")
	MOVIES_SEEN.mark_startup_seen()
	MOVIES_SEEN.set_game("k2")
	_say("k2_seen_before", ",".join(MOVIES_SEEN.list()) + "|startup=%s" % MOVIES_SEEN.startup_seen)
	MOVIES_SEEN.add("obsidianent")
	MOVIES_SEEN.set_game("k1")
	_say("k1_seen", ",".join(MOVIES_SEEN.list()) + "|startup=%s" % MOVIES_SEEN.startup_seen)
	MOVIES_SEEN.set_game("k2")
	_say("k2_seen", ",".join(MOVIES_SEEN.list()) + "|startup=%s" % MOVIES_SEEN.startup_seen)
	MOVIES_SEEN.set_game("")
	MOVIES_SEEN.reset()


# KotOR I active, KotOR II on and installed: the switch is offered, KotOR I's assets are used.
func _kotor_one() -> void:
	LAUNCH.switched_profile = ""
	var setup := FakeSetup.new()
	setup.offer = {"available": true, "k2_enabled": true, "current": "k1", "other": "k2",
		"other_title": "KotOR II", "profile": "k2-patched", "reason": ""}
	var title := _title(_args["cfg-k1"], setup)
	await _armed(title)
	_say("k1_game", title.game())
	_say("k1_items", _items(title))
	_say("k1_scene", title.menu_scene())
	_say("k1_logo_text", title.logo_text())
	_say("k1_config_given", setup.config_used == _args["cfg-k1"])
	# The switch writes through the setup, then asks for the reload (not done here: no scene change).
	title.switch_game()
	_say("k1_switched_to", setup.switched_to)
	_say("k1_switched_profile", LAUNCH.switched_profile)
	LAUNCH.switched_profile = ""
	await _free(title)


# KotOR II active: its assets, and the switch offers KotOR I.
func _kotor_two() -> void:
	var setup := FakeSetup.new()
	setup.offer = {"available": true, "k2_enabled": true, "current": "k2", "other": "k1",
		"other_title": "KotOR I", "profile": "k1-patched", "reason": ""}
	var title := _title(_args["cfg-k2"], setup)
	await _armed(title)
	_say("k2_game", title.game())
	_say("k2_items", _items(title))
	_say("k2_logo_text", title.logo_text())
	# The scene for each title value; no record and other values give the first.
	var scenes := PackedStringArray([title.menu_scene()])
	for value in [0, 1, 2, 3, 4, 5, 255, -1]:
		title.sith_lord_override = value
		scenes.append(title.menu_scene())
	_say("k2_scenes", ",".join(scenes))
	await _free(title)
	# The same, with the switch not offered (one game installed, or KotOR II off): no entry at all.
	var none := FakeSetup.new()
	title = _title(_args["cfg-k2"], none)
	await _armed(title)
	_say("none_items", _items(title))
	await _free(title)


# `--game=k2` while KotOR II is off: refused with the setup's message, no fall back to KotOR I.
func _refused() -> void:
	var setup := FakeSetup.new()
	setup.refuse_k2 = "KotOR II is not enabled in this build's configuration"
	var title := _title(_args["cfg-k1"], setup, "k2", "", false)
	await _armed(title)
	_say("refused_problem", title._problem)
	_say("refused_usable", title._usable)
	_say("refused_profile", title._profile_id)
	_say("refused_items", _items(title))
	await _free(title)
