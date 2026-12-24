# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke test of the looping clips of room models (scripts/room_loops.gd).
# A synthetic room is built in code: a glTF with five meshes (three
# with mesh tracks, as the converter writes them) loaded by Godot's importer, and an
# AnimationPlayer holding two `animloop*` clips on different nodes and a clip that is
# no loop. No game content. It checks:
#   - `start` plays every `animloop*` clip at once, each on its own player (the
#     first on the model's player, the others on players beside it that share the
#     library), looping, from time 0; other clips are left alone
#   - both clips advance together and wrap at their own length
#   - the players freeze while the clock is held and go on after
#   - a mesh track of the second clip drives its mesh while the first clip plays on the
#     main player; a mesh two clips key follows the first in the list; a mesh no loop
#     keys but the `default` clip does follows `default` on the clock
#   - `--room-loops=0` leaves the room still, and the flag parses
#   - real frames move a started room, and a held clock stops it
#   - script loops (PlayRoomAnimation): `start_script` plays `scriptloopNN` looping on a player
#     beside the others, the `animloop*` loops go on, a second call replaces the first, a
#     missing clip is counted and ignored, the clock hold freezes it, `--room-loops=0` skips it
#   - a clip with only a placeholder channel (a few milliseconds long) takes its stated length, so keyed glow pulses
# Prints ROOM_LOOPS_SMOKE_OK.
extends Node

const ROOM_LOOPS := preload("res://scripts/room_loops.gd")
const MESH_FX := preload("res://scripts/mesh_fx.gd")
const CREATURE_MODEL := preload("res://scripts/creature_model.gd")

var _failures := 0


func _ready() -> void:
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("room_loops_smoke FAIL: %s" % what)


func _near(a: float, b: float, eps := 0.001) -> bool:
	return absf(a - b) < eps


# ---- the synthetic room ----

func _mesh_track(node: int, node_name: String, values: Array, length: float) -> Dictionary:
	return {"node": node, "name": node_name, "controller": "selfillumcolor", "columns": 3,
		"times": [0.0, length], "values": values}


# Three meshes that clips key (Glow, Both, Pulse) and two that clips move (Mover1, Mover2).
func _gltf() -> Dictionary:
	var pos := PackedFloat32Array([0, 1, 0, 1, 1, 0, 1, 0, 0, 0, 0, 0])
	var nor := PackedFloat32Array([0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1])
	var uv := PackedFloat32Array([0, 0, 1, 0, 1, 1, 0, 1])
	var order := [0, 1, 2, 0, 2, 3]
	var idx := PackedByteArray()
	idx.resize(12)
	for i in order.size():
		idx.encode_u16(i * 2, order[i])
	var buf := PackedByteArray()
	buf.append_array(pos.to_byte_array())   # 0   48
	buf.append_array(nor.to_byte_array())   # 48  48
	buf.append_array(uv.to_byte_array())    # 96  32
	buf.append_array(idx)                   # 128 12
	var animations := [
		# Glow: only animloop2 keys it (red 0 -> 1 over 8 s).
		# Both: animloop1 (green 0 -> 1 over 4 s) and animloop2 (blue 0 -> 1 over 8 s).
		{"name": "animloop1", "channels": [], "samplers": [], "extras": {"kotor": {"length": 4.0, "mesh_tracks": [
			_mesh_track(3, "both", [0.0, 0.0, 0.0, 0.0, 1.0, 0.0], 4.0)]}}},
		{"name": "animloop2", "channels": [], "samplers": [], "extras": {"kotor": {"length": 8.0, "mesh_tracks": [
			_mesh_track(2, "glow", [0.0, 0.0, 0.0, 1.0, 0.0, 0.0], 8.0),
			_mesh_track(3, "both", [0.0, 0.0, 0.0, 0.0, 0.0, 1.0], 8.0)]}}},
		# Pulse: only the default clip keys it (white 0 -> 1 over 2 s).
		{"name": "default", "channels": [], "samplers": [], "extras": {"kotor": {"length": 2.0, "mesh_tracks": [
			_mesh_track(4, "pulse", [0.0, 0.0, 0.0, 1.0, 1.0, 1.0], 2.0)]}}},
	]
	var node_list := []
	for n in ["Mover1", "Mover2", "Glow", "Both", "Pulse"]:
		node_list.append({"name": n, "mesh": 0, "extras": {"kotor": {"mesh": {}}}})
	return {
		"asset": {"version": "2.0"},
		"scene": 0, "scenes": [{"nodes": [0, 1, 2, 3, 4]}],
		"nodes": node_list,
		"meshes": [{"primitives": [{"attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2}, "indices": 3, "material": 0}]}],
		"materials": [{"name": "plain", "pbrMetallicRoughness": {"baseColorFactor": [1, 1, 1, 1], "metallicFactor": 0.0, "roughnessFactor": 1.0},
			"extras": {"kotor": {"bitmap": "plain"}}}],
		"animations": animations,
		"buffers": [{"byteLength": buf.size(), "uri": "data:application/octet-stream;base64," + Marshalls.raw_to_base64(buf)}],
		"bufferViews": [
			{"buffer": 0, "byteOffset": 0, "byteLength": 48, "target": 34962},
			{"buffer": 0, "byteOffset": 48, "byteLength": 48, "target": 34962},
			{"buffer": 0, "byteOffset": 96, "byteLength": 32, "target": 34962},
			{"buffer": 0, "byteOffset": 128, "byteLength": 12, "target": 34963},
		],
		"accessors": [
			{"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0]},
			{"bufferView": 1, "componentType": 5126, "count": 4, "type": "VEC3"},
			{"bufferView": 2, "componentType": 5126, "count": 4, "type": "VEC2"},
			{"bufferView": 3, "componentType": 5123, "count": 6, "type": "SCALAR"},
		],
	}


func _move(node_name: String, to: Vector3, length: float) -> Animation:
	var anim := Animation.new()
	anim.length = length
	var t := anim.add_track(Animation.TYPE_POSITION_3D)
	anim.track_set_path(t, NodePath(node_name))
	anim.position_track_insert_key(t, 0.0, Vector3.ZERO)
	anim.position_track_insert_key(t, length, to)
	return anim


# A room as module.gd builds one: the template from the glTF (tracks, MESH_FX), a
# player of ours in place of the importer's, bound, and in the tree.
func _room() -> Node3D:
	var doc := GLTFDocument.new()
	var state := GLTFState.new()
	var err := doc.append_from_buffer(JSON.stringify(_gltf()).to_utf8_buffer(), "", state)
	_check(err == OK, "the synthetic glTF loads (%d)" % err)
	var root := doc.generate_scene(state) as Node3D
	root.set_meta(MESH_FX.TRACKS_META, MESH_FX.read_tracks(state))
	MESH_FX.prepare(root)
	for old in root.find_children("*", "AnimationPlayer", true, false):
		old.free()
	var player := AnimationPlayer.new()
	player.name = "AnimationPlayer"
	var library := AnimationLibrary.new()
	library.add_animation("animloop1", _move("Mover1", Vector3(4, 0, 0), 4.0))
	library.add_animation("animloop2", _move("Mover2", Vector3(0, 8, 0), 8.0))
	library.add_animation("idle", _move("Mover1", Vector3(0, 0, 9), 1.0))
	library.add_animation("scriptloop03", _move("Mover1", Vector3(0, 6, 0), 6.0))
	library.add_animation("scriptloop05", _move("Mover2", Vector3(0, 0, 10), 5.0))
	player.add_animation_library("", library)
	root.add_child(player)
	var bound := MESH_FX.bind(root)
	_check(bound == 3, "bind lists the three tracked meshes (%d)" % bound)
	add_child(root)
	return root


func _mover(room: Node, node_name: String) -> Node3D:
	return room.find_child(node_name, true, false) as Node3D


func _glow(room: Node, node_name: String) -> Vector4:
	var v: Variant = (room.find_child(node_name, true, false) as MeshInstance3D).get_instance_shader_parameter("fx_glow")
	return v if v is Vector4 else Vector4.ZERO


# Advances each player `seconds` by hand (the position the nodes take is the player's).
func _advance(players: Array, seconds: float) -> void:
	for p in players:
		(p as AnimationPlayer).advance(seconds)


# Flat pieces in one plane: each later overlapping piece rises a layer; others stay.
func _flat_piece(room: Node3D, x: float, y: float, size: float, height := 0.0) -> MeshInstance3D:
	var mi := MeshInstance3D.new()
	var box := BoxMesh.new()
	box.size = Vector3(size, height, size)
	mi.mesh = box
	mi.position = Vector3(x, y, 0.0)
	room.add_child(mi)
	return mi


func _run_coplanar() -> void:
	var coplanar := preload("res://scripts/room_coplanar.gd")
	var room := Node3D.new()
	add_child(room)
	var floor_piece := _flat_piece(room, 0.0, 1.0, 8.0)
	var panel := _flat_piece(room, 0.0, 1.0, 2.0)
	var on_panel := _flat_piece(room, 0.0, 1.0, 1.0)
	var apart := _flat_piece(room, 20.0, 1.0, 2.0)
	var other_height := _flat_piece(room, 0.0, 1.5, 2.0)
	var solid := _flat_piece(room, 0.0, 1.0, 2.0, 0.5)
	_check(coplanar.separate(room) == 2, "two flat pieces move")
	_check(floor_piece.position.y == 1.0, "the first piece stays")
	_check(is_equal_approx(panel.position.y, 1.0 + coplanar.LIFT), "the piece over it rises one layer")
	_check(is_equal_approx(on_panel.position.y, 1.0 + 2.0 * coplanar.LIFT), "a third rises two layers")
	_check(apart.position.y == 1.0, "a piece elsewhere stays")
	_check(other_height.position.y == 1.5, "a piece at another height stays")
	_check(solid.position.y == 1.0, "a solid mesh stays")
	room.queue_free()


func _run() -> void:
	MESH_FX.tracks_enabled = true
	_run_flag()
	_run_start()
	_run_flock()
	_run_tracks()
	_run_placeholder_length()
	_run_copy_length()
	_run_off()
	_run_script()
	await _run_script_rest()
	_run_coplanar()
	await _run_frames()

	if _failures == 0:
		print("ROOM_LOOPS_SMOKE_OK")
		get_tree().quit(0)
	else:
		printerr("room_loops_smoke: %d failure(s)" % _failures)
		get_tree().quit(1)


func _run_flag() -> void:
	_check(not ROOM_LOOPS.parse_flag("--room-loops=0", true), "--room-loops=0 turns it off")
	_check(ROOM_LOOPS.parse_flag("--room-loops=1", false), "--room-loops=1 turns it on")
	_check(ROOM_LOOPS.parse_flag("--room-loops=maybe", true) and not ROOM_LOOPS.parse_flag("--mute", false),
		"another value or argument leaves it")


func _run_start() -> void:
	var room := _room()
	var first := room.get_node("AnimationPlayer") as AnimationPlayer
	_check(ROOM_LOOPS.loop_clips(first) == [["animloop1", ""], ["animloop2", ""]], "the loop clips, sorted, without `idle`: %s" % [ROOM_LOOPS.loop_clips(first)])
	var loops: Array = ROOM_LOOPS.start(room)
	_check(loops.size() == 2 and loops[0] == first and loops[1] != first, "two players: the model's own and one more")
	var second := loops[1] as AnimationPlayer
	_check(second.get_parent() == room and second.root_node == first.root_node, "the second sits beside the first with the same root")
	_check(first.assigned_animation == "animloop1" and second.assigned_animation == "animloop2", "each plays its clip")
	_check(first.is_playing() and second.is_playing(), "both are playing")
	_check(first.get_animation("animloop1").loop_mode == Animation.LOOP_LINEAR
		and second.get_animation("animloop2").loop_mode == Animation.LOOP_LINEAR, "both clips loop")
	_check(first.get_animation("idle").loop_mode == Animation.LOOP_NONE, "a clip that is no loop is left alone")
	_check(first.get_animation_library("") == second.get_animation_library(""), "the library is shared")
	# Both advance at the same time and wrap at their own length.
	_advance(loops, 1.0)
	_check(_near(_mover(room, "Mover1").position.x, 1.0) and _near(_mover(room, "Mover2").position.y, 1.0),
		"after 1 s: %s %s" % [_mover(room, "Mover1").position, _mover(room, "Mover2").position])
	_advance(loops, 3.5)
	_check(_near(_mover(room, "Mover1").position.x, 0.5) and _near(_mover(room, "Mover2").position.y, 4.5),
		"after 4.5 s the short clip has wrapped and the long one has not: %s %s" % [_mover(room, "Mover1").position, _mover(room, "Mover2").position])
	# Held: nothing moves; released: both go on from where they were.
	ROOM_LOOPS.hold(loops, true)
	var before1 := _mover(room, "Mover1").position
	var before2 := _mover(room, "Mover2").position
	_advance(loops, 2.0)
	_check(_mover(room, "Mover1").position == before1 and _mover(room, "Mover2").position == before2, "held: frozen")
	ROOM_LOOPS.hold(loops, false)
	_advance(loops, 1.0)
	_check(_near(_mover(room, "Mover1").position.x, 1.5) and _near(_mover(room, "Mover2").position.y, 5.5), "released: on from where they were")
	# Beyond 35 units from the room the loops stand still; inside it they go on.
	var far_before := _mover(room, "Mover1").position
	ROOM_LOOPS.hold(loops, false, Vector3(100.0, 0.0, 0.0))
	_advance(loops, 1.0)
	_check(_mover(room, "Mover1").position == far_before, "a camera 100 units off: frozen")
	ROOM_LOOPS.hold(loops, false, Vector3(30.0, 0.0, 0.0))
	_advance(loops, 1.0)
	_check(_mover(room, "Mover1").position != far_before, "a camera 30 units off: they go on")
	room.free()


# A clip that carries a flock is slowed to FLOCK_SPEED; one that does not keeps its rate.
func _run_flock() -> void:
	var root := Node3D.new()
	var flock := Node3D.new()
	flock.name = "Flock"
	var bird := Node3D.new()
	bird.name = "bird"
	bird.set_meta("extras", {"kotor": {"emitter": {"update": "single", "blend": "normal", "x_grid": 4, "y_grid": 4},
		"static_controllers": {"fps": [30.0]}}})
	flock.add_child(bird)
	var other := Node3D.new()
	other.name = "Other"
	var glow := Node3D.new()
	glow.name = "glow"
	glow.set_meta("extras", {"kotor": {"emitter": {"update": "single", "blend": "lighten", "x_grid": 4, "y_grid": 4},
		"static_controllers": {"fps": [30.0]}}})
	other.add_child(glow)
	root.add_child(flock)
	root.add_child(other)
	var player := AnimationPlayer.new()
	var library := AnimationLibrary.new()
	library.add_animation("animloop1", _move("Flock", Vector3(180, 0, 0), 10.0))
	library.add_animation("animloop2", _move("Other", Vector3(180, 0, 0), 10.0))
	library.add_animation("animloop3", _move("Flock", Vector3(10, 0, 0), 10.0))
	player.add_animation_library("", library)
	root.add_child(player)
	add_child(root)
	player.root_node = player.get_path_to(root)
	_check(_near(ROOM_LOOPS.flock_rate(player, "animloop1"), ROOM_LOOPS.FLOCK_SPEED / 18.0), "18 m/s is slowed to FLOCK_SPEED")
	_check(_near(ROOM_LOOPS.flock_rate(player, "animloop2"), 1.0), "a clip with a glow and no card keeps its rate")
	_check(_near(ROOM_LOOPS.flock_rate(player, "animloop3"), 1.0), "a slow flock keeps its rate")
	var loops: Array = ROOM_LOOPS.start(root)
	_check(_near((loops[0] as AnimationPlayer).speed_scale, ROOM_LOOPS.FLOCK_SPEED / 18.0), "start plays it at that rate")
	ROOM_LOOPS.hold(loops, true)
	_check((loops[0] as AnimationPlayer).speed_scale == 0.0, "held: stopped")
	ROOM_LOOPS.hold(loops, false)
	_check(_near((loops[0] as AnimationPlayer).speed_scale, ROOM_LOOPS.FLOCK_SPEED / 18.0), "released: back at that rate, not at 1")
	root.free()


func _run_tracks() -> void:
	var room := _room()
	var loops: Array = ROOM_LOOPS.start(room)
	_advance(loops, 2.0)
	# Glow is keyed by animloop2 only, which plays on the second player while the first is on animloop1.
	var pairs: Array = MESH_FX.drive_loops(room, loops, 0.0)
	_check(pairs.size() == 3 and pairs[0][0] == "animloop1" and pairs[1][0] == "animloop2" and pairs[2][0] == "default", "the pairs are the playing clips, then default (%s)" % [pairs])
	_check(_near(_glow(room, "Glow").x, 0.25) and _glow(room, "Glow").w == 1.0, "Glow follows animloop2 (2/8) on the second player: %s" % [_glow(room, "Glow")])
	# Both is keyed by both: the first clip of the list wins (green, 2/4).
	_check(_near(_glow(room, "Both").y, 0.5) and _near(_glow(room, "Both").z, 0.0), "Both follows animloop1: %s" % [_glow(room, "Both")])
	# Pulse is keyed by `default` alone: that clip on the clock, looped at its length.
	_check(_near(_glow(room, "Pulse").x, 0.0), "Pulse follows default on the clock (0 s): %s" % [_glow(room, "Pulse")])
	MESH_FX.drive_loops(room, loops, 1.0)
	_check(_near(_glow(room, "Pulse").x, 0.5), "Pulse follows default on the clock (1 s of 2): %s" % [_glow(room, "Pulse")])
	MESH_FX.drive_loops(room, loops, 3.0)
	_check(_near(_glow(room, "Pulse").x, 0.5), "...looped at its length (3 s of 2 -> 1 s)")
	# It keeps pace with the players: animloop1 wraps at 4 s, animloop2 is half way.
	_advance(loops, 1.0)
	MESH_FX.drive_loops(room, loops, 0.0)
	_check(_near(_glow(room, "Glow").x, 0.375) and _near(_glow(room, "Both").y, 0.75, 0.01),
		"3 s: Glow at 3/8, Both at 3/4: %s %s" % [_glow(room, "Glow"), _glow(room, "Both")])
	# No players: the default clip alone; Glow and Both are at their static value (no glow).
	MESH_FX.drive_loops(room, [], 1.0)
	_check(_glow(room, "Glow").w == 0.0 and _glow(room, "Both").w == 0.0 and _near(_glow(room, "Pulse").x, 0.5), "no players: static, and default for Pulse")
	# Direct pairs.
	MESH_FX.update_loops(room, [["animloop2", 4.0]])
	_check(_near(_glow(room, "Glow").x, 0.5) and _near(_glow(room, "Both").z, 0.5) and _glow(room, "Pulse").w == 0.0, "update_loops with one clip")
	# --tracks=0
	MESH_FX.tracks_enabled = false
	MESH_FX.drive_loops(room, loops, 0.0)
	_check(_glow(room, "Glow").w == 0.0, "--tracks=0: no glow")
	MESH_FX.tracks_enabled = true
	room.free()


# A clip that only keys glow/light controllers reaches Godot with a placeholder channel and a
# length of a few milliseconds (the glTF importer reads it from the last key). `start` gives the
# clip the length the content states, so that the keyed values pulse at their own rate.
# A copy of a model (a placeable, a door) plays a keyed clip by its own player: the clip takes the
# content's length when read, and the glow follows the player, not the first row.
func _run_copy_length() -> void:
	var template := _room()
	var library := (template.get_node("AnimationPlayer") as AnimationPlayer).get_animation_library("")
	library.remove_animation("animloop1")
	var tiny := Animation.new()
	tiny.length = 0.001
	var t := tiny.add_track(Animation.TYPE_POSITION_3D)
	tiny.track_set_path(t, NodePath("Mover1"))
	tiny.position_track_insert_key(t, 0.0, Vector3.ZERO)
	library.add_animation("animloop1", tiny)
	CREATURE_MODEL.fit_keyed_lengths(template)
	var copy: Node3D = CREATURE_MODEL.copy_of(template)
	add_child(copy)
	MESH_FX.bind(copy)
	var player := copy.get_node("AnimationPlayer") as AnimationPlayer
	_check(_near(player.get_animation("animloop1").length, 4.0), "a copy's keyed clip has the content's length: %s" % player.get_animation("animloop1").length)
	_check(_near(player.get_animation("idle").length, 1.0), "a copy's clip with no keyed tracks keeps its length")
	player.play("animloop1")
	player.seek(0.0, true)
	MESH_FX.drive(copy, player, 0.0)
	var first := [_glow(copy, "Both"), _glow(copy, "Glow")]
	player.seek(2.0, true)
	MESH_FX.drive(copy, player, 0.0)
	_check([_glow(copy, "Both"), _glow(copy, "Glow")] != first, "at 2 s the glow has left its first row: %s" % [first])
	copy.free()
	template.free()


func _run_placeholder_length() -> void:
	var room := _room()
	var player := room.get_node("AnimationPlayer") as AnimationPlayer
	var library := player.get_animation_library("")
	for clip in ["animloop1", "animloop2"]:
		library.remove_animation(clip)
		var tiny := Animation.new()
		tiny.length = 0.001
		var t := tiny.add_track(Animation.TYPE_POSITION_3D)
		tiny.track_set_path(t, NodePath("Mover1"))
		tiny.position_track_insert_key(t, 0.0, Vector3.ZERO)
		library.add_animation(clip, tiny)
	var loops: Array = ROOM_LOOPS.start(room)
	_check(_near(player.get_animation("animloop1").length, 4.0) and _near(player.get_animation("animloop2").length, 8.0),
		"a placeholder clip takes the length the content states (4 and 8 s): %s %s" % [player.get_animation("animloop1").length, player.get_animation("animloop2").length])
	_advance(loops, 2.0)
	MESH_FX.drive_loops(room, loops, 0.0)
	_check(_near(_glow(room, "Both").y, 0.5) and _near(_glow(room, "Glow").x, 0.25),
		"after 2 s the keyed glow is part way, not stuck at its first row: %s %s" % [_glow(room, "Both"), _glow(room, "Glow")])
	_check(ROOM_LOOPS.fit_length(room, player.get_animation("idle"), "idle") == 1.0, "a clip with no keyed tracks keeps its length")
	library.get_animation("scriptloop03").length = 9.0
	_check(ROOM_LOOPS.fit_length(room, library.get_animation("animloop1"), "animloop1") == 4.0, "fit_length never shortens or lengthens twice")
	_check(ROOM_LOOPS.fit_length(room, null, "animloop1") == 0.0, "no animation: 0")
	room.free()


func _run_off() -> void:
	var room := _room()
	var on := ROOM_LOOPS.parse_flag("--room-loops=0", true)
	var loops: Array = ROOM_LOOPS.start(room, on)
	_check(loops.is_empty(), "--room-loops=0: no player started")
	var player := room.get_node("AnimationPlayer") as AnimationPlayer
	_check(not player.is_playing() and player.assigned_animation == "" and room.find_children("*", "AnimationPlayer", true, false).size() == 1,
		"...and no player added or playing")
	_check(player.get_animation("animloop1").loop_mode == Animation.LOOP_NONE, "...clips untouched")
	room.free()


# Real frames, as module.gd runs them.
func _run_frames() -> void:
	var room := _room()
	var loops: Array = ROOM_LOOPS.start(room)
	for i in 5:
		await get_tree().process_frame
	_check(_mover(room, "Mover1").position.x > 0.0 and _mover(room, "Mover2").position.y > 0.0, "frames move both clips")
	ROOM_LOOPS.hold(loops, true)
	await get_tree().process_frame
	var held := [_mover(room, "Mover1").position, _mover(room, "Mover2").position]
	for i in 5:
		await get_tree().process_frame
	_check(_mover(room, "Mover1").position == held[0] and _mover(room, "Mover2").position == held[1], "frames while held: frozen")
	ROOM_LOOPS.hold(loops, false)
	for i in 5:
		await get_tree().process_frame
	_check(_mover(room, "Mover1").position != held[0] and _mover(room, "Mover2").position != held[1], "frames after release: moving again")
	room.free()


func _run_script() -> void:
	var room := _room()
	var ambient: Array = ROOM_LOOPS.start(room)
	_check(ROOM_LOOPS.script_clip_name(3) == "scriptloop03" and ROOM_LOOPS.script_clip_name(12) == "scriptloop12", "clip names have two digits")
	_check(ROOM_LOOPS.script_player(room) == null, "no script loop yet")
	# `start` leaves the scriptloop clips alone.
	_check(ambient.size() == 2, "the ambient loops are the animloop clips only (%d)" % ambient.size())
	var missing_before: int = ROOM_LOOPS.missing_script_clips
	_check(ROOM_LOOPS.start_script(room, 9) == null and ROOM_LOOPS.missing_script_clips == missing_before + 1, "a clip the model lacks is counted and ignored")
	_check(ROOM_LOOPS.start_script(room, 3, false) == null, "off: nothing")
	var loop := ROOM_LOOPS.start_script(room, 3)
	_check(loop != null and ROOM_LOOPS.script_player(room) == loop, "scriptloop03 plays on a player of its own")
	_check(loop != ambient[0] and loop != ambient[1] and loop.get_parent() == room, "...beside the ambient ones")
	_check(loop.assigned_animation == "scriptloop03" and loop.is_playing(), "it plays its clip")
	_check(loop.get_animation("scriptloop03").loop_mode == Animation.LOOP_LINEAR, "looping")
	_check(ambient[0].is_playing() and ambient[1].is_playing(), "the ambient loops run on")
	# From time 0, and wrapping at its own length (6 s).
	_advance([loop], 2.0)
	_check(_near(_mover(room, "Mover1").position.y, 2.0), "after 2 s: %s" % _mover(room, "Mover1").position)
	_advance([loop], 5.0)
	_check(_near(_mover(room, "Mover1").position.y, 1.0), "7 s wraps at 6: %s" % _mover(room, "Mover1").position)
	# Held: frozen, then on.
	ROOM_LOOPS.hold([loop], true)
	var before := _mover(room, "Mover1").position
	_advance([loop], 2.0)
	_check(_mover(room, "Mover1").position == before, "held: frozen")
	ROOM_LOOPS.hold([loop], false)
	_check(_near(loop.speed_scale, 1.0), "released: unit rate")
	# A second call replaces the first: the old player is gone, the new one starts from 0.
	var next := ROOM_LOOPS.start_script(room, 5)
	_check(next != null and ROOM_LOOPS.script_player(room) == next and not is_instance_valid(loop), "a second call replaces the first")
	_check(next.assigned_animation == "scriptloop05" and _near(next.current_animation_position, 0.0), "...from time 0")
	# A call for a missing clip leaves the running loop as it was.
	_check(ROOM_LOOPS.start_script(room, 11) == null and ROOM_LOOPS.script_player(room) == next, "a missing clip leaves the running loop")
	_check(room.find_children("*", "AnimationPlayer", true, false).size() == 3, "model player, one more ambient, one script loop: %d" % room.find_children("*", "AnimationPlayer", true, false).size())
	room.free()


# A script clip that does not key a node another script clip moves puts it back at rest: the
# glTF import drops a track at the rest pose (the window boxes of a starship interior,
# where one box stayed in the window). Shaped like that
# model: one-frame constant clips, switched by the module with frames running between.
func _run_script_rest() -> void:
	var room := Node3D.new()
	var near := Node3D.new()
	near.name = "Near"
	near.position = Vector3(0, -300, 0)
	room.add_child(near)
	var far := Node3D.new()
	far.name = "Far"
	far.position = Vector3(0, -250, 0)
	room.add_child(far)
	var player := AnimationPlayer.new()
	player.name = "AnimationPlayer"
	var library := AnimationLibrary.new()
	# Clip 10 brings Near into view; 9 and 4 key only Far, as if Near's rest track was dropped.
	library.add_animation("scriptloop10", _hold_at(["Near", "Far"], [Vector3(0, -5, 0), Vector3(0, -260, 0)]))
	library.add_animation("scriptloop09", _hold_at(["Far"], [Vector3(0, -270, 0)]))
	library.add_animation("scriptloop04", _hold_at(["Far"], [Vector3(0, -5, 0)]))
	player.add_animation_library("", library)
	room.add_child(player)
	add_child(room)
	ROOM_LOOPS.start_script(room, 10)
	await _frames(5)
	_check(_near(near.position.y, -5.0) and _near(far.position.y, -260.0), "clip 10: Near in view (%s, %s)" % [near.position, far.position])
	var rest: Dictionary = room.get_meta(ROOM_LOOPS.SCRIPT_REST_META)
	_check(rest.size() == 2 and rest[NodePath("Near")][0] == Vector3(0, -300, 0), "the rest poses are the ones before any script loop: %s" % [rest])
	ROOM_LOOPS.start_script(room, 9)
	await _frames(5)
	_check(_near(near.position.y, -300.0) and _near(far.position.y, -270.0), "clip 9 does not key Near: back at rest (%s, %s)" % [near.position, far.position])
	ROOM_LOOPS.start_script(room, 4)
	await _frames(5)
	_check(_near(near.position.y, -300.0) and _near(far.position.y, -5.0), "clip 4: only Far in view (%s, %s)" % [near.position, far.position])
	room.free()
	# A node an `animloop` clip moves is never reset: its loop owns it.
	var looped := _room()
	ROOM_LOOPS.start(looped)
	ROOM_LOOPS.start_script(looped, 3)
	var kept: Dictionary = looped.get_meta(ROOM_LOOPS.SCRIPT_REST_META)
	_check(not kept.has(NodePath("Mover1")) and not kept.has(NodePath("Mover2")), "nodes the animloop clips move are left out: %s" % [kept.keys()])
	looped.free()


# A one-frame clip that holds each node of `paths` at its value, like the original's script loops.
func _hold_at(paths: Array, values: Array) -> Animation:
	var anim := Animation.new()
	anim.length = 1.0 / 30.0
	for i in paths.size():
		var t := anim.add_track(Animation.TYPE_POSITION_3D)
		anim.track_set_path(t, NodePath(paths[i]))
		anim.position_track_insert_key(t, 0.0, values[i])
		anim.position_track_insert_key(t, anim.length, values[i])
	return anim


func _frames(n: int) -> void:
	for i in n:
		await get_tree().process_frame
