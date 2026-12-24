# SPDX-License-Identifier: GPL-3.0-or-later
#
# Which hostile creature F and Shift+F select (combat interface, ADR-0047). Presentation
# only: the core's `hp_bars()` lists the living creatures the leader regards as hostile; this
# keeps the ones the player can see (drawn, in front of the camera and on screen, and with a clear
# line of sight from the leader as the core reports it, `in_line_of_sight`: the frontend works no
# sight out itself) and puts the nearest to the camera first. Auto-next and F both use it, so they
# agree.
extends RefCounted


## The indices of the visible hostile creatures, nearest to `camera` first. `node_of` is a
## Callable(index) -> Node3D (or null).
static func visible_hostiles(world: Object, camera: Camera3D, node_of: Callable) -> Array:
	var found: Array = []
	if camera == null:
		return found
	var rect := camera.get_viewport().get_visible_rect()
	for row in world.hp_bars():
		var i: int = row["index"]
		var holder: Node3D = node_of.call(i)
		if holder == null or not is_instance_valid(holder) or not holder.is_visible_in_tree():
			continue
		if world.has_method("in_line_of_sight") and not world.in_line_of_sight(i):
			continue
		var at := holder.global_position + Vector3(0.0, 1.0, 0.0)
		if camera.is_position_behind(at):
			continue
		if not rect.has_point(camera.unproject_position(at)):
			continue
		found.append({"index": i, "distance": camera.global_position.distance_to(holder.global_position)})
	found.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
		return a["distance"] < b["distance"] if a["distance"] != b["distance"] else a["index"] < b["index"])
	return found.map(func(d: Dictionary) -> int: return d["index"])


## The next (`step` 1) or previous (-1) index after `current` in `order`, wrapping; the
## first (nearest) one when `current` is not in the list. -1 for an empty list.
static func step(order: Array, current: int, step_by: int) -> int:
	if order.is_empty():
		return -1
	var at := order.find(current)
	if at < 0:
		return order[0] if step_by >= 0 else order[order.size() - 1]
	return order[(at + step_by + order.size()) % order.size()]


## The hostile creatures already fighting (the core's `in_combat`), drawn and in the leader's
## line of sight, nearest to `from` (the leader) first. Auto-next uses it, so a kill never sends
## the character across the map to an enemy that has not joined the fight; it ignores the camera,
## so an engaged enemy just off screen still counts.
static func engaged_hostiles(world: Object, node_of: Callable, from: Vector3) -> Array:
	var found: Array = []
	for row in world.hp_bars():
		if not bool(row.get("in_combat", false)):
			continue
		var i: int = row["index"]
		var holder: Node3D = node_of.call(i)
		if holder == null or not is_instance_valid(holder) or not holder.is_visible_in_tree():
			continue
		if world.has_method("in_line_of_sight") and not world.in_line_of_sight(i):
			continue
		found.append({"index": i, "distance": from.distance_to(holder.global_position)})
	found.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
		return a["distance"] < b["distance"] if a["distance"] != b["distance"] else a["index"] < b["index"])
	return found.map(func(d: Dictionary) -> int: return d["index"])
