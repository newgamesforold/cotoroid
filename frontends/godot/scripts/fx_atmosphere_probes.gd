# SPDX-License-Identifier: GPL-3.0-or-later
#
# Reflections of the rooms (tier 3 and up, scripts/modern_fx.gd). Each room model gets one
# ReflectionProbe that fills its box, captured once (UPDATE_ONCE, never every frame) and kept
# for as long as the room stands. The probes are made one at a time, nearest the camera first, a
# few frames apart, so loading an area does not stall on a burst of cube captures. A probe
# captures only the rooms' baked layer, so no creature is frozen into a reflection, and it blends
# with the area's own environment map (the Environment's reflection sky) at its edges and
# outside its box, because it is not an interior probe. Water, polished floors and metal
# (scripts/surface_materials.gd) pick the room up in their reflections; the lightmapped room
# surfaces themselves have no specular.
#
# Owned by area_lighting.gd, which calls `update` each frame and `apply_tier` when the tier
# changes. It finds the rooms as the children named "Rooms*" of the node area_lighting.gd is
# a child of (module.gd). Presentation only; the probes carry the metadata `cotoroid_room_probe`.
extends Node

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const LAYER_BAKED := 2
const HUGE_MESH_SIZE := 300.0
const MAX_PROBES := 24
## One probe is made every this many frames (60 fps: about 5 a second).
const FRAMES_PER_PROBE := 12
## The rooms are looked for again this often (frames); a loaded save builds new ones.
const RESCAN_FRAMES := 45
const MARGIN := 0.75
const MIN_SIZE := 2.0
const INTENSITY := 0.85
const BLEND_DISTANCE := 1.5
const META := &"cotoroid_room_probe"

var stats := {"rooms": 0, "probes": 0, "skipped": 0}
var enabled := true
var _host: Node
var _camera: Camera3D
var _frames := 0
var _was_on := false
var _seen := {}
var _queue: Array = []
var _probes: Array = []


func setup(host: Node, camera: Camera3D) -> void:
	_host = host
	_camera = camera


## The tier changed (or the area did): below FULL the probes go.
func apply_tier() -> void:
	var on: bool = MODERN_FX.at_least(MODERN_FX.FULL) and enabled
	if not on:
		_clear()
	elif not _was_on:
		_frames = RESCAN_FRAMES - 1
	_was_on = on


func reset() -> void:
	_clear()


func _clear() -> void:
	for p in _probes:
		if is_instance_valid(p):
			p.queue_free()
	_probes.clear()
	_queue.clear()
	_seen.clear()
	stats.probes = 0
	stats.rooms = 0


func update() -> void:
	if _host == null or not (MODERN_FX.at_least(MODERN_FX.FULL) and enabled) or not is_inside_tree():
		return
	_frames += 1
	if _frames % RESCAN_FRAMES == 0:
		_scan()
	if _frames % FRAMES_PER_PROBE == 0 and not _queue.is_empty():
		_make(_queue.pop_front())


# Queues the rooms not yet seen, nearest the camera first.
func _scan() -> void:
	_probes = _probes.filter(func(p): return is_instance_valid(p))
	stats.probes = _probes.size()
	var fresh: Array = []
	for child in _host.get_children():
		var group := child as Node3D
		if group == null or not String(group.name).begins_with("Rooms") or group.is_queued_for_deletion():
			continue
		for found in group.get_children():
			var room := found as Node3D
			if room != null and not _seen.has(room.get_instance_id()):
				_seen[room.get_instance_id()] = true
				fresh.append(room)
	if fresh.is_empty():
		return
	var eye := _camera.global_position if _camera != null else Vector3.ZERO
	var keyed: Array = []
	for room in fresh:
		var box := room_box(room)
		stats.rooms += 1
		if box.size.x < MIN_SIZE and box.size.z < MIN_SIZE:
			stats.skipped += 1
			continue
		keyed.append([(room.global_transform * box.get_center()).distance_squared_to(eye), room, box])
	keyed.sort_custom(func(a, b): return a[0] < b[0])
	_queue.append_array(keyed.map(func(k): return [k[1], k[2]]))


# The box of the room's solid meshes, in the room's own space (the glows, dust and sky boxes
# do not count).
static func room_box(room: Node3D) -> AABB:
	var out := AABB()
	var first := true
	var inverse := room.global_transform.affine_inverse() if room.is_inside_tree() else Transform3D.IDENTITY
	for found in room.find_children("*", "MeshInstance3D", true, false):
		var mi := found as MeshInstance3D
		if mi == null or mi.mesh == null or not mi.visible or mi.get_class() != "MeshInstance3D":
			continue
		var local: AABB = mi.mesh.get_aabb()
		if local.size.length() > HUGE_MESH_SIZE or _is_additive(mi.mesh):
			continue
		var box: AABB = (inverse * mi.global_transform if mi.is_inside_tree() else mi.transform) * local
		out = box if first else out.merge(box)
		first = false
	return out


static func _is_additive(mesh: Mesh) -> bool:
	for s in mesh.get_surface_count():
		var material := mesh.surface_get_material(s)
		if material == null or not material.has_meta("extras"):
			continue
		var extras: Variant = material.get_meta("extras", null)
		if extras is Dictionary and extras.get("kotor", {}) is Dictionary and extras["kotor"].get("blending", "") == "additive":
			return true
	return false


func _make(entry: Array) -> void:
	# The room may have been freed while it was queued; a typed variable refuses that.
	if not is_instance_valid(entry[0]) or (entry[0] as Node3D).is_queued_for_deletion() or _probes.size() >= MAX_PROBES:
		return
	var room: Node3D = entry[0]
	var box: AABB = entry[1]
	var probe := make_probe(box)
	room.add_child(probe)
	_probes.append(probe)
	stats.probes = _probes.size()


# A probe for a room whose solid meshes fill `box` (the room's own space).
static func make_probe(box: AABB) -> ReflectionProbe:
	var probe := ReflectionProbe.new()
	probe.name = "RoomProbe"
	probe.set_meta(META, true)
	probe.position = box.get_center()
	probe.size = box.size + Vector3.ONE * MARGIN * 2.0
	probe.box_projection = true
	probe.interior = false
	probe.max_distance = maxf(box.size.x, maxf(box.size.y, box.size.z)) * 1.5
	probe.cull_mask = LAYER_BAKED
	probe.update_mode = ReflectionProbe.UPDATE_ONCE
	probe.intensity = INTENSITY
	probe.blend_distance = BLEND_DISTANCE
	probe.ambient_mode = ReflectionProbe.AMBIENT_ENVIRONMENT
	return probe
