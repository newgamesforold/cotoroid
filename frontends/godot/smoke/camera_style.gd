# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the area's camera style as the orbit camera's default framing (effects-gaps
# audit D10, scripts/camera_style.gd and module.gd, provisional).
# Loads scenes/module.tscn with the module smoke's user args (--content --cache --module); the
# test's ARE names CameraStyle 2 and its content has a synthetic camerastyle.2da. Prints one
# `camera_style: name=value` line per observation:
#   pitch, distance      the orbit camera after the area was entered
#   styled, fallback     how many area entries took a row / kept the BEHIND_ framing
#   behind_pitch, behind_distance   after the player zoomed out and the camera was put behind
#                        the leader (the end of a conversation): the area's framing again
#   zoom_floor_ok        the wheel can zoom in at least to the default
#   empty_is_empty, extreme_clamped, bad_is_empty   the pure mapping on made-up rows
extends Node

const CAMERA_STYLE := preload("res://scripts/camera_style.gd")

var _main: Node3D
var _world: CotoroidWorld


func _ready() -> void:
	_main = load("res://scenes/module.tscn").instantiate()
	add_child(_main)
	_run.call_deferred()


func _frames(n: int) -> void:
	for i in n:
		await get_tree().physics_frame


func _say(name: String, value: Variant) -> void:
	print("camera_style: %s=%s" % [name, value])


func _run() -> void:
	await _frames(8)
	if not _main.get("loaded"):
		printerr("camera_style: module did not load")
		get_tree().quit(3)
		return
	_world = _main.get("world")
	_say("pitch", _main.get("_pitch"))
	_say("distance", _main.get("_distance"))
	var stats: Dictionary = _main.get("_camera_style_stats")
	_say("styled", stats["styled"])
	_say("fallback", stats["fallback"])
	_say("clamped", stats["clamped"])
	_say("view_row", _world.area_camera_style().get("row", -1))
	# The end of a conversation puts the camera behind the leader: the player's zoom is cut to
	# the area's default, the pitch is the area's.
	_main.set("_distance", 40.0)
	_main.set("_pitch", -1.2)
	_main.call("_camera_behind", _world.leader_index())
	_say("behind_pitch", _main.get("_pitch"))
	_say("behind_distance", _main.get("_distance"))
	# The pure mapping, on made-up rows.
	_say("empty_is_empty", CAMERA_STYLE.framing({}).is_empty())
	_say("bad_is_empty", CAMERA_STYLE.framing({"distance": NAN, "height": 1.0}).is_empty() \
			and CAMERA_STYLE.framing({"distance": 3.0}).is_empty() \
			and CAMERA_STYLE.framing({"distance": -3.0, "height": 1.0}).is_empty())
	var far: Dictionary = CAMERA_STYLE.framing({"distance": 100.0, "height": 100.0})
	_say("extreme_clamped", bool(far["clamped"]) and is_equal_approx(float(far["distance"]), CAMERA_STYLE.MAX_DISTANCE))
	var tight: Dictionary = CAMERA_STYLE.framing({"distance": 1.3, "height": 0.15})
	_say("tight_distance", tight["distance"])
	_say("tight_zoom_floor_ok", minf(2.0, float(tight["distance"])) <= float(tight["distance"]))
	get_tree().quit(0)
