# SPDX-License-Identifier: GPL-3.0-or-later
#
# Room culling. The original draws only the rooms the VIS file
# lists for the room the camera is in, and does not draw or animate the objects in the other rooms.
# This node does the same for presentation: module.gd asks `entity_shown(i)` for each entity and
# skips the drawing, posing and animation of the ones in hidden rooms; the hidden rooms' own
# animation players stop. Nothing here reaches the core, a snapshot or a save: the core runs every
# object in the area whatever is drawn. Sounds are not culled by room
# markers (waypoints, triggers, sounds, cameras) are never culled. A hidden room's or
# object's lights go with it, as in the original (hide the lights too).
#
# The rooms come from world.room_visibility() (the area's VIS file, crates/cotoroid-frontend/src/room_vis.rs).
# Choices of ours, provisional:
#   - The VIS table is made symmetric: a room that lists the camera's room is drawn too, since some
#     VIS files list a pair one way only (the Sandral estate).
#   - The camera's room is the one whose bounds hold the camera; the leader's walkmesh room wins
#     when it is one of them, else the smallest. The rooms drawn are those listed for the camera's
#     room and for the leader's, so the party never vanishes when the camera pulls back through a
#     wall. When neither is known, nothing is culled.
#   - Nothing is culled while content holds the camera (conversations, cutscenes) or a minigame runs, but
#     for rooms that cut into each other: a room the VIS file leaves out altogether is a set of its own,
#     and an area may have one built into the space of its other rooms (the ship's rooms at the ruined
#     enclave, for scenes aboard). A scene draws the one the camera is in and not the other, going by the
#     room of who speaks when the camera is within the bounds of both. A room that encloses the set, the
#     landscape around it, stays.
#   - A room that leaves the set stays drawn for HIDE_DELAY seconds (the original's 0.25 s fade-out, as a
#     delay rather than a fade), so a quick turn at a doorway does not blink it out and in.
#   - An object's room is its walkmesh room (creatures every ROOM_SECONDS, others every
#     STILL_SECONDS); off the walkmesh, every room whose bounds hold it or end within MARGIN of it, and
#     away from every room it is always drawn. It is shown when any of its rooms is.
#   - A shown-again object takes the core's state at once: a cue seeks to the core's elapsed time,
#     a loop starts at its own phase (module.gd _drive_player); the original's behaviour here is unknown.
extends RefCounted

const HIDE_DELAY := 0.25
const ROOM_SECONDS := 0.25
const STILL_SECONDS := 2.0
## Room bounds are grown by this much (metres) for the camera and for what stands beside the floor: a camera at a
## wall counts, and so does a door, which stands at the edge of its room or a little outside.
const MARGIN := 0.5
## A room encloses another when this much of the other's bounds is within its own.
const ENCLOSED := 0.99

var enabled := true
## How it went, for the debug text and the smoke test.
var stats := {"ok": false, "reason": "", "rooms": 0, "rooms_shown": 0, "entities_hidden": 0, "camera_room": -1, "leader_room": -1}

var _sets: Array = []            # layout index -> PackedInt32Array (drawn from that room)
var _rooms: Array = []           # layout index -> Node3D or null
var _bounds: Array[AABB] = []    # layout index -> world bounds (size zero when unknown)
var _clash := {}                 # layout index -> the rooms that cut into it, for rooms set apart
var _players: Array = []         # layout index -> Array of the room's AnimationPlayers
var _shown := PackedByteArray()  # layout index -> 1 drawn
var _left := PackedFloat32Array()   # layout index -> seconds since it left the set (-1 in it)
var _entity_rooms: Array = []    # entity index -> PackedInt32Array (empty: outside every room)
var _entity_wait := PackedFloat32Array()
var _entity_shown := PackedByteArray()
var _active := false


## Reads the VIS table for the rooms just built (`rooms`: one Node3D or null per layout room).
func setup(world: Object, rooms: Array) -> void:
	_rooms = rooms
	_sets = []
	_bounds = []
	_players = []
	_entity_rooms = []
	_entity_wait = PackedFloat32Array()
	_entity_shown = PackedByteArray()
	var table: Dictionary = world.room_visibility()
	stats.ok = bool(table.get("ok", false))
	stats.reason = str(table.get("reason", ""))
	stats.rooms = rooms.size()
	if stats.ok:
		_sets = table.get("sets", [])
		if _sets.size() != rooms.size():
			stats.ok = false
			stats.reason = "room_count_mismatch"
			_sets = []
		elif int(table.get("unknown_names", 0)) > 0 or int(table.get("rooms_without_block", 0)) > 0:
			push_warning("room culling: VIS names %d unknown rooms; %d rooms have no block (they see every room)" % [
				int(table.get("unknown_names", 0)), int(table.get("rooms_without_block", 0))])
	elif stats.reason != "no_vis":
		push_warning("room culling off: %s %s" % [stats.reason, str(table.get("error", ""))])
	for room in rooms:
		_bounds.append(_bounds_of(room))
		_players.append(_players_of(room))
	_clash = _clashes(table.get("apart", PackedInt32Array()))
	_shown.resize(rooms.size())
	_shown.fill(1)
	_left.resize(rooms.size())
	_left.fill(-1.0)
	_active = false


## Forgets everything (a module change).
func clear() -> void:
	_rooms = []
	_sets = []
	_bounds = []
	_clash = {}
	_players = []
	_shown = PackedByteArray()
	_left = PackedFloat32Array()
	_entity_rooms = []
	_entity_wait = PackedFloat32Array()
	_entity_shown = PackedByteArray()
	_active = false
	stats.ok = false
	stats.reason = ""


## Once a frame, before the entity loop. `hold`: content has the camera or a minigame runs. `speaker`:
## the entity that speaks (-1: none).
func update(world: Object, camera: Camera3D, leader: int, delta: float, hold: bool, speaker := -1) -> void:
	var on: bool = enabled and bool(stats.ok) and not hold and camera != null
	var wanted := {}
	var camera_room := -1
	var leader_room := -1
	if on:
		leader_room = int(world.entity_room(leader)) if leader >= 0 else -1
		camera_room = _camera_room(camera.global_position, leader_room)
		if camera_room < 0 and leader_room < 0:
			on = false
	stats.camera_room = camera_room
	stats.leader_room = leader_room
	if on:
		for r in [camera_room, leader_room]:
			if r >= 0 and r < _sets.size():
				for j in _sets[r]:
					wanted[j] = true
	var other_set: Array = []
	if hold and not _clash.is_empty() and enabled and camera != null:
		var spoken := int(world.entity_room(speaker)) if speaker >= 0 else -1
		var here := _camera_room(camera.global_position, spoken)
		if here >= 0 and _bounds[here].grow(MARGIN).has_point(camera.global_position):
			other_set = _clash.get(here, [])
	var shown := 0
	for i in _rooms.size():
		var want: bool = (not on or wanted.has(i)) and not i in other_set
		if want or i in other_set:
			_left[i] = -1.0
		elif _shown[i] == 1:
			_left[i] = (0.0 if _left[i] < 0.0 else _left[i]) + delta
			want = _left[i] < HIDE_DELAY
		if (_shown[i] == 1) != want:
			_set_room_shown(i, want)
		shown += _shown[i]
	stats.rooms_shown = shown
	_active = on


## Whether entity `i` is drawn and animated this frame. `role` is module.gd's: 0 marker, 1 object, 2 actor.
func entity_shown(world: Object, i: int, role: int, position: Vector3, delta: float) -> bool:
	if not _active or role == 0:
		return true
	if i >= _entity_rooms.size():
		var n := i + 1
		var old := _entity_rooms.size()
		_entity_rooms.resize(n)
		_entity_wait.resize(n)
		_entity_shown.resize(n)
		for k in range(old, n):
			_entity_rooms[k] = null
			_entity_wait[k] = 0.0
			_entity_shown[k] = 1
	_entity_wait[i] -= delta
	if _entity_rooms[i] == null or _entity_wait[i] <= 0.0:
		_entity_rooms[i] = _rooms_of(world, i, position)
		var period := ROOM_SECONDS if role == 2 else STILL_SECONDS
		# Staggered by index, so the creatures do not all ask on the same frame.
		_entity_wait[i] = period * (1.0 + float(i % 8) / 8.0)
	var rooms: PackedInt32Array = _entity_rooms[i]
	var show := rooms.is_empty()
	for r in rooms:
		if r < _shown.size() and _shown[r] == 1:
			show = true
			break
	return show


## Counts the entities hidden this frame (module.gd calls it after its loop).
func count_hidden(hidden: int) -> void:
	stats.entities_hidden = hidden


func text() -> String:
	if not stats.ok:
		return "room culling: off (%s)" % stats.reason
	return "room culling: %s, rooms %d of %d drawn, camera room %d, leader room %d, entities hidden %d" % [
		"on" if _active else "held", stats.rooms_shown, stats.rooms, stats.camera_room, stats.leader_room, stats.entities_hidden]


func _camera_room(at: Vector3, leader_room: int) -> int:
	var best := -1
	var best_volume := INF
	for i in _bounds.size():
		var box: AABB = _bounds[i]
		if box.size == Vector3.ZERO or not box.grow(MARGIN).has_point(at):
			continue
		if i == leader_room:
			return i
		var volume := box.get_volume()
		if volume < best_volume:
			best_volume = volume
			best = i
	return best if best >= 0 else leader_room


func _rooms_of(world: Object, i: int, position: Vector3) -> PackedInt32Array:
	var out := PackedInt32Array()
	var on_mesh := int(world.entity_room(i))
	if on_mesh >= 0:
		out.append(on_mesh)
		return out
	for r in _bounds.size():
		var box: AABB = _bounds[r]
		if box.size != Vector3.ZERO and box.grow(MARGIN).has_point(position):
			out.append(r)
	return out


func _set_room_shown(i: int, on: bool) -> void:
	_shown[i] = 1 if on else 0
	var room: Node3D = _rooms[i]
	if room == null or not is_instance_valid(room):
		return
	room.visible = on
	for p in _players[i]:
		if is_instance_valid(p):
			(p as AnimationMixer).active = on


# {room: [the rooms that cut into it]} for the rooms set apart (`apart`) and those they are built into.
func _clashes(apart: PackedInt32Array) -> Dictionary:
	var out := {}
	for a in apart:
		if a >= _bounds.size() or _bounds[a].size == Vector3.ZERO:
			continue
		for b in _bounds.size():
			if b in apart or _bounds[b].size == Vector3.ZERO:
				continue
			var common := _bounds[a].intersection(_bounds[b]).get_volume()
			if common <= 0.0 or common >= ENCLOSED * _bounds[a].get_volume():
				continue
			out.get_or_add(a, []).append(b)
			out.get_or_add(b, []).append(a)
	return out


static func _bounds_of(room: Node3D) -> AABB:
	if room == null:
		return AABB()
	var box := AABB()
	var have := false
	for found in room.find_children("*", "GeometryInstance3D", true, false):
		var v := found as GeometryInstance3D
		var b := v.global_transform * v.get_aabb()
		if b.size == Vector3.ZERO:
			continue
		box = b if not have else box.merge(b)
		have = true
	return box if have else AABB()


static func _players_of(room: Node3D) -> Array:
	if room == null:
		return []
	return room.find_children("*", "AnimationMixer", true, false)
