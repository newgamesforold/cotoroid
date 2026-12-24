# SPDX-License-Identifier: GPL-3.0-or-later
#
# Head turning in conversations (effects-gaps). A character
# that takes part in a conversation turns its head toward whoever is speaking (the speaker looks
# at the node's listener, else at the player). The original's data give the limits (headtrack.2da defaults
# 40 degrees yaw, 30 pitch) and the 0.25 blend; the rest (speed caps, REST_BEYOND) is ours.
#
# What decides, and where:
#   the core            who takes part and whom each head follows (CotoroidWorld.head_look_targets),
#                       and whether a script locked the head (SetLockHeadFollowInDialog, -2)
#   appearance.2da      `headtrack` says which creatures may do it (CotoroidWorld.head_track_row);
#                       `modeltype` B is a body with a separate head model, the only rig turned
#   this script         the angles, their smoothing and the bone; presentation only, in Godot
#
# The pose: a SkeletonModifier3D on the head model's skeleton turns its `hturn_g` bone (the
# model's own head-turn joint; `head_g` when a rig has none) over whatever the animation did that
# frame, so talk clips, lip sync and idle sway play underneath. The body is never turned. The
# angles are measured from the body's facing: up to MAX_YAW (40 degrees) sideways and
# MAX_PITCH (30 degrees) up or down, moved at a limited speed and eased so a head never snaps. A
# target behind the character (more than REST_BEYOND from its facing) is not followed: the head
# stays at rest rather than twisting round. `appearance.2da` `head_arc_h` / `head_arc_v` are not used.
# SetLockHeadFollowInDialog TRUE clears the look-at target at once (the core sends -2: the wanted
# angle is zero and the head eases back).
#
# It leaves alone, and counts in `stats`: a locked head ("locked"), a creature whose headtrack is
# 0 or unset or whose table row is unknown ("headtrack"), a rig that is not a body with a separate
# head ("non_humanoid"), a body with no head model ("no_head"), a head with no usable bone
# ("no_bone"), an entity a stunt or an animated camera shot drives ("content_owned"), and a
# dead one ("dead"). Each is counted once per entity per conversation. When the conversation
# ends every head eases back to rest within a fraction of a second and the modifier switches off.
extends RefCounted

const ARMOUR_BODIES := preload("res://scripts/armour_bodies.gd")

## The farthest a head turns sideways and up or down from the body's facing, radians: the defaults
## the original uses when `headtrack.2da` has no row (40 and 30 degrees; replaces
## an earlier provisional 70). The 2DA's own column names are not known here, so its
## limits are not read yet (the defaults apply to every creature).
const MAX_YAW := deg_to_rad(40.0)
const MAX_PITCH := deg_to_rad(30.0)
## While its head covers the partner, a body holds still when the partner is within MAX_YAW of its
## facing, and otherwise turns only enough to bring the partner to BODY_MARGIN inside that range (a
## behaviour description of the original's conversation facing, provisional). BODY_MARGIN is ours.
const BODY_MARGIN := deg_to_rad(5.0)
## A target farther round than this (from the body's facing) is not followed.
const REST_BEYOND := deg_to_rad(110.0)
## The head blends toward its target by 0.25 of the gap per frame (60 frames a
## second; scaled to the real frame time), and the fastest it may move (rad/s).
const BLEND := 0.25
const BLEND_FPS := 60.0
const MAX_YAW_RATE := 3.5
const MAX_PITCH_RATE := 2.5
## Below this the head counts as at rest, radians.
const REST_EPSILON := 0.002
## Where a head is taken to be when its model has no usable bone: metres above the origin.
const FALLBACK_HEAD_HEIGHT := 1.6
const TURN_BONES := ["hturn_g", "head_g"]
const EYE_BONE := "head_g"
## Where a body looks in its holder's frame: -Z. The core's facing 0 looks along its +Y
## (`cotoroid-core/src/angle.rs`), which is Godot's -Z, and `holder.rotation.y` is that facing as a
## counter-clockwise yaw. (Measuring from +X put every target a quarter turn off: heads swung to
## their side limit, away from the speaker.)
const FORWARD := Vector3(0.0, 0.0, -1.0)


## The modifier that turns one head. It is given the angles (relative to the body's facing, in the
## holder's frame) and the holder's world basis; it rotates `bone` about its own origin by that
## much in world space, on top of the pose the animation left.
class Turner extends SkeletonModifier3D:
	var bone := -1
	var yaw := 0.0
	var pitch := 0.0
	var holder_basis := Basis.IDENTITY
	# The bone's rotation before this modifier touched it, and what it wrote: when the animation
	# did not key the bone this frame the pose is still what was written, and the base must not be
	# turned a second time.
	var _base := Quaternion.IDENTITY
	var _written := Quaternion.IDENTITY
	var _has_written := false

	func _process_modification_with_delta(_delta: float) -> void:
		var skeleton := get_skeleton()
		if skeleton == null or bone < 0 or bone >= skeleton.get_bone_count():
			return
		var rot := skeleton.get_bone_pose_rotation(bone)
		if _has_written and rot.is_equal_approx(_written):
			rot = _base
		_base = rot
		if absf(yaw) < 0.002 and absf(pitch) < 0.002:
			if _has_written:
				skeleton.set_bone_pose_rotation(bone, rot)
				_has_written = false
			return
		var parent := skeleton.get_bone_parent(bone)
		var p := Basis.IDENTITY
		if parent >= 0:
			p = skeleton.get_bone_global_pose(parent).basis.orthonormalized()
		var s := skeleton.global_transform.basis.orthonormalized()
		var hb := holder_basis.orthonormalized()
		var r_holder := Basis(Vector3.UP, yaw)
		var axis := (r_holder * FORWARD).cross(Vector3.UP)
		if axis.length() > 0.000001:
			r_holder = Basis(axis.normalized(), pitch) * r_holder
		# World rotation -> skeleton space -> the bone's parent space.
		var r_skeleton := s.inverse() * (hb * r_holder * hb.inverse()) * s
		var local := p.inverse() * r_skeleton * p * Basis(rot)
		var out := local.get_rotation_quaternion()
		skeleton.set_bone_pose_rotation(bone, out)
		_written = out
		_has_written = true

	## Marks the skeleton as changed, so its modifiers run this frame: a head model with no clip
	## playing would otherwise not be updated, and the turn would not show.
	func nudge() -> void:
		var skeleton := get_skeleton()
		if skeleton != null and bone >= 0 and bone < skeleton.get_bone_count():
			skeleton.set_bone_pose_rotation(bone, skeleton.get_bone_pose_rotation(bone))

	## The bone's world position now.
	func bone_world() -> Vector3:
		var skeleton := get_skeleton()
		if skeleton == null or bone < 0 or bone >= skeleton.get_bone_count():
			return Vector3.ZERO
		return skeleton.global_transform * skeleton.get_bone_global_pose(bone).origin


var stats := {
	"turned": 0, "locked": 0, "headtrack": 0, "non_humanoid": 0, "no_head": 0, "no_bone": 0,
	"content_owned": 0, "dead": 0,
}

var _world: Object
var _module: Node
# Entity index -> {"yaw", "pitch", "turner"} while the head is away from rest.
var _states := {}
# Entity index -> the rig found for its head node: {"head": instance id, "turner", "eye"} or
# {"head": id, "why": reason}.
var _rigs := {}
# appearance row -> world.head_track_row() answer.
var _rows := {}
# "index:reason" already counted in this conversation.
var _noted := {}
# Entity index -> true while its head covers its partner this frame (the body may hold: `body_aim`).
var _covering := {}


func setup(world: Object, module: Node) -> void:
	_world = world
	_module = module


## Forgets every entity (a module change frees the nodes).
func reset() -> void:
	_states.clear()
	_covering.clear()
	_rigs.clear()
	_noted.clear()


## Whether entity `i`'s head follows its partner now, so its body need not face the partner.
func covers(i: int) -> bool:
	return bool(_covering.get(i, false))


# ------------------------------------------------------------------------------ pure maths

## The yaw (radians, the body's own convention) a body at `drawn` aims for when its head covers the
## partner that stands at `wanted`: `drawn` itself while the partner is within MAX_YAW of it, else the
## yaw that leaves the partner BODY_MARGIN inside the head's range.
static func body_aim(drawn: float, wanted: float) -> float:
	var off := wrapf(wanted - drawn, -PI, PI)
	if absf(off) <= MAX_YAW:
		return drawn
	return drawn + off - signf(off) * (MAX_YAW - BODY_MARGIN)


## The yaw and pitch (radians) from a body whose world basis is `holder_basis`, standing at
## `head_pos`, to `target_pos`: yaw positive turns left, toward -X of the holder (the body faces
## FORWARD, -Z; up is +Y), pitch positive looks up. Not limited.
static func angles(holder_basis: Basis, head_pos: Vector3, target_pos: Vector3) -> Vector2:
	var d := holder_basis.orthonormalized().inverse() * (target_pos - head_pos)
	return Vector2(atan2(-d.x, -d.z), atan2(d.y, Vector2(d.x, d.z).length()))


## `wanted` (from `angles`) within what a human head does: clamped to MAX_YAW and MAX_PITCH, and
## the rest pose when the target is farther round than REST_BEYOND.
static func limited(wanted: Vector2) -> Vector2:
	if absf(wanted.x) > REST_BEYOND:
		return Vector2.ZERO
	return Vector2(clampf(wanted.x, -MAX_YAW, MAX_YAW), clampf(wanted.y, -MAX_PITCH, MAX_PITCH))


## One step of `current` toward `target`: eased, and never faster than `max_rate`.
static func eased(current: float, target: float, delta: float, max_rate: float) -> float:
	var dt := clampf(delta, 0.0, 0.1)
	var step := (target - current) * (1.0 - pow(1.0 - BLEND, dt * BLEND_FPS))
	var cap := max_rate * dt
	return current + clampf(step, -cap, cap)


# ------------------------------------------------------------------------------ per frame

## Call once a frame, after the entities were posed.
func update(delta: float) -> void:
	var targets: PackedInt32Array = _world.head_look_targets()
	if targets.is_empty() and _states.is_empty():
		_noted.clear()
		return
	var seen := {}
	for i in targets.size():
		if targets[i] == -1:
			continue
		seen[i] = true
		_follow(i, int(targets[i]), delta)
	for i in _states.keys():
		if not seen.has(i):
			_follow(i, -1, delta)
	if targets.is_empty():
		_noted.clear()


# Entity `i` follows entity `target` (-1: nobody, -2: locked).
func _follow(i: int, target: int, delta: float) -> void:
	var wanted := Vector2.ZERO
	var why := ""
	if target == -2:
		why = "locked"
	elif target >= 0:
		why = _refusal(i)
	var turner: Turner = null
	if target >= 0 and why == "":
		turner = _turner(i)
		if turner == null:
			why = String(_rigs.get(i, {}).get("why", "no_bone"))
	if why != "":
		_note(i, why)
	if turner != null and target < _module._nodes.size():
		var holder: Node3D = _module._nodes[i]
		wanted = limited(angles(holder.global_basis, turner.bone_world(), _eye(target)))
	_covering[i] = turner != null and target >= 0 and why == ""
	var state: Dictionary = _states.get(i, {})
	if state.is_empty():
		if wanted == Vector2.ZERO or turner == null:
			return
		state = {"yaw": 0.0, "pitch": 0.0, "turner": turner}
		_states[i] = state
		_note(i, "turned")
	var yaw: float = eased(float(state["yaw"]), wanted.x, delta, MAX_YAW_RATE)
	var pitch: float = eased(float(state["pitch"]), wanted.y, delta, MAX_PITCH_RATE)
	state["yaw"] = yaw
	state["pitch"] = pitch
	var mod: Turner = state["turner"]
	if not is_instance_valid(mod):
		_states.erase(i)
		return
	if i < _module._nodes.size() and _module._nodes[i] != null:
		mod.holder_basis = _module._nodes[i].global_basis
	if wanted == Vector2.ZERO and absf(yaw) < REST_EPSILON and absf(pitch) < REST_EPSILON:
		# At rest. The modifier runs once with zero angles and writes the untouched pose back;
		# the next frame switches it off.
		if state.get("rest", false):
			mod.active = false
			_states.erase(i)
			return
		state["rest"] = true
		mod.yaw = 0.0
		mod.pitch = 0.0
		mod.nudge()
		return
	state["rest"] = false
	mod.yaw = yaw
	mod.pitch = pitch
	mod.active = true
	mod.nudge()


# Why entity `i` may not turn now, "" when it may.
func _refusal(i: int) -> String:
	if not _world.entity_alive(i):
		return "dead"
	if _world.entity_is_staged(i) or _module._in_area_space.get(i, false):
		return "content_owned"
	var last_kind: String = _module._content_camera.last_kind if _module._content_camera != null else ""
	if last_kind == "animated":
		return "content_owned"
	var row := _row(int(_world.entity_appearance(i)))
	if not bool(row.get("track", false)):
		return "headtrack"
	if String(row.get("model_type", "")) != "B":
		return "non_humanoid"
	return ""


func _row(appearance: int) -> Dictionary:
	if not _rows.has(appearance):
		_rows[appearance] = _world.head_track_row(appearance)
	return _rows[appearance]


func _note(i: int, why: String) -> void:
	var key := "%d:%s" % [i, why]
	if _noted.has(key):
		return
	_noted[key] = true
	stats[why] = int(stats.get(why, 0)) + 1


# The modifier of entity `i`'s head (created on first use), or null with the reason in `_rigs`.
func _turner(i: int) -> Turner:
	return _rig(i).get("turner", null)


# Where entity `i`'s head is: its head bone, else a point above its origin.
func _eye(i: int) -> Vector3:
	var eye: Turner = _rig(i).get("eye", null)
	if eye != null and is_instance_valid(eye):
		return eye.bone_world()
	if i < _module._nodes.size() and _module._nodes[i] != null:
		return _module._nodes[i].global_position + Vector3(0.0, FALLBACK_HEAD_HEIGHT, 0.0)
	return Vector3.ZERO


# The rig of entity `i`'s head model, found once per head node.
func _rig(i: int) -> Dictionary:
	if i < 0 or i >= _module._nodes.size() or _module._nodes[i] == null:
		return {}
	var head := ARMOUR_BODIES.head_on(_module._nodes[i])
	var known: Dictionary = _rigs.get(i, {})
	if head == null:
		if known.get("head", 0) != -1:
			_rigs[i] = {"head": -1, "why": "no_head"}
		return _rigs[i]
	var current: bool = known.get("head", 0) == head.get_instance_id()
	if current and (not known.has("turner") or is_instance_valid(known["turner"])):
		return known
	var rig := {"head": head.get_instance_id(), "why": "no_bone"}
	for skeleton: Skeleton3D in head.find_children("*", "Skeleton3D", true, false):
		var bone := -1
		for bone_name in TURN_BONES:
			bone = skeleton.find_bone(bone_name)
			if bone >= 0:
				break
		if bone < 0:
			continue
		var turner := Turner.new()
		turner.name = "HeadTurner"
		turner.bone = bone
		turner.active = false
		skeleton.add_child(turner)
		skeleton.modifier_callback_mode_process = Skeleton3D.MODIFIER_CALLBACK_MODE_PROCESS_IDLE
		rig["turner"] = turner
		rig.erase("why")
		# A second, never-active modifier only reads the position of the head bone, for the
		# others to look at.
		var eye_bone := skeleton.find_bone(EYE_BONE)
		if eye_bone >= 0:
			var eye := Turner.new()
			eye.name = "HeadEye"
			eye.bone = eye_bone
			eye.active = false
			skeleton.add_child(eye)
			rig["eye"] = eye
		break
	_rigs[i] = rig
	return rig
