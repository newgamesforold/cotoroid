# SPDX-License-Identifier: GPL-3.0-or-later
#
# Loads a module with scenes/module.tscn (the same user args as the module
# smoke: --profile=<p> --module=<m>, or --content/--cache/--module), lets it run
# --frames=<n> frames (default 120) and prints counts only, in one line:
#   emitter_module: <what>=<n> ...
# the emitters found/drawn/skipped, the sprites (single emitters drawn, batched
# into groups, own nodes), the models whose emitters a clip keys, how many of
# the keyed ones are on, and the cost per frame (the script time of driving the keyed emitters, the wall
# time of a frame, and in a windowed run the draw calls). --no-model-sprites (a module
# arg) starts with the sprites hidden, to compare.
extends Node

const CLIP_SHARE := preload("res://scripts/clip_share.gd")
const EMITTERS := preload("res://scripts/emitters.gd")

var _main: Node3D
var _frames := 120


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--frames="):
			_frames = arg.substr(9).to_int()
	_main = load("res://scenes/module.tscn").instantiate()
	add_child(_main)
	# Every emitter of the module is counted, so none may be in a room culled from the camera's view.
	_main.get("_culling").enabled = false
	_run.call_deferred()


func _run() -> void:
	await get_tree().process_frame
	if not _main.get("loaded"):
		printerr("emitter_module: module did not load")
		get_tree().quit(3)
		return
	for i in 10:
		await get_tree().process_frame
	var started := Time.get_ticks_usec()
	var draw_calls := 0
	for i in _frames:
		await get_tree().process_frame
		draw_calls = maxi(draw_calls, int(RenderingServer.get_rendering_info(RenderingServer.RENDERING_INFO_TOTAL_DRAW_CALLS_IN_FRAME)))
	var wall_ms := float(Time.get_ticks_usec() - started) / 1000.0
	# The script cost of driving the keyed emitters, per frame.
	var drive_started := Time.get_ticks_usec()
	for i in 1000:
		_main._update_emitters(0.0)
	var drive_us := float(Time.get_ticks_usec() - drive_started) / 1000.0
	var batched := 0
	var groups := 0
	var dynamic := 0
	var shown := 0
	var biggest_at := Vector3.ZERO
	var biggest_n := 0
	for node in get_tree().get_nodes_in_group(EMITTERS.SPRITE_GROUP):
		var multi := node as MultiMeshInstance3D
		if multi.get_meta(EMITTERS.SPRITE_META) == "batched":
			groups += 1
			batched += multi.multimesh.instance_count
			if multi.multimesh.instance_count > biggest_n:
				biggest_n = multi.multimesh.instance_count
				var rows: Dictionary = multi.get_meta(EMITTERS.ROWS_META)
				biggest_at = multi.global_transform * (rows["origins"][0] as Vector3)
		else:
			dynamic += 1
		if multi.is_visible_in_tree():
			shown += multi.multimesh.instance_count
	var roots: Array = _main.get("_emitter_roots")
	var keyed_on := 0
	var keyed_total := 0
	var kinds := {}
	for entry in roots:
		for b in entry["root"].get_meta(EMITTERS.BOUND_META, []):
			keyed_total += 1
			var player: Variant = entry["player"]
			var clip: String = CLIP_SHARE.clip_name(player.assigned_animation) if player != null and player.assigned_animation != "" else "(default)"
			var kind := "%s on=%s clip=%s has=%s" % ["sprite" if b["single"] else "fountain", b["view"].get_meta("cotoroid_sprite_state", {}).get("on", "?"), clip, entry["root"].get_meta(EMITTERS.TRACKS_META).has(clip)]
			kinds[kind] = int(kinds.get(kind, 0)) + 1
			var state: Dictionary = b["view"].get_meta("cotoroid_sprite_state", {})
			if state.get("on", false):
				keyed_on += 1
	# Ctrl+8 hides the sprites (the module's own key), and the count of those shown follows.
	var key := InputEventKey.new()
	key.keycode = KEY_8
	key.ctrl_pressed = true
	key.pressed = true
	_main._unhandled_input(key)
	await get_tree().process_frame
	var shown_after_m := 0
	for node in get_tree().get_nodes_in_group(EMITTERS.SPRITE_GROUP):
		if (node as Node3D).is_visible_in_tree():
			shown_after_m += (node as MultiMeshInstance3D).multimesh.instance_count
	var stats: Dictionary = _main.get("emitter_stats")
	var line := "emitter_module:"
	for k in stats:
		line += " %s=%d" % [k, stats[k]]
	line += " nodes_batched=%d groups=%d nodes_dynamic=%d instances_shown=%d" % [batched, groups, dynamic, shown]
	line += " biggest_group_at=%s" % biggest_at
	line += " instances_shown_after_m=%d" % shown_after_m
	line += " keyed_roots=%d keyed_emitters=%d keyed_on=%d" % [roots.size(), keyed_total, keyed_on]
	line += " frames=%d drive_us_per_frame=%.1f wall_ms_per_frame=%.3f draw_calls_max=%d" % [
		_frames, drive_us, wall_ms / _frames, draw_calls]
	print(line)
	print("emitter_module: keyed ", kinds)
	get_tree().quit(0)
