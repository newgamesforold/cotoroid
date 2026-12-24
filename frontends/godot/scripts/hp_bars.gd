# SPDX-License-Identifier: GPL-3.0-or-later
#
# Hit-point bars over hostile creatures. The core's
# `hp_bars()` lists each living creature the leader regards as hostile with its current and
# maximum hit points; a bar shows while the creature is hurt, in combat or hovered, and never
# when it is dead. The bar is a screen-space Control of constant size, placed over the top of
# the creature's posed meshes (its head) each frame. A bar is left out when a wall or a door
# hides both the head and the middle of the creature from the camera: being drawn in screen
# space, it would otherwise show through them. Presentation only: nothing here decides an
# outcome, and the setting "display/enemy_hp_bars" turns it off.
extends RefCounted

const UI := preload("res://scripts/ui_kit.gd")
const PICK_HALO := preload("res://scripts/pick_halo.gd")

## The bar's size in units of the interface (2.4 by 0.3: 48 by 6 px at the base unit of 20).
const SIZE_UNITS := Vector2(2.4, 0.3)
const LIFT_M := 0.15
## A creature's posed box is measured this often (frames), not every frame: measuring walks every bone of a skinned body.
## The box is in the creature's own space, so the bar still follows it every frame; only a change of pose waits.
const BOX_FRAMES := 12

var _layer: CanvasLayer
var _bars := {}
# Entity index -> [the holder's instance id, its posed box]; see BOX_FRAMES.
var _boxes := {}


func _init(parent: Node) -> void:
	_layer = CanvasLayer.new()
	_layer.layer = 3
	parent.add_child(_layer)


## Updates every bar. `enabled` false hides them all; `sees` tells whether the camera can see
## a world position.
func update(world: Object, camera: Camera3D, nodes: Array, hovered: int, enabled: bool, sees: Callable) -> void:
	var live := {}
	if enabled and camera != null:
		for b in world.hp_bars():
			var i: int = b["index"]
			if not (b["shows"] or i == hovered) or i >= nodes.size():
				continue
			var holder: Node3D = nodes[i]
			if holder == null or not is_instance_valid(holder) or not holder.is_visible_in_tree():
				continue
			var box := _box(i, holder)
			var top := holder.global_transform * (box.get_center() + Vector3(0, box.size.y * 0.5, 0))
			top.y += LIFT_M
			if camera.is_position_behind(top):
				continue
			if not sees.call(top) and not sees.call(holder.global_transform * box.get_center()):
				continue
			var at := camera.unproject_position(top)
			var bar := _bar(i)
			var size := _size()
			var frac := clampf(float(b["hp"]) / float(maxi(1, b["max_hp"])), 0.0, 1.0)
			bar.size = size
			bar.position = at - Vector2(size.x * 0.5, size.y)
			var fill: ColorRect = bar.get_meta("fill")
			fill.size = Vector2((size.x - 2.0) * frac, size.y - 2.0)
			bar.visible = true
			live[i] = true
	for i in _bars.keys():
		if not live.has(i):
			_bars[i].visible = false


# The posed box of entity `i`, measured afresh every BOX_FRAMES frames (each entity on its own frame) and whenever its
# node is another one.
func _box(i: int, holder: Node3D) -> AABB:
	var kept: Array = _boxes.get(i, [])
	if kept.is_empty() or kept[0] != holder.get_instance_id() or (Engine.get_process_frames() + i) % BOX_FRAMES == 0:
		kept = [holder.get_instance_id(), PICK_HALO.posed_box(holder)]
		_boxes[i] = kept
	return kept[1]


# The bar's size now, at least 4 by 3 pixels.
func _size() -> Vector2:
	return (SIZE_UNITS * float(UI.current_unit(_layer.get_viewport()))).max(Vector2(4.0, 3.0))


func _bar(i: int) -> Control:
	if _bars.has(i):
		return _bars[i]
	var back := ColorRect.new()
	back.color = UI.DEEP
	back.size = _size()
	back.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var fill := ColorRect.new()
	fill.color = UI.ERROR
	fill.position = Vector2(1, 1)
	fill.mouse_filter = Control.MOUSE_FILTER_IGNORE
	back.add_child(fill)
	back.set_meta("fill", fill)
	_layer.add_child(back)
	_bars[i] = back
	return back
