# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of scripts/module.gd's animation state machine and
# AnimationLibrary isolation: verifies that duplicated models do not share
# Animation resource instances and that the player's AnimationPlayer transitions
# from pause1 (idle) -> run (steered) -> pause1 (stopped). Also checks the
# driver rules that can be seen headlessly: the MDL transition time
# reaches the Animation resources (A1), idle loops start at their own phases
# (A4), a held clock freezes every loop and a release resumes it (A3), and a
# steered run is a locomotion loop (A2, A5), whose feet stop with the body (A1).
extends Node

const CLIP_SHARE := preload("res://scripts/clip_share.gd")

const SETTLE_FRAMES := 10

var _main: Node3D
var _world: CotoroidWorld


func _ready() -> void:
	_main = load("res://scenes/module.tscn").instantiate()
	add_child(_main)
	_run.call_deferred()


func _frames(n: int) -> void:
	for i in n:
		await get_tree().physics_frame
		await get_tree().process_frame


# Gives the clips `run` and `pause1` of `player` one more bone, a foot that the run moves 100 m in a
# loop and that is at 0 when standing.
func _add_foot(player: AnimationPlayer) -> Node3D:
	var foot := Node3D.new()
	foot.name = "FootProbe"
	player.get_node(player.root_node).add_child(foot)
	for clip: String in ["run", "pause1"]:
		var anim := player.get_animation(CLIP_SHARE.for_looping(player, clip, true))
		var track := anim.add_track(Animation.TYPE_POSITION_3D)
		anim.track_set_path(track, NodePath("FootProbe"))
		anim.position_track_insert_key(track, 0.0, Vector3.ZERO)
		anim.position_track_insert_key(track, anim.length, Vector3(100.0 if clip == "run" else 0.0, 0.0, 0.0))
	return foot


# Whether `foot` only goes evenly back to 0 once `player` has left the run: a stride that went on
# while it fades out would bend that line.
func _foot_stops(player: AnimationPlayer, foot: Node3D) -> bool:
	for k in SETTLE_FRAMES:
		if CLIP_SHARE.clip_name(player.current_animation) == "pause1":
			break
		await get_tree().process_frame
	var seen: Array[float] = []
	for k in 2 * SETTLE_FRAMES:
		await get_tree().process_frame
		if foot.position.x <= 0.01:
			break
		seen.append(foot.position.x)
	var even := seen.size() >= 5
	for k in range(2, seen.size()):
		even = even and absf(seen[k] - 2.0 * seen[k - 1] + seen[k - 2]) < 0.01
	if not even:
		print("anim_smoke: foot after the stop: ", seen)
	return even


func _key(keycode: Key, pressed: bool) -> void:
	var ev := InputEventKey.new()
	ev.keycode = keycode
	ev.pressed = pressed
	_main._unhandled_input(ev)


func _run() -> void:
	await _frames(5)
	if not _main.get("loaded"):
		printerr("module_animations: module did not load")
		get_tree().quit(3)
		return
	_world = _main.get_node("World")

	var player_idx := _world.player_index()
	var player_player: AnimationPlayer = _main._body_players[player_idx]

	var other_player: AnimationPlayer = null
	for i in _main._body_players.size():
		if i != player_idx and _main._body_players[i] != null:
			if _main._body_players[i].has_animation("pause1"):
				other_player = _main._body_players[i]
				break

	# Two creatures of one model share its clips, and each plays them with its own loop mode.
	var shared_clips := false
	if player_player != null and other_player != null:
		var anim_a: Animation = player_player.get_animation("pause1")
		var anim_b: Animation = other_player.get_animation("pause1")
		var looped := CLIP_SHARE.for_looping(player_player, "pause1", true)
		var once := CLIP_SHARE.for_looping(other_player, "pause1", false)
		shared_clips = anim_a == anim_b \
				and player_player.get_animation(looped).loop_mode == Animation.LOOP_LINEAR \
				and other_player.get_animation(once).loop_mode == Animation.LOOP_NONE

	# Wait for idle animation to update
	await _frames(SETTLE_FRAMES)
	var idle_clip: String = CLIP_SHARE.clip_name(player_player.current_animation) if player_player != null else ""

	# A1: the converter's extras.kotor.transition (0.2 s in the synthetic
	# models) is on the Animation, and the driver blends over it.
	var transition := -1.0
	var blend := -1.0
	if player_player != null and player_player.has_animation("run"):
		var run_anim: Animation = player_player.get_animation("run")
		if run_anim.has_meta("kotor_transition"):
			transition = float(run_anim.get_meta("kotor_transition"))
		blend = _main._blend_into(player_player, "run")

	# A4: two idling creatures do not breathe in lockstep.
	var phases_differ := false
	if other_player != null and player_player != null and other_player.is_playing() and player_player.is_playing():
		var len_a := player_player.current_animation_length
		var pa := fposmod(player_player.current_animation_position / len_a, 1.0)
		var pb := fposmod(other_player.current_animation_position / other_player.current_animation_length, 1.0)
		phases_differ = absf(pa - pb) > 0.01

	# A3: a held clock freezes the idle loops; a release resumes them.
	_world.set_hold_clock_for_screens(true)
	_world.set_inventory_open(true)
	await _frames(3)
	var frozen_a := player_player.current_animation_position
	var frozen_playing := player_player.is_playing()
	await _frames(SETTLE_FRAMES)
	var hold_frozen: bool = (not frozen_playing) and is_equal_approx(frozen_a, player_player.current_animation_position)
	_world.set_inventory_open(false)
	_world.set_hold_clock_for_screens(false)
	await _frames(SETTLE_FRAMES)
	var resumed: bool = player_player.is_playing() and not is_equal_approx(frozen_a, player_player.current_animation_position)

	# Steer forward (Run), for longer than the run fades in
	var foot := _add_foot(player_player)
	_key(KEY_W, true)
	await _frames(2 * SETTLE_FRAMES)
	var run_clip: String = CLIP_SHARE.clip_name(player_player.current_animation) if player_player != null else ""
	var run_locomotion: bool = _world.entity_anim_locomotion(player_idx) and _main._playing_locomotion[player_idx]
	var run_rate: float = player_player.speed_scale
	# The test's animations.2da hides the held items in `run` and not in `pause1`.
	var hands_run: bool = _main._clip_hides_hands.has(player_idx)

	# Release forward (Stop)
	_key(KEY_W, false)
	var foot_stops := await _foot_stops(player_player, foot)
	await _frames(SETTLE_FRAMES)
	var stop_clip: String = CLIP_SHARE.clip_name(player_player.current_animation) if player_player != null else ""
	var hands_stop: bool = _main._clip_hides_hands.has(player_idx)

	print("anim_smoke: shared_clips=%s idle=%s run=%s stop=%s" % [
		"true" if shared_clips else "false",
		idle_clip,
		run_clip,
		stop_clip,
	])
	print("anim_smoke: transition_run=%.2f blend_run=%.2f" % [transition, blend])
	print("anim_smoke: idle_phases_differ=%s" % ("true" if phases_differ else "false"))
	print("anim_smoke: hold_frozen=%s resumed=%s" % [("true" if hold_frozen else "false"), ("true" if resumed else "false")])
	print("anim_smoke: run_locomotion=%s run_rate_near_one=%s" % [("true" if run_locomotion else "false"), ("true" if run_rate > 0.5 and run_rate < 1.5 else "false")])

	print("anim_smoke: foot_stops=%s" % ("true" if foot_stops else "false"))
	print("anim_smoke: hands_hidden run=%s stop=%s" % [("true" if hands_run else "false"), ("true" if hands_stop else "false")])

	get_tree().quit(0)
