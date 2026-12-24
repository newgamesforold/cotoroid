# SPDX-License-Identifier: GPL-3.0-or-later
#
# Hands that meet in an animated cutscene (`scripts/stunt_reach.gd`), without a world: each body's
# stunt variant and the other actor's are loaded from a converted asset cache, posed in a clip at
# a time, and the hand gap is measured with the reach off and on. Headless.
#
# User args (after `--`):
#   --cache=<fingerprint dir>   the asset cache (models/, stunts/v1/)
#   --stunt=<model>             the stunt model of the bodies under test
#   --other=<body>:<stunt>      the other actor's body and stunt model
#   --bodies=<b1,b2,..>         the bodies under test
#   --clip=<name> --times=<t1,t2,..>   the clip and the seconds into it to measure
#   --tolerance=<metres>        pass when every body's hands end within this of the gap the
#                               animation has on its own stunt models (the "ghosts"), and a body
#                               already within it is not moved by more (default 0.01)
# Prints `stunt_reach: <body> t=<s> authored=<m> gap_off=<m> gap_on=<m> reach=<arms>` and
# `STUNT_REACH_OK` or `STUNT_REACH_FAILED: <why>`; exits 0 or 1 (2: missing content).
extends Node

const STUNT_REACH := preload("res://scripts/stunt_reach.gd")
const CREATURE_MODEL := preload("res://scripts/creature_model.gd")

var _cache := ""
var _stunt := ""
var _other_body := ""
var _other_stunt := ""
var _bodies: PackedStringArray = []
var _clip := ""
var _times: PackedFloat32Array = []
var _want := 0.01


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--cache="):
			_cache = arg.substr(8)
		elif arg.begins_with("--stunt="):
			_stunt = arg.substr(8)
		elif arg.begins_with("--other="):
			var p := arg.substr(8).split(":")
			_other_body = p[0]
			_other_stunt = p[1]
		elif arg.begins_with("--bodies="):
			_bodies = arg.substr(9).split(",", false)
		elif arg.begins_with("--clip="):
			_clip = arg.substr(7)
		elif arg.begins_with("--times="):
			for t in arg.substr(8).split(",", false):
				_times.append(t.to_float())
		elif arg.begins_with("--tolerance="):
			_want = arg.substr(12).to_float()
	_run.call_deferred()


# A copy of a converted model as the game makes one (`creature_model.gd`), or null.
func _model(path: String) -> Node3D:
	if not FileAccess.file_exists(path):
		return null
	var t: Dictionary = CREATURE_MODEL.load_template(path, null, true, null)
	if t["node"] == null:
		return null
	return CREATURE_MODEL.copy_of(t["node"])


# A body as module.gd stages it: its own model, with the stunt variant's clips as library
# "stunts" (`_update_staged_animation`). Null when either file is missing.
func _body(body: String, stunt: String) -> Node3D:
	var variant := "%s/stunts/v1/%s__%s.glb" % [_cache, body, stunt]
	var inst := _model("%s/models/%s.glb" % [_cache, body])
	if inst == null or not FileAccess.file_exists(variant):
		return null
	add_child(inst)
	var player := inst.find_children("*", "AnimationPlayer", true, false)[0] as AnimationPlayer
	var root := player.get_node_or_null(player.root_node) as Node3D
	var lib: AnimationLibrary = CREATURE_MODEL.stunt_library(CREATURE_MODEL.parse_stunt(variant), root if root != null else inst)
	player.add_animation_library("stunts", lib)
	return inst


func _ghost(model: String) -> Node3D:
	return _model("%s/models/%s.glb" % [_cache, model])


func _pose(actor: Node3D, t: float, clip := "") -> void:
	if clip == "":
		clip = "stunts/" + _clip
	var player := actor.find_children("*", "AnimationPlayer", true, false)[0] as AnimationPlayer
	if player.assigned_animation != clip:
		player.play(clip, 0.0)
	player.seek(t, true)
	player.pause()


func _hand(actor: Node3D) -> Vector3:
	return (actor.find_child("rhand", true, false) as Node3D).global_position


func _frames(n: int) -> void:
	for k in n:
		await get_tree().process_frame


func _run() -> void:
	var other := _body(_other_body, _other_stunt)
	if other == null:
		print("STUNT_REACH_MISSING: %s__%s" % [_other_body, _other_stunt])
		get_tree().quit(2)
		return
	# The animation on its own stunt models: where the animator put the hands.
	var ghost_a := _ghost(_stunt)
	var ghost_b := _ghost(_other_stunt)
	if ghost_a == null or ghost_b == null:
		print("STUNT_REACH_MISSING: %s or %s" % [_stunt, _other_stunt])
		get_tree().quit(2)
		return
	add_child(ghost_a)
	add_child(ghost_b)
	ghost_a.visible = false
	ghost_b.visible = false
	var authored := PackedFloat32Array()
	for t in _times:
		_pose(ghost_a, t, _clip)
		_pose(ghost_b, t, _clip)
		await _frames(2)
		authored.append(_hand(ghost_a).distance_to(_hand(ghost_b)))
	var failures: PackedStringArray = []
	for body in _bodies:
		var actor := _body(body, _stunt)
		if actor == null:
			print("STUNT_REACH_MISSING: %s__%s" % [body, _stunt])
			get_tree().quit(2)
			return
		var reach := STUNT_REACH.new()
		reach.setup(self, _ghost)
		for ti in _times.size():
			var t := _times[ti]
			var want := authored[ti]
			_pose(actor, t)
			_pose(other, t)
			reach.update([])  # off: no actors, no reach
			await _frames(2)
			var off := _hand(actor).distance_to(_hand(other))
			var actors := [
				{"key": 0, "body": actor, "stunt": _stunt, "clip": _clip, "time": t},
				{"key": 1, "body": other, "stunt": _other_stunt, "clip": _clip, "time": t},
			]
			reach.update(actors)
			await _frames(2)
			_pose(actor, t)
			_pose(other, t)
			reach.update(actors)
			await _frames(2)
			var on := _hand(actor).distance_to(_hand(other))
			print("stunt_reach: %s t=%.2f authored=%.3f gap_off=%.3f gap_on=%.3f reach=%d" % [body, t, want, off, on, reach.reaching])
			if absf(off - want) <= _want and absf(on - off) > _want:
				failures.append("%s at %.2f s: a body the animation fits moved %.3f m" % [body, t, absf(on - off)])
			elif absf(on - want) > _want:
				failures.append("%s at %.2f s: %.3f m apart, the animation has %.3f" % [body, t, on, want])
		reach.clear()
		await _frames(1)
		actor.queue_free()
		await _frames(1)
	if failures.is_empty():
		print("STUNT_REACH_OK")
		get_tree().quit(0)
	else:
		print("STUNT_REACH_FAILED: " + "; ".join(failures))
		get_tree().quit(1)
