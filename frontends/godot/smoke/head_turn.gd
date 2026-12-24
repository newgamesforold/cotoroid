# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke test of the head turn (scripts/head_turn.gd, effects-gaps audit C12, provisional).
# A hand-built rig and a stand-in world and module, no game content.
# Prints HEAD_TURN_SMOKE_OK. Checks:
#   - angles() measures yaw and pitch in the body's frame, whichever way the body faces
#   - limited() keeps to 40 degrees sideways and 30 up or down, and leaves a target behind
#     the body alone
#   - eased() never snaps: the first step is small, the speed is capped, it arrives, no overshoot
#   - the Turner turns the head bone about its own origin by exactly the asked angles in world
#     space, on a skeleton whose own space and bone frames are rotated, over a pose the animation
#     keys every frame and over one it does not (no build-up), and writes the pose back at rest
#   - the controller turns heads toward their target, within the range, without snapping; leaves a
#     locked head, a creature whose headtrack is off, a rig that is not a body with a separate
#     head, a dead one and one a stunt drives alone, and counts each; eases back to rest when the
#     conversation ends and switches the modifier off
extends Node

const HEAD_TURN := preload("res://scripts/head_turn.gd")
const FPS := 60.0

var _failures := 0
# The pose the stand-in animation keys on the head-turn bone each frame (null: none).
var _animate_bone := -1
var _animate_rot := Quaternion.IDENTITY
var _animated_skeleton: Skeleton3D


## The stand-in world of the controller: the answers CotoroidWorld gives.
class FakeWorld extends RefCounted:
	var targets := PackedInt32Array()
	var rows := {}
	var appearance := {}
	var dead := {}
	var staged := {}

	func head_look_targets() -> PackedInt32Array:
		return targets

	func head_track_row(row: int) -> Dictionary:
		return rows.get(row, {"known": false, "track": false, "model_type": "", "why": "no_table"})

	func entity_appearance(i: int) -> int:
		return appearance.get(i, -1)

	func entity_alive(i: int) -> bool:
		return not dead.has(i)

	func entity_is_staged(i: int) -> bool:
		return staged.has(i)


## The stand-in module: what the controller reads from module.gd.
class FakeModule extends Node:
	var _nodes: Array = []
	var _in_area_space := {}
	var _content_camera = null


func _ready() -> void:
	_run.call_deferred()


func _process(_delta: float) -> void:
	if _animate_bone >= 0 and is_instance_valid(_animated_skeleton):
		_animated_skeleton.set_bone_pose_rotation(_animate_bone, _animate_rot)


func _check(ok: bool, what: String) -> void:
	if ok:
		print("head_turn_smoke ok: ", what)
	else:
		_failures += 1
		printerr("head_turn_smoke FAIL: ", what)


func _frames(n: int) -> void:
	for i in n:
		await get_tree().process_frame


# A holder turned `yaw` about Y at `at`, with a body, a `headhook`, and a head model holding a
# skeleton of the usual four joints. The skeleton node and every rest pose are rotated oddly on
# purpose: the turn must not depend on a bone's local axes. Returns {holder, skeleton, bone, head}.
func _character(yaw: float, at: Vector3) -> Dictionary:
	var holder := Node3D.new()
	holder.rotation.y = yaw
	holder.position = at
	var body := Node3D.new()
	body.name = "body"
	holder.add_child(body)
	var hook := Node3D.new()
	hook.name = "headhook"
	hook.position = Vector3(0.0, 1.5, 0.0)
	body.add_child(hook)
	var head := Node3D.new()
	head.name = "head_model"
	hook.add_child(head)
	var skeleton := Skeleton3D.new()
	skeleton.name = "Skeleton3D"
	skeleton.rotation = Vector3(0.3, 1.1, -0.4)
	head.add_child(skeleton)
	var names := ["necklwr_g", "neck_g", "hturn_g", "head_g"]
	for k in names.size():
		var b := skeleton.add_bone(names[k])
		if k > 0:
			skeleton.set_bone_parent(b, k - 1)
		var rest := Transform3D(Basis.from_euler(Vector3(0.2 * k, 0.5 - 0.3 * k, 0.1 + 0.2 * k)), Vector3(0.0, 0.08, 0.0))
		skeleton.set_bone_rest(b, rest)
		skeleton.set_bone_pose_position(b, rest.origin)
		skeleton.set_bone_pose_rotation(b, rest.basis.get_rotation_quaternion())
	return {"holder": holder, "skeleton": skeleton, "bone": skeleton.find_bone("hturn_g"), "head": head}


# Godot puts a bone back to its animated pose after the modifiers ran, so the turned pose is only
# readable inside the update: `skeleton_updated` is emitted after the modifiers, and the world pose
# of the bone is taken there.
var _seen := {}


func _watch(skeleton: Skeleton3D, bone: int) -> void:
	skeleton.skeleton_updated.connect(func() -> void:
		_seen[skeleton.get_instance_id()] = {
			"basis": (skeleton.global_transform.basis * skeleton.get_bone_global_pose(bone).basis).orthonormalized(),
			"origin": skeleton.global_transform * skeleton.get_bone_global_pose(bone).origin,
		})


func _bone_world_basis(skeleton: Skeleton3D, _bone: int) -> Basis:
	return _seen[skeleton.get_instance_id()]["basis"]


func _bone_world_origin(skeleton: Skeleton3D, _bone: int) -> Vector3:
	return _seen[skeleton.get_instance_id()]["origin"]


func _run() -> void:
	_pure_maths()
	await _turner_on_a_rig()
	await _controller()
	if _failures == 0:
		print("HEAD_TURN_SMOKE_OK")
		get_tree().quit(0)
	else:
		printerr("head_turn_smoke: %d failures" % _failures)
		get_tree().quit(1)


func _pure_maths() -> void:
	var facing := Basis(Vector3.UP, 0.6)
	var head := Vector3(2.0, 1.5, 1.0)
	var ahead := head + facing * Vector3(0.0, 0.0, -2.0)
	var a: Vector2 = HEAD_TURN.angles(facing, head, ahead)
	_check(absf(a.x) < 1e-5 and absf(a.y) < 1e-5, "straight ahead is 0, 0 whichever way the body faces")
	var side := head + facing * Vector3(-1.0, 0.5, -1.0)
	a = HEAD_TURN.angles(facing, head, side)
	_check(absf(a.x - PI / 4.0) < 1e-5 and absf(a.y - atan2(0.5, sqrt(2.0))) < 1e-5, "a point ahead-left (the holder's -X) and up is positive yaw and pitch")
	var other := head + facing * Vector3(1.0, -0.2, -1.0)
	_check(HEAD_TURN.angles(facing, head, other).x < 0.0 and HEAD_TURN.angles(facing, head, other).y < 0.0, "the other side and below is negative")
	# The core's convention end to end: facing 0 looks along the core's +Y, Godot's -Z, and a
	# quarter turn (yaw PI/2) along the core's -X. +X is a quarter turn to the right, not ahead.
	var quarter := Basis(Vector3.UP, PI / 2.0)
	_check(HEAD_TURN.angles(Basis.IDENTITY, head, head + Vector3(0.0, 0.0, -3.0)).length() < 1e-5, "facing 0 looks along -Z (the core's +Y)")
	_check(HEAD_TURN.angles(quarter, head, head + Vector3(-3.0, 0.0, 0.0)).length() < 1e-5, "a quarter turn looks along -X (the core's -X)")
	_check(absf(HEAD_TURN.angles(Basis.IDENTITY, head, head + Vector3(3.0, 0.0, 0.0)).x + PI / 2.0) < 1e-5, "+X is a quarter turn to the right, not straight ahead")

	var lim: Vector2 = HEAD_TURN.limited(Vector2(deg_to_rad(40.0), deg_to_rad(10.0)))
	_check(is_equal_approx(lim.x, deg_to_rad(40.0)) and is_equal_approx(lim.y, deg_to_rad(10.0)), "inside the range is kept")
	lim = HEAD_TURN.limited(Vector2(deg_to_rad(100.0), deg_to_rad(-80.0)))
	_check(is_equal_approx(lim.x, deg_to_rad(40.0)) and is_equal_approx(lim.y, deg_to_rad(-30.0)), "40 degrees sideways and 30 up or down at most")
	_check(HEAD_TURN.limited(Vector2(deg_to_rad(-150.0), 0.1)) == Vector2.ZERO, "a target behind the body is not followed")

	# A body whose head covers the partner holds within the head's range and otherwise turns only enough.
	_check(HEAD_TURN.body_aim(0.3, 0.3 + deg_to_rad(39.0)) == 0.3, "a partner 39 degrees off: the body holds")
	var aim: float = HEAD_TURN.body_aim(0.0, deg_to_rad(90.0))
	_check(is_equal_approx(aim, deg_to_rad(90.0 - 35.0)), "a partner 90 degrees off: the body turns until 35 are left")
	aim = HEAD_TURN.body_aim(0.0, deg_to_rad(-90.0))
	_check(is_equal_approx(aim, deg_to_rad(-55.0)), "...the same the other way")
	aim = HEAD_TURN.body_aim(deg_to_rad(170.0), deg_to_rad(-170.0))
	_check(is_equal_approx(aim, deg_to_rad(170.0)), "across the wrap: 20 degrees off, the body holds")

	var v := 0.0
	var first := HEAD_TURN.eased(v, deg_to_rad(40.0), 1.0 / FPS, HEAD_TURN.MAX_YAW_RATE)
	_check(first > 0.0 and first <= HEAD_TURN.MAX_YAW_RATE / FPS + 1e-9, "the first step toward 40 degrees is small and capped")
	var steps := 0
	var overshoot := false
	while absf(v - deg_to_rad(40.0)) > 0.002 and steps < 600:
		v = HEAD_TURN.eased(v, deg_to_rad(40.0), 1.0 / FPS, HEAD_TURN.MAX_YAW_RATE)
		overshoot = overshoot or v > deg_to_rad(40.0) + 1e-9
		steps += 1
	_check(steps > 8 and steps < 150 and not overshoot, "a 40 degree turn takes a visible moment (%d frames) and does not overshoot" % steps)
	_check(HEAD_TURN.eased(0.5, 0.5, 1.0 / FPS, 1.0) == 0.5, "no change when already there")


func _turner_on_a_rig() -> void:
	var c := _character(0.6, Vector3(1.0, 0.0, 2.0))
	add_child(c["holder"])
	var skeleton: Skeleton3D = c["skeleton"]
	var bone: int = c["bone"]
	var holder: Node3D = c["holder"]
	_watch(skeleton, bone)
	var turner := HEAD_TURN.Turner.new()
	turner.bone = bone
	skeleton.add_child(turner)
	skeleton.modifier_callback_mode_process = Skeleton3D.MODIFIER_CALLBACK_MODE_PROCESS_IDLE
	turner.active = true
	turner.holder_basis = holder.global_basis
	turner.nudge()
	await _frames(3)
	var rest_basis := _bone_world_basis(skeleton, bone)
	var rest_origin := _bone_world_origin(skeleton, bone)
	var rest_rot := skeleton.get_bone_pose_rotation(bone)

	# Not animated: the pose the rig was given stays what the animation "left".
	turner.yaw = 0.5
	turner.pitch = 0.2
	turner.nudge()
	await _frames(3)
	var turned := _bone_world_basis(skeleton, bone)
	var delta_basis := turned * rest_basis.inverse()
	var forward_before: Vector3 = holder.global_basis * HEAD_TURN.FORWARD
	var forward_after: Vector3 = delta_basis * forward_before
	var local := holder.global_basis.inverse() * forward_after
	_check(absf(atan2(-local.x, -local.z) - 0.5) < 1e-3, "the head turns by the asked yaw about the body's up (%.4f)" % atan2(-local.x, -local.z))
	_check(absf(atan2(local.y, Vector2(local.x, local.z).length()) - 0.2) < 1e-3, "and by the asked pitch")
	_check(_bone_world_origin(skeleton, bone).distance_to(rest_origin) < 1e-5, "about the bone's own origin")
	for n in 8:
		turner.nudge()
		await _frames(1)
	var later := _bone_world_basis(skeleton, bone)
	_check(later.is_equal_approx(turned), "a pose the animation does not key is not turned again every frame")

	# Back to rest: the pose written back is the one the animation left.
	turner.yaw = 0.0
	turner.pitch = 0.0
	turner.nudge()
	await _frames(3)
	_check(skeleton.get_bone_pose_rotation(bone).is_equal_approx(rest_rot), "at rest the bone has its own pose again")
	_check(_bone_world_basis(skeleton, bone).is_equal_approx(rest_basis), "and its own world pose")

	# Animated every frame: the turn rides on top of whatever the animation keys.
	_animated_skeleton = skeleton
	_animate_bone = bone
	_animate_rot = Quaternion(Vector3(0.3, 0.8, 0.2).normalized(), 0.15) * rest_rot
	await _frames(3)
	var anim_rest := _bone_world_basis(skeleton, bone)
	turner.yaw = -0.4
	turner.pitch = -0.1
	turner.nudge()
	await _frames(3)
	var on_top := _bone_world_basis(skeleton, bone)
	await _frames(6)
	_check(_bone_world_basis(skeleton, bone).is_equal_approx(on_top), "a keyed pose is turned once, not accumulated")
	var d2 := on_top * anim_rest.inverse()
	var f2: Vector3 = holder.global_basis.inverse() * (d2 * forward_before)
	_check(absf(atan2(-f2.x, -f2.z) + 0.4) < 1e-3, "over a keyed pose, by the asked yaw (%.4f)" % atan2(-f2.x, -f2.z))
	_animate_bone = -1
	holder.queue_free()
	await _frames(2)


func _fixture(count: int) -> Dictionary:
	var module := FakeModule.new()
	add_child(module)
	var world := FakeWorld.new()
	var rigs: Array = []
	for k in count:
		var c := _character(0.0, Vector3(3.0 * k, 0.0, 0.0))
		_watch(c["skeleton"], c["bone"])
		module.add_child(c["holder"])
		module._nodes.append(c["holder"])
		rigs.append(c)
	var turn := HEAD_TURN.new()
	turn.setup(world, module)
	return {"module": module, "world": world, "turn": turn, "rigs": rigs}


func _controller() -> void:
	var f := _fixture(6)
	var module: Node = f["module"]
	var world: FakeWorld = f["world"]
	var turn = f["turn"]
	var rigs: Array = f["rigs"]
	# Entity 0 looks at entity 1; 1 looks at 0; 2 is locked; 3's headtrack is off; 4 is not a body
	# with a separate head; 5 is dead.
	for k in 6:
		world.appearance[k] = k
		world.rows[k] = {"known": true, "track": true, "model_type": "B", "why": ""}
	world.rows[3]["track"] = false
	world.rows[3]["why"] = "off"
	world.rows[4]["model_type"] = "F"
	world.dead[5] = true
	await _frames(2)
	# Move entity 1 so entity 0 has to turn about 40 degrees to the side.
	var holder0: Node3D = rigs[0]["holder"]
	var holder1: Node3D = rigs[1]["holder"]
	holder1.global_position = holder0.global_position + holder0.global_basis * Vector3(-2.5, 0.0, -3.0)
	# Entity 1 faces entity 0, a little off, so it has a turn to make as well.
	holder1.rotation.y = atan2(-2.5, -3.0) + 0.3
	var rest_pose := (rigs[0]["skeleton"] as Skeleton3D).get_bone_pose_rotation(rigs[0]["bone"])
	var rest_world0: Basis = _bone_world_basis(rigs[0]["skeleton"], rigs[0]["bone"])
	world.targets = PackedInt32Array([1, 0, -2, 0, 0, 0])
	turn.update(1.0 / FPS)
	await _frames(1)
	var first_angle := absf(float(turn._states[0]["yaw"]))
	_check(first_angle > 0.0 and first_angle < 0.07, "the first frame of a turn moves the head a little (%.4f rad), no snap" % first_angle)
	for n in 120:
		turn.update(1.0 / FPS)
		await _frames(1)
	var want0 := HEAD_TURN.limited(HEAD_TURN.angles(holder0.global_basis, turn._rig(0)["turner"].bone_world(), turn._eye(1)))
	_check(absf(float(turn._states[0]["yaw"]) - want0.x) < 0.01 and absf(want0.x) > 0.5, "entity 0 faces its target (%.3f of %.3f rad)" % [float(turn._states[0]["yaw"]), want0.x])
	_check(absf(want0.x) <= deg_to_rad(40.0) + 1e-6, "inside the range here")
	var d0: Basis = _bone_world_basis(rigs[0]["skeleton"], rigs[0]["bone"]) * rest_world0.inverse()
	var f0: Vector3 = holder0.global_basis.inverse() * (d0 * (holder0.global_basis * HEAD_TURN.FORWARD))
	_check(absf(atan2(-f0.x, -f0.z) - want0.x) < 0.02, "and the head bone really is turned that far in the world (%.3f)" % atan2(-f0.x, -f0.z))
	_check(turn._states.has(1) and not turn._states.has(2) and not turn._states.has(3) and not turn._states.has(4) and not turn._states.has(5), "only the two that may turn are turned")
	_check(turn.stats["turned"] == 2 and turn.stats["locked"] == 1 and turn.stats["headtrack"] == 1 and turn.stats["non_humanoid"] == 1 and turn.stats["dead"] == 1, "each refusal is counted once: %s" % [turn.stats])
	_check(not (rigs[3]["skeleton"] as Skeleton3D).has_node("HeadTurner"), "a head with headtrack off gets no modifier")
	# A stunt takes entity 1: it eases to rest and is counted.
	module._in_area_space[1] = true
	for n in 90:
		turn.update(1.0 / FPS)
		await _frames(1)
	_check(not turn._states.has(1) and turn.stats["content_owned"] == 1, "an entity a stunt drives is let go of and counted")
	_check(not (turn._rigs[1]["turner"] as Node).get("active"), "its modifier is off")
	# The conversation ends.
	world.targets = PackedInt32Array()
	for n in 60:
		turn.update(1.0 / FPS)
		await _frames(1)
	_check(turn._states.is_empty(), "every head is back at rest when the conversation ends")
	var skeleton0: Skeleton3D = rigs[0]["skeleton"]
	_check(skeleton0.get_bone_pose_rotation(rigs[0]["bone"]).is_equal_approx(rest_pose), "and the bone has its own pose again")
	_check(_bone_world_basis(skeleton0, rigs[0]["bone"]).is_equal_approx(rest_world0), "and the world pose of the head is what it was before the conversation")
	_check(turn._rigs[0]["turner"].active == false, "with the modifier switched off")
	module.queue_free()
	await _frames(2)
