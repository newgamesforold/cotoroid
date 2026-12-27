# SPDX-License-Identifier: GPL-3.0-or-later
#
# The interface kit: every screen's colours, type, frames, theme and shared pieces, as
# specs/ui-design-language.md sets them. Presentation only; no game assets (everything is drawn).
# A screen names tokens and roles from here and draws no frames of its own.
#
# Sizes follow the window: `u` is the unit (section 3 of the spec). `adopt` keeps a screen's root
# on the current unit, re-applying the theme and every size made with `text`, `min_size`, `gap`
# and `margin` when the window changes.
extends RefCounted

const BOX := preload("res://scripts/ui_box.gd")
const SOUND := preload("res://scripts/ui_sound.gd")
const CACHE_TEXTURES := preload("res://scripts/cache_textures.gd")
const KEYMAP := preload("res://scripts/keymap.gd")
const PAD_GLYPHS := preload("res://scripts/pad_glyphs.gd")

const FONT_PATH := "res://fonts/Saira.ttf"
const ITALIC_PATH := "res://fonts/SairaItalic.ttf"
const MONO_PATH := "res://fonts/JetBrainsMono.ttf"

const PANEL := Color(0.03, 0.065, 0.11, 0.86)
const DEEP := Color(0.02, 0.04, 0.075, 0.92)
const LINE := Color(0.2, 0.42, 0.58)
const CYAN := Color(0.4, 0.86, 1.0)
const STEEL := Color(0.5, 0.64, 0.76)
const GOLD := Color(1.0, 0.8, 0.36)
const TEXT := Color(0.88, 0.94, 1.0)
const DIM := Color(0.5, 0.61, 0.72)
const OK := Color(0.5, 1.0, 0.7)
const WARN := Color(1.0, 0.72, 0.3)
const ERROR := Color(1.0, 0.48, 0.42)
const HP := Color(0.45, 0.9, 0.55)
const FP := Color(0.4, 0.7, 1.0)
const BODY_DIM := Color(0.0, 0.0, 0.0, 0.6)
const CHOSEN_FILL := Color(0.2, 0.15, 0.04, 0.92)
const HOVER_FILL := Color(0.06, 0.14, 0.22, 0.95)
const REST_FILL := Color(0.04, 0.09, 0.15, 0.9)
const PRIMARY_FILL := Color(0.08, 0.27, 0.38, 0.94)

## Text roles: [size in u, weight, tracking, upper case, colour] (spec section 3).
const ROLES := {
	"title": [1.9, 650.0, 0.16, true, TEXT],
	"name": [1.4, 700.0, 0.03, false, GOLD],
	"value": [1.8, 700.0, 0.02, false, TEXT],
	"section": [0.87, 600.0, 0.14, true, CYAN],
	"body": [1.0, 500.0, 0.0, false, TEXT],
	"small": [0.85, 500.0, 0.0, false, DIM],
	"caption": [0.7, 600.0, 0.1, true, STEEL],
}
const MIN_TEXT := 9

## The unit's floor in pixels, reached only by a window under 540 px tall (spec section 3).
const UNIT_FLOOR := 10.0
## The smallest unit at any player scale.
const UNIT_MIN := 8
## The Interface scale options of the Settings screen, in percent (spec section 3).
const SCALES := [75, 85, 100, 115, 130, 150]

## The current unit in pixels: height / 54 times the player's scale (13 at 720p, 20 at 1080p,
## 26 at 1440p, 40 at 2160p at 100%). Set by `adopt` / `apply_unit`.
static var u := 15
## The player's Interface scale (1.0 = 100%), set by `set_player_scale`.
static var player_scale := 1.0
## Every root given to `adopt` (weak), so a new player scale reaches the screens already open.
static var _adopted: Array = []
static var _fonts := {}
static var _themes := {}

const BACKDROP := """
shader_type canvas_item;
uniform vec4 top : source_color = vec4(0.02, 0.05, 0.1, 0.97);
uniform vec4 bottom : source_color = vec4(0.004, 0.01, 0.026, 0.985);
// How much of it shows. The shader sets COLOR itself, so `modulate` does nothing here.
uniform float strength : hint_range(0.0, 1.0) = 1.0;
void fragment() {
	vec2 uv = UV;
	vec3 c = mix(top.rgb, bottom.rgb, uv.y);
	vec2 px = FRAGCOORD.xy;
	vec2 g = (px + vec2(TIME * 5.0, TIME * 2.5)) / 72.0;
	vec2 f = abs(fract(g) - 0.5);
	float grid = smoothstep(0.482, 0.5, max(f.x, f.y));
	c += vec3(0.05, 0.19, 0.3) * grid * 0.33 * (1.0 - uv.y * 0.55);
	c *= 0.965 + 0.035 * sin(px.y * 1.6 - TIME * 0.9);
	vec2 cell = floor(px / 56.0);
	float h = fract(sin(dot(cell, vec2(12.9898, 78.233))) * 43758.5453);
	vec2 off = vec2(fract(h * 7.0), fract(h * 13.0)) * 56.0;
	float d = length(fract(px / 56.0) * 56.0 - off);
	float tw = 0.5 + 0.5 * sin(TIME * (0.5 + h * 2.0) + h * 30.0);
	c += vec3(0.6, 0.82, 1.0) * step(0.94, h) * smoothstep(1.7, 0.0, d) * tw * 0.7;
	float v = smoothstep(1.25, 0.25, length(uv - 0.5) * 1.5);
	c *= 0.5 + 0.5 * v;
	COLOR = vec4(c, mix(top.a, bottom.a, uv.y) * strength);
}
"""

const FLOOR := """
shader_type spatial;
render_mode unshaded, blend_mix, depth_draw_never, cull_disabled;
uniform vec3 tint : source_color = vec3(0.35, 0.8, 1.0);
void fragment() {
	vec2 p = UV - 0.5;
	float d = length(p) * 2.0;
	float ring = smoothstep(0.035, 0.0, abs(d - 0.8));
	float ring2 = smoothstep(0.02, 0.0, abs(d - 0.62)) * 0.45;
	float shadow = smoothstep(0.62, 0.0, d) * 0.55;
	float a = max(max(ring, ring2) * 0.9, shadow) * smoothstep(1.0, 0.9, d);
	ALBEDO = mix(vec3(0.0), tint, clamp(ring + ring2, 0.0, 1.0));
	ALPHA = a;
}
"""


## The interface font at `weight`, with `spacing` extra pixels per glyph.
static func font(weight := 500.0, spacing := 0.0) -> Font:
	return _variation(FONT_PATH, weight, spacing)


## Saira's own italic at `weight`: what is said to the player in a conversation.
static func italic(weight := 400.0, spacing := 0.0) -> Font:
	return _variation(ITALIC_PATH, weight, spacing)


## The monospace font (JetBrains Mono) of the computer terminal, at `weight`.
static func mono(weight := 400.0, spacing := 0.0) -> Font:
	return _variation(MONO_PATH, weight, spacing)


static func _variation(path: String, weight: float, spacing: float) -> Font:
	var key := "%s/%s/%s" % [path, weight, snappedf(spacing, 0.1)]
	if _fonts.has(key):
		return _fonts[key]
	var out: Font = null
	if ResourceLoader.exists(path):
		var base := load(path) as Font
		if base == null:
			# A checkout whose .godot folder has not imported this font yet: read the file itself.
			var raw := FontFile.new()
			if raw.load_dynamic_font(path) == Error.OK:
				base = raw
		if base != null:
			var variation := FontVariation.new()
			variation.base_font = base
			var tag := TextServerManager.get_primary_interface().name_to_tag("wght")
			variation.variation_opentype = {tag: weight}
			variation.spacing_glyph = int(roundf(spacing))
			out = variation
	if out == null:
		out = ThemeDB.fallback_font
	_fonts[key] = out
	return out


static func box(fill: Color, line: Color, width := 1.0, cut := 8.0, margin := 8, glow := Color(0, 0, 0, 0)) -> StyleBox:
	var b := BOX.new()
	b.fill = fill
	b.line = line
	b.width = width
	b.cut = cut
	b.glow = glow
	b.set_content_margin_all(margin)
	return b


static func shader(code: String) -> ShaderMaterial:
	var s := Shader.new()
	s.code = code
	var m := ShaderMaterial.new()
	m.shader = s
	return m


## A heading label: uppercase, spaced, in a heavier weight.
static func heading(text: String, size := 13, colour := CYAN, weight := 600.0) -> Label:
	var l := Label.new()
	l.text = text.to_upper()
	return styled(l, size, weight, colour, 0.14)


static func styled(l: Label, size: int, weight: float, colour: Color, tracking := 0.0) -> Label:
	size = maxi(size, MIN_TEXT)
	l.add_theme_font_override("font", font(weight, size * tracking))
	l.add_theme_font_size_override("font_size", size)
	l.add_theme_color_override("font_color", colour)
	return l


## `text` shortened with an ellipsis to fit `width` pixels.
static func fit(f: Font, size: int, text: String, width: float) -> String:
	if width <= 0.0 or f.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, size).x <= width:
		return text
	var s := text
	while s.length() > 1 and f.get_string_size(s + "…", HORIZONTAL_ALIGNMENT_LEFT, -1, size).x > width:
		s = s.substr(0, s.length() - 1)
	return s + "…"


## The unit for a window `height` pixels tall (spec section 3): height / 54 with no upper cap,
## at least UNIT_FLOOR, times the player's `scale`. `os_scale` is the desktop's display scaling
## (1.0 = 96 DPI), given only for a window that does not fill the screen: it raises the floor so
## that a small window on a high-DPI desktop is as legible as the desktop's own text, but never
## past height / 40, where the screens would start to overflow.
static func unit_for(height: float, scale := 1.0, os_scale := 1.0) -> int:
	var floor_px := minf(UNIT_FLOOR * maxf(os_scale, 1.0), maxf(height / 40.0, UNIT_FLOOR))
	var base := maxf(height / 54.0, floor_px)
	return maxi(int(base * scale + 0.001), UNIT_MIN)


## The desktop's display scaling for the window of `vp` when it is windowed (1.0 otherwise, and
## in a headless run): Windows reports it as DPI (96 = 100%), the other platforms as a scale.
static func os_scale_for(vp: Viewport) -> float:
	if DisplayServer.get_name() == "headless" or vp == null or vp != vp.get_tree().root:
		return 1.0
	var mode := DisplayServer.window_get_mode()
	if mode == DisplayServer.WINDOW_MODE_FULLSCREEN or mode == DisplayServer.WINDOW_MODE_EXCLUSIVE_FULLSCREEN:
		return 1.0
	var screen := DisplayServer.window_get_current_screen()
	var s := maxf(DisplayServer.screen_get_scale(screen), float(DisplayServer.screen_get_dpi(screen)) / 96.0)
	return clampf(s, 1.0, 3.0)


## Sets the player's Interface scale (`percent`, one of SCALES or any 50..200) and re-applies
## every adopted screen at once; screens that lay themselves out on the window's size_changed
## signal are told too, so the change shows without a restart.
static func set_player_scale(percent: float) -> void:
	var s := clampf(percent / 100.0, 0.5, 2.0)
	if is_equal_approx(s, player_scale):
		return
	player_scale = s
	var alive: Array = []
	for ref in _adopted:
		var root := (ref as WeakRef).get_ref() as Control
		if root != null and is_instance_valid(root):
			alive.append(ref)
			apply_unit(root)
	_adopted = alive
	var tree := Engine.get_main_loop() as SceneTree
	if tree != null and tree.root != null:
		tree.root.size_changed.emit()


## The theme at unit `size` (the current unit when 0). Built once per unit.
static func theme(size := 0) -> Theme:
	var s: int = size if size > 0 else u
	if _themes.has(s):
		return _themes[s]
	var t := Theme.new()
	t.default_font = font(500.0, 0.2)
	t.default_font_size = s
	var cut := maxf(s * 0.45, 5.0)
	var pad := int(s * 0.45)
	t.set_color("font_color", "Label", TEXT)
	for type in ["Button", "OptionButton", "MenuButton", "CheckBox", "PrimaryButton", "TabButton"]:
		for state in ["normal", "hover", "pressed", "hover_pressed", "focus", "disabled"]:
			t.set_stylebox(state, type, _control_box(type, state, cut, pad))
		t.set_color("font_color", type, Color.WHITE if type == "PrimaryButton" else TEXT)
		t.set_color("font_hover_color", type, Color.WHITE)
		t.set_color("font_pressed_color", type, GOLD)
		t.set_color("font_hover_pressed_color", type, GOLD)
		t.set_color("font_focus_color", type, Color.WHITE)
		t.set_color("font_disabled_color", type, Color(DIM, 0.6))
		t.set_font("font", type, font(600.0, s * 0.04))
	t.set_type_variation("PrimaryButton", "Button")
	t.set_type_variation("TabButton", "Button")
	# A checkbox reads as a line of text with a mark, not as a button with a frame.
	for state in ["normal", "pressed", "hover_pressed", "disabled"]:
		t.set_stylebox(state, "CheckBox", _flat_box(Color(0, 0, 0, 0), pad))
	t.set_stylebox("hover", "CheckBox", _flat_box(Color(HOVER_FILL, 0.5), pad))
	t.set_icon("unchecked", "CheckBox", _mark(s, false, LINE))
	t.set_icon("checked", "CheckBox", _mark(s, true, CYAN))
	t.set_icon("unchecked_disabled", "CheckBox", _mark(s, false, Color(LINE, 0.4)))
	t.set_icon("checked_disabled", "CheckBox", _mark(s, true, Color(DIM, 0.6)))
	# A radio choice (a CheckBox in a ButtonGroup): a round mark, filled when chosen.
	t.set_icon("radio_unchecked", "CheckBox", _radio(s, false, LINE))
	t.set_icon("radio_checked", "CheckBox", _radio(s, true, CYAN))
	t.set_icon("radio_unchecked_disabled", "CheckBox", _radio(s, false, Color(LINE, 0.4)))
	t.set_icon("radio_checked_disabled", "CheckBox", _radio(s, true, Color(DIM, 0.6)))
	t.set_stylebox("panel", "PanelContainer", box(PANEL, LINE, 1.0, s * 0.9, int(s * 1.1)))
	t.set_stylebox("panel", "Panel", box(PANEL, LINE, 1.0, s * 0.9, int(s * 1.1)))
	t.set_stylebox("normal", "LineEdit", box(DEEP, LINE, 1.0, cut, pad))
	t.set_stylebox("focus", "LineEdit", box(DEEP, CYAN, 1.5, cut, pad, Color(CYAN, 0.18)))
	t.set_stylebox("read_only", "LineEdit", box(DEEP, Color(LINE, 0.5), 1.0, cut, pad))
	t.set_color("font_color", "LineEdit", TEXT)
	t.set_color("font_placeholder_color", "LineEdit", Color(DIM, 0.8))
	t.set_color("caret_color", "LineEdit", GOLD)
	var pop := StyleBoxFlat.new()
	pop.bg_color = Color(0.03, 0.06, 0.1, 0.98)
	pop.border_color = CYAN
	pop.set_border_width_all(1)
	pop.set_content_margin_all(4)
	t.set_stylebox("panel", "PopupMenu", pop)
	t.set_stylebox("hover", "PopupMenu", _flat_box(Color(0.1, 0.22, 0.32, 0.95), 2))
	t.set_color("font_color", "PopupMenu", TEXT)
	t.set_color("font_hover_color", "PopupMenu", Color.WHITE)
	t.set_color("font_disabled_color", "PopupMenu", Color(DIM, 0.6))
	t.set_font("font", "PopupMenu", font(500.0, 0.2))
	var track := _flat_box(Color(0.05, 0.1, 0.16, 0.6), 0)
	track.set_content_margin_all(maxf(s * 0.2, 3.0))
	for type in ["VScrollBar", "HScrollBar"]:
		t.set_stylebox("scroll", type, track)
		t.set_stylebox("grabber", type, _flat_box(Color(LINE, 0.9), 0))
		t.set_stylebox("grabber_highlight", type, _flat_box(CYAN, 0))
		t.set_stylebox("grabber_pressed", type, _flat_box(CYAN, 0))
	var rail := _flat_box(DEEP, 0)
	rail.content_margin_top = maxf(s * 0.15, 2.0)
	rail.content_margin_bottom = maxf(s * 0.15, 2.0)
	t.set_stylebox("slider", "HSlider", rail)
	t.set_stylebox("grabber_area", "HSlider", _flat_box(LINE, 0))
	t.set_stylebox("grabber_area_highlight", "HSlider", _flat_box(CYAN, 0))
	t.set_icon("grabber", "HSlider", _knob(s, TEXT))
	t.set_icon("grabber_highlight", "HSlider", _knob(s, CYAN))
	t.set_stylebox("normal", "RichTextLabel", StyleBoxEmpty.new())
	t.set_color("default_color", "RichTextLabel", TEXT)
	t.set_font("normal_font", "RichTextLabel", font(500.0, 0.2))
	t.set_font("bold_font", "RichTextLabel", font(700.0, 0.2))
	t.set_font("italics_font", "RichTextLabel", italic(400.0, 0.2))
	t.set_font_size("normal_font_size", "RichTextLabel", s)
	t.set_font_size("bold_font_size", "RichTextLabel", s)
	t.set_font_size("italics_font_size", "RichTextLabel", s)
	t.set_stylebox("panel", "TooltipPanel", box(Color(0.02, 0.04, 0.07, 0.96), LINE, 1.0, cut, pad))
	t.set_color("font_color", "TooltipLabel", TEXT)
	t.set_font_size("font_size", "TooltipLabel", int(s * 0.85))
	t.set_constant("separation", "VBoxContainer", int(s * 0.3))
	t.set_constant("separation", "HBoxContainer", int(s * 0.5))
	_themes[s] = t
	return t


static func _control_box(type: String, state: String, cut: float, pad: int) -> StyleBox:
	var fill := PRIMARY_FILL if type == "PrimaryButton" else REST_FILL
	var line := CYAN if type == "PrimaryButton" else LINE
	var glow := Color(0, 0, 0, 0)
	match state:
		"hover":
			fill = fill.lightened(0.08) if type == "PrimaryButton" else HOVER_FILL
			line = CYAN
			glow = Color(CYAN, 0.16)
		"pressed", "hover_pressed":
			fill = CHOSEN_FILL
			line = GOLD
			glow = Color(GOLD, 0.14)
		"focus":
			fill = Color(0, 0, 0, 0)
			line = Color.WHITE if type == "PrimaryButton" else CYAN
			glow = Color(CYAN, 0.22)
		"disabled":
			fill = Color(0.03, 0.06, 0.1, 0.6)
			line = Color(LINE, 0.4)
	var b := box(fill, line, 1.5 if state == "focus" else 1.0, cut, pad, glow)
	b.content_margin_left = pad * 2
	b.content_margin_right = pad * 2
	return b


static func _flat_box(fill: Color, margin_px: int) -> StyleBoxFlat:
	var b := StyleBoxFlat.new()
	b.bg_color = fill
	b.set_content_margin_all(margin_px)
	return b


# A checkbox mark: a square frame, filled inside when on.
static func _mark(s: int, on: bool, colour: Color) -> Texture2D:
	var size := maxi(int(s * 0.9), 10)
	var img := Image.create(size, size, false, Image.FORMAT_RGBA8)
	img.fill(Color(DEEP, 1.0))
	for k in size:
		for p in [Vector2i(k, 0), Vector2i(k, size - 1), Vector2i(0, k), Vector2i(size - 1, k)]:
			img.set_pixelv(p, colour)
	if on:
		var inset := maxi(size / 4, 2)
		img.fill_rect(Rect2i(inset, inset, size - inset * 2, size - inset * 2), colour)
	return ImageTexture.create_from_image(img)


# A radio mark: a ring, with a dot inside when chosen.
static func _radio(s: int, on: bool, colour: Color) -> Texture2D:
	var size := maxi(int(s * 0.9), 10)
	var img := Image.create(size, size, false, Image.FORMAT_RGBA8)
	var centre := (size - 1) * 0.5
	var radius := size * 0.5 - 0.5
	for x in size:
		for y in size:
			var d := Vector2(x - centre, y - centre).length()
			if d <= radius - 1.0:
				img.set_pixel(x, y, Color(DEEP, 1.0))
				if on and d <= radius * 0.5:
					img.set_pixel(x, y, colour)
			elif d <= radius:
				img.set_pixel(x, y, colour)
	return ImageTexture.create_from_image(img)


static func _knob(s: int, colour: Color) -> Texture2D:
	var img := Image.create(maxi(int(s * 0.5), 6), maxi(int(s * 1.1), 12), false, Image.FORMAT_RGBA8)
	img.fill(colour)
	return ImageTexture.create_from_image(img)


# ----------------------------------------------------------- following the window ----

## Keeps `root` (a control filling the window) on the current unit from now on. Call it once.
static func adopt(root: Control) -> void:
	_adopted.append(weakref(root))
	root.resized.connect(func() -> void: apply_unit(root))
	root.visibility_changed.connect(func() -> void:
		if root.is_visible_in_tree():
			apply_unit(root))
	if root.is_inside_tree():
		apply_unit(root)
	else:
		root.tree_entered.connect(func() -> void: apply_unit(root), CONNECT_ONE_SHOT)


## The unit for viewport `vp` now: its height, the player's scale and (windowed) the desktop's.
static func current_unit(vp: Viewport) -> int:
	return unit_for(vp.get_visible_rect().size.y, player_scale, os_scale_for(vp))


## Sets the unit from the window and re-applies the theme and every kit size under `root`.
static func apply_unit(root: Control) -> void:
	if not root.is_inside_tree():
		return
	u = current_unit(root.get_viewport())
	root.theme = theme(u)
	_apply_node(root)
	for node in root.find_children("*", "", true, false):
		_apply_node(node)
	if root.has_meta("ui_on_unit"):
		(root.get_meta("ui_on_unit") as Callable).call()


## Adds `part`, a piece a screen keeps out of the tree while it is closed, to `parent` at the
## current unit: a new window size or interface scale passed it by while it was away.
static func rejoin(parent: Node, part: Control) -> void:
	parent.add_child(part)
	_apply_node(part)
	for node in part.find_children("*", "", true, false):
		_apply_node(node)


static func _apply_node(node: Node) -> void:
	if node is BaseButton:
		SOUND.wire(node)
	if node.has_meta("ui_role"):
		_style_role(node as Control, String(node.get_meta("ui_role")))
	if node.has_meta("ui_min"):
		(node as Control).custom_minimum_size = (node.get_meta("ui_min") as Vector2) * u
	if node.has_meta("ui_gap"):
		node.add_theme_constant_override("separation", int(float(node.get_meta("ui_gap")) * u))
	if node.has_meta("ui_margin"):
		for side in ["margin_left", "margin_right", "margin_top", "margin_bottom"]:
			node.add_theme_constant_override(side, int(float(node.get_meta("ui_margin")) * u))
	if node.has_meta("ui_box"):
		var spec: Array = node.get_meta("ui_box")
		node.add_theme_stylebox_override("panel", box(spec[0], spec[1], spec[2], spec[3] * u, int(spec[4] * u), spec[5]))


static func _style_role(c: Control, role: String) -> void:
	var r: Array = ROLES[role]
	var size := maxi(int(u * float(r[0])), MIN_TEXT)
	c.add_theme_font_override("font", font(float(r[1]), size * float(r[2])))
	c.add_theme_font_size_override("font_size", size)


## A label in a role of the type scale, in the role's colour unless `colour` is given.
static func text(content: String, role := "body", colour := Color(0, 0, 0, 0), wrap := false) -> Label:
	return as_role(Label.new(), content, role, colour, wrap)


## Makes `l` a label of `role`; for labels a screen keeps and fills later.
static func as_role(l: Label, content: String, role := "body", colour := Color(0, 0, 0, 0), wrap := false) -> Label:
	var r: Array = ROLES[role]
	l.text = content.to_upper() if bool(r[3]) else content
	l.set_meta("ui_role", role)
	_style_role(l, role)
	l.add_theme_color_override("font_color", colour if colour.a > 0.0 else (r[4] as Color))
	if wrap:
		l.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	return l


## `c`'s minimum size in units, kept on the current unit.
static func min_size(c: Control, w: float, h := 0.0) -> Control:
	c.set_meta("ui_min", Vector2(w, h))
	c.custom_minimum_size = Vector2(w, h) * u
	return c


## `container`'s separation in units, kept on the current unit.
static func gap(container: Control, units: float) -> Control:
	container.set_meta("ui_gap", units)
	container.add_theme_constant_override("separation", int(units * u))
	return container


## A margin of `units` on all sides, kept on the current unit.
static func margin(units := 1.1) -> MarginContainer:
	var m := MarginContainer.new()
	m.set_meta("ui_margin", units)
	for side in ["margin_left", "margin_right", "margin_top", "margin_bottom"]:
		m.add_theme_constant_override(side, int(units * u))
	return m


## A panel frame on `c` (cut and padding in units), kept on the current unit.
static func frame(c: Control, fill := PANEL, line := LINE, width := 1.0, cut := 0.9, padding := 1.1, glow := Color(0, 0, 0, 0)) -> Control:
	c.set_meta("ui_box", [fill, line, width, cut, padding, glow])
	c.add_theme_stylebox_override("panel", box(fill, line, width, cut * u, int(padding * u), glow))
	return c


# ------------------------------------------------------------------ screen scaffolds ----

## The workspace rectangle in a window (spec section 6, type A): the height of the window less
## margins, at most 16:9 wide, centred.
static func workspace_rect(viewport: Vector2) -> Rect2:
	var m := clampf(viewport.x * 0.02, 8.0, 32.0)
	var h := viewport.y - 2.0 * m
	var w := minf(viewport.x - 2.0 * m, h * 16.0 / 9.0)
	return Rect2((viewport.x - w) * 0.5, m, w, h)


## A type A screen. Returns {root, frame, title, top, body, hints, message}: add `root` to the
## layer, then fill `top` (controls of the top bar, before the Close button) and `body`. `on_close`
## makes the Close button (`close_button` in the result); pass an invalid Callable for none.
static func workspace(title_text: String, on_close: Callable) -> Dictionary:
	var root := Control.new()
	root.name = "Screen"
	root.set_anchors_preset(Control.PRESET_FULL_RECT)
	root.mouse_filter = Control.MOUSE_FILTER_STOP
	var backdrop := ColorRect.new()
	backdrop.color = Color.WHITE
	backdrop.material = shader(BACKDROP)
	backdrop.set_anchors_preset(Control.PRESET_FULL_RECT)
	backdrop.mouse_filter = Control.MOUSE_FILTER_IGNORE
	root.add_child(backdrop)
	var work := PanelContainer.new()
	work.name = "Workspace"
	work.clip_contents = true
	frame(work, Color(0.02, 0.045, 0.085, 0.55), LINE, 1.5, 1.1, 0.0)
	root.add_child(work)
	var m := margin(0.8)
	work.add_child(m)
	var page := VBoxContainer.new()
	gap(page, 0.5)
	m.add_child(page)
	var strip := HBoxContainer.new()
	gap(strip, 1.0)
	page.add_child(strip)
	var title_label := text(title_text, "title")
	strip.add_child(title_label)
	var top := HBoxContainer.new()
	top.name = "Top"
	gap(top, 0.5)
	top.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	top.alignment = BoxContainer.ALIGNMENT_END
	title_label.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	strip.add_child(top)
	var out := {"root": root, "frame": work, "title": title_label, "top": top}
	if on_close.is_valid():
		var close := button("Close", on_close)
		close.name = "Close"
		close.alignment = HORIZONTAL_ALIGNMENT_CENTER
		close.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		strip.add_child(close)
		out["close_button"] = close
	var body_box := VBoxContainer.new()
	body_box.name = "Body"
	body_box.size_flags_vertical = Control.SIZE_EXPAND_FILL
	gap(body_box, 0.5)
	page.add_child(body_box)
	out["body"] = body_box
	var foot := HBoxContainer.new()
	foot.name = "Footer"
	gap(foot, 1.0)
	page.add_child(foot)
	var hints := HBoxContainer.new()
	hints.name = "Hints"
	gap(hints, 0.3)
	foot.add_child(hints)
	var message := text("", "small", ERROR)
	message.name = "Message"
	message.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	message.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	message.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	foot.add_child(message)
	out["hints"] = hints
	out["message"] = message
	root.set_meta("ui_on_unit", func() -> void: _place_workspace(root, work))
	adopt(root)
	SOUND.wire_panel(root)
	return out


static func _place_workspace(root: Control, work: Control) -> void:
	var r := workspace_rect(root.get_viewport().get_visible_rect().size)
	work.set_anchors_preset(Control.PRESET_TOP_LEFT)
	work.offset_left = r.position.x
	work.offset_top = r.position.y
	work.offset_right = r.end.x
	work.offset_bottom = r.end.y


## A type C modal: a dimmed world and one centred framed panel, `width` pixels wide at the base
## unit of 15 and scaled with the window. Returns [root, body]: add `root` to the layer and the
## page's controls to `body`.
static func modal(width: float, border := LINE) -> Array:
	var root := Control.new()
	root.set_anchors_preset(Control.PRESET_FULL_RECT)
	root.mouse_filter = Control.MOUSE_FILTER_STOP
	var dim := ColorRect.new()
	dim.color = BODY_DIM
	dim.set_anchors_preset(Control.PRESET_FULL_RECT)
	dim.mouse_filter = Control.MOUSE_FILTER_IGNORE
	root.add_child(dim)
	var centre := CenterContainer.new()
	centre.set_anchors_preset(Control.PRESET_FULL_RECT)
	centre.mouse_filter = Control.MOUSE_FILTER_IGNORE
	root.add_child(centre)
	var panel := PanelContainer.new()
	min_size(panel, width / 15.0)
	frame(panel, Color(0.025, 0.055, 0.1, 0.97), border, 1.5, 1.1, 1.1)
	centre.add_child(panel)
	var body := VBoxContainer.new()
	gap(body, 0.4)
	panel.add_child(body)
	adopt(root)
	return [root, body]


# ------------------------------------------------------------------------ components ----

## A label: the short form for a line of a menu. `color` is any token; `wrap` wraps it.
static func label(content: String, color := TEXT, wrap := false) -> Label:
	var l := text(content, "body", color, wrap)
	if wrap:
		min_size(l, 20.0)
	return l


## A button running `on_press`.
static func button(content: String, on_press: Callable, disabled := false) -> Button:
	var b := Button.new()
	b.text = content
	b.disabled = disabled
	b.alignment = HORIZONTAL_ALIGNMENT_LEFT
	b.pressed.connect(on_press)
	SOUND.wire(b)
	return b


## The one main action of a view.
static func primary(content: String, on_press: Callable, disabled := false) -> Button:
	var b := button(content, on_press, disabled)
	b.alignment = HORIZONTAL_ALIGNMENT_CENTER
	b.theme_type_variation = "PrimaryButton"
	return b


## A tab or one option of a segmented choice: a toggle in the chosen state while on.
static func tab(content: String, on_press: Callable, on := false) -> Button:
	var b := button(content, on_press)
	b.alignment = HORIZONTAL_ALIGNMENT_CENTER
	b.theme_type_variation = "TabButton"
	b.toggle_mode = true
	b.set_pressed_no_signal(on)
	return b


## A section heading in the `section` role.
static func section(content: String, colour := CYAN) -> Label:
	return text(content, "section", colour)


## A big number over its caption. The value label is named "Value".
static func stat(value: String, caption: String, colour := TEXT) -> VBoxContainer:
	var v := VBoxContainer.new()
	gap(v, 0.0)
	var big := text(value, "value", colour)
	big.name = "Value"
	v.add_child(big)
	v.add_child(text(caption, "caption"))
	return v


## A stat for a workspace's top bar: its caption, then the number on one line, so that the bar
## stays one height and titles sit level from screen to screen. The value label is named "Value".
static func stat_inline(value: String, caption: String, colour := TEXT) -> HBoxContainer:
	var h := HBoxContainer.new()
	gap(h, 0.4)
	h.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	var cap := text(caption, "caption")
	cap.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	h.add_child(cap)
	var big := text(value, "name", colour)
	big.name = "Value"
	h.add_child(big)
	return h


## A framed card for the selected thing. Returns [card, body].
static func card() -> Array:
	var c := PanelContainer.new()
	frame(c)
	var body := VBoxContainer.new()
	gap(body, 0.5)
	c.add_child(body)
	return [c, body]


## Fills `box_node` with key hints: `pairs` is an array of [key, what it does]. A key is text, a
## key-map action or generic navigation name (a StringName: `&"tactical_pause"`, `&"ui_accept"`;
## shows the key, or the pad glyph chips while a pad is in use) or an Array of those, joined with " / ".
## A box with device-aware keys redraws itself when the device changes.
static func key_hints(box_node: Control, pairs: Array) -> void:
	clear(box_node)
	var pad := _pad_now()
	var aware := false
	for p in pairs:
		aware = aware or _device_aware(p[0])
		var chip := PanelContainer.new()
		var shown := _hint_text(p[0])
		if pad and _device_aware(p[0]):
			chip.mouse_filter = Control.MOUSE_FILTER_IGNORE
			chip.add_theme_stylebox_override("panel", StyleBoxEmpty.new())
			var row := HBoxContainer.new()
			row.add_theme_constant_override("separation", int(u * 0.3))
			for group in shown.split(" / "):
				row.add_child(pad_cap(group, float(u)))
			chip.add_child(row)
		else:
			frame(chip, Color(0.06, 0.12, 0.18, 0.9), LINE, 1.0, 0.2, 0.3)
			min_size(chip, 1.7)
			var cap := text(shown, "small", GOLD)
			cap.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
			chip.add_child(cap)
		chip.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		box_node.add_child(chip)
		var what := text(String(p[1]), "small")
		box_node.add_child(what)
		var space := Control.new()
		min_size(space, 0.5)
		box_node.add_child(space)
	box_node.set_meta("hint_pairs", pairs)
	if aware:
		_follow_device(box_node, func(node: Control) -> void: key_hints(node, node.get_meta("hint_pairs")))


## A flat meter from 0 to 1. Update it with `set_meter`.
static func meter(value: float, colour: Color) -> Control:
	var back := Panel.new()
	frame(back, DEEP, Color(LINE, 0.7), 1.0, 0.0, 0.0)
	min_size(back, 4.0, 0.45)
	var fill := ColorRect.new()
	fill.name = "Fill"
	fill.color = colour
	fill.mouse_filter = Control.MOUSE_FILTER_IGNORE
	fill.anchor_bottom = 1.0
	back.add_child(fill)
	set_meter(back, value)
	return back


static func set_meter(m: Control, value: float) -> void:
	var fill := m.get_node("Fill") as ColorRect
	# From the left edge, wherever a sweeping block (mods_page.gd) left it.
	fill.anchor_left = 0.0
	fill.anchor_right = clampf(value, 0.0, 1.0)


## The line a list shows in place of its rows.
static func empty(content := "Nothing here") -> Label:
	return text(content, "small")


## A thin rule between groups.
static func rule() -> ColorRect:
	var r := ColorRect.new()
	r.color = Color(LINE, 0.5)
	r.custom_minimum_size = Vector2(0, 1)
	r.mouse_filter = Control.MOUSE_FILTER_IGNORE
	return r


## Frees `node`'s children now.
static func clear(node: Node) -> void:
	for child in node.get_children():
		node.remove_child(child)
		child.queue_free()


## Gives `control` keyboard focus once it is in the tree (a page that was rebuilt in the meantime
## freed it: then nothing happens). Call it deferred.
static func focus(control: Control) -> void:
	if is_instance_valid(control) and control.is_inside_tree() and control.is_visible_in_tree():
		control.grab_focus()


# ------------------------------------------------------------- pictures ----
## The picture in the file at `path`, kept in `cache` (the caller's); null when there is none.
static func picture(path: String, cache: Dictionary, mipmaps := false) -> Texture2D:
	if path == "":
		return null
	if cache.has(path):
		return cache[path]
	var tex: Texture2D = null
	tex = CACHE_TEXTURES.texture(path, mipmaps, true)
	cache[path] = tex
	return tex


## The icon of an item row, by its handle. A test world may hand over a texture itself.
static func item_icon(world: Object, item: Dictionary, cache: Dictionary) -> Texture2D:
	var handle := int(item.get("item", -1))
	if handle < 0 or world == null or not world.has_method("item_icon"):
		return null
	if cache.has(handle):
		return cache[handle]
	var found = world.item_icon(handle)
	var tex: Texture2D = found if found is Texture2D else (picture(found, cache) if found is String else null)
	cache[handle] = tex
	return tex


## The picture `world.<kind>_icon(row)` names (`feat`, `skill`, `power`, `class`, `planet`).
static func row_icon(world: Object, kind: String, row: int, cache: Dictionary, mipmaps := false) -> Texture2D:
	var call := "%s_icon" % kind
	if world == null or not world.has_method(call):
		return null
	return picture(String(world.call(call, row)), cache, mipmaps)


## The portrait of the party member at frontend entity `entity`; null when it has none.
static func portrait(world: Object, entity: int, cache: Dictionary) -> Texture2D:
	if world == null or not world.has_method("member_portrait"):
		return null
	var found = world.member_portrait(entity)
	return found if found is Texture2D else (picture(found, cache) if found is String else null)


## Puts `tex` on `button`, `units` wide, when there is one.
static func with_picture(button: Button, tex: Texture2D, units := 1.6) -> Button:
	if tex != null:
		button.icon = tex
		button.expand_icon = true
		button.add_theme_constant_override("icon_max_width", int(u * units))
		# An expanded icon adds nothing to the button's minimum width: a button sized to its text
		# would leave it no room.
		var room := u * (units + 0.5)
		button.ready.connect(func() -> void: button.custom_minimum_size.x = button.get_combined_minimum_size().x + room, CONNECT_ONE_SHOT)
	return button


# --------------------------------------------------------- small pieces ----
## A small framed icon at the head of a row. An empty well keeps the row's text in line.
static func well(tex: Texture2D) -> Control:
	var holder := PanelContainer.new()
	frame(holder, DEEP, Color(LINE, 0.6), 1.0, 0.2, 0.0)
	min_size(holder, 2.0, 2.0)
	holder.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	if tex != null:
		var rect := TextureRect.new()
		rect.texture = tex
		rect.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		rect.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
		holder.add_child(rect)
	return holder


## The frame of a row that holds its own controls or only reads. A row pressed as a whole is
## `ui_tile.gd` in mode "row".
static func row_frame(chosen := false) -> PanelContainer:
	var panel := PanelContainer.new()
	frame(panel, CHOSEN_FILL if chosen else DEEP, GOLD if chosen else Color(LINE, 0.45), 1.0, 0.3, 0.4)
	return panel


## A read-only row: an optional icon, a name, an optional small note and a gold value.
static func list_row(title: String, small := "", value := "", icon: Control = null) -> PanelContainer:
	var panel := row_frame()
	var row := HBoxContainer.new()
	gap(row, 0.8)
	panel.add_child(row)
	if icon != null:
		row.add_child(icon)
	var name_label := text(title, "body")
	name_label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	name_label.clip_text = true
	name_label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	row.add_child(name_label)
	if small != "":
		row.add_child(text(small, "small"))
	if value != "":
		var v := text(value, "body", GOLD)
		v.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
		min_size(v, 2.0)
		row.add_child(v)
	return panel


## A message chip at the top centre of `parent`, `drop` units down.
static func top_chip(parent: Control, label: Label, drop: float) -> PanelContainer:
	var outer := margin(0.6)
	outer.set_anchors_preset(Control.PRESET_FULL_RECT)
	outer.mouse_filter = Control.MOUSE_FILTER_IGNORE
	parent.add_child(outer)
	var column := VBoxContainer.new()
	column.mouse_filter = Control.MOUSE_FILTER_IGNORE
	gap(column, 0.0)
	outer.add_child(column)
	var space := Control.new()
	space.mouse_filter = Control.MOUSE_FILTER_IGNORE
	min_size(space, 0.0, drop - 0.6)
	column.add_child(space)
	var chip := PanelContainer.new()
	chip.mouse_filter = Control.MOUSE_FILTER_IGNORE
	chip.size_flags_horizontal = Control.SIZE_SHRINK_CENTER
	frame(chip, DEEP, LINE, 1.0, 0.45, 0.5)
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	chip.add_child(label)
	column.add_child(chip)
	return chip


## A chip and its label show together; the label's own flag is what the headless checks read.
static func show_chip(chip: Control, label: Label, on: bool) -> void:
	chip.visible = on
	label.visible = on


## The key that presses a control, drawn as a key: neutral, because gold and blue numbers are the
## steps of a plan. `unit` is the caller's unit in pixels. `key` is plain text, or a key-map action
## (a StringName: "X" on the keyboard, the pad glyph chip while the last input was a pad; the cap
## redraws itself when the device changes).
static func key_cap(key: Variant, unit: float) -> Control:
	var cap := PanelContainer.new()
	cap.name = "Key"
	cap.position = Vector2(unit * 0.15, unit * 0.15)
	cap.mouse_filter = Control.MOUSE_FILTER_IGNORE
	cap.set_meta("cap_source", key)
	cap.set_meta("cap_unit", unit)
	_fill_cap(cap)
	if key is StringName:
		_follow_device(cap, _fill_cap)
	return cap


## Redraws a key_cap for the current device.
static func _fill_cap(cap: Control) -> void:
	var key: Variant = cap.get_meta("cap_source")
	var unit: float = cap.get_meta("cap_unit")
	for child in cap.get_children():
		cap.remove_child(child)
		child.queue_free()
	var pad := _pad_now()
	var shown := _hint_text(key)
	if pad and key is StringName and shown != "" and KEYMAP.pad_input(key).size() + int(KEYMAP.NAV.has(key)) > 0:
		cap.add_theme_stylebox_override("panel", StyleBoxEmpty.new())
		cap.add_child(pad_cap(shown, unit))
		return
	var style := box(REST_FILL, Color(STEEL, 0.8), 1.0, unit * 0.15, int(unit * 0.1))
	style.content_margin_left = unit * 0.3
	style.content_margin_right = unit * 0.3
	cap.add_theme_stylebox_override("panel", style)
	var label := styled(Label.new(), int(unit * 0.55), 600.0, TEXT)
	label.text = shown
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	cap.add_child(label)


## A gamepad glyph chip, the size of `key_cap`: round for the face buttons (A B X Y) and the stick
## clicks, a pill for LB / RB / LT / RT / View / Start / D-pad arrows. "RT+A" draws a chip for each
## part. Face buttons wear their colour (pad_glyphs.gd); the rest are neutral. Our own drawing.
static func pad_cap(glyph: String, unit: float) -> Control:
	var parts := PAD_GLYPHS.parts(glyph)
	if parts.size() == 1:
		return _pad_chip(String(parts[0]), unit)
	var row := HBoxContainer.new()
	row.name = "PadCap"
	row.mouse_filter = Control.MOUSE_FILTER_IGNORE
	row.add_theme_constant_override("separation", int(unit * 0.15))
	for i in parts.size():
		if i > 0:
			var plus := styled(Label.new(), int(unit * 0.5), 600.0, DIM)
			plus.text = "+"
			plus.mouse_filter = Control.MOUSE_FILTER_IGNORE
			row.add_child(plus)
		row.add_child(_pad_chip(String(parts[i]), unit))
	return row


static func _pad_chip(glyph: String, unit: float) -> Control:
	var chip := PanelContainer.new()
	chip.name = "PadCap"
	chip.mouse_filter = Control.MOUSE_FILTER_IGNORE
	chip.set_meta("pad_glyph", glyph)
	var colour: Color = PAD_GLYPHS.colour(glyph)
	var round_chip: bool = PAD_GLYPHS.is_round(glyph)
	var coloured := colour != PAD_GLYPHS.NEUTRAL
	var style := StyleBoxFlat.new()
	style.bg_color = Color(colour, 0.22) if coloured else REST_FILL
	style.border_color = colour if coloured else Color(STEEL, 0.8)
	style.set_border_width_all(maxi(1, int(unit * 0.08)))
	style.set_corner_radius_all(int(unit * 0.8))
	var side := unit * 0.3
	style.content_margin_left = side
	style.content_margin_right = side
	style.content_margin_top = unit * 0.1
	style.content_margin_bottom = unit * 0.1
	chip.add_theme_stylebox_override("panel", style)
	if round_chip:
		chip.custom_minimum_size = Vector2(unit * 1.15, unit * 1.15)
	var label := styled(Label.new(), int(unit * 0.55), 700.0, colour if coloured else TEXT)
	label.text = glyph
	label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	label.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	chip.add_child(label)
	return chip


## The text for a hint source: a String as it is, a StringName through KEYMAP.hint (the pad glyph
## text while a pad is in use), an Array as its parts joined with " / ".
static func _hint_text(source: Variant) -> String:
	if source is StringName:
		return KEYMAP.hint(source)
	if source is Array:
		var out: Array = []
		for part in source:
			out.append(_hint_text(part))
		return " / ".join(out)
	return String(source)


## Whether `source` follows the device (it holds an action or a nav name).
static func _device_aware(source: Variant) -> bool:
	if source is StringName:
		return true
	if source is Array:
		for part in source:
			if _device_aware(part):
				return true
	return false


static func _pad_now() -> bool:
	var pad := pad_node()
	return pad != null and bool(pad.call("is_pad"))


## The PadInput autoload (null outside a running scene tree).
static func pad_node() -> Node:
	var loop := Engine.get_main_loop()
	return (loop as SceneTree).root.get_node_or_null("PadInput") if loop is SceneTree else null


## Holds the device connection of a node: it lives in the node's meta, so it is freed with the node and
## the signal drops it (a lambda capturing the node would log an error once the node was gone).
class DeviceFollower extends RefCounted:
	var node: Control
	var redraw: Callable

	func on_change(_is_pad: bool) -> void:
		if is_instance_valid(node):
			redraw.call(node)


## Calls `redraw.call(node)` whenever the device changes, until `node` is freed (the connection is
## dropped with it). One connection per node.
static func _follow_device(node: Control, redraw: Callable) -> void:
	var pad := pad_node()
	if pad == null or node.has_meta("follows_device"):
		return
	var follower := DeviceFollower.new()
	follower.node = node
	follower.redraw = redraw
	node.set_meta("follows_device", follower)
	pad.device_changed.connect(follower.on_change)


## An empty space of `units` across, for rows of hand-placed columns.
static func spacer(units: float) -> Control:
	var space := Control.new()
	space.mouse_filter = Control.MOUSE_FILTER_IGNORE
	min_size(space, units)
	return space


## A whole number with its sign, for bonuses.
static func signed(n: int) -> String:
	return "+%d" % n if n >= 0 else "-%d" % -n


## The name of the control under `root` that has focus ("": none), to find it after a rebuild.
static func focused_name(root: Control) -> String:
	var f := root.get_viewport().gui_get_focus_owner() if root.is_inside_tree() else null
	return String(f.name) if f != null and root.is_ancestor_of(f) else ""


# --------------------------------------------------------------- glyphs ----

## Draws the outline glyph `key` (an equipment slot name, "body" for the silhouette, or "rename" and
## "delete" for a save row's buttons) inside `r`.
static func draw_glyph(ci: CanvasItem, key: String, r: Rect2, colour: Color, w := 1.6) -> void:
	var s := minf(r.size.x, r.size.y)
	var o := r.position + (r.size - Vector2(s, s)) * 0.5
	match key:
		"head":
			_poly(ci, o, s, colour, w, [[0.22, 0.56], [0.22, 0.36], [0.31, 0.19], [0.5, 0.11], [0.69, 0.19],
					[0.78, 0.36], [0.78, 0.56], [0.7, 0.63], [0.7, 0.85], [0.3, 0.85], [0.3, 0.63]], true)
			_poly(ci, o, s, colour, w, [[0.3, 0.42], [0.7, 0.42]], false)
		"implant":
			_poly(ci, o, s, colour, w, [[0.3, 0.3], [0.7, 0.3], [0.7, 0.7], [0.3, 0.7]], true)
			for k in [0.4, 0.6]:
				_poly(ci, o, s, colour, w, [[k, 0.3], [k, 0.14]], false)
				_poly(ci, o, s, colour, w, [[k, 0.7], [k, 0.86]], false)
				_poly(ci, o, s, colour, w, [[0.3, k], [0.14, k]], false)
				_poly(ci, o, s, colour, w, [[0.7, k], [0.86, k]], false)
			_poly(ci, o, s, colour, w, [[0.43, 0.43], [0.57, 0.43], [0.57, 0.57], [0.43, 0.57]], true)
		"body":
			_poly(ci, o, s, colour, w, [[0.3, 0.12], [0.7, 0.12], [0.9, 0.28], [0.8, 0.46], [0.74, 0.46],
					[0.74, 0.9], [0.26, 0.9], [0.26, 0.46], [0.2, 0.46], [0.1, 0.28]], true)
			_poly(ci, o, s, colour, w, [[0.4, 0.12], [0.5, 0.26], [0.6, 0.12]], false)
		"hands":
			_poly(ci, o, s, colour, w, [[0.27, 0.5], [0.73, 0.5], [0.73, 0.86], [0.27, 0.86]], true)
			for k in [0.3, 0.43, 0.57, 0.7]:
				_poly(ci, o, s, colour, w, [[k, 0.5], [k, 0.16 + absf(k - 0.5) * 0.35]], false)
			_poly(ci, o, s, colour, w, [[0.27, 0.62], [0.12, 0.46]], false)
		"leftarm", "rightarm":
			_poly(ci, o, s, colour, w, [[0.32, 0.12], [0.68, 0.12], [0.78, 0.88], [0.22, 0.88]], true)
			_poly(ci, o, s, colour, w, [[0.28, 0.4], [0.72, 0.4]], false)
			_poly(ci, o, s, colour, w, [[0.25, 0.64], [0.75, 0.64]], false)
			var tick := 0.88 if key == "rightarm" else 0.12
			_poly(ci, o, s, colour, w, [[tick, 0.3], [tick, 0.7]], false)
		"belt":
			_poly(ci, o, s, colour, w, [[0.08, 0.42], [0.92, 0.42], [0.92, 0.62], [0.08, 0.62]], true)
			_poly(ci, o, s, colour, w, [[0.42, 0.36], [0.58, 0.36], [0.58, 0.68], [0.42, 0.68]], true)
		"rename":
			# A pencil.
			_poly(ci, o, s, colour, w, [[0.12, 0.88], [0.14, 0.68], [0.68, 0.14], [0.86, 0.32], [0.32, 0.86]], true)
			_poly(ci, o, s, colour, w, [[0.56, 0.26], [0.74, 0.44]], false)
		"delete":
			# A bin with its lid.
			_poly(ci, o, s, colour, w, [[0.12, 0.26], [0.88, 0.26]], false)
			_poly(ci, o, s, colour, w, [[0.38, 0.26], [0.38, 0.12], [0.62, 0.12], [0.62, 0.26]], false)
			_poly(ci, o, s, colour, w, [[0.2, 0.26], [0.26, 0.9], [0.74, 0.9], [0.8, 0.26]], false)
		"rightweapon", "rightweapon2":
			_poly(ci, o, s, colour, w, [[0.43, 0.62], [0.84, 0.14]], false)
			_poly(ci, o, s, colour, w, [[0.4, 0.55], [0.5, 0.7]], false)
			_poly(ci, o, s, colour, w, [[0.4, 0.66], [0.2, 0.88]], false)
		"leftweapon", "leftweapon2":
			_poly(ci, o, s, colour, w, [[0.57, 0.62], [0.16, 0.14]], false)
			_poly(ci, o, s, colour, w, [[0.6, 0.55], [0.5, 0.7]], false)
			_poly(ci, o, s, colour, w, [[0.6, 0.66], [0.8, 0.88]], false)
		_:
			_poly(ci, o, s, colour, w, [[0.3, 0.3], [0.7, 0.3], [0.7, 0.7], [0.3, 0.7]], true)


static func _poly(ci: CanvasItem, o: Vector2, s: float, colour: Color, w: float, points: Array, closed: bool) -> void:
	var arr := PackedVector2Array()
	for q in points:
		arr.append(o + Vector2(q[0], q[1]) * s)
	if closed:
		arr.append(arr[0])
	ci.draw_polyline(arr, colour, w, true)
