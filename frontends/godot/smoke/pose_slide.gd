# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke test of the slide between pose loops (scripts/pose_slide.gd).
# Hand-built AnimationPlayers, no game content. Prints POSE_SLIDE_SMOKE_OK. Checks:
#   - a step from one one-frame `animloop*` pose to another slides: halfway through the slide
#     the node stands between the two poses, and at its end on the new one
#   - playing the same pose again (a cue ending into the rest it set) keeps the slide going
#   - a long loop, a clip that is not a loop, or a player with nothing assigned keeps the
#     usual blend (-1)
extends Node

const POSE_SLIDE := preload("res://scripts/pose_slide.gd")

var _failures := 0


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		print("pose_slide_smoke FAIL: ", what)


func _clip(length: float, y: float) -> Animation:
	var anim := Animation.new()
	anim.length = length
	anim.loop_mode = Animation.LOOP_LINEAR
	var t := anim.add_track(Animation.TYPE_POSITION_3D)
	anim.track_set_path(t, NodePath("Level"))
	anim.position_track_insert_key(t, 0.0, Vector3(0.0, y, 0.0))
	anim.position_track_insert_key(t, length, Vector3(0.0, y, 0.0))
	return anim


# Advances `player` by `seconds` in 60 fps frames, as the game does.
func _run(player: AnimationPlayer, seconds: float) -> void:
	for _f in int(roundf(seconds * 60.0)):
		player.advance(1.0 / 60.0)


func _player() -> Array:
	var root := Node3D.new()
	add_child(root)
	var level := Node3D.new()
	level.name = "Level"
	root.add_child(level)
	var lib := AnimationLibrary.new()
	lib.add_animation("animloop01", _clip(1.0 / 30.0, 0.0))
	lib.add_animation("animloop04", _clip(1.0 / 30.0, -1.5))
	lib.add_animation("animloop02", _clip(20.0, -0.5))
	lib.add_animation("open", _clip(1.0 / 30.0, -0.5))
	var player := AnimationPlayer.new()
	root.add_child(player)
	player.root_node = NodePath("..")
	player.add_animation_library("", lib)
	return [player, level]


func _ready() -> void:
	var pair := _player()
	var player: AnimationPlayer = pair[0]
	var level: Node3D = pair[1]
	_check(POSE_SLIDE.blend(player, "animloop04") < 0.0, "nothing assigned: the usual blend")
	player.play("animloop01", 0.0)
	player.advance(0.2)
	_check(is_equal_approx(level.position.y, 0.0), "the first pose stands")
	_check(POSE_SLIDE.is_pose(player, "animloop04"), "a one-frame animloop is a pose")
	_check(not POSE_SLIDE.is_pose(player, "animloop02"), "a 20 s loop is not a pose")
	_check(not POSE_SLIDE.is_pose(player, "open"), "a short clip that is not a loop is not a pose")
	_check(POSE_SLIDE.blend(player, "animloop02") < 0.0, "into a long loop: the usual blend")
	_check(POSE_SLIDE.blend(player, "open") < 0.0, "into another clip: the usual blend")

	var slide: float = POSE_SLIDE.blend(player, "animloop04")
	_check(is_equal_approx(slide, POSE_SLIDE.SECONDS), "pose to pose slides")
	player.play("animloop04", slide)
	_run(player, POSE_SLIDE.SECONDS * 0.5)
	var mid := level.position.y
	_check(mid < -0.1 and mid > -1.4, "halfway the level is between the poses (%f)" % mid)
	# The cue's time runs out and the rest plays the same pose: the slide goes on.
	var again: float = POSE_SLIDE.blend(player, "animloop04")
	_check(is_equal_approx(again, POSE_SLIDE.SECONDS), "the same pose again keeps the slide")
	player.play("animloop04", again)
	_run(player, 0.1)
	_check(level.position.y < mid and level.position.y > -1.5 + 0.001,
			"the slide is still under way after the rest takes over (%f)" % level.position.y)
	_run(player, POSE_SLIDE.SECONDS + 0.1)
	_check(absf(level.position.y + 1.5) < 0.005, "at the end the new pose stands (%f)" % level.position.y)

	if _failures == 0:
		print("POSE_SLIDE_SMOKE_OK")
	get_tree().quit(0 if _failures == 0 else 1)
