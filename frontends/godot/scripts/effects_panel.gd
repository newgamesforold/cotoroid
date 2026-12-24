# SPDX-License-Identifier: GPL-3.0-or-later
#
# The "hold Alt over a character" panel: every lasting effect on the hovered creature, floating
# beside it (anchored like hover_name.gd, which module.gd feeds the same hovered index each frame).
# One row per effect group from `world.active_effects(index)`: icon, name, what it does, the time
# left or "Permanent", the shield points left; "No active effects" when there are none. Shown only
# while the key of KEYMAP.SHOW_HIT_TERMS (Alt by default, the same hold as the hit-chance reasons)
# is held, over a creature, with no screen in the way. While an enemy is aimed at, the target panel
# shows its reasons too: this panel moves clear of it (`avoid`). Presentation only.
extends CanvasLayer

const UI := preload("res://scripts/ui_kit.gd")
const STRIP := preload("res://scripts/effect_icon_strip.gd")
const KEYMAP := preload("res://scripts/keymap.gd")

# Metres above the node's origin the panel's anchor sits (the body's middle).
const ANCHOR_HEIGHT := 1.0
const MARGIN_PX := 8.0
const ICON_UNITS := 1.6
const NONE_TEXT := "No active effects"

var world: Object = null
var camera: Camera3D = null
var node_of := Callable()
var blocked_of := Callable()
## Returns the Rect2 (screen) of the target panel when it shows, else an empty Rect2.
var avoid_of := Callable()
## Whether the hold key is down; the default reads the input action. A test swaps it.
var held_of := Callable()

var _panel: PanelContainer = null
var _rows: VBoxContainer = null
var _pictures := {}
var _sig := ""
var _seen_u := -1
var _index := -1


## Whether the panel shows for a hovered index: over a creature, key held, not blocked.
static func wanted(index: int, held: bool, blocked: bool) -> bool:
	return index >= 0 and held and not blocked


## The panel's top-left for a panel of `size` beside the screen point `anchor` in a `view`: to the
## right of the creature, else its left, kept on screen, and moved below (else above) `avoid` when
## the two would overlap. An empty `avoid` is ignored.
static func place(anchor: Vector2, size: Vector2, view: Vector2, avoid: Rect2) -> Vector2:
	var pos := Vector2(anchor.x + MARGIN_PX * 3.0, anchor.y - size.y * 0.5)
	if pos.x + size.x > view.x - MARGIN_PX:
		pos.x = anchor.x - MARGIN_PX * 3.0 - size.x
	pos.x = clampf(pos.x, MARGIN_PX, maxf(MARGIN_PX, view.x - size.x - MARGIN_PX))
	pos.y = clampf(pos.y, MARGIN_PX, maxf(MARGIN_PX, view.y - size.y - MARGIN_PX))
	if avoid.size != Vector2.ZERO and Rect2(pos, size).intersects(avoid):
		var below := avoid.end.y + MARGIN_PX
		if below + size.y <= view.y - MARGIN_PX:
			pos.y = below
		else:
			pos.y = maxf(MARGIN_PX, avoid.position.y - MARGIN_PX - size.y)
	return pos


func setup(world_: Object, camera_: Camera3D, node_of_: Callable, blocked_of_: Callable, avoid_of_ := Callable()) -> void:
	world = world_
	camera = camera_
	node_of = node_of_
	blocked_of = blocked_of_
	avoid_of = avoid_of_
	layer = 5
	_panel = PanelContainer.new()
	_panel.name = "Panel"
	_panel.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_rows = VBoxContainer.new()
	_rows.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_panel.add_child(_rows)
	_panel.visible = false
	add_child(_panel)
	_restyle()


func _restyle() -> void:
	_seen_u = UI.u
	UI.frame(_panel, Color(UI.PANEL, 0.97), UI.CYAN, 1.0, 0.5, 0.8)
	_rows.add_theme_constant_override("separation", int(UI.u * 0.5))
	_sig = ""


## Whether the panel shows now.
func is_shown() -> bool:
	return _panel != null and _panel.visible


## The text of the rows now built (name lines), for a test.
func shown_names() -> PackedStringArray:
	var out := PackedStringArray()
	if _rows == null:
		return out
	for row in _rows.get_children():
		var label := row.find_child("Name", true, false)
		if label is Label:
			out.append((label as Label).text)
	return out


func _held() -> bool:
	if held_of.is_valid():
		return bool(held_of.call())
	return Input.is_action_pressed(KEYMAP.SHOW_HIT_TERMS)


## Shows the effects of creature `index` beside it, or hides the panel (`index` < 0, key not held,
## blocked HUD, not a creature, no node, behind the camera).
func update(index: int) -> void:
	if _panel == null:
		return
	if UI.u != _seen_u:
		_restyle()
	_panel.visible = false
	var blocked := blocked_of.is_valid() and bool(blocked_of.call())
	if not wanted(index, _held(), blocked) or world == null or camera == null or not node_of.is_valid():
		return
	if not String(world.entity_kind(index)) in ["creature", "player"]:
		return
	var node: Node3D = node_of.call(index)
	if node == null or not is_instance_valid(node):
		return
	var anchor3 := node.global_position + Vector3.UP * ANCHOR_HEIGHT
	if camera.is_position_behind(anchor3):
		return
	var groups: Array = []
	if world.has_method("active_effects"):
		groups = world.active_effects(index)
	var sig := "%d|%s" % [index, STRIP.signature(groups)]
	if sig != _sig:
		_sig = sig
		_rebuild(groups)
	_panel.visible = true
	_panel.reset_size()
	var avoid := Rect2()
	if avoid_of.is_valid():
		avoid = avoid_of.call()
	_panel.position = place(camera.unproject_position(anchor3), _panel.size, get_viewport().get_visible_rect().size, avoid)


func _rebuild(groups: Array) -> void:
	for c in _rows.get_children():
		_rows.remove_child(c)
		c.queue_free()
	if groups.is_empty():
		_rows.add_child(UI.text(NONE_TEXT, "small", UI.DIM))
		return
	for v in groups:
		if v is Dictionary:
			_rows.add_child(_row(v))


func _row(v: Dictionary) -> Control:
	var row := HBoxContainer.new()
	row.mouse_filter = Control.MOUSE_FILTER_IGNORE
	row.add_theme_constant_override("separation", int(UI.u * 0.6))
	var line := UI.OK if bool(v.get("good", false)) else UI.ERROR
	var icon := PanelContainer.new()
	icon.mouse_filter = Control.MOUSE_FILTER_IGNORE
	icon.custom_minimum_size = Vector2(UI.u * ICON_UNITS, UI.u * ICON_UNITS)
	icon.size_flags_vertical = Control.SIZE_SHRINK_BEGIN
	icon.add_theme_stylebox_override("panel", UI.box(Color(0.03, 0.07, 0.11, 0.85), line, 1.0, UI.u * 0.25, int(UI.u * 0.08)))
	var tex := TextureRect.new()
	tex.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	tex.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	tex.mouse_filter = Control.MOUSE_FILTER_IGNORE
	tex.texture = UI.picture(str(v.get("path", "")), _pictures)
	icon.add_child(tex)
	if tex.texture == null:
		var mark := UI.text(STRIP.glyph_text(str(v.get("glyph", "other"))), "small", UI.DIM)
		mark.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
		mark.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
		mark.mouse_filter = Control.MOUSE_FILTER_IGNORE
		icon.add_child(mark)
	row.add_child(icon)
	var col := VBoxContainer.new()
	col.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var name_label := UI.text(str(v.get("name", "Effect")), "body", UI.OK if bool(v.get("good", false)) else UI.ERROR)
	name_label.name = "Name"
	name_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	col.add_child(name_label)
	var lines := STRIP.lines_text(v)
	if lines != "":
		var detail := UI.text(lines, "small", UI.TEXT)
		detail.mouse_filter = Control.MOUSE_FILTER_IGNORE
		col.add_child(detail)
	var facts := [STRIP.time_text(v)]
	var shield := STRIP.shield_text(v)
	if shield != "":
		facts.append(shield)
	var fact_label := UI.text(" · ".join(facts), "small", UI.DIM)
	fact_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	col.add_child(fact_label)
	row.add_child(col)
	return row
