# SPDX-License-Identifier: GPL-3.0-or-later
#
# The name of the hovered object, floating above it (the original shows it for any usable
# placeable, door or creature). Presentation only: module.gd feeds it the hovered index each
# frame (-1: none, or the halo is hidden). The name comes from world.entity_name(i); an empty
# name, or one equal to the raw tag, shows nothing (an internal tag is worse than no label).
extends CanvasLayer

const UI := preload("res://scripts/ui_kit.gd")

# Metres above the node's origin the label floats, by entity kind.
const HEIGHT_CREATURE := 2.2
const HEIGHT_OTHER := 1.5
const MARGIN_PX := 4.0

var world: Object = null
var camera: Camera3D = null
var node_of := Callable()
## `func(index) -> Variant`: a world position to float the name over instead of HEIGHT_* above
## the node, or null (module.gd: an object that shows nothing of its own, over what it adopted).
var anchor_of := Callable()
var blocked_of := Callable()

var _label: Label = null
var _seen_u := -1


## The text to show for a name and a tag: "" when there is nothing worth showing.
static func display_text(entity_name: String, tag: String) -> String:
	var n := entity_name.strip_edges()
	if n.is_empty() or n.to_lower() == tag.strip_edges().to_lower():
		return ""
	return n


func setup(world_: Object, camera_: Camera3D, node_of_: Callable, blocked_of_: Callable) -> void:
	world = world_
	camera = camera_
	node_of = node_of_
	blocked_of = blocked_of_
	layer = 5
	_label = UI.text("", "body", UI.TEXT)
	_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_label.add_theme_color_override("font_outline_color", Color(0, 0, 0, 0.95))
	_restyle()
	_label.add_theme_color_override("font_shadow_color", Color(0, 0, 0, 0.7))
	_label.add_theme_constant_override("shadow_offset_x", 1)
	_label.add_theme_constant_override("shadow_offset_y", 1)
	_label.visible = false
	add_child(_label)


# The label follows the kit's unit (it is not under an adopted screen, so it checks each frame).
func _restyle() -> void:
	_seen_u = UI.u
	UI.as_role(_label, _label.text, "body", UI.TEXT)
	_label.add_theme_constant_override("outline_size", maxi(int(UI.u * 0.2), 2))


## The text now shown ("" when hidden).
func shown_text() -> String:
	return _label.text if _label != null and _label.visible else ""


## Shows the name of entity `index` above it, or hides the label (`index` < 0, blocked, no name,
## behind the camera).
func update(index: int) -> void:
	if _label == null:
		return
	if UI.u != _seen_u:
		_restyle()
	_label.visible = false
	if index < 0 or world == null or (blocked_of.is_valid() and bool(blocked_of.call())):
		return
	var shown := display_text(String(world.entity_name(index)), String(world.entity_tag(index)))
	if shown.is_empty() or camera == null or not node_of.is_valid():
		return
	var node: Node3D = node_of.call(index)
	if node == null or not is_instance_valid(node):
		return
	var height := HEIGHT_CREATURE if String(world.entity_kind(index)) in ["creature", "player"] else HEIGHT_OTHER
	var anchor := node.global_position + Vector3.UP * height
	if anchor_of.is_valid():
		var other: Variant = anchor_of.call(index)
		if other is Vector3:
			anchor = other
	if camera.is_position_behind(anchor):
		return
	_label.text = shown
	_label.reset_size()
	var screen := camera.unproject_position(anchor)
	var size := _label.size
	var view := get_viewport().get_visible_rect().size
	var pos := Vector2(screen.x - size.x * 0.5, screen.y - size.y - MARGIN_PX)
	pos.x = clampf(pos.x, MARGIN_PX, maxf(MARGIN_PX, view.x - size.x - MARGIN_PX))
	pos.y = clampf(pos.y, MARGIN_PX, maxf(MARGIN_PX, view.y - size.y - MARGIN_PX))
	_label.position = pos
	_label.visible = true
