# SPDX-License-Identifier: GPL-3.0-or-later
#
# A creature the party leader walks through fades to see-through (ADR-0015
# amendment 10). There is no shove animation, so the core lists the creatures the leader is
# passing (the snapshot's `passing`, via `entity_passed_through`) and this fades their whole
# model while they are listed: it goes to OPACITY_PASSED over FADE_OUT_SECONDS and returns to
# opaque over FADE_IN_SECONDS once the leader is clear. Presentation only; the core never reads
# it. It sets `GeometryInstance3D.transparency` on every mesh under the entity's holder (the
# body, the head, weapons on their hooks, gear), so it neither touches the materials (the glow,
# fade and light tracks of mesh_fx.gd, combat_fx.gd's own effects) nor the hover halo
# (`material_overlay`) or the click box (bones and bounds). The shadow is left as it is: the
# creature keeps its footprint on the ground. Meshes that are not part of the model are skipped
# (name tags, debug dots, projectile quads, the halo beacon).
extends RefCounted

## How opaque a passed creature is at the most.
const OPACITY_PASSED := 0.38
## Seconds to fade out when the leader starts to pass, and to fade back in when it is clear.
const FADE_OUT_SECONDS := 0.2
const FADE_IN_SECONDS := 0.3

const PICK_HALO := preload("res://scripts/pick_halo.gd")

# Entity index -> its current transparency (0 opaque .. 1 - OPACITY_PASSED); absent while opaque.
var _transparency := {}


## The transparency after `delta` seconds when the creature is `passed` now, from `current`.
static func next_transparency(current: float, passed: bool, delta: float) -> float:
	var most := 1.0 - OPACITY_PASSED
	if passed:
		return minf(current + most / FADE_OUT_SECONDS * delta, most)
	return maxf(current - most / FADE_IN_SECONDS * delta, 0.0)


## Whether a node is part of the entity's model (a mesh to fade).
static func fades(node: Node) -> bool:
	if not (node is GeometryInstance3D) or node is Label3D:
		return false
	if node.is_in_group(PICK_HALO.MARKER_GROUP):
		return false
	return not (node.name.begins_with(PICK_HALO.EMITTER_PREFIX) or node.name == PICK_HALO.BEACON_NAME)


## Fades the entities `world` says are passed through. `nodes` are the entity holders by index.
func update(world: Object, nodes: Array, delta: float) -> void:
	# Only the entities being passed through and those still fading back need a look: the core
	# lists the first in one call when the world offers it.
	var indices: Array = []
	if world.has_method("passing_indices"):
		var passing := {}
		for i in world.passing_indices():
			passing[int(i)] = true
		for i in _transparency:
			passing[int(i)] = true
		indices = passing.keys()
	else:
		indices = range(nodes.size())
	for i in indices:
		if i < 0 or i >= nodes.size():
			continue
		var node: Node3D = nodes[i]
		if node == null or not is_instance_valid(node):
			continue
		var passed: bool = world.entity_alive(i) and world.entity_passed_through(i)
		if not passed and not _transparency.has(i):
			continue
		var value := next_transparency(float(_transparency.get(i, 0.0)), passed, delta)
		if value <= 0.0:
			_transparency.erase(i)
		else:
			_transparency[i] = value
		_apply(node, value)


## Entity `i`'s current transparency (0 while opaque).
func transparency_of(i: int) -> float:
	return float(_transparency.get(i, 0.0))


func _apply(holder: Node3D, value: float) -> void:
	for node in holder.find_children("*", "GeometryInstance3D", true, false):
		if fades(node):
			(node as GeometryInstance3D).transparency = value
