# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke test of room culling (scripts/room_culling.gd), with three synthetic
# rooms in a row (A, B, C; A sees B, B sees A and C, C sees B) and a stand-in for the world's two
# calls. No game content. Checks:
#   - the rooms the camera's room lists are drawn; another one is hidden after the hide
#     delay, not before, its animation players stop and its lights go too; it comes back at once
#   - an actor in a hidden room is hidden; a marker never is; an object off the walkmesh is in the
#     rooms whose bounds hold it, and outside every room it is always drawn
#   - a door a little outside a drawn room is drawn with it, though a hidden room's bounds hold it
#   - the camera's room and the leader's room both count (the camera pulled back through a wall)
#   - nothing is culled while held (content camera, minigame) or without a VIS file, but for two rooms in
#     that cut into each other, one of them left out of the VIS file: a scene draws the one it plays in
# Prints ROOM_CULLING_SMOKE_OK.
extends Node

const CULLING := preload("res://scripts/room_culling.gd")


class FakeWorld:
	extends RefCounted
	var table := {}
	var rooms := {}   # entity index -> walkmesh room

	func room_visibility() -> Dictionary:
		return table

	func entity_room(i: int) -> int:
		return int(rooms.get(i, -1))


var _failures := 0


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("room_culling_smoke: FAIL %s" % what)


func _room(x: float) -> Node3D:
	var room := Node3D.new()
	room.position = Vector3(x, 0.0, 0.0)
	var mesh := MeshInstance3D.new()
	var box := BoxMesh.new()
	box.size = Vector3(10.0, 4.0, 10.0)
	mesh.mesh = box
	mesh.position = Vector3(0.0, 2.0, 0.0)
	room.add_child(mesh)
	room.add_child(AnimationPlayer.new())
	var lamp := OmniLight3D.new()
	lamp.position = Vector3(0.0, 3.0, 0.0)
	room.add_child(lamp)
	add_child(room)
	return room


func _drawn(room: Node3D) -> bool:
	return room.visible


func _ready() -> void:
	var rooms := [_room(5.0), _room(15.0), _room(25.0)]
	var camera := Camera3D.new()
	add_child(camera)
	var world := FakeWorld.new()
	world.table = {"ok": true, "sets": [PackedInt32Array([0, 1]), PackedInt32Array([0, 1, 2]), PackedInt32Array([1, 2])],
		"unknown_names": 0, "rooms_without_block": 0}
	# 0 the leader in A, 1 a creature in C, 2 a marker in C, 3 a placeable off the walkmesh in C,
	# 4 a placeable outside every room.
	world.rooms = {0: 0, 1: 2}
	var culling = CULLING.new()
	culling.setup(world, rooms)
	_check(culling.stats.ok, "the VIS table is read")

	camera.global_position = Vector3(5.0, 2.0, 0.0)
	culling.update(world, camera, 0, 0.1, false)
	_check(_drawn(rooms[0]) and _drawn(rooms[1]), "the camera's room and the room it lists are drawn")
	_check(_drawn(rooms[2]), "a room that just left the set is still drawn (hide delay)")
	culling.update(world, camera, 0, 0.2, false)
	_check(not _drawn(rooms[2]), "after the hide delay it is hidden")
	var player := rooms[2].get_child(1) as AnimationPlayer
	_check(not player.active, "a hidden room's animation player stops")
	_check(not (rooms[2].get_child(2) as Light3D).is_visible_in_tree(), "a hidden room's light goes with it")
	_check(int(culling.stats.rooms_shown) == 2, "two rooms of three drawn")

	_check(culling.entity_shown(world, 0, 2, Vector3(5.0, 0.0, 0.0), 0.0), "the leader is drawn")
	_check(not culling.entity_shown(world, 1, 2, Vector3(25.0, 0.0, 0.0), 0.0), "a creature in a hidden room is not")
	_check(culling.entity_shown(world, 2, 0, Vector3(25.0, 0.0, 0.0), 0.0), "a marker always is")
	_check(not culling.entity_shown(world, 3, 1, Vector3(25.0, 1.0, 0.0), 0.0), "an object off the walkmesh takes the room whose bounds hold it")
	_check(culling.entity_shown(world, 4, 1, Vector3(100.0, 1.0, 0.0), 0.0), "an object outside every room is always drawn")

	# The camera pulled back into C, the leader still in A: both rooms' lists count.
	camera.global_position = Vector3(25.0, 2.0, 0.0)
	culling.update(world, camera, 0, 0.1, false)
	_check(_drawn(rooms[0]) and _drawn(rooms[1]) and _drawn(rooms[2]), "the camera's and the leader's lists together")
	_check(player.active, "a room shown again restarts its player")
	_check(culling.entity_shown(world, 1, 2, Vector3(25.0, 0.0, 0.0), 1.0), "the creature in C is drawn again")

	# Held (content camera or minigame): nothing culled.
	camera.global_position = Vector3(5.0, 2.0, 0.0)
	culling.update(world, camera, 0, 1.0, false)
	_check(not _drawn(rooms[2]), "back in A, C is hidden")
	culling.update(world, camera, 0, 0.0, true)
	_check(_drawn(rooms[2]), "held: every room drawn at once")
	_check(culling.entity_shown(world, 1, 2, Vector3(25.0, 0.0, 0.0), 1.0), "held: every entity drawn")

	# A fourth room the VIS file leaves out, built into C: a scene draws the one it plays in. Within both,
	# the room of who speaks decides, else the smaller one. A landscape around them all stays.
	var ship := _room(28.0)
	var land := _room(15.0)
	land.scale = Vector3(20.0, 20.0, 20.0)
	land.position.y = -40.0
	ship.scale = Vector3(0.8, 0.8, 0.8)
	var with_ship := rooms + [ship, land]
	world.table = {"ok": true, "sets": [PackedInt32Array([0, 1]), PackedInt32Array([0, 1, 2]), PackedInt32Array([1, 2]), PackedInt32Array([0, 1, 2, 3, 4]), PackedInt32Array([4])],
		"unknown_names": 0, "rooms_without_block": 1, "apart": PackedInt32Array([3])}
	world.rooms = {0: 0, 1: 2, 5: 3}
	culling.setup(world, with_ship)
	camera.global_position = Vector3(26.0, 2.0, 0.0)
	culling.update(world, camera, 0, 0.0, true, 5)
	_check(_drawn(ship) and not _drawn(rooms[2]) and _drawn(rooms[0]) and _drawn(land), "a scene aboard: the room that cuts into the ship is not drawn")
	culling.update(world, camera, 0, 0.0, true, 1)
	_check(not _drawn(ship) and _drawn(rooms[2]), "a scene in C: the ship is not drawn")
	culling.update(world, camera, 0, 0.0, true, -1)
	_check(_drawn(ship) and not _drawn(rooms[2]), "nobody speaks: the smaller of the two")
	camera.global_position = Vector3(5.0, 2.0, 0.0)
	culling.update(world, camera, 0, 0.0, true, 5)
	_check(_drawn(ship) and _drawn(rooms[2]), "a scene elsewhere: nothing culled")

	# A door beside the floor, a little outside its room, and the bounds of a room far off around both.
	var wide := _room(5.0)
	wide.scale = Vector3(5.0, 5.0, 5.0)
	world.table = {"ok": true, "sets": [PackedInt32Array([0, 1]), PackedInt32Array([0, 1, 2]), PackedInt32Array([1, 2]), PackedInt32Array([3])],
		"unknown_names": 0, "rooms_without_block": 0}
	world.rooms = {0: 0}
	culling.setup(world, rooms + [wide])
	culling.update(world, camera, 0, 1.0, false)
	_check(_drawn(rooms[0]) and not _drawn(wide), "the wide room is not drawn")
	_check(culling.entity_shown(world, 6, 1, Vector3(5.0, 1.0, -5.2), 0.0), "a door at the edge of a drawn room is drawn with it")
	_check(not culling.entity_shown(world, 7, 1, Vector3(5.0, 1.0, -8.0), 0.0), "what is only in the hidden room is not")
	culling.update(world, camera, 0, 0.0, true)

	# No VIS file: nothing culled.
	world.table = {"ok": false, "reason": "no_vis"}
	culling.setup(world, rooms)
	culling.update(world, camera, 0, 1.0, false)
	_check(_drawn(rooms[0]) and _drawn(rooms[1]) and _drawn(rooms[2]), "no VIS: every room drawn")
	_check(culling.text().contains("off (no_vis)"), "no VIS: the debug text says so")

	if _failures == 0:
		print("ROOM_CULLING_SMOKE_OK")
		get_tree().quit(0)
	else:
		printerr("room_culling_smoke: %d failure(s)" % _failures)
		get_tree().quit(1)
