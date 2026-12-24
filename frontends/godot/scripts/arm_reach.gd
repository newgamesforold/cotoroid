# SPDX-License-Identifier: GPL-3.0-or-later
#
# Bends an arm so its wrist reaches a point: a two-bone solve (shoulder and elbow) run after the
# animation every frame, as a SkeletonModifier3D under the body's skeleton. Presentation only: the
# core never sees it. `stunt_reach.gd` sets the goals during a contact in an animated cutscene
# (a handshake), so a body of other proportions than the one the cutscene was made for still
# reaches the other actor's hand.
extends SkeletonModifier3D

## One arm: [upper, lower, end] bone indices (shoulder, elbow, wrist).
var arms: Array = []
## Per arm: the goal of its hand point in world space and how far towards it to go (0 leaves the
## arm alone). The hand point is `hand_offsets[k]` in the wrist bone's space (the model's hand
## node, which is what meets another hand; zero: the wrist itself).
var goals: Array[Vector3] = []
var hand_offsets: Array[Vector3] = []
var weights: PackedFloat32Array = PackedFloat32Array()
## Per arm, after the last solve: the distance from the hand point to its goal (metres, world).
var misses: PackedFloat32Array = PackedFloat32Array()
## A hand farther than `limit` (+ `fade`, easing out) from its goal is left alone: the arm would
## have to stretch or fold more than looks natural.
var limit := 0.20
var fade := 0.05


## Adds the arm whose bones are named `upper`, `lower`, `end`; false when the skeleton lacks one.
func add_arm(skeleton: Skeleton3D, upper: String, lower: String, end: String) -> bool:
	var ids := [skeleton.find_bone(upper), skeleton.find_bone(lower), skeleton.find_bone(end)]
	if ids.has(-1):
		return false
	arms.append(ids)
	goals.append(Vector3.ZERO)
	hand_offsets.append(Vector3.ZERO)
	weights.append(0.0)
	misses.append(0.0)
	return true


func _process_modification_with_delta(_delta: float) -> void:
	var skeleton := get_skeleton()
	if skeleton == null:
		return
	var to_local := skeleton.global_transform.affine_inverse()
	for k in arms.size():
		var w := weights[k]
		var bones: Array = arms[k]
		var goal := to_local * goals[k]
		var hand := _hand_point(skeleton, bones[2], hand_offsets[k])
		var gap := hand.distance_to(goal) * skeleton.global_transform.basis.get_scale().x
		w *= clampf((limit + fade - gap) / maxf(fade, 0.0001), 0.0, 1.0)
		if w > 0.0:
			var want := hand.lerp(goal, clampf(w, 0.0, 1.0))
			# The wrist goes where it puts the hand point on `want`; turning the forearm also
			# turns the hand point about the wrist, so a second pass takes up what is left.
			for _pass in 2:
				var wrist := skeleton.get_bone_global_pose(bones[2]).origin
				hand = _hand_point(skeleton, bones[2], hand_offsets[k])
				solve(skeleton, bones[0], bones[1], bones[2], wrist + (want - hand))
			hand = _hand_point(skeleton, bones[2], hand_offsets[k])
		misses[k] = (skeleton.global_transform * hand).distance_to(goals[k])


static func _hand_point(skeleton: Skeleton3D, wrist: int, offset: Vector3) -> Vector3:
	return skeleton.get_bone_global_pose(wrist) * offset


## Turns bone `upper` about its origin and then bone `lower` about its origin so that the origin of
## `end` lands on `goal` (skeleton space), the elbow staying on the side it bends to. A goal out of
## reach is reached as far as the arm stretches.
static func solve(skeleton: Skeleton3D, upper: int, lower: int, end: int, goal: Vector3) -> void:
	var up := skeleton.get_bone_global_pose(upper)
	var s := up.origin
	var e := skeleton.get_bone_global_pose(lower).origin
	var h := skeleton.get_bone_global_pose(end).origin
	var a := s.distance_to(e)
	var b := e.distance_to(h)
	var to_goal := goal - s
	if a < 0.0001 or b < 0.0001 or to_goal.length() < 0.0001:
		return
	var dist := clampf(to_goal.length(), absf(a - b) + 0.0001, a + b - 0.0001)
	var dir := to_goal.normalized()
	# The bend stays on the elbow's side of the shoulder-to-goal line.
	var se := e - s
	var side := se - dir * se.dot(dir)
	if side.length_squared() < 0.00000001:
		side = (h - s).cross(dir).cross(dir)
		if side.length_squared() < 0.00000001:
			return
	side = side.normalized()
	var cos_a := clampf((a * a + dist * dist - b * b) / (2.0 * a * dist), -1.0, 1.0)
	var elbow := s + a * (dir * cos_a + side * sqrt(maxf(0.0, 1.0 - cos_a * cos_a)))
	var turn_upper := Quaternion(se.normalized(), (elbow - s).normalized())
	skeleton.set_bone_global_pose(upper, Transform3D(Basis(turn_upper) * up.basis, s))
	var lo := skeleton.get_bone_global_pose(lower)
	var wrist := skeleton.get_bone_global_pose(end).origin
	var reach := s + dir * dist
	var from := wrist - lo.origin
	var to := reach - lo.origin
	if from.length_squared() < 0.00000001 or to.length_squared() < 0.00000001:
		return
	var turn_lower := Quaternion(from.normalized(), to.normalized())
	skeleton.set_bone_global_pose(lower, Transform3D(Basis(turn_lower) * lo.basis, lo.origin))
