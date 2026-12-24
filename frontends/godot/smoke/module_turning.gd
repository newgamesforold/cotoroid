# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the drawing rules of scripts/module.gd
# A module script turns the synthetic creature through 180 degrees
# at tick 60 and teleports it at tick 240. The drawn body must take about
# 0.93 s to arrive while a creature that stands still plays its turn
# clip, return to its idle, and snap at the teleport (the drawn yaw
# equals the core's on the first frame after the jump). It also checks the
# stride rate from walkdist and the slope tilt through the
# functions the driver uses, and the turn law of the Rust API.
extends Node

const CLIP_SHARE := preload("res://scripts/clip_share.gd")

var _main: Node3D
var _world: CotoroidWorld
# Frame time accumulated by this node's _process (the same delta the module sees).
var _t := 0.0
var _checks: Array = []


func _ready() -> void:
	_main = load("res://scenes/module.tscn").instantiate()
	add_child(_main)
	_run.call_deferred()


func _process(delta: float) -> void:
	_t += delta


func _frames(n: int) -> void:
	for i in n:
		await get_tree().process_frame


func _check(name: String, ok: bool) -> void:
	_checks.append(name)
	print("turn_smoke: %s=%s" % [name, "true" if ok else "false"])


func _creature() -> int:
	for i in _world.entity_count():
		if _world.entity_tag(i) == "SYN_CREATURE":
			return i
	return -1


func _gap(c: int) -> float:
	return absf(angle_difference(_main._turn_yaw[c], _world.entity_target_yaw(c)))


func _run() -> void:
	await _frames(5)
	if not _main.get("loaded"):
		printerr("turn_smoke: module did not load")
		get_tree().quit(3)
		return
	_world = _main.get_node("World")
	var c := _creature()
	if c < 0:
		printerr("turn_smoke: no SYN_CREATURE")
		get_tree().quit(3)
		return
	var body: AnimationPlayer = _main._body_players[c]

	# The turn law through the API: a 180 degree turn takes 0.90 .. 0.97 s
	# walking and 0.86 .. 0.93 s running, at 60 frames per second.
	var walk_s := _world.turn_duration(PI, false, 60.0)
	var run_s := _world.turn_duration(PI, true, 60.0)
	print("turn_smoke: law_walk=%.3f law_run=%.3f" % [walk_s, run_s])
	_check("law_times", walk_s > 0.90 and walk_s < 0.97 and run_s > 0.86 and run_s < 0.93 and run_s < walk_s)

	# Spawn: the first drawn yaw is the core's (nothing to turn from).
	_check("spawn_snaps", _gap(c) < 0.01)

	# The script turns the creature at tick 60: wait for the core's facing to move.
	var yaw0: float = _main._turn_yaw[c]
	var guard := 0
	while absf(angle_difference(_world.entity_target_yaw(c), yaw0)) < 1.0 and guard < 1200:
		await get_tree().process_frame
		guard += 1
	if guard >= 1200:
		printerr("turn_smoke: the creature never turned")
		get_tree().quit(4)
		return
	var t_start := _t
	# Not a snap: the body is still well short of the facing a frame later.
	await get_tree().process_frame
	_check("turn_does_not_snap", _gap(c) > 1.0)
	var seen_clips := {}
	guard = 0
	while _gap(c) > 0.001 and guard < 1200:
		if body != null:
			seen_clips[CLIP_SHARE.clip_name(body.assigned_animation)] = true
		await get_tree().process_frame
		guard += 1
	var duration := _t - t_start
	print("turn_smoke: turn_seconds=%.3f clips=%s" % [duration, str(seen_clips.keys())])
	_check("turn_takes_about_0_9_s", duration > 0.80 and duration < 1.10)
	_check("turn_clip_played", seen_clips.has("turnleft") or seen_clips.has("turnright"))
	# A turn of exactly 180 degrees: the side is left (positive) by convention.
	_check("turn_side_left", seen_clips.has("turnleft") and not seen_clips.has("turnright"))
	await _frames(30)
	var idle_after: String = CLIP_SHARE.clip_name(body.assigned_animation) if body != null else ""
	_check("idle_after_turn", idle_after == "pause1")

	# Teleport at tick 240: the drawn yaw is the core's on the first frame
	# after the jump, though the new facing is 90 degrees away.
	var pos0: Vector3 = _main._core_position(c)
	guard = 0
	while _main._core_position(c).distance_to(pos0) < 1.5 and guard < 2400:
		await get_tree().process_frame
		guard += 1
	if guard >= 2400:
		printerr("turn_smoke: the creature never jumped")
		get_tree().quit(4)
		return
	# One more frame, for the module's own _process (it runs before or after this node's).
	await get_tree().process_frame
	var snap_gap := _gap(c)
	print("turn_smoke: gap_after_jump=%.3f" % snap_gap)
	_check("teleport_snaps", snap_gap < 0.01)

	# Freeze: a held clock does not step the law. The body is put 1 rad off
	# the facing; held, a frame leaves it there, released, a frame turns it.
	_world.set_hold_clock_for_screens(true)
	_world.set_inventory_open(true)
	await _frames(3)
	_check("held_clock", _world.clock_held())
	var off: float = _world.entity_target_yaw(c) + 1.0
	_main._turn_yaw[c] = off
	var held_after: float = _main._drawn_yaw(c, 0.1)
	_check("held_clock_freezes_the_turn", absf(angle_difference(held_after, off)) < 0.001)
	_world.set_inventory_open(false)
	_world.set_hold_clock_for_screens(false)
	await _frames(3)
	_main._turn_yaw[c] = off
	var free_after: float = _main._drawn_yaw(c, 0.1)
	_check("released_clock_turns", absf(angle_difference(free_after, off)) > 0.1)

	# The stride rate. A creature at 1.7 m/s on a clip of 1.07 s whose
	# cycle covers 1.81 m plays at about 1.0; with no walkdist the earlier
	# ratio stands; the rate is bounded.
	var rate: float = _main._stride_rate(Vector2(1.7, 1.81), 1.07, 0.5)
	_check("stride_rate_from_walkdist", absf(rate - 1.7 * 1.07 / 1.81) < 0.001)
	_check("stride_rate_falls_back", is_equal_approx(_main._stride_rate(Vector2(1.7, 0.0), 1.07, 0.5), 0.5))
	_check("stride_rate_without_motion_falls_back", is_equal_approx(_main._stride_rate(Vector2(0.0, 1.8), 1.07, 0.5), 0.5))
	_check("stride_rate_is_bounded", is_equal_approx(_main._stride_rate(Vector2(50.0, 1.0), 1.0, 1.0), 4.0) and is_equal_approx(_main._stride_rate(Vector2(0.01, 5.0), 1.0, 1.0), 0.1))
	# The synthetic tables carry no walkdist: the entity reports no cycle.
	_check("synthetic_has_no_cycle", _world.entity_stride_cycle(_world.player_index()) == Vector2.ZERO)

	# A slope. Flat ground is the identity; a 30 degree slope shows 15
	# degrees at first (halfway from the retained target), then arrives; the
	# retained value is the target, not the output.
	var key := -7
	var flat: Quaternion = _main._tilt_step(key, Vector3.UP)
	var a := deg_to_rad(30.0)
	var slope := Vector3(sin(a), cos(a), 0.0)
	var first: Quaternion = _main._tilt_step(key, slope)
	var second: Quaternion = _main._tilt_step(key, slope)
	var up_first := first * Vector3.UP
	var up_second := second * Vector3.UP
	print("turn_smoke: tilt_first=%.2f tilt_second=%.2f" % [rad_to_deg(Vector3.UP.angle_to(up_first)), rad_to_deg(Vector3.UP.angle_to(up_second))])
	_check("flat_is_identity", flat.is_equal_approx(Quaternion.IDENTITY))
	_check("tilt_halfway_then_arrives", absf(rad_to_deg(Vector3.UP.angle_to(up_first)) - 15.0) < 0.1 and absf(rad_to_deg(Vector3.UP.angle_to(up_second)) - 30.0) < 0.1 and up_second.is_equal_approx(slope))
	# Composed as tilt x heading: the heading about the tilted up axis keeps it.
	var composed := second * Quaternion(Vector3.UP, 1.2)
	_check("tilt_times_heading_keeps_up", (composed * Vector3.UP).is_equal_approx(slope))
	# A humanoid stays upright.
	_check("humanoid_does_not_tilt", not _world.entity_tilts(c) and not _world.entity_tilts(_world.player_index()))

	print("turn_smoke: done checks=%d" % _checks.size())
	get_tree().quit(0)
