# SPDX-License-Identifier: GPL-3.0-or-later
#
# Marking the screenshot of a report (ADR-0069): the frame taken when the pause menu opened,
# shown to fit, and red marks drawn over it. Drag with the mouse to ring a spot (an ellipse in
# the box dragged), or with Pen on to draw freehand. With a pad, the stick or d-pad moves a
# cross and the accept button rings the spot under it. Undo takes the last mark off, Clear all.
#
# Marks are kept in the picture's own pixels, so `marked()` bakes them into a copy of the full
# frame at its size; the frame itself is never changed.
extends Control

const PAD_HUB := preload("res://scripts/pad_hub.gd")
const RED := Color(1.0, 0.16, 0.12)
## The line's width, as a share of the picture's height.
const WIDTH_SHARE := 0.006
## A pad's ring, as a share of the picture's height.
const PAD_RING_SHARE := 0.12
## How far the pad's cross moves a frame at full tilt, as a share of the picture's height.
const PAD_SPEED_SHARE := 0.012

## Called when the marks change (the page counts them).
var changed := Callable()
## Freehand when on; rings when off.
var pen := false

var _image: Image
var _texture: ImageTexture
## Each mark: {"ring": Rect2} or {"line": PackedVector2Array}, in picture pixels.
var _marks: Array = []
var _drag_from := Vector2.ZERO
var _dragging := false
var _line := PackedVector2Array()
var _cross := Vector2(-1, -1)


func setup(image: Image, marks: Array) -> void:
	_image = image
	_texture = ImageTexture.create_from_image(image)
	_marks = marks.duplicate(true)
	mouse_filter = Control.MOUSE_FILTER_STOP
	focus_mode = Control.FOCUS_ALL
	_cross = Vector2(image.get_width(), image.get_height()) / 2.0
	queue_redraw()


func marks() -> Array:
	return _marks.duplicate(true)


func undo() -> void:
	if not _marks.is_empty():
		_marks.pop_back()
		_changed()


func clear() -> void:
	_marks.clear()
	_changed()


func _changed() -> void:
	queue_redraw()
	if changed.is_valid():
		changed.call(_marks.size())


## The picture's place in this control: fitted, centred, aspect kept.
func _fit() -> Rect2:
	if _image == null:
		return Rect2()
	var pic := Vector2(_image.get_width(), _image.get_height())
	var s: float = min(size.x / pic.x, size.y / pic.y)
	var shown := pic * s
	return Rect2((size - shown) / 2.0, shown)


func _to_picture(p: Vector2) -> Vector2:
	var r := _fit()
	if r.size.x <= 0.0:
		return Vector2.ZERO
	var q := (p - r.position) / r.size * Vector2(_image.get_width(), _image.get_height())
	return q.clamp(Vector2.ZERO, Vector2(_image.get_width() - 1, _image.get_height() - 1))


func _to_screen(q: Vector2) -> Vector2:
	var r := _fit()
	return r.position + q / Vector2(_image.get_width(), _image.get_height()) * r.size


func _gui_input(event: InputEvent) -> void:
	if _image == null:
		return
	if event is InputEventMouseButton and event.button_index == MOUSE_BUTTON_LEFT:
		if event.pressed:
			_dragging = true
			_drag_from = _to_picture(event.position)
			_line = PackedVector2Array([_drag_from])
		elif _dragging:
			_dragging = false
			_finish(_to_picture(event.position))
		accept_event()
	elif event is InputEventMouseMotion and _dragging:
		if pen:
			_line.append(_to_picture(event.position))
		else:
			_line = PackedVector2Array([_drag_from, _to_picture(event.position)])
		queue_redraw()
		accept_event()
	elif PAD_HUB.using_pad() and _is_direction(event):
		# With a pad the stick moves the cross (_process), not the focus.
		accept_event()
	elif event.is_action_pressed("ui_accept") and not (event is InputEventMouseButton):
		var r := _image.get_height() * PAD_RING_SHARE
		_marks.append({"ring": Rect2(_cross - Vector2(r, r), Vector2(r, r) * 2.0)})
		_changed()
		accept_event()


static func _is_direction(event: InputEvent) -> bool:
	for a in ["ui_left", "ui_right", "ui_up", "ui_down"]:
		if event.is_action(a):
			return true
	return false


func _process(_delta: float) -> void:
	if _image == null or not has_focus() or not PAD_HUB.using_pad():
		return
	var v := Input.get_vector("ui_left", "ui_right", "ui_up", "ui_down")
	if v == Vector2.ZERO:
		return
	_cross = (_cross + v * _image.get_height() * PAD_SPEED_SHARE).clamp(Vector2.ZERO, Vector2(_image.get_width() - 1, _image.get_height() - 1))
	queue_redraw()


func _finish(to: Vector2) -> void:
	if pen:
		if _line.size() > 1:
			_marks.append({"line": _line})
	else:
		var box := Rect2(_drag_from, Vector2.ZERO).expand(to)
		# A click with no drag rings the spot at the pad's size.
		if box.size.length() < _image.get_height() * 0.01:
			var r := _image.get_height() * PAD_RING_SHARE
			box = Rect2(to - Vector2(r, r), Vector2(r, r) * 2.0)
		_marks.append({"ring": box})
	_line = PackedVector2Array()
	_changed()


## Points round the ellipse in `box`.
static func ring_points(box: Rect2, count := 64) -> PackedVector2Array:
	var pts := PackedVector2Array()
	var c := box.get_center()
	var half := box.size / 2.0
	for i in count + 1:
		var a := TAU * float(i) / float(count)
		pts.append(c + Vector2(cos(a) * half.x, sin(a) * half.y))
	return pts


static func mark_points(mark: Dictionary) -> PackedVector2Array:
	if mark.has("ring"):
		return ring_points(mark["ring"])
	return mark["line"]


func _draw() -> void:
	if _image == null:
		return
	var r := _fit()
	draw_texture_rect(_texture, r, false)
	var w: float = max(2.0, r.size.y * WIDTH_SHARE)
	var all := _marks.duplicate()
	if _dragging and _line.size() > 1:
		all.append({"line": _line} if pen else {"ring": Rect2(_line[0], Vector2.ZERO).expand(_line[1])})
	for m in all:
		var pts := PackedVector2Array()
		for q in mark_points(m):
			pts.append(_to_screen(q))
		if pts.size() > 1:
			draw_polyline(pts, RED, w, true)
	if has_focus() and PAD_HUB.using_pad():
		var c := _to_screen(_cross)
		draw_line(c - Vector2(w * 4, 0), c + Vector2(w * 4, 0), RED, w)
		draw_line(c - Vector2(0, w * 4), c + Vector2(0, w * 4), RED, w)


## A copy of the frame with the marks drawn in, at the frame's size.
static func bake(image: Image, marks: Array) -> Image:
	var out := image.duplicate() as Image
	if out.is_compressed():
		out.decompress()
	out.convert(Image.FORMAT_RGB8)
	var half: int = max(1, int(round(out.get_height() * WIDTH_SHARE / 2.0)))
	for m in marks:
		var pts := mark_points(m)
		for i in range(1, pts.size()):
			_stamp_segment(out, pts[i - 1], pts[i], half)
	return out


static func _stamp_segment(img: Image, a: Vector2, b: Vector2, half: int) -> void:
	var steps: int = max(1, int(ceil(a.distance_to(b) / max(1.0, half * 0.5))))
	for s in steps + 1:
		var p := a.lerp(b, float(s) / float(steps))
		img.fill_rect(Rect2i(int(p.x) - half, int(p.y) - half, half * 2 + 1, half * 2 + 1).intersection(Rect2i(0, 0, img.get_width(), img.get_height())), RED)
