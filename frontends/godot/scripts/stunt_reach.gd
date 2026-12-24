# SPDX-License-Identifier: GPL-3.0-or-later
#
# Hands that meet in an animated cutscene (a handshake) on bodies of other proportions than the
# ones the cutscene was made for. A stunt clip is made on its stunt model's own skeleton; played on
# a smaller or larger body the same joint angles put the hand elsewhere (the Dantooine training
# montage: a small female body's hand 16 cm from Zhar's, the animation's 6 cm).
#
# For every actor a stunt clip drives, a hidden copy of the stunt model (the "ghost") plays the same
# clip at the same time: its hand nodes are where the animator put the hands. Where two actors'
# ghost hands come close (a contact), each arm is bent (`arm_reach.gd`) so its wrist goes where
# the ghost's is. Nothing is decided here: a body whose hands already land there is not changed, and
# hands that never come close in the animation are left alone. Presentation only.
extends RefCounted

const ARM_REACH := preload("res://scripts/arm_reach.gd")

## Ghost hands this close are a contact (full reach); from CONTACT_NONE on, none; between, eased.
const CONTACT_FULL := 0.10
const CONTACT_NONE := 0.13
## [hand node, shoulder, elbow, wrist] of each arm, as the models name them.
const ARMS := [["rhand", "rbicep_g", "rforearm_g", "rhand_g"], ["lhand", "lbicep_g", "lforearm_g", "lhand_g"]]

## Where the ghosts live: hidden, at the area origin (a stunt clip is in area space).
var holder: Node3D
## name -> Node3D (a fresh copy of the converted model) or null.
var load_model: Callable
## Arms bent in the last update, and the largest goal weight given.
var reaching := 0
var ghosts_made := 0

var _ghosts := {}   # key -> {"model": String, "node": Node3D, "player": AnimationPlayer}
var _reach := {}    # key -> {"skeleton": Skeleton3D, "modifier": ARM_REACH, "arms": [arm index or -1, ...]}


func setup(parent: Node, loader: Callable) -> void:
	holder = Node3D.new()
	holder.name = "StuntReachGhosts"
	holder.visible = false
	parent.add_child(holder)
	load_model = loader


## `actors`: one Dictionary per actor a stunt clip drives this frame:
## {"key": Variant, "body": Node3D (the drawn body's root), "stunt": String (stunt model),
##  "clip": String, "time": float (seconds into the clip)}.
func update(actors: Array) -> void:
	reaching = 0
	var live := {}
	var hands: Array = []   # per actor: [[hand node pos, wrist pos] or null per arm]
	for a in actors:
		live[a.key] = true
		hands.append(_ghost_hands(a))
	for i in actors.size():
		var a: Dictionary = actors[i]
		var weights := PackedFloat32Array()
		var goals: Array[Vector3] = []
		for k in ARMS.size():
			var mine: Variant = hands[i][k] if hands[i] != null else null
			var w := 0.0
			if mine != null:
				for j in actors.size():
					if j == i or hands[j] == null:
						continue
					for other in hands[j]:
						if other != null:
							w = maxf(w, contact_weight((mine[0] as Vector3).distance_to(other[0])))
			weights.append(w)
			goals.append(mine[1] if mine != null else Vector3.ZERO)
		_set_goals(a, goals, weights)
	for key in _ghosts.keys():
		if not live.has(key):
			release(key)
	for key in _reach.keys():
		if not live.has(key):
			release(key)


## The share of the way to the ghost's wrist for ghost hands `d` metres apart.
static func contact_weight(d: float) -> float:
	return clampf((CONTACT_NONE - d) / (CONTACT_NONE - CONTACT_FULL), 0.0, 1.0)


## Forgets actor `key`: its ghost goes, its arms are its animation's again.
func release(key: Variant) -> void:
	var g: Dictionary = _ghosts.get(key, {})
	_ghosts.erase(key)
	if g.has("node") and is_instance_valid(g.node):
		(g.node as Node).queue_free()
	var r: Dictionary = _reach.get(key, {})
	_reach.erase(key)
	if r.has("modifier") and is_instance_valid(r.modifier):
		(r.modifier as Node).queue_free()


func clear() -> void:
	for key in _ghosts.keys():
		release(key)
	for key in _reach.keys():
		release(key)


## The ghost's [hand node, wrist] world positions per arm at the actor's clip time, or null
## when its stunt model has no ghost or no such clip.
func _ghost_hands(a: Dictionary) -> Variant:
	var g := _ghost(a.key, a.stunt)
	if g.is_empty():
		return null
	var player: AnimationPlayer = g.player
	var clip: String = a.clip
	if not player.has_animation(clip):
		return null
	if player.assigned_animation != clip:
		player.play(clip, 0.0)
	player.seek(a.time, true)
	player.pause()
	var node: Node3D = g.node
	var body: Node3D = a.body
	if is_instance_valid(body):
		node.global_transform = body.global_transform
	var out: Array = []
	for arm in ARMS:
		var hand := _find(node, arm[0])
		out.append([hand.global_position, hand.global_position] if hand != null else null)
	return out


func _ghost(key: Variant, stunt: String) -> Dictionary:
	var g: Dictionary = _ghosts.get(key, {})
	if not g.is_empty() and g.model == stunt:
		if g.get("missing", false):
			return {}  # no such model: not looked up again every frame
		if is_instance_valid(g.node):
			return g
	if not g.is_empty():
		release(key)
	if stunt == "" or not load_model.is_valid():
		return {}
	var node: Node3D = load_model.call(stunt)
	if node == null:
		_ghosts[key] = {"model": stunt, "node": null, "player": null, "missing": true}
		return {}
	var players := node.find_children("*", "AnimationPlayer", true, false)
	if players.is_empty():
		node.free()
		_ghosts[key] = {"model": stunt, "node": null, "player": null, "missing": true}
		return {}
	holder.add_child(node)
	ghosts_made += 1
	g = {"model": stunt, "node": node, "player": players[0]}
	_ghosts[key] = g
	return g


func _set_goals(a: Dictionary, goals: Array[Vector3], weights: PackedFloat32Array) -> void:
	var r: Dictionary = _reach.get(a.key, {})
	var body: Node3D = a.body
	if r.is_empty() or not is_instance_valid(r.modifier) or not is_instance_valid(r.skeleton) or not body.is_ancestor_of(r.skeleton):
		if weights.is_empty() or weights[0] + weights[1] <= 0.0:
			return
		r = _make_reach(a.key, body)
		if r.is_empty():
			return
	var m: ARM_REACH = r.modifier
	var arms: Array = r.arms
	for k in arms.size():
		var slot: int = arms[k]
		if slot < 0:
			continue
		m.goals[slot] = goals[k]
		m.weights[slot] = weights[k]
		if weights[k] > 0.0:
			reaching += 1


func _make_reach(key: Variant, body: Node3D) -> Dictionary:
	release_reach(key)
	for s in body.find_children("*", "Skeleton3D", true, false):
		var skeleton := s as Skeleton3D
		var m := ARM_REACH.new()
		m.name = "ArmReach"
		var arms: Array = []
		for arm in ARMS:
			var slot := m.arms.size()
			if m.add_arm(skeleton, arm[1], arm[2], arm[3]):
				m.hand_offsets[slot] = _hand_offset(body, skeleton, arm[0], arm[3])
				arms.append(slot)
			else:
				arms.append(-1)
		if m.arms.is_empty():
			m.free()
			continue
		skeleton.add_child(m)
		var r := {"skeleton": skeleton, "modifier": m, "arms": arms}
		_reach[key] = r
		return r
	return {}


func release_reach(key: Variant) -> void:
	var r: Dictionary = _reach.get(key, {})
	_reach.erase(key)
	if r.has("modifier") and is_instance_valid(r.modifier):
		(r.modifier as Node).queue_free()


## Where the body's hand node `hand` sits in the space of its wrist bone `wrist`: the model keeps it
## under a bone attachment of that bone. Zero (the wrist) when it is not found so.
static func _hand_offset(body: Node3D, skeleton: Skeleton3D, hand: String, wrist: String) -> Vector3:
	var node := _find(body, hand)
	if node == null:
		return Vector3.ZERO
	var parent := node.get_parent()
	if parent is BoneAttachment3D and String((parent as BoneAttachment3D).bone_name) == wrist:
		return node.transform.origin
	# Otherwise from where both are now (same skeleton, same frame).
	var bone := skeleton.find_bone(wrist)
	var world := skeleton.global_transform * skeleton.get_bone_global_pose(bone)
	return world.affine_inverse() * node.global_position


## The arm modifier of actor `key` (tests): null when none was made.
func modifier_of(key: Variant) -> Variant:
	var r: Dictionary = _reach.get(key, {})
	return r.get("modifier", null)


static func _find(root: Node, name: String) -> Node3D:
	if String(root.name).to_lower() == name:
		return root as Node3D
	return root.find_child(name, true, false) as Node3D
