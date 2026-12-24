# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke test of the clock hold on resting loops (scripts/clock_hold.gd). Hand-built
# AnimationPlayers, no game content. Prints CLOCK_HOLD_SMOKE_OK. Checks:
#   - a playing loop pauses while held and resumes from the same phase on release
#   - a player stopped because it drives nothing (a dead creature's head, whose last clip is
#     still assigned) stays stopped through a hold and its release
#   - the precondition of that bug: Godot's play() with no name restarts a stopped player's clip
extends Node

const CLOCK_HOLD := preload("res://scripts/clock_hold.gd")

var _failures := 0


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		print("clock_hold_smoke FAIL: ", what)


func _player(clip: String) -> AnimationPlayer:
	var root := Node3D.new()
	add_child(root)
	var target := Node3D.new()
	target.name = "Target"
	root.add_child(target)
	var anim := Animation.new()
	anim.length = 2.0
	anim.loop_mode = Animation.LOOP_LINEAR
	var t := anim.add_track(Animation.TYPE_VALUE)
	anim.track_set_path(t, NodePath("Target:position:x"))
	anim.track_insert_key(t, 0.0, 0.0)
	anim.track_insert_key(t, 2.0, 1.0)
	var lib := AnimationLibrary.new()
	lib.add_animation(clip, anim)
	var player := AnimationPlayer.new()
	root.add_child(player)
	player.root_node = NodePath("..")
	player.add_animation_library("", lib)
	return player


func _ready() -> void:
	var body := _player("dead")
	var head := _player("pause1")
	head.play("pause1")
	head.advance(0.1)
	# Death: the head gets no clips and is stopped; the body plays its dead loop.
	head.stop()
	body.play("dead")
	body.advance(0.5)

	# Precondition: a bare play() brings the stopped head's idle back.
	var probe := _player("pause1")
	probe.play("pause1")
	probe.stop()
	probe.play()
	_check(probe.is_playing(), "a bare play() restarts a stopped player (the bug's cause)")

	var driven := PackedStringArray(["dead", ""])
	var applied := CLOCK_HOLD.apply([body, head], driven, true, false)
	_check(applied, "the hold says it paused something")
	_check(not body.is_playing(), "the body's loop pauses while held")
	var phase := body.current_animation_position
	applied = CLOCK_HOLD.apply([body, head], driven, true, applied)
	_check(applied, "a hold over several frames stays applied")
	applied = CLOCK_HOLD.apply([body, head], driven, false, applied)
	_check(not applied, "the release clears the flag")
	_check(body.is_playing(), "the body's loop resumes on release")
	_check(is_equal_approx(body.current_animation_position, phase), "it resumes from the held phase")
	_check(not head.is_playing(), "a dead creature's head stays stopped after the release")

	# A living creature: both players resume.
	var head2 := _player("pause1")
	head2.play("pause1")
	var both := PackedStringArray(["dead", "pause1"])
	applied = CLOCK_HOLD.apply([body, head2], both, true, false)
	_check(not head2.is_playing(), "a living head pauses while held")
	applied = CLOCK_HOLD.apply([body, head2], both, false, applied)
	_check(head2.is_playing(), "a living head resumes on release")
	# No hold applied: a release resumes nothing that was stopped.
	head2.stop()
	CLOCK_HOLD.apply([body, head2], both, false, false)
	_check(not head2.is_playing(), "a release with no hold applied starts nothing")

	if _failures == 0:
		print("CLOCK_HOLD_SMOKE_OK")
	get_tree().quit(1 if _failures > 0 else 0)
