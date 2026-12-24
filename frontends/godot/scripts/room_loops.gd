# SPDX-License-Identifier: GPL-3.0-or-later
#
# The looping clips of room models. A room model carries `animloop*` clips (the
# star sphere and planet turning outside a window, fighters flying past with
# their fire). Cotoroid plays them all at once, from time 0, for as long as the
# room exists: our reading of the data, confirmed in part by research which
# has the original request the first three ordinary named room loops in succession, each at unit
# rate with start offset 0. So all loops
# at unit rate from 0 is right; the research says three, and by name the only models with more
# than three are placeables (`plc_kolp1`, `plc_kolp2`, `plc_light`, `plc_starmap`), none a room,
# so "all" and "the first three" are the same for rooms. Playback admission and later advancement
# stay unverified, and the flock speed cap below stays a designed difference.
# The clips of one model move different nodes, so they can run side by side:
# `start` plays the first on the model's own AnimationPlayer and each further one
# on an AnimationPlayer added next to it (one player plays one clip at a time),
# all from time 0 and looping. The glow, fade, light and emitter tracks of the
# room follow them too: `EMITTERS.drive_loops` and `MESH_FX.drive_loops` take the
# players `start` returns. While the core's clock is held (menus, pause) the
# rooms freeze like everything else: `hold`. Presentation only. `--room-loops=0`
# leaves the rooms still, as they were before.
# A clip that carries a flock (cut-out cards with a flipbook, below a node the clip
# moves) is the content's fastest thing near the eye, 18 to 21 m/s in most models:
# it was found too fast, so such a clip plays no faster
# than FLOCK_SPEED, with anything else it moves. A designed reading.

extends RefCounted

const MESH_FX := preload("res://scripts/mesh_fx.gd")
const EMITTERS := preload("res://scripts/emitters.gd")

const PREFIX := "animloop"
const FLOCK_SPEED := 5.0     # metres a second
const RATE_META := &"cotoroid_loop_rate"
## The room a loop player belongs to, and the room's world box (cached), for the culling distance.
const ROOM_META := &"cotoroid_loop_room"
const BOX_META := &"cotoroid_loop_box"
## A room's loops stand still while the camera is farther than this from the room, in units (a
## behaviour description of the original's animation pass, provisional; a unit is a metre).
const CULL_UNITS := 35.0


## `--room-loops=0|1` as `arg`: the setting `current` changes to (unchanged for
## any other argument or value).
static func parse_flag(arg: String, current: bool) -> bool:
	if arg == "--room-loops=0":
		return false
	if arg == "--room-loops=1":
		return true
	return current


## Whether a room's sprites are built to follow its clips (`EMITTERS.apply`'s `moves`), with
## the loops `on` or not. A loop moves the nodes above some sprites: Kashyyyk's flocks are
## cut-out cards under a dummy that `animloop1` flies round the sky, and drawn as fixed quads
## they flapped where the dummy rests and never flew. With the
## loops off nothing moves, so the sprites stay batched.
static func sprites_follow(on: bool) -> bool:
	return on


## The clips of `player` whose name starts with PREFIX, sorted, as
## [[full clip name, library name], ...] (a clip of the default library has no
## library part in its name).
static func loop_clips(player: AnimationPlayer) -> Array:
	var out := []
	for lib_name in player.get_animation_library_list():
		var lib: AnimationLibrary = player.get_animation_library(lib_name)
		if lib == null:
			continue
		for clip in lib.get_animation_list():
			if not String(clip).to_lower().begins_with(PREFIX):
				continue
			var full := String(clip) if String(lib_name) == "" else "%s/%s" % [lib_name, clip]
			out.append([full, String(lib_name)])
	out.sort()
	return out


## Starts every `animloop*` clip of the AnimationPlayers below `room` (in the
## tree), looping, from time 0. The rooms of one model share its clips, and all
## of them loop these. Returns the players that play them, one per clip ([] when `on` is
## false or the model has none).
static func start(room: Node, on := true) -> Array:
	var started := []
	if not on:
		return started
	for found in room.find_children("*", "AnimationPlayer", true, false):
		var first := found as AnimationPlayer
		var clips := loop_clips(first)
		for i in clips.size():
			var player := first
			if i > 0:
				# Another player beside the first, on the same library, so the clip
				# runs at the same time as the others.
				player = AnimationPlayer.new()
				player.name = "RoomLoop%d" % i
				first.get_parent().add_child(player, true)
				player.root_node = first.root_node
				player.add_animation_library(clips[i][1], first.get_animation_library(clips[i][1]))
			fit_length(room, player.get_animation(clips[i][0]), clips[i][0])
			player.get_animation(clips[i][0]).loop_mode = Animation.LOOP_LINEAR
			player.play(clips[i][0])
			var rate := flock_rate(player, clips[i][0])
			player.set_meta(RATE_META, rate)
			player.set_meta(ROOM_META, room)
			player.speed_scale = rate
			started.append(player)
	return started


## Lengthens `animation` (the clip `clip` of a room's player) to the length the content gives
## the clip. A clip that moves no node of the model (it only keys glow, fade, light or emitter
## controllers: the pulsing panels and lamps) reaches Godot as one placeholder channel whose
## last key is at 0 (or short of the clip), so the importer makes it a few milliseconds long
## and a loop of it would restart a thousand times a second, freezing every keyed value at
## its first row. The length comes from the keyed tracks (`extras.kotor.length`, or the last
## key of a track: `MESH_FX.read_tracks`, `EMITTERS.read_tracks`). Never shortens. Returns the
## length the clip has after.
static func fit_length(room: Node, animation: Animation, clip: String) -> float:
	if animation == null:
		return 0.0
	var wanted := _keyed_length(room, clip)
	if wanted > animation.length:
		animation.length = wanted
	return animation.length


# The longest length that the keyed-track metadata of `room` gives the clip named `clip`
# (the library part of a full name is dropped; compared without case), 0 when it has none.
static func _keyed_length(room: Node, clip: String) -> float:
	var bare := clip.get_slice("/", clip.get_slice_count("/") - 1).to_lower()
	var best := 0.0
	for meta in [MESH_FX.TRACKS_META, EMITTERS.TRACKS_META]:
		var tracks: Variant = room.get_meta(meta, null) if room.has_meta(meta) else null
		if not tracks is Dictionary:
			continue
		for key in tracks:
			if String(key).to_lower() == bare and tracks[key] is Dictionary:
				best = maxf(best, float(tracks[key].get("length", 0.0)))
	return best


## The rate at which `player` plays `clip`: 1, or below it when the clip carries a flock faster
## than FLOCK_SPEED (the fastest such node, by the length of its path over the clip's length).
static func flock_rate(player: AnimationPlayer, clip: String) -> float:
	var animation := player.get_animation(clip)
	var root := player.get_node_or_null(player.root_node)
	if animation == null or root == null or animation.length <= 0.0:
		return 1.0
	var fastest := 0.0
	for t in animation.get_track_count():
		if animation.track_get_type(t) != Animation.TYPE_POSITION_3D or animation.track_get_key_count(t) < 2:
			continue
		var path := 0.0
		for k in animation.track_get_key_count(t) - 1:
			path += (animation.track_get_key_value(t, k) as Vector3).distance_to(animation.track_get_key_value(t, k + 1))
		var speed := path / animation.length
		if speed > fastest and _carries_flock(root.get_node_or_null(NodePath(String(animation.track_get_path(t).get_concatenated_names())))):
			fastest = speed
	return minf(1.0, FLOCK_SPEED / fastest) if fastest > 0.0 else 1.0


# Whether `node` or anything below it is a cut-out card with a flipbook that plays.
static func _carries_flock(node: Node) -> bool:
	if node == null:
		return false
	var extras: Variant = node.get_meta("extras", null) if node.has_meta("extras") else null
	var kotor: Variant = extras.get("kotor", null) if extras is Dictionary else null
	if kotor is Dictionary and kotor.get("emitter") is Dictionary:
		var e: Dictionary = kotor["emitter"]
		var fps: Variant = kotor.get("static_controllers", {}).get("fps", [0.0])
		if str(e.get("update", "")) == "single" and str(e.get("blend", "")) != "lighten" and int(e.get("x_grid", 1)) * int(e.get("y_grid", 1)) > 1 \
				and fps is Array and not fps.is_empty() and float(fps[0]) > 0.0:
			return true
	for child in node.get_children():
		if _carries_flock(child):
			return true
	return false


## Freezes `players` while the core's clock is `held`, lets them run otherwise. A room's loops
## (not a script loop) also stand still while `camera_at` is more than CULL_UNITS from the room;
## leave `camera_at` at its default for no culling.
static func hold(players: Array, held: bool, camera_at := Vector3.INF) -> void:
	for p in players:
		var player := p as AnimationPlayer
		if not is_instance_valid(player):
			continue
		var culled := camera_at != Vector3.INF and is_culled(player, camera_at)
		var scale: float = 0.0 if held or culled else float(player.get_meta(RATE_META, 1.0))
		if player.speed_scale != scale:
			player.speed_scale = scale


## Whether the room of `player`'s loop is farther than CULL_UNITS from `camera_at` (a player that
## belongs to no room is never culled).
static func is_culled(player: AnimationPlayer, camera_at: Vector3) -> bool:
	var room: Variant = player.get_meta(ROOM_META, null) if player.has_meta(ROOM_META) else null
	if not room is Node3D or not is_instance_valid(room):
		return false
	return room_distance(room as Node3D, camera_at) > CULL_UNITS


## The distance from `point` to the box of `room`'s meshes (0 inside it).
static func room_distance(room: Node3D, point: Vector3) -> float:
	var box := AABB()
	if room.has_meta(BOX_META):
		box = room.get_meta(BOX_META)
	else:
		box = _world_box(room)
		room.set_meta(BOX_META, box)
	return point.distance_to(point.clamp(box.position, box.end))


static func _world_box(room: Node3D) -> AABB:
	var box := AABB()
	var first := true
	for found in room.find_children("*", "MeshInstance3D", true, false):
		var mi := found as MeshInstance3D
		if mi.mesh == null or not mi.is_inside_tree():
			continue
		var world_box := mi.global_transform * mi.get_aabb()
		box = world_box if first else box.merge(world_box)
		first = false
	if first:
		return AABB(room.global_position if room.is_inside_tree() else room.position, Vector3.ZERO)
	return box


# ---- script loops (PlayRoomAnimation, ADR-0029 amendment 4) ----
# A script sets a room looping with `PlayRoomAnimation(room, N)`: the core keeps the last N
# per room (snapshot `presentation.room_animations`) and the room plays its `scriptloopNN`
# clip (NN = N, two digits), looping, from the moment it is applied. Reading, on the
# evidence of the call and the clip names alone (guesses, not research): the clip loops
# (the K1CP calls are never repeated to keep one going); a later call replaces the
# earlier script loop of that room (the old player is stopped and freed); the ambient
# `animloop*` loops keep running beside it, each on its own player, because the script
# loop is played on one more player added beside the first, as the further `animloop`
# clips are, so it never takes the model's own player from them. A clip the model
# lacks is counted (`missing_script_clips`) and ignored. `hold` freezes the script
# player with the others (it keeps RATE_META). `--room-loops=0` leaves it still too.

const SCRIPT_PREFIX := "scriptloop"
const SCRIPT_META := &"cotoroid_script_loop"

## Script loops asked for that the room model has no clip for (tooling).
static var missing_script_clips := 0


## The clip name of script animation `animation` (1 to 20): `scriptloop03`.
static func script_clip_name(animation: int) -> String:
	return "%s%02d" % [SCRIPT_PREFIX, animation]


## The AnimationPlayer playing the script loop of `room`, or null.
static func script_player(room: Node) -> AnimationPlayer:
	if not room.has_meta(SCRIPT_META):
		return null
	var p: Variant = room.get_meta(SCRIPT_META)
	return p as AnimationPlayer if is_instance_valid(p) else null


# A script clip does not key every node the room's other script clips move: Godot's glTF
# import leaves out a track whose keys all equal the node's rest pose (the Ebon Hawk's
# window boxes, `m12aa_01q`: Yavin's box is at rest in clips 01 to 09, so only clip 10
# keys it). Played as it is, a clip after another leaves those nodes where the earlier one
# put them: the Yavin box stayed in the window when the Hawk flew on to Tatooine, the two
# boxes one centimetre apart, and their depths fought in stripes that crawled as the camera
# turned. So each such node is put back at its rest pose when a
# clip starts that does not key it. The rest poses are read on the room's first script
# loop, before any has moved a node; a node an `animloop` clip also moves is left alone.
const SCRIPT_REST_META := &"cotoroid_script_rest"


## The nodes (paths from `player`'s root) that the `scriptloop*` clips of `lib` key, with
## the position, rotation and scale each has now: {NodePath: [Vector3, Quaternion, Vector3]}.
static func script_rest_poses(player: AnimationPlayer, lib: AnimationLibrary) -> Dictionary:
	var root := player.get_node_or_null(player.root_node)
	var out := {}
	if root == null:
		return out
	var moved_by_loops := {}
	for clip in lib.get_animation_list():
		if String(clip).to_lower().begins_with(PREFIX):
			for path in _keyed_nodes(lib.get_animation(clip)):
				moved_by_loops[path] = true
	for clip in lib.get_animation_list():
		if not String(clip).to_lower().begins_with(SCRIPT_PREFIX):
			continue
		for path in _keyed_nodes(lib.get_animation(clip)):
			if out.has(path) or moved_by_loops.has(path):
				continue
			var node := root.get_node_or_null(path) as Node3D
			if node != null:
				out[path] = [node.position, node.quaternion, node.scale]
	return out


## Puts the nodes of `rest` (`script_rest_poses`) that `animation` does not key back at
## their rest poses. Returns how many it put back.
static func reset_unkeyed(player: AnimationPlayer, rest: Dictionary, animation: Animation) -> int:
	var root := player.get_node_or_null(player.root_node)
	if root == null or animation == null:
		return 0
	var keyed := {}
	for path in _keyed_nodes(animation):
		keyed[path] = true
	var reset := 0
	for path in rest:
		if keyed.has(path):
			continue
		var node := root.get_node_or_null(path) as Node3D
		if node == null:
			continue
		node.position = rest[path][0]
		node.quaternion = rest[path][1]
		node.scale = rest[path][2]
		reset += 1
	return reset


# The node paths (no property part) of the transform tracks of `animation`.
static func _keyed_nodes(animation: Animation) -> Array:
	var out := []
	if animation == null:
		return out
	for t in animation.get_track_count():
		match animation.track_get_type(t):
			Animation.TYPE_POSITION_3D, Animation.TYPE_ROTATION_3D, Animation.TYPE_SCALE_3D:
				var path := NodePath(String(animation.track_get_path(t).get_concatenated_names()))
				if not out.has(path):
					out.append(path)
	return out


## Starts `animation`'s `scriptloopNN` clip of `room` looping from time 0 in place of the
## room's earlier script loop (stopped and freed; the caller drops it from its lists
## first: `script_player`). Returns the player now playing it, or null when `on` is false
## or the model has no such clip (the earlier loop is then left as it was).
static func start_script(room: Node, animation: int, on := true) -> AnimationPlayer:
	if not on:
		return null
	var wanted := script_clip_name(animation)
	for found in room.find_children("*", "AnimationPlayer", true, false):
		var first := found as AnimationPlayer
		if first.has_meta(SCRIPT_META):
			continue
		for lib_name in first.get_animation_library_list():
			var lib: AnimationLibrary = first.get_animation_library(lib_name)
			if lib == null:
				continue
			for clip in lib.get_animation_list():
				if String(clip).to_lower() != wanted:
					continue
				if not room.has_meta(SCRIPT_REST_META):
					room.set_meta(SCRIPT_REST_META, script_rest_poses(first, lib))
				var old := script_player(room)
				if old != null:
					old.stop()
					old.get_parent().remove_child(old)
					old.free()
				var player := AnimationPlayer.new()
				player.name = "ScriptLoop"
				player.set_meta(SCRIPT_META, true)
				first.get_parent().add_child(player, true)
				player.root_node = first.root_node
				player.add_animation_library(lib_name, lib)
				var full := String(clip) if String(lib_name) == "" else "%s/%s" % [lib_name, clip]
				fit_length(room, player.get_animation(full), full)
				player.get_animation(full).loop_mode = Animation.LOOP_LINEAR
				reset_unkeyed(player, room.get_meta(SCRIPT_REST_META), player.get_animation(full))
				player.play(full)
				player.set_meta(RATE_META, 1.0)
				player.speed_scale = 1.0
				room.set_meta(SCRIPT_META, player)
				return player
	missing_script_clips += 1
	return null
