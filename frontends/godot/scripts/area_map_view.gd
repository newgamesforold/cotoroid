# SPDX-License-Identifier: GPL-3.0-or-later
#
# The area map's drawing (specs/area-map.md), shared by the Map screen and the mini-map: the
# picture, the fog over unexplored cells, the map notes and the party. Takes CotoroidWorld.area_map's
# dictionary. Presentation only.
extends Control

const UI := preload("res://scripts/ui_kit.gd")

## The marker domain a map without a "domain" key has (KotOR I's, 440 by 256 map units). The area_map dictionary names its
## own: GameTraits::map_domain, 588 by 294 in KotOR II.
const DEFAULT_DOMAIN := Vector2(440.0, 256.0)
## A map picture is 512 by 256 pixels (in a 512-wide texture's units).
const TEXTURE_SIZE := Vector2(512.0, 256.0)


## The marker domain of an area_map dictionary, in map units.
static func domain_of(map: Dictionary) -> Vector2:
	return map.get("domain", DEFAULT_DOMAIN)


## The part of the picture that holds the map, in a 512-wide texture's pixels: the domain's units as pixels, up to the
## picture. KotOR I's domain is the first 440 of 512 columns; KotOR II's 588 by 294 is the whole picture.
static func picture_part(domain: Vector2) -> Vector2:
	return Vector2(minf(domain.x, TEXTURE_SIZE.x), minf(domain.y, TEXTURE_SIZE.y))

var data: Dictionary = {}
var picture: Texture2D = null
## The note drawn as chosen, by index in the data's notes; -1 for none.
var chosen_note := -1
## The size of the markers.
var mark_scale := 1.0
## The magnification (1 = the whole map) and the map point (0..1) at the middle of the view: the pad pans and
## zooms the Map screen (right stick, triggers); the mini-map stays at 1.
const ZOOM_MAX := 4.0
var zoom := 1.0
var centre := Vector2(0.5, 0.5)


func _init() -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	clip_contents = true


func show_map(map: Dictionary, tex: Texture2D) -> void:
	data = map
	picture = tex
	queue_redraw()


## The magnification and pan of the picture, as the rectangle the whole map covers in this control.
func map_rect() -> Rect2:
	var span := size * zoom
	var origin := size * 0.5 - Vector2(centre.x * span.x, centre.y * span.y)
	origin = origin.clamp(size - span, Vector2.ZERO)
	return Rect2(origin, span)


## Zooms by `step` (+1 in, -1 out) steps of a quarter again; the pan stays valid.
func zoom_by(step: float) -> void:
	zoom = clampf(zoom * pow(1.25, step), 1.0, ZOOM_MAX)
	clamp_centre()
	queue_redraw()


## Moves the middle of the view by `delta` of the visible span (1 = a whole view).
func pan_by(delta: Vector2) -> void:
	centre += delta / zoom
	clamp_centre()
	queue_redraw()


func clamp_centre() -> void:
	var half := 0.5 / zoom
	centre = Vector2(clampf(centre.x, half, 1.0 - half), clampf(centre.y, half, 1.0 - half))


## Where a position of the map's domain (0..1 across) falls in this control.
func spot(at: Vector2) -> Vector2:
	var r := map_rect()
	return r.position + at * r.size


func _draw() -> void:
	draw_rect(Rect2(Vector2.ZERO, size), Color(UI.DEEP, 1.0))
	if data.is_empty():
		return
	if picture != null:
		var scale_px := float(picture.get_width()) / TEXTURE_SIZE.x
		draw_texture_rect_region(picture, map_rect(), Rect2(Vector2.ZERO, picture_part(domain_of(data)) * scale_px))
	_draw_fog()
	var notes: Array = data.get("notes", [])
	for i in notes.size():
		_draw_note(Vector2(notes[i]["x"], notes[i]["y"]), i == chosen_note)
	var party: Array = data.get("party", [])
	for member: Dictionary in party:
		if not member["leader"]:
			draw_circle(spot(Vector2(member["x"], member["y"])), _mark() * 0.6, UI.CYAN)
	for member: Dictionary in party:
		if member["leader"]:
			_draw_arrow(spot(Vector2(member["x"], member["y"])), _heading(member))


# The way a member's arrow points, on the screen (specs/area-map.md "Mini-map" and ADR-0048 amendment 4): the
# picture stays north-up and only the arrow turns, by the member's facing plus the area's NorthAxis offset
# (`arrow_turn_degrees`: 0, 180, 90 or 270 counter-clockwise). Facing 0 is east; the screen's y runs down.
func _heading(member: Dictionary) -> Vector2:
	var turn := deg_to_rad(float(data.get("arrow_turn_degrees", 0)))
	return Vector2.from_angle(-(float(member["facing"]) + turn))


func _mark() -> float:
	return maxf(float(UI.u) * 0.5 * mark_scale, 3.0)


## The fog's feather (specs/area-map.md "Fog"): every unexplored cell is opaque over its own square and fades out
## radially to nothing `FOG_REACH` cells beyond its rim; the fades combine by their maximum (they do not add up), so
## deep unexplored ground is opaque, explored ground next to unexplored ground takes only the nearest fade's value and
## ground two cells from any unexplored centre is clear.
const FOG_REACH := 1.0
## Pixels of the fog texture per cell.
const FOG_PX := 4

var _fog_texture: ImageTexture = null
## What the fog texture was made from: the explored cells and the grid. It is made again only when these change.
var _fog_made_from := PackedByteArray()
var _fog_grid := Vector2i.ZERO


func _draw_fog() -> void:
	var columns := int(data.get("columns", 0))
	var rows := int(data.get("rows", 0))
	var explored: PackedByteArray = data.get("explored", PackedByteArray())
	if columns <= 0 or rows <= 0 or explored.size() < columns * rows:
		return
	if _fog_texture == null or _fog_grid != Vector2i(columns, rows) or _fog_made_from != explored:
		_fog_texture = _make_fog(columns, rows, explored)
		_fog_grid = Vector2i(columns, rows)
		_fog_made_from = explored.duplicate()
	draw_texture_rect(_fog_texture, map_rect(), false)


# One image of the whole grid (a pixel per quarter cell), made once per change of the explored cells, never per
# frame, and drawn stretched with linear filtering. An unexplored cell is filled opaque; a pixel of an explored cell
# takes the largest fade of its unexplored neighbours (only the eight cells round it can reach it).
func _make_fog(columns: int, rows: int, explored: PackedByteArray) -> ImageTexture:
	var fog := Image.create(columns * FOG_PX, rows * FOG_PX, false, Image.FORMAT_RGBA8)
	fog.fill(Color(UI.DEEP, 0.0))
	for row in rows:
		for column in columns:
			if explored[row * columns + column] == 0:
				fog.fill_rect(Rect2i(column * FOG_PX, row * FOG_PX, FOG_PX, FOG_PX), Color(UI.DEEP, 1.0))
	for row in rows:
		for column in columns:
			if explored[row * columns + column] != 0:
				_feather_cell(fog, columns, rows, explored, column, row)
	return ImageTexture.create_from_image(fog)


# The pixels of the explored cell (column, row): the largest fade of the unexplored cells next to it.
func _feather_cell(fog: Image, columns: int, rows: int, explored: PackedByteArray, column: int, row: int) -> void:
	var near: Array[Vector2i] = []
	for dy in range(-1, 2):
		for dx in range(-1, 2):
			var u := column + dx
			var v := row + dy
			if (dx != 0 or dy != 0) and u >= 0 and v >= 0 and u < columns and v < rows and explored[v * columns + u] == 0:
				near.append(Vector2i(u, v))
	if near.is_empty():
		return
	for y in FOG_PX:
		for x in FOG_PX:
			var at := Vector2(column + (x + 0.5) / FOG_PX, row + (y + 0.5) / FOG_PX)
			var best := 0.0
			for cell in near:
				var gap := Vector2(maxf(maxf(cell.x - at.x, at.x - (cell.x + 1.0)), 0.0), maxf(maxf(cell.y - at.y, at.y - (cell.y + 1.0)), 0.0))
				best = maxf(best, 1.0 - gap.length() / FOG_REACH)
			if best > 0.0:
				fog.set_pixel(column * FOG_PX + x, row * FOG_PX + y, Color(UI.DEEP, best))


func _draw_note(at_map: Vector2, chosen: bool) -> void:
	var at := spot(at_map)
	var r := _mark() * (1.0 if chosen else 0.7)
	var colour := UI.GOLD if chosen else UI.TEXT
	draw_colored_polygon(PackedVector2Array([at + Vector2(0, -r), at + Vector2(r, 0), at + Vector2(0, r), at + Vector2(-r, 0)]), colour)


func _draw_arrow(at: Vector2, ahead: Vector2) -> void:
	var r := _mark() * 1.3
	var side := ahead.orthogonal()
	draw_colored_polygon(PackedVector2Array([at + ahead * r, at - ahead * r * 0.7 + side * r * 0.7, at - ahead * r * 0.35, at - ahead * r * 0.7 - side * r * 0.7]), UI.GOLD)


# ---- what is under the pointer ----

## Whether the view answers the pointer with a tooltip naming the marker under it. Only the Map
## screen turns it on (the mini-map ignores the mouse).
var hoverable := false
## The CotoroidWorld that finds the marker (`map_marker_at`) and names a party member.
var world: Object = null


## The name of the marker at `at` (this control's pixels): a party member's name or a map note's
## text, from what the core sent; "" when none is near.
func marker_text(at: Vector2) -> String:
	if world == null or data.is_empty():
		return ""
	var points := PackedVector2Array()
	var labels: Array[String] = []
	var party: Array = data.get("party", [])
	# The leader first, so it wins where members stand together.
	for want_leader in [true, false]:
		for member: Dictionary in party:
			if bool(member["leader"]) == want_leader:
				points.append(spot(Vector2(member["x"], member["y"])))
				var who := str(world.entity_name(int(member["entity"])))
				labels.append(who if who != "" else "Party member")
	var notes: Array = data.get("notes", [])
	for note: Dictionary in notes:
		points.append(spot(Vector2(note["x"], note["y"])))
		labels.append(str(note["text"]))
	var hit: int = world.map_marker_at(points, at, _mark() * 1.3 + float(UI.u) * 0.25)
	return labels[hit] if hit >= 0 else ""


func _get_tooltip(at_position: Vector2) -> String:
	return marker_text(at_position) if hoverable else ""


# The markers are sized from the unit: a new unit (the theme is replaced with it) redraws them.
func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED:
		queue_redraw()
