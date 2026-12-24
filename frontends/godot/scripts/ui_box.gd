# SPDX-License-Identifier: GPL-3.0-or-later
#
# A flat panel with two cut (chamfered) corners, top left and bottom right, for every frame,
# button and field of the interface (scripts/ui_kit.gd builds the theme from it). Drawing only.
extends StyleBox

## Defaults for a box made without the kit (the kit always passes its tokens).
const DEFAULT_FILL := Color(0.03, 0.06, 0.1, 0.9)
const DEFAULT_LINE := Color(0.22, 0.45, 0.62)
const NO_GLOW := Color(0.0, 0.0, 0.0, 0.0)

var fill := DEFAULT_FILL
var line := DEFAULT_LINE
var width := 1.0
var cut := 8.0  # pixels: the kit passes a multiple of its unit
var glow := NO_GLOW


## The outline of `rect` with its top-left and bottom-right corners cut by `c`.
static func chamfer(rect: Rect2, c: float) -> PackedVector2Array:
	c = minf(c, minf(rect.size.x, rect.size.y) * 0.4)
	var l := rect.position.x
	var t := rect.position.y
	var r := rect.end.x
	var b := rect.end.y
	return PackedVector2Array([Vector2(l + c, t), Vector2(r, t), Vector2(r, b - c),
			Vector2(r - c, b), Vector2(l, b), Vector2(l, t + c)])


func _draw(to_canvas_item: RID, rect: Rect2) -> void:
	if rect.size.x < 2.0 or rect.size.y < 2.0:
		return
	var pts := chamfer(rect.grow(-width * 0.5), cut)
	if fill.a > 0.0:
		RenderingServer.canvas_item_add_polygon(to_canvas_item, pts, PackedColorArray([fill]))
	var closed := pts.duplicate()
	closed.append(pts[0])
	if glow.a > 0.0:
		RenderingServer.canvas_item_add_polyline(to_canvas_item, closed, PackedColorArray([glow]), width + 4.0, true)
	if width > 0.0 and line.a > 0.0:
		RenderingServer.canvas_item_add_polyline(to_canvas_item, closed, PackedColorArray([line]), width, true)
