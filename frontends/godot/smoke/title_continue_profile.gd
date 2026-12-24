# SPDX-License-Identifier: GPL-3.0-or-later
#
# How long a save takes from the title screen to play: runs the real
# title scene (scenes/title.tscn, with its command line: --profile=<p>, the backdrop and settings),
# waits until it is armed, then starts the save --save=<bare name> as Continue does
# (`_load_checked`: header check, fade, scene change), and times what follows. Counts and times
# only, never text:
#   title_continue: title_ms=<n>        from start until the title is armed (its backdrop built)
#   title_continue: scene_ms=<n>        from the start of the load until the module scene is current
#   title_continue: loaded_ms=<n>       ... until the module scene says `loaded`
#   title_continue: veil_ms=<n>         ... until its loading screen is gone (the player sees play)
#   title_continue: gap_ms=<n> frames=<n>   longest stretch with no frame, and frames, in that time
#   title_continue: long_frames=<start>+<ms> ...   every frame over 100 ms: when it began (ms after
#                                       the start of the load) and how long it took
#   title_continue: bar=<ms>:<percent> ...   how far the loading bar was, each tenth of a second
#                                       (ms after the start of the load); a straight line is a bar
#                                       that moves as the time does
#   title_continue: stages=<stage>:<usual ms>:<ms> ...   the bar's stages (load_progress.gd), the time
#                                       each is taken to need and the time it took
#   load_profile: <phase>=<ms> n=<count>    the module load's phases (scripts/load_profile.gd)
# This node is put next to the title under the root, so the title's scene change does not free it.
extends Node

const LOAD_PROFILE := preload("res://scripts/load_profile.gd")
const PHASES := [
	"core_load", "refresh_area", "build_rooms", "build_entities", "overlays_fixups", "panels_and_rest",
	"template_total", "gltf_append", "gltf_generate", "copy_of", "entity_body", "entity_head",
	"entity_weapons", "prefetch_list", "prefetch_start", "stunt_prefetch_start", "prefetch_wait", "prefetched", "stunt_prefetched", "stunt_parsed_late",
]
const LIMIT_USEC := 180000000

var _save := ""
var _last_usec := 0
var _gap_usec := 0
var _frames := 0
var _counting := false
var _t0 := 0
var _long: Array = []
var _bar: Array = []
var _bar_next := 0
var _stages: Array = []
var _cover: Object


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--save="):
			_save = arg.substr(7)
	if _save == "":
		printerr("title_continue: --save=<bare name> is required")
		get_tree().quit(2)
		return
	get_tree().process_frame.connect(_on_frame)
	_run.call_deferred()


func _on_frame() -> void:
	var now := Time.get_ticks_usec()
	if _counting:
		_frames += 1
		_gap_usec = maxi(_gap_usec, now - _last_usec)
		if now - _last_usec > 100000:
			_long.append("%.0f+%.0f" % [float(_last_usec - _t0) / 1000.0, float(now - _last_usec) / 1000.0])
	_last_usec = now
	if _counting and _cover != null and is_instance_valid(_cover) and now >= _bar_next:
		_bar_next = now + 100000
		_stages = _cover.progress.timings.map(func(t): return "%s:%.0f:%d" % t)
		_bar.append("%.0f:%.0f" % [float(now - _t0) / 1000.0, 100.0 * float(_cover.progress.value())])


func _run() -> void:
	var started := Time.get_ticks_usec()
	var title: Node = load("res://scenes/title.tscn").instantiate()
	get_tree().root.add_child(title)
	get_tree().current_scene = title
	while not bool(title.get("_armed")) and Time.get_ticks_usec() - started < LIMIT_USEC:
		await get_tree().process_frame
	# The backdrop settles a few frames more; then the player presses Continue.
	for i in 30:
		await get_tree().process_frame
	print("title_continue: title_ms=%.0f" % (float(Time.get_ticks_usec() - started) / 1000.0))
	LOAD_PROFILE.enable()
	var t0 := Time.get_ticks_usec()
	_t0 = t0
	_last_usec = t0
	_counting = true
	title.call("_load_checked", _save)
	var module: Node = null
	while Time.get_ticks_usec() - t0 < LIMIT_USEC:
		await get_tree().process_frame
		var current := get_tree().current_scene
		if current != null and current != title and is_instance_valid(current) and "loaded" in current:
			module = current
			break
	if module == null:
		printerr("title_continue: the module scene never came")
		get_tree().quit(3)
		return
	print("title_continue: scene_ms=%.0f" % (float(Time.get_ticks_usec() - t0) / 1000.0))
	# The module drops its own reference to the loading screen when the lift starts; the screen
	# frees itself once it has faded out.
	var cover: Object = module.get("_loading_cover")
	_cover = cover
	while not bool(module.get("loaded")) and Time.get_ticks_usec() - t0 < LIMIT_USEC:
		var c = module.get("_loading_cover")
		if c != null:
			cover = c
			_cover = c
		await get_tree().process_frame
	print("title_continue: loaded_ms=%.0f" % (float(Time.get_ticks_usec() - t0) / 1000.0))
	while cover != null and is_instance_valid(cover) and Time.get_ticks_usec() - t0 < LIMIT_USEC:
		await get_tree().process_frame
	_counting = false
	print("title_continue: veil_ms=%.0f" % (float(Time.get_ticks_usec() - t0) / 1000.0))
	print("title_continue: gap_ms=%.1f frames=%d" % [float(_gap_usec) / 1000.0, _frames])
	print("title_continue: bar=%s" % " ".join(_bar))
	print("title_continue: stages=%s" % " ".join(_stages))
	print("title_continue: long_frames=%s" % " ".join(_long))
	LOAD_PROFILE.report(PHASES)
	for i in 60:
		await get_tree().process_frame
	get_tree().quit(0 if bool(module.get("loaded")) else 3)

