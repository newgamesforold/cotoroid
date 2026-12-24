# SPDX-License-Identifier: GPL-3.0-or-later
#
# Flat floor pieces of a room model that lie in one plane and overlap (a panel laid over a larger
# floor, at exactly the same height). Their depth is equal, so a depth buffer picks one or the
# other per pixel by rounding: a sawtooth edge that crawls as the camera turns (seen on
# the stage of the Lower City cantina). The model's own order says which belongs on
# top, the later node, so each later piece is lifted by a hair. Presentation only: the walkmesh is
# the core's and does not move.
extends RefCounted

## Metres one layer is lifted: enough to separate depths near the camera, too little to see.
const LIFT := 0.002
## A mesh thicker than this, in metres, is not a flat piece.
const FLAT := 0.0005
## Two pieces within this of each other, in metres, are in one plane.
const SAME_PLANE := 0.0005


## Lifts the overlapping flat pieces under `room`, which must be in the tree. Returns how many moved.
static func separate(room: Node3D) -> int:
	var flats: Array = []
	var moved := 0
	for found in room.find_children("*", "MeshInstance3D", true, false):
		var mi := found as MeshInstance3D
		if mi == null or mi.mesh == null:
			continue
		var box: AABB = mi.global_transform * mi.mesh.get_aabb()
		if box.size.y > FLAT:
			continue
		var rank := 0
		for other in flats:
			if absf(other["box"].position.y - box.position.y) <= SAME_PLANE and _overlap(other["box"], box):
				rank = maxi(rank, int(other["rank"]) + 1)
		flats.append({"box": box, "rank": rank})
		if rank > 0:
			mi.global_position.y += LIFT * float(rank)
			moved += 1
	return moved


# Whether two boxes share an area on the ground plane (touching along an edge does not count).
static func _overlap(a: AABB, b: AABB) -> bool:
	return a.position.x < b.end.x and b.position.x < a.end.x and a.position.z < b.end.z and b.position.z < a.end.z
