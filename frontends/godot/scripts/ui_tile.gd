# SPDX-License-Identifier: GPL-3.0-or-later
#
# A drawn button of the interface's item screens: an equipment slot tile ("tile"), a weapon tile
# ("wide"), a quick-access tile ("quick") or a list row ("row", the list row of the design
# language). The base Button gives focus, toggling and the `pressed` signal; this script draws the
# cut-corner frame, the icon (or the slot's vector glyph), the texts and the hover / focus glow (a
# short tween). Every size is a multiple of the kit's unit `UI.u` (text follows the type roles), so
# a tile grows with the window like the rest of the screen; the caller sets its minimum size with
# `UI.min_size`.
extends Button

const UI := preload("res://scripts/ui_kit.gd")
const BOX := preload("res://scripts/ui_box.gd")

var mode := "tile"
var glyph := ""               # slot glyph key shown when there is no icon
var caption := ""             # small uppercase label (the slot)
var main := ""                # item name
var sub := ""                 # item type
var icon_tex: Texture2D = null
var initial := ""             # a letter drawn when an item has no icon
var filled := false
var lit := false              # the selected pack item can go in this slot
var badge := 0                # stack count (shown above one)
var charges := 0              # charges left (shown when above zero)
var headline := ""            # the big number of a weapon tile (empty until the core gives one)
var cut := 0.53               # the corner cut, in units
var hover := 0.0:
	set(v):
		hover = v
		queue_redraw()
var _tween: Tween


func _init(tile_mode := "tile") -> void:
	mode = tile_mode
	toggle_mode = true
	focus_mode = Control.FOCUS_ALL
	clip_text = true
	for state in ["normal", "hover", "pressed", "hover_pressed", "focus", "disabled"]:
		add_theme_stylebox_override(state, StyleBoxEmpty.new())
	for c in ["font_color", "font_hover_color", "font_pressed_color", "font_hover_pressed_color",
			"font_focus_color", "font_disabled_color"]:
		add_theme_color_override(c, Color.TRANSPARENT)
	mouse_entered.connect(_glow.bind(1.0))
	mouse_exited.connect(func(): _glow(1.0 if has_focus() else 0.0))
	focus_entered.connect(_glow.bind(1.0))
	focus_exited.connect(func(): _glow(1.0 if is_hovered() else 0.0))
	toggled.connect(func(_on): queue_redraw())


func _glow(to: float) -> void:
	if _tween != null and _tween.is_valid():
		_tween.kill()
	if not is_inside_tree():
		hover = to
		return
	_tween = create_tween()
	_tween.tween_property(self, "hover", to, 0.12)


# `units` of the interface unit, in pixels.
func _u(units: float) -> float:
	return units * UI.u


# The pixel size of a type role (the kit's sizes and minimum).
func _role_px(role: String) -> int:
	return maxi(int(UI.u * float(UI.ROLES[role][0])), UI.MIN_TEXT)


func _draw() -> void:
	var r := Rect2(Vector2.ZERO, size)
	var sel := button_pressed
	var h := hover
	var fill := UI.DEEP.lerp(UI.HOVER_FILL, h * 0.7)
	var line := UI.LINE.lerp(UI.CYAN, h)
	var glow_c := Color(UI.CYAN, 0.2 * h)
	if sel:
		fill = fill.lerp(UI.CHOSEN_FILL, 0.8)
		line = UI.GOLD
		glow_c = Color(UI.GOLD, 0.2)
	elif lit:
		line = line.lerp(UI.GOLD, 0.7)
	var inner := r.grow(-1.0)
	if mode == "row":
		_draw_row(r, fill, line, glow_c, sel)
		return
	var pts := BOX.chamfer(inner, _u(cut))
	draw_colored_polygon(pts, fill)
	var closed := pts.duplicate()
	closed.append(pts[0])
	if glow_c.a > 0.01:
		draw_polyline(closed, glow_c, 5.0, true)
	draw_polyline(closed, line, 1.6 if (sel or h > 0.5) else 1.1, true)
	if lit and not sel:
		_draw_corner_ticks(inner, UI.GOLD)
	var icon_colour := UI.CYAN if filled else Color(UI.STEEL, 0.55)
	if sel:
		icon_colour = UI.GOLD
	match mode:
		"wide":
			_draw_wide(r, icon_colour)
		_:
			_draw_square(r, icon_colour)
	if disabled:
		draw_rect(r, Color(UI.BODY_DIM, 0.58))


func _draw_corner_ticks(r: Rect2, c: Color) -> void:
	var t := _u(0.47)
	var inset := _u(0.4)
	draw_line(r.position + Vector2(r.size.x, inset), r.position + Vector2(r.size.x, inset + t), c, 2.0)
	draw_line(r.position + Vector2(_u(0.13), r.size.y), r.position + Vector2(_u(0.13) + t, r.size.y), c, 2.0)


func _icon_into(box: Rect2, colour: Color) -> void:
	if icon_tex != null:
		var s := minf(box.size.x, box.size.y)
		var ir := Rect2(box.position + (box.size - Vector2(s, s)) * 0.5, Vector2(s, s))
		draw_texture_rect(icon_tex, ir, false)
	elif filled and glyph == "" and initial != "":
		_draw_initial(box, colour)
	elif glyph != "":
		UI.draw_glyph(self, glyph, box.grow(-box.size.x * 0.1), colour, 1.8 if filled else 1.4)
	elif initial != "":
		_draw_initial(box, colour)


func _draw_initial(box: Rect2, colour: Color) -> void:
	var f := UI.font(700.0)
	var fs := int(box.size.y * 0.5)
	var w := f.get_string_size(initial, HORIZONTAL_ALIGNMENT_LEFT, -1, fs).x
	draw_string(f, box.position + Vector2((box.size.x - w) * 0.5, box.size.y * 0.5 + fs * 0.35),
			initial, HORIZONTAL_ALIGNMENT_LEFT, -1, fs, colour)


func _draw_square(r: Rect2, colour: Color) -> void:
	var pad := r.size.x * 0.16
	var box := Rect2(r.position + Vector2(pad, pad * 1.1), r.size - Vector2(pad * 2.0, pad * 2.0))
	if filled and glyph != "" and icon_tex == null:
		# No icon yet: the slot's glyph, bright, with the first letter of the type under it.
		UI.draw_glyph(self, glyph, box, colour, 1.9)
	else:
		_icon_into(box, colour)
	if caption != "":
		var cs := _role_px("caption")
		var f := UI.font(600.0, cs * 0.1)
		draw_string(f, Vector2(_u(0.47), cs + _u(0.15)), caption.to_upper(), HORIZONTAL_ALIGNMENT_LEFT,
				r.size.x - _u(0.67), cs, Color(UI.STEEL, 0.55 + 0.4 * hover))
	var badge_txt := badge_text(badge, charges)
	if badge_txt != "":
		var bs := _role_px("small")
		var f2 := UI.font(700.0)
		var txt := badge_txt
		var tw := f2.get_string_size(txt, HORIZONTAL_ALIGNMENT_LEFT, -1, bs).x
		var bh := bs * 1.25
		var bx := Rect2(r.end - Vector2(tw + _u(0.67), bh + _u(0.2)), Vector2(tw + _u(0.4), bh))
		draw_rect(bx, UI.DEEP)
		draw_rect(bx, UI.GOLD, false, 1.0)
		draw_string(f2, bx.position + Vector2(_u(0.2), bh * 0.5 + bs * 0.35), txt, HORIZONTAL_ALIGNMENT_LEFT, -1, bs, UI.GOLD)


func _draw_wide(r: Rect2, colour: Color) -> void:
	var pad := _u(0.53)
	var top := pad + _u(0.53)
	var head_w := r.size.y * 0.78
	# The headline number: empty until the core gives numbers.
	var hb := Rect2(Vector2(pad, top), Vector2(head_w, r.size.y - pad * 2.0 - _u(0.53)))
	if headline != "":
		var big := UI.font(700.0)
		var fs := int(hb.size.y * 0.6)
		draw_string(big, hb.position + Vector2(0, hb.size.y * 0.7), headline, HORIZONTAL_ALIGNMENT_LEFT, hb.size.x, fs, UI.GOLD)
	else:
		draw_line(hb.position + Vector2(hb.size.x * 0.25, hb.size.y * 0.55), hb.position + Vector2(hb.size.x * 0.75, hb.size.y * 0.55),
				Color(UI.STEEL, 0.3), 2.0)
	draw_line(Vector2(pad + head_w + _u(0.27), top), Vector2(pad + head_w + _u(0.27), r.size.y - pad), Color(UI.LINE, 0.6), 1.0)
	var ic_side := r.size.y - pad * 2.0 - _u(0.4)
	var ic := Rect2(Vector2(pad + head_w + _u(0.8), pad + _u(0.4)), Vector2(ic_side, ic_side))
	_icon_into(ic, colour)
	var tx := ic.end.x + _u(0.67)
	var avail := r.size.x - tx - _u(0.67)
	var cs := _role_px("caption")
	var cf := UI.font(600.0, cs * 0.1)
	draw_string(cf, Vector2(tx, _u(1.33)), UI.fit(cf, cs, caption.to_upper(), avail), HORIZONTAL_ALIGNMENT_LEFT, -1, cs, Color(UI.STEEL, 0.7 + 0.3 * hover))
	var ns := _role_px("body")
	var nf := UI.font(600.0, ns * 0.02)
	var name_text := main if filled else "Empty"
	var name_col := UI.TEXT if filled else Color(UI.DIM, 0.7)
	if button_pressed:
		name_col = UI.GOLD
	var name_y := r.size.y * 0.56
	draw_string(nf, Vector2(tx, name_y), UI.fit(nf, ns, name_text, avail), HORIZONTAL_ALIGNMENT_LEFT, -1, ns, name_col)
	if sub != "":
		var ss := _role_px("small")
		var sf := UI.font(500.0)
		draw_string(sf, Vector2(tx, name_y + _u(1.2)), UI.fit(sf, ss, sub, avail), HORIZONTAL_ALIGNMENT_LEFT, -1, ss, Color(UI.DIM, 0.95))


func _draw_row(r: Rect2, fill: Color, line: Color, glow_c: Color, sel: bool) -> void:
	var bg := fill
	if not sel:
		bg = Color(UI.DEEP, 0.55).lerp(UI.HOVER_FILL, hover * 0.7)
	draw_rect(r, bg)
	if sel or hover > 0.01:
		draw_rect(Rect2(r.position, Vector2(3.0, r.size.y)), UI.GOLD if sel else UI.CYAN)
	if glow_c.a > 0.01:
		draw_rect(r.grow(-0.5), Color(glow_c, glow_c.a * 0.5), false, 1.0)
	if has_focus():
		draw_rect(r.grow(-1.0), UI.CYAN, false, 1.5)
	var s := r.size.y - _u(0.53)
	var ib := Rect2(Vector2(_u(0.67), _u(0.27)), Vector2(s, s))
	if icon_tex != null:
		draw_texture_rect(icon_tex, ib, false)
	else:
		draw_rect(ib, UI.REST_FILL)
		draw_rect(ib, Color(UI.LINE, 0.8), false, 1.0)
		if initial != "":
			_draw_initial(ib, UI.CYAN if not sel else UI.GOLD)
	var tx := ib.end.x + _u(0.67)
	var fs := _role_px("body")
	var f := UI.font(600.0, fs * 0.02)
	var ks := _role_px("small")
	var kf := UI.font(500.0, ks * 0.03)
	var kind_w := 0.0
	if sub != "":
		kind_w = kf.get_string_size(sub, HORIZONTAL_ALIGNMENT_LEFT, -1, ks).x
		draw_string(kf, Vector2(r.size.x - kind_w - _u(0.8), r.size.y * 0.5 + ks * 0.36), sub, HORIZONTAL_ALIGNMENT_LEFT, -1, ks, Color(UI.DIM, 0.95))
	var avail := r.size.x - tx - kind_w - _u(1.73)
	draw_string(f, Vector2(tx, r.size.y * 0.5 + fs * 0.36), UI.fit(f, fs, text, avail), HORIZONTAL_ALIGNMENT_LEFT, -1, fs,
			UI.GOLD if sel else UI.TEXT)


## The corner badge: the stack count as `xN` above one, then the charges left as `N ch`;
## empty when neither shows.
static func badge_text(stack: int, charges_left: int) -> String:
	var bits: Array[String] = []
	if stack > 1:
		bits.append("x%d" % stack)
	if charges_left > 0:
		bits.append("%d ch" % charges_left)
	return " ".join(bits)
