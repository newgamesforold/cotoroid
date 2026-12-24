# SPDX-License-Identifier: GPL-3.0-or-later
#
# The drawn Pazaak cards of the Pazaak screen (pazaak_panel.gd): no textures, the interface's own
# shape. A card is an upright face with the kit's two cut corners, a colour band along the top, the
# value in a wide six-sided plate and a small copy of the value in the top-left corner. The kind sets
# the colours: a main-deck card is steel, a plus card blue, a minus card red, a flip card split blue
# and red; the sign on the value says the same, so colour is never the only signal. KotOR II's special
# cards are gold, a tiebreaker and a variable card split like a flip card with a gold edge. A card back is a
# fine crosshatch with a diamond in the middle (the main deck, the opponent's hand).
#
# Presentation only: what a card is comes from the core's view.
extends RefCounted

const UI := preload("res://scripts/ui_kit.gd")

# The face's own art colours (drawn glyph art, named here per specs/ui-design-language.md section 2).
const FACE_TOP := Color(0.05, 0.1, 0.165, 0.97)
const FACE_BOTTOM := Color(0.024, 0.047, 0.086, 0.97)
const PLATE_FILL := Color(0.02, 0.045, 0.08, 0.95)

## Card heights per width (an upright card).
const ASPECT := 1.39


## The colours of a card of `kind`: [band left, band right, edge, value].
static func colours(kind: String) -> Array:
	match kind:
		"plus":
			return [UI.FP, UI.FP, UI.FP.darkened(0.35), UI.FP.lerp(UI.TEXT, 0.45)]
		"minus":
			return [UI.ERROR, UI.ERROR, UI.ERROR.darkened(0.3), UI.ERROR.lerp(UI.TEXT, 0.4)]
		"flip":
			return [UI.FP, UI.ERROR, UI.WARN.darkened(0.4), UI.TEXT]
		"tiebreaker", "variable":
			return [UI.FP, UI.ERROR, UI.GOLD.darkened(0.2), UI.TEXT]
		"double", "flip_two_four", "flip_three_six":
			return [UI.GOLD, UI.GOLD, UI.GOLD.darkened(0.35), UI.GOLD.lerp(UI.TEXT, 0.45)]
		"back":
			return [UI.LINE, UI.LINE, UI.LINE, UI.TEXT]
	return [Color(UI.STEEL, 0.5), Color(UI.STEEL, 0.5), Color(UI.STEEL, 0.5), UI.TEXT]


## What a card's text shows: "+/-3" as "±3", a minus as a true minus sign, the core's star
## (a card played from the hand) dropped.
static func shown(text: String) -> String:
	return text.replace("*", "").replace("+/-", "±").replace("-", "−")


## The kind of a table card from the core's text: a played hand card carries its sign.
static func table_kind(text: String, from_hand: bool) -> String:
	if not from_hand:
		return "main"
	return "minus" if text.begins_with("-") else "plus"


## Paints a card of `kind` showing `text` into `r` on `ci`. `small` drops the corner value,
## `fade` is the whole card's opacity.
static func paint(ci: CanvasItem, r: Rect2, kind: String, text: String, small := false, fade := 1.0) -> void:
	var u := float(UI.u)
	var c: Array = colours(kind)
	var cut := minf(r.size.x * 0.13, u * 0.55)
	var pts := UI.BOX.chamfer(r.grow(-1.0), cut)
	var fills := PackedColorArray()
	for p in pts:
		var t := clampf((p.y - r.position.y) / maxf(r.size.y, 1.0), 0.0, 1.0)
		var f := FACE_TOP.lerp(FACE_BOTTOM, t)
		fills.append(Color(f, f.a * fade))
	ci.draw_polygon(pts, fills)
	var centre := Vector2(r.get_center().x, r.position.y + r.size.y * 0.52)
	if kind == "back":
		_paint_back(ci, r, cut, fade)
	else:
		# A soft glow of the kind's colour behind the plate.
		for i in 4:
			var k := (c[0] as Color).lerp(c[1], 0.5)
			ci.draw_circle(centre, r.size.x * (0.46 - 0.09 * i), Color(k, 0.035 * fade))
		_paint_band(ci, r, cut, c, fade, u, kind == "main")
		_paint_plate(ci, r, centre, c, text, fade)
		if not small:
			var fs := maxi(int(u * 0.62), UI.MIN_TEXT)
			var f := UI.font(700.0)
			var band := maxf(u * 0.3, 3.0)
			ci.draw_string(f, Vector2(r.position.x + u * 0.35, r.position.y + band + u * 0.2 + fs * 0.85), shown(text),
					HORIZONTAL_ALIGNMENT_LEFT, -1, fs, Color(c[3], 0.8 * fade))
	var closed := pts.duplicate()
	closed.append(pts[0])
	ci.draw_polyline(closed, Color(c[2], (c[2] as Color).a * fade), 1.3, true)


static func _paint_band(ci: CanvasItem, r: Rect2, cut: float, c: Array, fade: float, u: float, quiet: bool) -> void:
	var bh := maxf(u * 0.3, 3.0)
	var x0 := r.position.x + 1.0
	var y0 := r.position.y + 1.0
	var x1 := r.end.x - 1.0
	var xm := r.get_center().x
	var left := PackedVector2Array([Vector2(x0 + cut, y0), Vector2(xm, y0), Vector2(xm, y0 + bh), Vector2(x0 + maxf(cut - bh, 0.0), y0 + bh)])
	var right := PackedVector2Array([Vector2(xm, y0), Vector2(x1, y0), Vector2(x1, y0 + bh), Vector2(xm, y0 + bh)])
	var a := 0.55 if quiet else 1.0
	ci.draw_colored_polygon(left, Color(c[0], (c[0] as Color).a * a * fade))
	ci.draw_colored_polygon(right, Color(c[1], (c[1] as Color).a * a * fade))
	if not quiet:
		ci.draw_line(Vector2(x0 + cut, y0 + bh + 1.0), Vector2(xm, y0 + bh + 1.0), Color(c[0], 0.35 * fade), 2.0)
		ci.draw_line(Vector2(xm, y0 + bh + 1.0), Vector2(x1, y0 + bh + 1.0), Color(c[1], 0.35 * fade), 2.0)


static func _paint_plate(ci: CanvasItem, r: Rect2, centre: Vector2, c: Array, text: String, fade: float) -> void:
	var pw := r.size.x * 0.8
	var ph := r.size.y * 0.3
	var tip := pw * 0.15
	var l := centre.x - pw * 0.5
	var rr := centre.x + pw * 0.5
	var t := centre.y - ph * 0.5
	var b := centre.y + ph * 0.5
	var hexagon := PackedVector2Array([Vector2(l, centre.y), Vector2(l + tip, t), Vector2(rr - tip, t), Vector2(rr, centre.y),
			Vector2(rr - tip, b), Vector2(l + tip, b)])
	ci.draw_colored_polygon(hexagon, Color(PLATE_FILL, PLATE_FILL.a * fade))
	# Each half of the outline in its side's colour (one colour unless the card is a flip card).
	var top := Vector2(centre.x, t)
	var bottom := Vector2(centre.x, b)
	var left_half := PackedVector2Array([top, Vector2(l + tip, t), Vector2(l, centre.y), Vector2(l + tip, b), bottom])
	var right_half := PackedVector2Array([top, Vector2(rr - tip, t), Vector2(rr, centre.y), Vector2(rr - tip, b), bottom])
	for half in [[left_half, c[0]], [right_half, c[1]]]:
		var k: Color = half[1]
		ci.draw_polyline(half[0], Color(k, 0.18 * fade), 4.0, true)
		ci.draw_polyline(half[0], Color(k, minf(k.a + 0.2, 1.0) * fade), 1.3, true)
	var value := shown(text)
	var f := UI.font(700.0)
	var fs := maxi(int(ph * 0.78), UI.MIN_TEXT)
	while fs > UI.MIN_TEXT and f.get_string_size(value, HORIZONTAL_ALIGNMENT_LEFT, -1, fs).x > pw - tip * 2.2:
		fs -= 1
	var w := f.get_string_size(value, HORIZONTAL_ALIGNMENT_LEFT, -1, fs).x
	var colour: Color = c[3]
	var at := Vector2(centre.x - w * 0.5, centre.y + fs * 0.36)
	ci.draw_string(f, at, value, HORIZONTAL_ALIGNMENT_LEFT, -1, fs, Color(colour, 0.25 * fade))
	ci.draw_string(f, at, value, HORIZONTAL_ALIGNMENT_LEFT, -1, fs, Color(colour, fade))


static func _paint_back(ci: CanvasItem, r: Rect2, cut: float, fade: float) -> void:
	var u := float(UI.u)
	var inner := UI.BOX.chamfer(r.grow(-u * 0.3), cut * 0.7)
	# The crosshatch, kept inside the inner frame.
	var step := maxf(u * 0.32, 4.0)
	var span := r.size.x + r.size.y
	var hatch := Color(UI.LINE, 0.28 * fade)
	var n := int(span / step) + 1
	for i in n:
		var d := i * step
		for line in [[Vector2(r.position.x + d - r.size.y, r.end.y), Vector2(r.position.x + d, r.position.y)],
				[Vector2(r.position.x + d - r.size.y, r.position.y), Vector2(r.position.x + d, r.end.y)]]:
			for piece in Geometry2D.intersect_polyline_with_polygon(PackedVector2Array(line), inner):
				ci.draw_polyline(piece, hatch, 1.0)
	var closed := inner.duplicate()
	closed.append(inner[0])
	ci.draw_polyline(closed, Color(UI.LINE, 0.75 * fade), 1.0, true)
	var c := r.get_center()
	var d2 := r.size.x * 0.22
	var diamond := PackedVector2Array([c + Vector2(0, -d2), c + Vector2(d2, 0), c + Vector2(0, d2), c + Vector2(-d2, 0)])
	ci.draw_colored_polygon(diamond, Color(UI.DEEP, 0.95 * fade))
	var ring := diamond.duplicate()
	ring.append(diamond[0])
	ci.draw_polyline(ring, Color(UI.CYAN, 0.2 * fade), 4.0, true)
	ci.draw_polyline(ring, Color(UI.CYAN, 0.6 * fade), 1.4, true)
	var d3 := d2 * 0.42
	ci.draw_colored_polygon(PackedVector2Array([c + Vector2(0, -d3), c + Vector2(d3, 0), c + Vector2(0, d3), c + Vector2(-d3, 0)]),
			Color(UI.LINE, fade))


## An empty place on the table: a dashed outline in the card's shape.
static func paint_slot(ci: CanvasItem, r: Rect2) -> void:
	var u := float(UI.u)
	var cut := minf(r.size.x * 0.13, u * 0.55)
	var pts := UI.BOX.chamfer(r.grow(-1.0), cut)
	ci.draw_colored_polygon(pts, Color(UI.DEEP, 0.45))
	var closed := pts.duplicate()
	closed.append(pts[0])
	for i in closed.size() - 1:
		ci.draw_dashed_line(closed[i], closed[i + 1], Color(UI.LINE, 0.45), 1.0, u * 0.25)
