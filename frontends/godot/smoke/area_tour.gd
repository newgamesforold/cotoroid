# SPDX-License-Identifier: GPL-3.0-or-later
#
# Windowed tour of one area: loads scenes/module.tscn (the user args of the module smokes: --profile=, --module=
# or --load=) and saves one contact sheet to --out=<png>: the view the player starts with, interface included,
# then --people=<n> creatures seen from the front (default 5, different bodies first) and --places=<n> views of the
# floor from eye height, spread over the area, each along its longest clear line (default 6). Rooms are not culled
# in the views after the first. --full also saves each view at full size beside the sheet.
# --bare-start leaves the interface off the first view too.
# --behind=<m>,<m>,<degrees>,<fov> takes the first view from that far behind the leader, that high over the
# floor, looking that far down, instead of the player camera (the original's own framing, to compare pictures).
# --at=<tag> looks at the object with that tag only (all of them when several share it).
#
# Prints counts, tags and models, never text:
#   tour: load_ms=<n> creatures=<n> rooms=<n>
#   tour_view: <n> <kind> <tag or room> <model> at <position>
#   tour_person: <tag> <model> <head> <what is odd>   a creature with no clip playing, or off the floor by over 0.4 m
# Exit 3 when the module did not load.
extends Node

const LOAD_WAIT_MS := 90000
# A script error ends _run without a quit; the tour ends here instead.
const TOTAL_WAIT_S := 150.0
const START_FRAMES := 150
const SETTLE_FRAMES := 12
const EYE := 1.7
const TILE := Vector2i(640, 360)
const COLUMNS := 3
const FLOOR_GAP := 0.4
const ANGLES := [0.0, 0.6, -0.6, 1.2, -1.2, 1.9, -1.9, PI]

var _main: Node3D
var _world: CotoroidWorld
var _out := ""
var _people := 5
var _places := 6
var _full := false
var _bare_start := false
var _behind := PackedFloat64Array()
var _at := ""
var _camera: Camera3D
var _eye := Vector3.ZERO
var _look := Vector3.FORWARD
var _views: Array[Image] = []
var _solids: Array = []  # [world AABB, TriangleMesh, inverse transform]


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--out="):
			_out = arg.substr(6)
		elif arg.begins_with("--people="):
			_people = arg.substr(9).to_int()
		elif arg.begins_with("--places="):
			_places = arg.substr(9).to_int()
		elif arg.begins_with("--at="):
			_at = arg.substr(5).to_lower()
		elif arg == "--full":
			_full = true
		elif arg.begins_with("--behind="):
			_behind = arg.substr(9).split_floats(",")
		elif arg == "--bare-start":
			_bare_start = true
	_main = load("res://scenes/module.tscn").instantiate()
	add_child(_main)
	get_tree().create_timer(TOTAL_WAIT_S, true, false, true).timeout.connect(_give_up)
	_run.call_deferred()


func _run() -> void:
	var started := Time.get_ticks_msec()
	while not _main.get("loaded"):
		if Time.get_ticks_msec() - started > LOAD_WAIT_MS:
			printerr("tour: module did not load")
			get_tree().quit(3)
			return
		await get_tree().process_frame
	var load_ms := Time.get_ticks_msec() - started
	_world = _main.get_node("World")
	for i in START_FRAMES:
		await get_tree().process_frame
	if not _bare_start:
		await _shot("start", "-", "-")
	for layer in _main.find_children("*", "CanvasLayer", true, false):
		(layer as CanvasLayer).visible = false
	_make_camera()
	if _bare_start:
		if _behind.size() == 4:
			_stand_behind()
		await _shot("start", "-", "-")
	_main.get("_culling").enabled = false
	for i in 3:
		await get_tree().process_frame
	_gather_solids()
	if not RenderingServer.frame_pre_draw.is_connected(_hold_camera):
		RenderingServer.frame_pre_draw.connect(_hold_camera)
	_camera.fov = 75.0
	var creatures := _creatures()
	print("tour: load_ms=%d creatures=%d rooms=%d" % [load_ms, creatures.size(), _world.room_count()])
	_report_people(creatures)
	if _at != "":
		for i in _world.entity_count():
			if String(_world.entity_tag(i)).to_lower() == _at:
				await _visit(i)
	else:
		for i in _choose_people(creatures):
			await _visit(i)
		for spot in _choose_places():
			_stand_at(spot)
			await _shot("place", "-", "-")
	_save_sheet()
	get_tree().quit(0)


func _make_camera() -> void:
	_camera = Camera3D.new()
	_camera.name = "TourCamera"
	var was := get_viewport().get_camera_3d()
	if was != null:
		_camera.fov = was.fov
		_camera.near = was.near
		_camera.far = was.far
		_camera.cull_mask = was.cull_mask
		_camera.environment = was.environment
		_camera.attributes = was.attributes
	add_child(_camera)


# The leader seen from behind, as --behind says.
func _stand_behind() -> void:
	var leader: int = _main.call("_focus")
	var node: Node3D = _main.get_node("Entities").get_child(leader)
	var ahead := node.global_transform.basis * Vector3.FORWARD
	ahead.y = 0.0
	ahead = ahead.normalized()
	_eye = _world.interpolated_position(leader) - ahead * _behind[0] + Vector3.UP * _behind[1]
	_look = _eye + ahead.rotated(ahead.cross(Vector3.UP), -deg_to_rad(_behind[2])) * 10.0
	_camera.fov = _behind[3]
	RenderingServer.frame_pre_draw.connect(_hold_camera)


func _hold_camera() -> void:
	# Content or the module may take the view back each frame.
	if not _camera.current:
		_camera.make_current()
	_camera.global_position = _eye
	if _eye.distance_to(_look) > 0.01:
		_camera.look_at(_look)


func _creatures() -> Array:
	var out := []
	for i in _world.entity_count():
		if String(_world.entity_kind(i)) == "creature" and String(_world.entity_model(i)) != "" and not _world.entity_dead(i):
			out.append(i)
	return out


# The creatures with no clip playing or away from the floor under them.
func _report_people(creatures: Array) -> void:
	var nodes: Node = _main.get_node("Entities")
	for i: int in creatures:
		var odd := PackedStringArray()
		var node := nodes.get_child(i) as Node3D
		if not node.is_visible_in_tree():
			continue  # kept off stage by the content
		var playing := false
		for player in node.find_children("*", "AnimationPlayer", true, false):
			playing = playing or (player as AnimationPlayer).is_playing() or (player as AnimationPlayer).assigned_animation != ""
		if not playing:
			odd.append("no clip (wants %s)" % ",".join(_world.entity_anim_candidates(i)))
		var at: Vector3 = _world.interpolated_position(i)
		var ground: Variant = _world.pick(at + Vector3.UP * 1.5, Vector3.DOWN)
		if ground == null:
			odd.append("no floor under it")
		elif absf(ground.y - at.y) > FLOOR_GAP:
			odd.append("floor %+.2f m" % (ground.y - at.y))
		if not odd.is_empty():
			print("tour_person: %s %s %s %s" % [_world.entity_tag(i), _world.entity_model(i), _world.entity_head(i), "; ".join(odd)])


# Different bodies and heads first, then the rest, up to _people.
func _choose_people(creatures: Array) -> Array:
	var seen := {}
	var first := []
	var rest := []
	for i: int in creatures:
		var look := "%s/%s" % [_world.entity_model(i), _world.entity_head(i)]
		if seen.has(look):
			rest.append(i)
		else:
			seen[look] = true
			first.append(i)
	return (first + rest).slice(0, _people)


# Floor points spread over the area: each the farthest from those before, the first the player's.
func _choose_places() -> Array:
	var corners: PackedVector3Array = _world.walkmesh_triangles()
	var classes: PackedInt32Array = _world.walkmesh_classes()
	var middles: Array[Vector3] = []
	for t in corners.size() / 3:
		if t < classes.size() and classes[t] != 0:  # 0 is walkable
			continue
		middles.append((corners[t * 3] + corners[t * 3 + 1] + corners[t * 3 + 2]) / 3.0)
	var out: Array[Vector3] = []
	var last: Vector3 = _world.interpolated_position(_world.player_index())
	var gaps := PackedFloat32Array()
	gaps.resize(middles.size())
	gaps.fill(INF)
	while out.size() < _places and not middles.is_empty():
		var best := 0
		for m in middles.size():
			gaps[m] = minf(gaps[m], middles[m].distance_squared_to(last))
			if gaps[m] > gaps[best]:
				best = m
		last = middles[best]
		out.append(last)
	return out


# Eye height over the floor point, looking along the longest clear line.
func _stand_at(floor_point: Vector3) -> void:
	_eye = floor_point + Vector3.UP * EYE
	var best := -1.0
	for step in 16:
		var dir := Vector3.FORWARD.rotated(Vector3.UP, TAU * step / 16.0)
		var clear := _clear(_eye, _eye + dir * 40.0)
		if clear > best:
			best = clear
			_look = _eye + dir * 10.0 + Vector3.DOWN * 0.8


func _visit(i: int) -> void:
	var at: Vector3 = _world.interpolated_position(i)
	var node: Node3D = _main.get_node("Entities").get_child(i)
	var box := AABB(at, Vector3.ZERO)
	for found in node.find_children("*", "MeshInstance3D", true, false):
		var mesh := found as MeshInstance3D
		if mesh.is_visible_in_tree() and mesh.mesh != null:
			box = box.merge(mesh.global_transform * mesh.get_aabb())
	var tall := clampf(box.end.y - at.y, 0.6, 8.0)
	var middle := at + Vector3.UP * tall * 0.55
	var away := maxf(tall * 1.45, 1.6)
	var facing := node.global_transform.basis * Vector3.FORWARD
	facing.y = 0.0
	facing = facing.normalized() if facing.length() > 0.01 else Vector3.FORWARD
	var best := -1.0
	for angle: float in ANGLES:
		var dir := facing.rotated(Vector3.UP, angle)
		var clear := _clear(middle, middle + dir * away)
		if clear > best + 0.2:
			best = clear
			_eye = middle + dir * clampf(clear - 0.15, 0.4, away) + Vector3.UP * 0.15 * tall
			_look = middle
	await _shot(String(_world.entity_kind(i)), _world.entity_tag(i), "%s/%s" % [_world.entity_model(i), _world.entity_head(i)])


func _gather_solids() -> void:
	for found in _main.get_node("Rooms").find_children("*", "MeshInstance3D", true, false):
		var mesh := found as MeshInstance3D
		if mesh.mesh == null or not mesh.is_visible_in_tree():
			continue
		var tri := mesh.mesh.generate_triangle_mesh()
		if tri != null:
			_solids.append([mesh.global_transform * mesh.get_aabb(), tri, mesh.global_transform.affine_inverse()])


# How far the line from `from` to `to` is free of room surfaces.
func _clear(from: Vector3, to: Vector3) -> float:
	var best := from.distance_to(to)
	for solid in _solids:
		if not (solid[0] as AABB).intersects_segment(from, to):
			continue
		var hit: Dictionary = (solid[1] as TriangleMesh).intersect_segment(solid[2] * from, solid[2] * to)
		if not hit.is_empty():
			best = minf(best, from.distance_to((solid[2] as Transform3D).affine_inverse() * (hit["position"] as Vector3)))
	return best


func _shot(kind: String, what: String, model: String) -> void:
	for i in SETTLE_FRAMES:
		await get_tree().process_frame
	await RenderingServer.frame_post_draw
	var image := get_viewport().get_texture().get_image()
	print("tour_view: %d %s %s %s at %s" % [_views.size(), kind, what, model, _eye])
	if _full:
		image.save_png("%s-%02d.png" % [_out.get_basename(), _views.size()])
	image.resize(TILE.x, TILE.y, Image.INTERPOLATE_LANCZOS)
	image.convert(Image.FORMAT_RGB8)
	_views.append(image)


func _save_sheet() -> void:
	var rows := ceili(float(_views.size()) / COLUMNS)
	var sheet := Image.create_empty(TILE.x * COLUMNS, TILE.y * rows, false, Image.FORMAT_RGB8)
	for n in _views.size():
		sheet.blit_rect(_views[n], Rect2i(Vector2i.ZERO, TILE), Vector2i(n % COLUMNS, n / COLUMNS) * TILE)
	var err := sheet.save_png(_out)
	print("tour: views=%d err=%d out=%s" % [_views.size(), err, _out])


func _give_up() -> void:
	printerr("tour: not done in %d s" % int(TOTAL_WAIT_S))
	get_tree().quit(4)
