# SPDX-License-Identifier: GPL-3.0-or-later
#
# The time sweep over a timed effect's icon: a see-through shade that turns
# clockwise from twelve o'clock over the part of the effect's time already gone, with a faint bright
# edge where it stands now. Not a clock face, only the turning shade. The icon under it stays
# readable; a full icon means the effect has just begun, a nearly covered one that it is about to end.
# Drawn only; it reads `ticks_left` and `ticks_total` of `world.active_effects()` and decides nothing.
extends Control

## The shade over the time gone, and the edge line at the sweep's hand.
const SHADE := Color(0.0, 0.0, 0.0, 0.5)
const EDGE := Color(1.0, 1.0, 1.0, 0.45)
## Degrees between the points of the shade's outline (the outline follows the square's edges).
const STEP_DEG := 3.0
## A change smaller than this is not redrawn.
const EPSILON := 0.002

## The share of the effect's time gone, 0..1; below 0 nothing is drawn.
var gone := -1.0


func _init() -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	set_anchors_preset(Control.PRESET_FULL_RECT)


## The share of `v`'s time gone (0..1), or -1 when it has no length to sweep: permanent, or
## without a known whole length.
static func gone_of(v: Dictionary) -> float:
	if bool(v.get("permanent", false)):
		return -1.0
	var total := int(v.get("ticks_total", 0))
	var left := int(v.get("ticks_left", 0))
	if total <= 0 or left <= 0:
		return -1.0
	return clampf(1.0 - float(left) / float(total), 0.0, 1.0)


## Sets the share gone from a group; redraws only on a visible change.
func show_group(v: Dictionary) -> void:
	set_gone(gone_of(v))


func set_gone(value: float) -> void:
	if (value < 0.0) == (gone < 0.0) and absf(value - gone) < EPSILON:
		return
	gone = value
	visible = gone > 0.0
	queue_redraw()


## The point where a ray from the centre at `deg` (0 = twelve o'clock, clockwise) leaves the
## rectangle of half-size `half` around `centre`.
static func edge_point(centre: Vector2, half: Vector2, deg: float) -> Vector2:
	var a := deg_to_rad(deg - 90.0)
	var dir := Vector2(cos(a), sin(a))
	var tx := INF if is_zero_approx(dir.x) else half.x / absf(dir.x)
	var ty := INF if is_zero_approx(dir.y) else half.y / absf(dir.y)
	return centre + dir * minf(tx, ty)


## The outline of the shade over `gone` of the turn: the centre, then the rectangle's edge from
## twelve o'clock clockwise to the hand, with the corners it passes.
static func shade_points(rect_size: Vector2, share: float) -> PackedVector2Array:
	var pts := PackedVector2Array()
	if share <= 0.0:
		return pts
	var half := rect_size * 0.5
	var centre := half
	var end := 360.0 * clampf(share, 0.0, 1.0)
	pts.append(centre)
	var deg := 0.0
	while deg < end:
		pts.append(edge_point(centre, half, deg))
		deg += STEP_DEG
	pts.append(edge_point(centre, half, end))
	return pts


func _draw() -> void:
	if gone <= 0.0 or size.x <= 0.0 or size.y <= 0.0:
		return
	if gone >= 0.995:
		draw_rect(Rect2(Vector2.ZERO, size), SHADE)
		return
	var pts := shade_points(size, gone)
	if pts.size() >= 3:
		draw_colored_polygon(pts, SHADE)
	var half := size * 0.5
	draw_line(half, edge_point(half, half, 360.0 * gone), EDGE, maxf(1.0, size.x * 0.04), true)
