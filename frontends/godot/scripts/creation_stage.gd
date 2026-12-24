# SPDX-License-Identifier: GPL-3.0-or-later
#
# The 3D stage of the character creator (design
# section 6): a full-screen backdrop (the title's dark gradient, a slow haze, a vignette and a
# podium light in the accent colour under each figure), three posed figures for step 1 and one
# large preview for the editor. Each figure is an inv_model_view.gd (its own World3D, key and
# rim light, floor ring, idle clip, drag and wheel) built from creature_model.gd with no
# entity: CotoroidWorld.player_body(appearance) names the body, its texture and its head.
#
# A body the asset cache does not hold shows its portrait texture instead, with a line naming
# the cache command; nothing here can stop Play. Presentation only: nothing reads or changes
# the core's state.
extends Control

const MODEL_VIEW := preload("res://scripts/inv_model_view.gd")
const CREATURE_MODEL := preload("res://scripts/creature_model.gd")
const UI := preload("res://scripts/ui_kit.gd")
const CACHE_TEXTURES := preload("res://scripts/cache_textures.gd")

const FIGURES := 3
## The figures' floor ring (side of its square in metres): their views are narrow, and the
## default ring was cut off at their sides.
const FIGURE_FLOOR := 1.05
## The preview's soft edge, as a share of its shorter side.
const PREVIEW_EDGE_FADE := 0.12
## How much a figure that is not focused is dimmed and shrunk.
const DIM := Color(0.42, 0.47, 0.56, 1.0)
const DIM_SCALE := 0.9
const EASE := 0.32
## The head framing's opening zoom (1 = the face filling the view).
const HEAD_ZOOM := 0.8
const CACHE_LINE := "Not in the asset cache: run cotoroid-cli --profile %s assets build"

const BACKDROP := """
shader_type canvas_item;
uniform vec4 top_col : source_color = vec4(0.03, 0.06, 0.1, 1.0);
uniform vec4 bottom_col : source_color = vec4(0.0, 0.005, 0.015, 1.0);
uniform vec4 accent : source_color = vec4(0.25, 0.78, 1.0, 1.0);
uniform float alpha = 1.0;
uniform vec2 size = vec2(1280.0, 720.0);
uniform vec4 pods[4];
float hash(vec2 p) { return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453); }
float noise(vec2 p) {
	vec2 i = floor(p);
	vec2 f = fract(p);
	vec2 u = f * f * (3.0 - 2.0 * f);
	return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), u.x), mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), u.x), u.y);
}
void fragment() {
	vec2 px = UV * size;
	vec2 q = px / size.y;
	vec3 c = mix(top_col.rgb, bottom_col.rgb, smoothstep(0.0, 1.0, UV.y));
	float n = noise(q * 2.2 + vec2(TIME * 0.018, TIME * 0.006)) * 0.6
		+ noise(q * 5.5 - vec2(TIME * 0.012, -TIME * 0.004)) * 0.4;
	float band = exp(-pow((UV.y - 0.66) / 0.3, 2.0));
	c += accent.rgb * (n * n) * band * 0.075;
	for (int i = 0; i < 4; i++) {
		vec4 p = pods[i];
		if (p.w <= 0.0) { continue; }
		vec2 d = (px - p.xy) / vec2(p.z, p.z * 0.22);
		float r = length(d);
		c += accent.rgb * p.w * (exp(-r * r * 1.8) * 0.42 + smoothstep(0.07, 0.0, abs(r - 1.0)) * 0.22);
		vec2 col = (px - p.xy) / vec2(p.z * 0.8, size.y * 0.75);
		if (col.y < 0.0) {
			c += accent.rgb * p.w * exp(-col.x * col.x * 2.5) * exp(col.y * 2.2) * 0.055;
		}
	}
	float v = smoothstep(1.25, 0.35, length((UV - vec2(0.5, 0.48)) * vec2(1.0, 1.3)));
	c *= 0.4 + 0.6 * v;
	COLOR = vec4(c, alpha);
}
"""

## A CotoroidWorld with a profile open (or a stand-in: player_body, model_path, gui_icon).
var world: Object = null
var profile_id := "k1-patched"
var accent := Color(0.25, 0.78, 1.0)

var _backdrop: ColorRect
var _figures: Array = []
var _figure_rects: Array = []
var _figure_on := []
var _fallbacks: Array = []
var _preview: Control
var _preview_rect := Rect2()
var _preview_fallback: Control
var _builder := CREATURE_MODEL.new()
# The lighting that styles the preview bodies like the world's (CREATURE_MODEL.scratch_lighting).
var _lighting: Node3D = null
var _focus := 1
var _mode := ""
var _textures := {}
var _bodies := {}


func _init() -> void:
	set_anchors_preset(Control.PRESET_FULL_RECT)
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	_backdrop = ColorRect.new()
	_backdrop.name = "Backdrop"
	_backdrop.set_anchors_preset(Control.PRESET_FULL_RECT)
	_backdrop.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_backdrop.material = UI.shader(BACKDROP)
	add_child(_backdrop)
	for i in FIGURES:
		var v: Control = MODEL_VIEW.new()
		v.name = "Figure%d" % i
		v.visible = false
		add_child(v)
		v.set_floor_size(FIGURE_FLOOR)
		_figures.append(v)
		_figure_rects.append(Rect2())
		_figure_on.append(false)
		var fb := _fallback_node("FigureFallback%d" % i)
		add_child(fb)
		_fallbacks.append(fb)
	_preview = MODEL_VIEW.new()
	_preview.name = "Preview"
	_preview.visible = false
	add_child(_preview)
	_preview.set_turn_keys(true)
	_preview.same_head_view = true
	_preview_fallback = _fallback_node("PreviewFallback")
	add_child(_preview_fallback)


## `world_` answers player_body and model_path; `accent_` colours the podiums; `alpha` < 1
## lets a host's scene show through the backdrop.
func setup(world_: Object, profile: String, accent_: Color, alpha := 1.0) -> void:
	world = world_
	profile_id = profile
	accent = accent_
	if _lighting == null:
		_lighting = CREATURE_MODEL.preview_lighting(self)
	_builder.setup(world, _lighting)
	var m := _backdrop.material as ShaderMaterial
	m.set_shader_parameter("accent", accent)
	m.set_shader_parameter("alpha", alpha)


func _exit_tree() -> void:
	_builder.free_templates()


func figure(i: int) -> Control:
	return _figures[i]


func preview() -> Control:
	return _preview


## Which views are on: "figures" (step 1), "preview" (the editor) or "" (none).
func set_mode(mode: String) -> void:
	_mode = mode
	for i in FIGURES:
		var on: bool = mode == "figures" and _figure_on[i]
		_figures[i].visible = on
		_figures[i].set_active(on)
		_fallbacks[i].visible = on and not _figures[i].has_model() and _fallbacks[i].get_meta("wanted", false)
	_preview.visible = mode == "preview"
	_preview.set_active(mode == "preview")
	_preview_fallback.visible = mode == "preview" and not _preview.has_model() and _preview_fallback.get_meta("wanted", false)
	_update_pods()


func mode() -> String:
	return _mode


## Where figure `i` stands (its view's rect); `rect.size` zero hides it.
func place_figure(i: int, rect: Rect2) -> void:
	_figure_rects[i] = rect
	_figure_on[i] = rect.size.x > 1.0
	_apply_figure_rect(i, false)


func place_preview(rect: Rect2) -> void:
	_preview_rect = rect
	_preview.position = rect.position
	_preview.size = rect.size
	# A close view of the head would end at the view's rectangle: fade its edges instead.
	_preview.set_edge_fade(minf(rect.size.x, rect.size.y) * PREVIEW_EDGE_FADE)
	_place_fallback(_preview_fallback, rect)
	_update_pods()


## The focused figure steps forward (full size, full light); the others dim and shrink.
func focus_figure(i: int, animate := true) -> void:
	_focus = i
	for k in FIGURES:
		_apply_figure_rect(k, animate)
	_update_pods()


func _apply_figure_rect(i: int, animate: bool) -> void:
	var r: Rect2 = _figure_rects[i]
	var focused := i == _focus
	var s := 1.0 if focused else DIM_SCALE
	var size := r.size * s
	var pos := Vector2(r.position.x + (r.size.x - size.x) * 0.5, r.end.y - size.y)
	var tint := Color.WHITE if focused else DIM
	var v: Control = _figures[i]
	if animate and v.is_inside_tree() and v.visible:
		var t := create_tween().set_parallel(true).set_trans(Tween.TRANS_CUBIC).set_ease(Tween.EASE_OUT)
		t.tween_property(v, "position", pos, EASE)
		t.tween_property(v, "size", size, EASE)
		t.tween_property(v, "modulate", tint, EASE)
	else:
		v.position = pos
		v.size = size
		v.modulate = tint
	_place_fallback(_fallbacks[i], Rect2(pos, size))
	_fallbacks[i].modulate = tint


# The podium lights: one under each shown figure (the focused one full), or one under the
# preview. In pixels of the stage.
func _update_pods() -> void:
	var pods: Array = []
	if _mode == "figures":
		for i in FIGURES:
			var r: Rect2 = _figure_rects[i]
			if _figure_on[i]:
				pods.append(Vector4(r.get_center().x, r.end.y - r.size.y * 0.075, r.size.x * 0.34, 1.0 if i == _focus else 0.32))
	elif _mode == "preview" and _preview_rect.size.x > 1.0:
		var r := _preview_rect
		pods.append(Vector4(r.get_center().x, r.end.y - r.size.y * 0.075, minf(r.size.x * 0.3, r.size.y * 0.32), 0.8))
	while pods.size() < 4:
		pods.append(Vector4(0, 0, 1, 0))
	var m := _backdrop.material as ShaderMaterial
	m.set_shader_parameter("pods", pods)
	m.set_shader_parameter("size", size if size.x > 1.0 else get_viewport_rect().size)


func _notification(what: int) -> void:
	if what == NOTIFICATION_RESIZED and _backdrop != null:
		_update_pods()


# ---------------------------------------------------------------- bodies

## Shows the body of `appearance` on figure `i` (rebuilt only when `key` changes). `portrait`
## is the portrait texture shown when the cache has no body. Returns whether a model shows.
func set_figure_body(i: int, key: String, appearance: int, portrait: Texture2D) -> bool:
	return _show_body(_figures[i], _fallbacks[i], key, appearance, portrait)


func set_preview_body(key: String, appearance: int, portrait: Texture2D) -> bool:
	return _show_body(_preview, _preview_fallback, key, appearance, portrait)


func _show_body(view: Control, fallback: Control, key: String, appearance: int, portrait: Texture2D) -> bool:
	# Call with the view's mode on (set_mode): an inactive view builds nothing.
	var shown: bool = view.set_subject(key, _build.bind(appearance))
	var body: Dictionary = _bodies.get(appearance, {})
	var tex := fallback.get_node("Portrait") as TextureRect
	tex.texture = portrait
	var line := fallback.get_node("Line") as Label
	if shown:
		fallback.set_meta("wanted", false)
		fallback.visible = false
	else:
		fallback.set_meta("wanted", true)
		line.text = CACHE_LINE % profile_id if not body.is_empty() and bool(body.get("ok", false)) \
				else "No body for this portrait."
		fallback.visible = view.visible
	return shown


# The body for an appearance row (CotoroidWorld.player_body), or null when the cache lacks it.
func _build(appearance: int) -> Node3D:
	if world == null or appearance < 0 or not world.has_method("player_body"):
		return null
	# The scene's lighting can be rebuilt under the creator (the title backdrop changes its scene).
	if _lighting == null or not is_instance_valid(_lighting):
		_lighting = CREATURE_MODEL.preview_lighting(self)
		_builder.setup(world, _lighting)
	var body: Dictionary = world.player_body(appearance)
	_bodies[appearance] = body
	if not bool(body.get("ok", false)):
		return null
	return _builder.build_body(String(body.get("model", "")), String(body.get("texture", "")),
			String(body.get("head", "")), String(body.get("fallback_model", "")))


## Head or body framing for the editor's preview. The head framing opens at head-and-shoulders
## (HEAD_ZOOM of the face view; the wheel still reaches the face and the full body).
func frame_preview(mode: String) -> void:
	if _preview.framing() == mode:
		return
	_preview.set_framing(mode)
	if mode == "head":
		var limits: Dictionary = _preview.frame_state()
		_preview.set("_zoom", clampf(HEAD_ZOOM, float(limits["zoom_min"]), float(limits["zoom_max"])))
		_preview.call("_frame")


## The body answer last used for an appearance (empty before it was built).
func body_info(appearance: int) -> Dictionary:
	return _bodies.get(appearance, {})


## A portrait texture (CotoroidWorld.gui_icon of the portrait's base resref), or null.
func portrait_texture(resref: String) -> Texture2D:
	if resref == "" or world == null or not world.has_method("gui_icon"):
		return null
	if _textures.has(resref):
		return _textures[resref]
	var tex: Texture2D = null
	var path := String(world.gui_icon(resref))
	tex = CACHE_TEXTURES.texture(path, true, true)
	_textures[resref] = tex
	return tex


func _fallback_node(node_name: String) -> Control:
	var root := Control.new()
	root.name = node_name
	root.mouse_filter = Control.MOUSE_FILTER_IGNORE
	root.visible = false
	var tex := TextureRect.new()
	tex.name = "Portrait"
	tex.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	tex.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	tex.texture_filter = CanvasItem.TEXTURE_FILTER_LINEAR_WITH_MIPMAPS
	tex.mouse_filter = Control.MOUSE_FILTER_IGNORE
	root.add_child(tex)
	var line := Label.new()
	line.name = "Line"
	line.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	line.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	line.mouse_filter = Control.MOUSE_FILTER_IGNORE
	UI.styled(line, int(UI.u * 0.85), 500.0, UI.DIM)
	root.add_child(line)
	return root


func _place_fallback(fb: Control, rect: Rect2) -> void:
	fb.position = rect.position
	fb.size = rect.size
	var side := minf(rect.size.x * 0.62, rect.size.y * 0.45)
	var tex := fb.get_node("Portrait") as TextureRect
	tex.position = Vector2((rect.size.x - side) * 0.5, rect.size.y * 0.18)
	tex.size = Vector2(side, side)
	var line := fb.get_node("Line") as Label
	line.position = Vector2(rect.size.x * 0.08, rect.size.y * 0.18 + side + UI.u * 0.5)
	line.size = Vector2(rect.size.x * 0.84, UI.u * 3.2)
	UI.styled(line, int(UI.u * 0.85), 500.0, UI.DIM)
