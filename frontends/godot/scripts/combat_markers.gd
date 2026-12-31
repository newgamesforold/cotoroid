# SPDX-License-Identifier: GPL-3.0-or-later
#
# Who the leader's plan is aimed at, and what it will do to them, in the world (combat interface,
# ADR-0047). Words stay in the queue strip;
# here a ring on the floor says who, and an icon over the head says what:
#
#   * solid gold ring: the target of what the leader is doing now;
#   * blue ring: only queued orders are aimed here;
#   * dim grey ring: only the attack the leader returns to, after its orders, is aimed here;
#   * over the head, one icon per step of the plan on this target, numbered as in the queue
#     strip: 1 with a gold rim is what the leader is doing now, 2 to 5 with a blue rim are queued;
#   * a throw at the floor has the same icon over the place, and its ring is the blast's reach.
#
# Presentation only: it reads the leader's row of `combat_status` and decides nothing. An order
# on the leader itself (a heal) has no marker: the strip already says it, and a ring underfoot
# would only hide what is near.
extends RefCounted

const UI := preload("res://scripts/ui_kit.gd")
const PICK_HALO := preload("res://scripts/pick_halo.gd")

## Over the hit-point bar (hp_bars.gd sits LIFT_M above the head, 6 px tall).
const LIFT_M := 0.15
const CLEAR_PX := 10.0
const STACK_GAP_PX := 2.0
## Off the floor, so that the ring does not fight with it.
const RING_LIFT_M := 0.04
const RING_MIN_M := 0.45
const RING_MAX_M := 1.6
const BACK_RING_ALPHA := 0.5
## How high over a place on the floor its icon stands.
const FLOOR_ICON_M := 1.2

## Callable(action: Dictionary) -> Texture2D: the picture of an action, or null.
var icon_of := Callable()
## Callable(action: Dictionary) -> float: how far a thrown item reaches, metres, or 0.
var area_of := Callable()

var _parent: Node
var _layer: CanvasLayer
# {entity index: {"box": HBoxContainer, "ring": MeshInstance3D, "sig": String}}
var _marks := {}
var _ring_mesh: TorusMesh
var _thin_ring_mesh: TorusMesh
var _unit := 20.0
# Where this frame's badges went, screen rectangles.
var _placed: Array = []


func _init(parent: Node) -> void:
	_parent = parent
	_layer = CanvasLayer.new()
	_layer.layer = 3
	parent.add_child(_layer)
	_ring_mesh = TorusMesh.new()
	_ring_mesh.inner_radius = 0.86
	_ring_mesh.outer_radius = 1.0
	_ring_mesh.rings = 48
	_ring_mesh.ring_segments = 6
	# A blast's reach is metres across: the same band would be half a metre wide.
	_thin_ring_mesh = TorusMesh.new()
	_thin_ring_mesh.inner_radius = 0.975
	_thin_ring_mesh.outer_radius = 1.0
	_thin_ring_mesh.rings = 96
	_thin_ring_mesh.ring_segments = 4


## The leader's plan in the order it will really happen, one number for each step, for the queue
## strip and the markers alike. {"steps": [{"number", "action", "order"}], "then": action or {}}.
## Step 1 is the current action, if any. An order with a feat, power or item goes ahead of the
## attack at the next round, which then resumes; a plain attack order waits for that attack to
## end, so the attack is a step of its own before it, and nothing is left to go back to after it.
## "order" is false on a step that is not an order and so cannot be removed.
static func sequence(row: Dictionary) -> Dictionary:
	var current: Dictionary = row.get("current", {})
	var orders: Array = row.get("orders", [])
	var standing: Dictionary = row.get("resumes", {})
	var current_stands: bool = standing.is_empty() and current.get("kind", "") == "attack" and not current.get("order", false)
	if current_stands:
		standing = current
	var steps: Array = []
	if not current.is_empty():
		steps.append({"number": 1, "action": current, "order": false})
	var number := 2
	var has_plain := false
	for n in orders.size():
		var plain: bool = orders[n].get("kind", "") == "attack" and orders[n].get("mode", "") == ""
		if plain and not has_plain:
			has_plain = true
			if not standing.is_empty() and (n > 0 or not current_stands):
				steps.append({"number": number, "action": standing, "order": false})
				number += 1
		steps.append({"number": number, "action": orders[n], "order": true})
		number += 1
	var then: Dictionary = {}
	if not has_plain and (not row.get("resumes", {}).is_empty() or (current_stands and not orders.is_empty())):
		then = standing
	return {"steps": steps, "then": then, "next": number}


## The plan by target: [{"index", "ring" ("now"|"order"|"back"), "orders": [{"number", "action"}]}].
## "orders" holds every step aimed here, the current action as number 1.
static func plan(row: Dictionary) -> Array:
	var leader := int(row.get("entity", -1))
	var out := {}
	var entry := func(action: Dictionary, ring: String) -> Variant:
		var target := int(action.get("target", -1))
		if target < 0 or target == leader:
			return null
		if not out.has(target):
			out[target] = {"index": target, "ring": ring, "orders": []}
		return out[target]
	var seq := sequence(row)
	for step: Dictionary in seq["steps"]:
		var target = entry.call(step["action"], "now" if step["number"] == 1 else "order")
		if target != null:
			target["orders"].append({"number": step["number"], "action": step["action"]})
	if not seq["then"].is_empty():
		entry.call(seq["then"], "back")
	return out.values()


## The steps aimed at a place on the floor: [{"key", "point", "number", "action"}].
static func floor_plan(row: Dictionary) -> Array:
	var out: Array = []
	for step: Dictionary in sequence(row)["steps"]:
		if step["action"].has("point") and int(step["action"].get("target", -1)) < 0:
			out.append({"key": "floor_%d" % int(step["action"]["action"]), "point": step["action"]["point"],
				"number": step["number"], "action": step["action"]})
	return out


## Updates the markers. `shown` false hides them all (a conversation, a panel, the player dead).
func update(row: Dictionary, camera: Camera3D, nodes: Array, shown: bool, unit: float) -> void:
	_unit = unit
	var live := {}
	_placed = []
	if shown and camera != null:
		for target in plan(row):
			var i: int = target["index"]
			if i >= nodes.size():
				continue
			var holder: Node3D = nodes[i]
			if holder == null or not is_instance_valid(holder) or not holder.is_visible_in_tree():
				continue
			_place(i, target, holder, camera)
			live[i] = true
		for spot: Dictionary in floor_plan(row):
			_place_floor(spot, camera)
			live[spot["key"]] = true
	for i in _marks.keys():
		if not live.has(i):
			_marks[i]["box"].visible = false
			_marks[i]["ring"].visible = false


# A throw at the floor: the ring is its reach, and its icon stands over the place.
func _place_floor(spot: Dictionary, camera: Camera3D) -> void:
	var mark := _mark(spot["key"])
	var target := {"ring": "now" if spot["number"] == 1 else "order", "orders": [spot]}
	var sig := "%d|%s|%d" % [int(_unit), target["ring"], spot["number"]]
	if sig != mark["sig"]:
		mark["sig"] = sig
		_fill(mark, target)
	var reach: float = area_of.call(spot["action"]) if area_of.is_valid() else 0.0
	if reach <= 0.0:
		reach = RING_MIN_M
	var ring: MeshInstance3D = mark["ring"]
	ring.mesh = _thin_ring_mesh
	ring.global_transform = Transform3D(Basis.IDENTITY.scaled(Vector3(reach, 0.2, reach)), spot["point"] + Vector3(0, RING_LIFT_M, 0))
	ring.visible = true
	_place_badges(mark, spot["point"] + Vector3(0, FLOOR_ICON_M, 0), camera, true)


## The radius of a ring round the feet of what `holder` shows, metres.
static func ring_radius(holder: Node3D) -> float:
	return _radius_of(PICK_HALO.posed_box(holder), holder)


static func _radius_of(box: AABB, holder: Node3D) -> float:
	return clampf(maxf(box.size.x, box.size.z) * 0.6 * holder.global_transform.basis.get_scale().x, RING_MIN_M, RING_MAX_M)


func _place(i: Variant, target: Dictionary, holder: Node3D, camera: Camera3D) -> void:
	var mark := _mark(i)
	var sig := "%d|%s|" % [int(_unit), target["ring"]]
	for o in target["orders"]:
		sig += "%d:%s," % [o["number"], o["action"].get("action", -1)]
	if sig != mark["sig"]:
		mark["sig"] = sig
		_fill(mark, target)
	var box := PICK_HALO.posed_box(holder)
	var ring: MeshInstance3D = mark["ring"]
	var reach := _radius_of(box, holder)
	ring.global_transform = Transform3D(Basis.IDENTITY.scaled(Vector3(reach, 0.2, reach)), holder.global_position + Vector3(0, RING_LIFT_M, 0))
	ring.visible = true
	var top := holder.global_transform * (box.get_center() + Vector3(0, box.size.y * 0.5, 0))
	top.y += LIFT_M
	_place_badges(mark, top, camera, not target["orders"].is_empty())


# Over a place in the world, stacked upward clear of those already placed this frame.
func _place_badges(mark: Dictionary, top: Vector3, camera: Camera3D, any: bool) -> void:
	var badges: HBoxContainer = mark["box"]
	if not any or camera.is_position_behind(top):
		badges.visible = false
		return
	badges.visible = true
	badges.reset_size()
	var at := camera.unproject_position(top) - Vector2(badges.size.x * 0.5, badges.size.y + _unit * 0.4)
	# Targets in line down a corridor land on one spot on screen: the later ones stack upward.
	var rect := Rect2(at, badges.size)
	var moved := true
	while moved:
		moved = false
		for other: Rect2 in _placed:
			if rect.intersects(other):
				rect.position.y = other.position.y - rect.size.y - maxf(2.0, _unit * 0.08)
				moved = true
	_placed.append(rect)
	badges.position = rect.position


func _fill(mark: Dictionary, target: Dictionary) -> void:
	var badges: HBoxContainer = mark["box"]
	for c in badges.get_children():
		badges.remove_child(c)
		c.queue_free()
	for o in target["orders"]:
		badges.add_child(_chip(o))
	var material := mark["ring"].material_override as StandardMaterial3D
	match target["ring"]:
		"now":
			material.albedo_color = UI.GOLD
		"order":
			material.albedo_color = UI.CYAN
		_:
			material.albedo_color = Color(UI.STEEL, BACK_RING_ALPHA)


# One step over a head: its picture with its number in the corner, gold for what is happening
# now, blue for what is queued.
func _chip(order: Dictionary) -> Control:
	var picture: Texture2D = icon_of.call(order["action"]) if icon_of.is_valid() else null
	return disc(picture, order["number"], step_colour(order["number"]), _unit * 2.4, _unit)


## The colour of a step of the plan: gold for what is happening now, blue for what is queued.
static func step_colour(number: int) -> Color:
	return UI.GOLD if number == 1 else UI.CYAN


## A step of the plan, the same in the queue strip and over a head: a round picture with a filled
## number badge. Round so that it cannot be taken for a square button of the action bar, whose
## corners show the key that presses it. `number` 0 has no badge.
static func disc(picture: Texture2D, number: int, rim: Color, size: float, unit: float) -> PanelContainer:
	var chip := PanelContainer.new()
	chip.name = "Disc"
	chip.add_theme_stylebox_override("panel", round_box(Color(UI.PANEL, 1.0), rim, 2, size))
	chip.custom_minimum_size = Vector2(size, size)
	chip.size_flags_horizontal = Control.SIZE_SHRINK_CENTER
	chip.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if picture != null:
		var pic := TextureRect.new()
		pic.name = "Icon"
		pic.texture = picture
		pic.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		pic.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
		pic.mouse_filter = Control.MOUSE_FILTER_IGNORE
		chip.add_child(pic)
	if number > 0:
		var badge := PanelContainer.new()
		badge.name = "Number"
		badge.add_theme_stylebox_override("panel", round_box(rim, rim, 0, unit))
		badge.custom_minimum_size = Vector2(unit * 0.95, unit * 0.95)
		badge.size_flags_horizontal = Control.SIZE_SHRINK_BEGIN
		badge.size_flags_vertical = Control.SIZE_SHRINK_BEGIN
		badge.mouse_filter = Control.MOUSE_FILTER_IGNORE
		var digit := UI.styled(Label.new(), int(unit * 0.65), 700.0, Color(UI.DEEP, 1.0))
		digit.name = "Text"
		digit.text = str(number)
		digit.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
		digit.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
		digit.mouse_filter = Control.MOUSE_FILTER_IGNORE
		badge.add_child(digit)
		chip.add_child(badge)
	return chip


## A circle `size` across.
static func round_box(fill: Color, line: Color, width: int, size: float) -> StyleBoxFlat:
	var b := StyleBoxFlat.new()
	b.bg_color = fill
	b.border_color = line
	b.set_border_width_all(width)
	b.set_corner_radius_all(int(size * 0.5))
	b.anti_aliasing = true
	return b


func _mark(i: Variant) -> Dictionary:
	if _marks.has(i):
		return _marks[i]
	var box := HBoxContainer.new()
	box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	box.add_theme_constant_override("separation", 2)
	_layer.add_child(box)
	var material := StandardMaterial3D.new()
	material.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	material.cull_mode = BaseMaterial3D.CULL_DISABLED
	material.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	var ring := MeshInstance3D.new()
	ring.mesh = _ring_mesh
	ring.material_override = material
	ring.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	_parent.add_child(ring)
	_marks[i] = {"box": box, "ring": ring, "sig": ""}
	return _marks[i]
