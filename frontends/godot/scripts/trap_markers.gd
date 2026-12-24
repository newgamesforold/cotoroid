# SPDX-License-Identifier: GPL-3.0-or-later
#
# The mines and traps the party can see, on the floor (protocol v29, ADR-0030 amendment 3). The core
# searches for traps by itself, lists the ones the party found (or laid) in the snapshot and
# validates Disarm and Recover; this draws what the core lists and nothing else:
#
#   * a translucent fill and an outline on the trap's area, with a clear pulse (the fill and the
#     outline swell and glow brighter once every 1.5 s): red for a trap of the area, a cool
#     blue-green for a mine the party laid;
#   * the marker brightens, and the trap's name shows over it, while the pointer is over it;
#   * a click on the floor in the area (or near its middle) is offered to the actions panel, which
#     opens the Disarm / Recover menu instead of anything else;
#   * the events of a find, a disarm, a failed attempt and a mine on a lock become a line of text
#     (`notice`).
#
# Ground height: each point of the area is put on the floor with the same ray the floor click uses
# (`world.pick`, from above, straight down), plus a small lift, so the decal follows a slope; where
# the ray finds nothing the point keeps the object's own height. The area is drawn as rings (the
# edge, an inner ring, the middle) so a bend of the floor inside it cannot cut through the fill.
# Presentation only: nothing here decides whether a trap can be disarmed.
extends RefCounted

const UI := preload("res://scripts/ui_kit.gd")
const POINTER := preload("res://scripts/pointer.gd")

## A trap of the area (the kit's error red) and a mine the party laid (cool blue-green).
const HOSTILE := UI.ERROR
const OWN := Color(0.3, 0.85, 0.78)

## Off the floor, metres: the fill and the outline sit above it so they do not fight with it.
const FILL_LIFT_M := 0.05
const LINE_LIFT_M := 0.065
## The ray for the floor starts this far above the area's own height.
const RAY_UP_M := 1.5
## The edge is cut into pieces of at most this length so each point can follow the floor (and into
## no more than MAX_EDGE_POINTS in all).
const EDGE_STEP_M := 1.0
const MAX_EDGE_POINTS := 96
## The width of the outline, metres.
const LINE_WIDTH_M := 0.1
## A click this close to the middle of a trap is on it, whatever its area.
const CLICK_RADIUS_M := 1.5
## The opacity of the fill and the outline at the low and the high of the pulse.
const FILL_ALPHA_LOW := 0.1
const FILL_ALPHA_HIGH := 0.35
const LINE_ALPHA_LOW := 0.4
const LINE_ALPHA_HIGH := 1.0
## Hovered: held near the high, still breathing a little.
const HOVER_FILL_ALPHA_LOW := 0.4
const HOVER_FILL_ALPHA_HIGH := 0.55
## One beat every 1.5 s; at its high the colour is lightened this much (the glow).
const PULSE_HZ := 1.0 / 1.5
const PULSE_GLOW := 0.35
## The line of a failed attempt names a trap the party knows.
const FALLBACK_NAME := "mine"
## The row of Demolitions in `skills.2da`.
const DEMOLITIONS := 1

## Callable(text: String): shows a line (the actions panel's toast).
var notice := Callable()
## Whether the markers are drawn and take clicks; module.gd sets it every frame.
var shown := true

var _world: Object
var _parent: Node
var _root: Node3D
var _layer: CanvasLayer
var _label: Label
# {key: {"row": Dictionary, "fill": MeshInstance3D, "line": MeshInstance3D, "color": Color}}
var _marks := {}
var _sig := ""
var _time := 0.0
var _hover_key := ""


func _init(parent: Node, world: Object) -> void:
	_parent = parent
	_world = world
	_root = Node3D.new()
	_root.name = "TrapMarkers"
	parent.add_child(_root)
	_layer = CanvasLayer.new()
	_layer.layer = 3
	parent.add_child(_layer)
	_label = UI.as_role(Label.new(), "", "name")
	_label.visible = false
	_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_layer.add_child(_label)
	if world != null and world.has_signal("step_events"):
		world.step_events.connect(_on_step_events, CONNECT_DEFERRED)


## The key a trap is known by in the rows and the events.
static func key_of(index: int, generation: int) -> String:
	return "%d:%d" % [index, generation]


static func _row_key(row: Dictionary) -> String:
	return key_of(int(row.get("entity_index", -1)), int(row.get("entity_generation", -1)))


## Removes every marker (an area changed or a save was loaded); the next `update` draws the
## core's list again.
func reset() -> void:
	_clear()
	_sig = ""
	_hover_key = ""


func _clear() -> void:
	for key in _marks:
		for part in ["fill", "line"]:
			var node: Node3D = _marks[key].get(part)
			if node != null and is_instance_valid(node):
				_root.remove_child(node)
				node.queue_free()
	_marks = {}


func has_traps() -> bool:
	return shown and not _marks.is_empty()


## The drawn traps' rows (what the headless check reads).
func rows() -> Array:
	var out: Array = []
	for key in _marks:
		out.append(_marks[key]["row"])
	return out


func marker_count() -> int:
	return _marks.size()


## Whether the marker of the trap with `key` is drawn brighter (the pointer is on it).
func is_hovered(key: String) -> bool:
	return _hover_key == key


## Whether the markers are on screen now.
func markers_visible() -> bool:
	return _root != null and _root.visible


## One frame: draws the core's list (rebuilt when it changes), pulses it, and brightens the one the
## pointer is on. `active` false hides everything (a cutscene, a conversation, a screen over the
## world); `pointer_free` says nothing else (an entity, a panel) has the pointer.
func update(delta: float, active: bool, camera: Camera3D, pointer_free: bool) -> void:
	shown = active
	_root.visible = active
	if not active:
		_label.visible = false
		_hover_key = ""
		return
	var list: Array = _world.detected_traps()
	var sig := _signature(list)
	if sig != _sig:
		_sig = sig
		_rebuild(list)
	_time += delta
	var hover := ""
	if pointer_free and camera != null and not _marks.is_empty() and DisplayServer.get_name() != "headless":
		var viewport := camera.get_viewport()
		var mouse := POINTER.position(viewport)
		if viewport.get_visible_rect().has_point(mouse):
			var hit: Variant = _world.pick(camera.project_ray_origin(mouse), camera.project_ray_normal(mouse))
			if hit is Vector3:
				hover = _row_key(trap_at(hit))
	set_hover(hover)
	_pulse()
	_place_label(camera)


## Puts the hover on the trap with `key` ("" for none).
func set_hover(key: String) -> void:
	_hover_key = key if _marks.has(key) else ""


func _signature(list: Array) -> String:
	var parts := PackedStringArray()
	for row in list:
		parts.append("%s|%s|%s|%s" % [_row_key(row), row.get("disarmable", false), row.get("laid", false), row.get("polygon", PackedVector3Array()).size()])
	return ",".join(parts)


func _rebuild(list: Array) -> void:
	_clear()
	for row in list:
		var key := _row_key(row)
		var colour: Color = OWN if bool(row.get("laid", false)) else HOSTILE
		var polygon: PackedVector3Array = row.get("polygon", PackedVector3Array())
		if polygon.size() < 3:
			continue
		var built := _build(row, polygon)
		var fill := MeshInstance3D.new()
		fill.name = "Fill"
		fill.mesh = built[0]
		fill.material_override = _material()
		fill.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		var line := MeshInstance3D.new()
		line.name = "Outline"
		line.mesh = built[1]
		line.material_override = _material()
		line.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		_root.add_child(fill)
		_root.add_child(line)
		_marks[key] = {"row": row, "fill": fill, "line": line, "color": colour}


# An unshaded, translucent material that is tested against the depth but writes none: it can sit
# on the floor without taking part in what the floor hides, and is drawn after it.
func _material() -> StandardMaterial3D:
	var m := StandardMaterial3D.new()
	m.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	m.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	m.cull_mode = BaseMaterial3D.CULL_DISABLED
	m.depth_draw_mode = BaseMaterial3D.DEPTH_DRAW_DISABLED
	m.render_priority = 2
	return m


# The y of the floor under (x, z): the ray the floor click uses, from above and straight down.
func _floor_y(x: float, z: float, ref_y: float) -> float:
	var hit: Variant = _world.pick(Vector3(x, ref_y + RAY_UP_M, z), Vector3.DOWN)
	return (hit as Vector3).y if hit is Vector3 else ref_y


# The edge of `polygon` cut into short pieces.
func _edge_points(polygon: PackedVector3Array) -> PackedVector3Array:
	var perimeter := 0.0
	for i in polygon.size():
		var a := polygon[i]
		var b := polygon[(i + 1) % polygon.size()]
		perimeter += Vector2(b.x - a.x, b.z - a.z).length()
	var step := maxf(EDGE_STEP_M, perimeter / float(MAX_EDGE_POINTS))
	var out := PackedVector3Array()
	for i in polygon.size():
		var a := polygon[i]
		var b := polygon[(i + 1) % polygon.size()]
		var pieces := maxi(1, int(ceil(Vector2(b.x - a.x, b.z - a.z).length() / step)))
		for k in pieces:
			out.append(a.lerp(b, float(k) / float(pieces)))
	return out


# [fill mesh, outline mesh] of a trap's area, on the floor.
func _build(row: Dictionary, polygon: PackedVector3Array) -> Array:
	var ref_y: float = (row["center"] as Vector3).y
	var centre: Vector3 = row["center"]
	var edge := _edge_points(polygon)
	var n := edge.size()
	# Rings: the edge (0..n-1), halfway to the middle (n..2n-1), the middle (2n).
	var fill_vertices := PackedVector3Array()
	var line_vertices := PackedVector3Array()
	var fill_indices := PackedInt32Array()
	var line_indices := PackedInt32Array()
	for p in edge:
		fill_vertices.append(Vector3(p.x, _floor_y(p.x, p.z, ref_y) + FILL_LIFT_M, p.z))
	for p in edge:
		var q := Vector3(centre.x + (p.x - centre.x) * 0.5, 0.0, centre.z + (p.z - centre.z) * 0.5)
		q.y = _floor_y(q.x, q.z, ref_y) + FILL_LIFT_M
		fill_vertices.append(q)
	fill_vertices.append(Vector3(centre.x, _floor_y(centre.x, centre.z, ref_y) + FILL_LIFT_M, centre.z))
	for i in n:
		var j := (i + 1) % n
		fill_indices.append_array([i, j, n + j, i, n + j, n + i, n + i, n + j, 2 * n])
	# The outline: a ribbon from the edge a little way toward the middle.
	for i in n:
		var p := fill_vertices[i]
		line_vertices.append(Vector3(p.x, p.y + (LINE_LIFT_M - FILL_LIFT_M), p.z))
	for i in n:
		var p := fill_vertices[i]
		var toward := Vector2(centre.x - p.x, centre.z - p.z)
		var inset := toward.normalized() * minf(LINE_WIDTH_M, toward.length() * 0.5) if toward.length() > 0.001 else Vector2.ZERO
		var x := p.x + inset.x
		var z := p.z + inset.y
		line_vertices.append(Vector3(x, _floor_y(x, z, ref_y) + LINE_LIFT_M, z))
	for i in n:
		var j := (i + 1) % n
		line_indices.append_array([i, j, n + j, i, n + j, n + i])
	return [_mesh(fill_vertices, fill_indices), _mesh(line_vertices, line_indices)]


func _mesh(vertices: PackedVector3Array, indices: PackedInt32Array) -> ArrayMesh:
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = vertices
	arrays[Mesh.ARRAY_INDEX] = indices
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	return mesh


## The colour and alpha a marker has now, for the fill and the outline (what the headless check
## reads): brighter when hovered, breathing with the pulse.
func alpha_of(key: String, line: bool) -> float:
	if not _marks.has(key):
		return 0.0
	var hovered := key == _hover_key
	var low: float
	var high: float
	if line:
		low = LINE_ALPHA_HIGH if hovered else LINE_ALPHA_LOW
		high = LINE_ALPHA_HIGH
	else:
		low = HOVER_FILL_ALPHA_LOW if hovered else FILL_ALPHA_LOW
		high = HOVER_FILL_ALPHA_HIGH if hovered else FILL_ALPHA_HIGH
	return clampf(lerpf(low, high, beat()), 0.0, 1.0)


## Where the pulse is now: 0 at its low, 1 at its high (what the headless check reads).
func beat() -> float:
	return 0.5 * (1.0 - cos(_time * TAU * PULSE_HZ))


## The colour a marker's part is drawn in now: its own colour, lightened toward its high (the glow)
## and more when hovered, with `alpha_of`'s opacity.
func colour_of(key: String, line: bool) -> Color:
	if not _marks.has(key):
		return Color(0, 0, 0, 0)
	var colour: Color = _marks[key]["color"]
	var glow := PULSE_GLOW * beat() + (0.25 if key == _hover_key else 0.0)
	var lit := colour.lightened(clampf(glow, 0.0, 1.0))
	lit.a = alpha_of(key, line)
	return lit


func _pulse() -> void:
	for key in _marks:
		var mark: Dictionary = _marks[key]
		for part in ["fill", "line"]:
			var node: MeshInstance3D = mark[part]
			(node.material_override as StandardMaterial3D).albedo_color = colour_of(key, part == "line")


func _place_label(camera: Camera3D) -> void:
	if _hover_key == "" or camera == null:
		_label.visible = false
		return
	var row: Dictionary = _marks[_hover_key]["row"]
	var at: Vector3 = row["center"] + Vector3(0.0, 0.4, 0.0)
	if camera.is_position_behind(at):
		_label.visible = false
		return
	UI.as_role(_label, str(row.get("name", FALLBACK_NAME)), "name", (_marks[_hover_key]["color"] as Color).lightened(0.3))
	_label.visible = true
	var screen := camera.unproject_position(at)
	var size := _label.get_combined_minimum_size()
	var view := _label.get_viewport().get_visible_rect().size
	var edge := float(UI.u) * 0.2
	var pos := screen - size * Vector2(0.5, 1.0)
	_label.position = Vector2(clampf(pos.x, edge, maxf(edge, view.x - size.x - edge)), clampf(pos.y, edge, maxf(edge, view.y - size.y - edge)))


# ---- clicks ----


## The row of the trap a floor point is on: inside its area, else within CLICK_RADIUS_M of its
## middle (the nearest middle wins); {} for none, and while the markers are hidden.
func trap_at(point: Vector3) -> Dictionary:
	if not shown:
		return {}
	var best := {}
	var best_d := INF
	for key in _marks:
		var row: Dictionary = _marks[key]["row"]
		var centre: Vector3 = row["center"]
		var d := Vector2(point.x - centre.x, point.z - centre.z).length()
		var inside := _inside(point, row.get("polygon", PackedVector3Array()))
		if (inside or d <= CLICK_RADIUS_M) and d < best_d:
			best = row
			best_d = d
	return best


# Whether (x, z) of `point` is inside the polygon's ground outline.
static func _inside(point: Vector3, polygon: PackedVector3Array) -> bool:
	var inside := false
	var n := polygon.size()
	var j := n - 1
	for i in n:
		var a := polygon[i]
		var b := polygon[j]
		if (a.z > point.z) != (b.z > point.z) and point.x < (b.x - a.x) * (point.z - a.z) / (b.z - a.z) + a.x:
			inside = not inside
		j = i
	return inside


# ---- events ----


func _on_step_events(events_json: String) -> void:
	var parsed: Variant = JSON.parse_string(events_json)
	if parsed is Array:
		on_events(parsed)


static func _name(value: Variant) -> String:
	if value is String:
		return value
	if value is Dictionary and not value.is_empty():
		return str(value.keys()[0])
	return ""


func _say(text: String) -> void:
	if text != "" and notice.is_valid():
		notice.call(text)


# The name of the trap with `key`: its row's name, else the plain word.
func _trap_name(key: String) -> String:
	if _marks.has(key):
		return str(_marks[key]["row"].get("name", FALLBACK_NAME))
	for row in _world.detected_traps():
		if _row_key(row) == key:
			return str(row.get("name", FALLBACK_NAME))
	return FALLBACK_NAME


func _creature_name(identity: Dictionary) -> String:
	var index: int = _world.entity_index_for_id(int(identity.get("index", -1)), int(identity.get("generation", -1)))
	var shown_name := str(_world.entity_name(index)) if index >= 0 else ""
	return shown_name if shown_name != "" else "Someone"


## Reads one ordered batch of core events (the `step_events` payload, parsed): a find, and what
## came of a disarm or a recover.
func on_events(events: Array) -> void:
	for event in events:
		if not event is Dictionary or event.is_empty():
			continue
		var kind: String = event.keys()[0]
		var p: Variant = event[kind]
		if not p is Dictionary:
			continue
		if kind == "TrapDetected":
			var key := _identity_key(p.get("trap", {}))
			_say("%s found a %s." % [_creature_name(p.get("detector", {})), _trap_name(key).to_lower()])
		elif kind == "SkillUsed":
			_skill_used(p)
		elif kind == "UnlockAttempted" and _name(p.get("method")) == "Mine":
			_say(_blast_text(p))


# Whether the object is a door or a container: what a mine is attached to.
func _is_lock(identity: Dictionary) -> bool:
	var index: int = _world.entity_index_for_id(int(identity.get("index", -1)), int(identity.get("generation", -1)))
	return index >= 0 and str(_world.entity_kind(index)) in ["door", "placeable"]


func _identity_key(identity: Variant) -> String:
	if identity is Dictionary:
		return key_of(int(identity.get("index", -1)), int(identity.get("generation", -1)))
	return ""


# What came of a mine on a lock, with the sum when it was not enough.
static func _blast_text(p: Dictionary) -> String:
	if bool(p.get("success", false)):
		return "The lock is blasted open."
	var total := int(p.get("roll", 0)) + int(p.get("bonus", 0)) + int(p["method"]["Mine"].get("strength", 0))
	return "The lock holds: the blast was %d against %d." % [total, int(p.get("dc", 0))]


# A skill used on something the party knows is a trap: say how it went.
func _skill_used(p: Dictionary) -> void:
	var key := _identity_key(p.get("target", {}))
	var effect := _name(p.get("effect"))
	var known := _marks.has(key)
	var trap_name := _trap_name(key).to_lower()
	match effect:
		"TrapDisarmed":
			_say("The %s is disarmed." % trap_name)
		"TrapRecovered":
			_say("The %s is disarmed and recovered." % trap_name)
		"MineAttached":
			_say("The mine goes off in three seconds.")
		"TrapSetOff":
			_say("The %s went off." % trap_name)
		"Failed":
			if known:
				_say("Could not disarm the %s." % trap_name)
			elif int(p.get("skill", -1)) == DEMOLITIONS and _is_lock(p.get("target", {})):
				_say("The mine could not be attached.")
