# SPDX-License-Identifier: GPL-3.0-or-later
#
# The member's model in the middle of the inventory screen: a SubViewport with its own World3D
# (camera, key and rim light, a soft floor ring), drag to turn, wheel to zoom. The model comes
# from a builder callable (module.gd's `build_preview_body`), so it is made the way the game
# makes it; it is built when the screen opens or the subject changes, and freed when the view
# goes inactive, so nothing renders or animates while the screen is closed. Presentation only.
#
# Options (all default to the inventory's behaviour):
# * `set_framing("body" | "head")` frames the whole body or the head; in the head framing the
#   wheel runs from a close face view out to the full body, with no stop below the chin.
# * `set_lighting("stage" | "neutral")` picks the key and rim stage light or an even,
#   colour-true one (character creation's Appearance section).
# * `set_margins(top, bottom)` keeps the body framing clear of text drawn over the view.
# * `set_turn_keys(true)` makes the view focusable and turns it by Q/E, the left and right
#   arrows (while it has focus) and the right stick, as well as by drag.
extends SubViewportContainer

const CLIP_SHARE := preload("res://scripts/clip_share.gd")
const UI := preload("res://scripts/ui_kit.gd")
const ARMOUR_BODIES := preload("res://scripts/armour_bodies.gd")
const SEE_THROUGH_ADD := preload("res://shaders/see_through_add.gdshader")
const FX_SABER := preload("res://scripts/fx_combat_saber.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const AREA_LIGHTING := preload("res://scripts/area_lighting.gd")
## The side of the floor ring's square, in metres; the ring itself is 0.8 of it across.
const FLOOR_SIZE := 1.7
## How far the ring's outer edge reaches from its middle, as a share of the square's side (the ring's
## soft edge in ui_kit.gd FLOOR), and the share of the room in the view a fitted ring takes.
const RING_REACH := 0.42
const RING_ROOM := 0.94
## Marks a held weapon of a preview body (module.gd `_mark_preview_weapon`): its blade gets the
## world's modern drawing here (fx_combat_saber.gd), as gear.gd gives the scene's weapons.
const WEAPON_META := &"cot_preview_weapon"

## The turn that faces the model to the camera (the game's models face +Z of the scene).
const BASE_YAW := PI
const FOV := 26.0
## The wheel's range in the body framing, and its closest zoom in both framings.
const BODY_ZOOM_MIN := 0.8
const ZOOM_MAX := 1.8
## The side of the cube used for the head when the head model has no measurable mesh.
const HEAD_FALLBACK := 0.34
## `same_head_view`: the height the head framing fits, and how far over the neck joint it aims. The
## faces of the player heads are alike to within 1 cm (eyes 13 to 14 cm over the joint); their
## measured boxes differ by 6 cm because of the hair.
const PORTRAIT_SPAN := 0.28
const PORTRAIT_RISE := 0.125
## Space left above the head in the body framing, in metres.
const HEAD_AIR := 0.05
## In the body framing, how far above the body's middle the camera aims and stands, as shares of the
## framing height.
const BODY_AIM := 0.02
const BODY_EYE := 0.06
## The view's height over the body's in the body framing, and the same for the space between the
## margins when there are any (set_margins): the text marks the edge there, so less air is needed.
const BODY_FIT := 1.16
const BODY_FIT_BETWEEN := 1.06
## Fades the view's edges to transparent over `edge` pixels (set_edge_fade), so a close view of
## a model ends softly instead of at the view's rectangle. Premultiplied, like the plain view (premul_material).
const EDGE_FADE := """
shader_type canvas_item;
render_mode blend_premul_alpha;
uniform vec2 size = vec2(1.0);
uniform float edge = 0.0;
void fragment() {
	vec4 c = texture(TEXTURE, UV);
	vec2 px = UV * size;
	vec2 d = min(px, size - px);
	float e = max(edge, 0.001);
	c *= smoothstep(0.0, e, d.x) * smoothstep(0.0, e, d.y);
	COLOR = c;
}
"""
## Radians per key press (and auto-repeat), and per second at full right-stick tilt.
const TURN_STEP := 0.12
const STICK_RATE := 2.6
const STICK_DEADZONE := 0.2
## How fast the head framing eases after the head as the idle clip moves it (per second): slow
## enough that the breathing sway reads as the figure moving, not the camera shaking.
const HEAD_FOLLOW := 1.5
## In the head framing, how high the top of the head may sit, as a share of the view's half
## height above the aim (the rest is the edge fade and some air).
const HEAD_TOP_ROOM := 0.7
## Light colours of the two lighting modes (scene art, not interface colours).
const WHITE_LIGHT := Color(1.0, 1.0, 1.0)
const STAGE_AMBIENT := Color(0.5, 0.62, 0.8)
const STAGE_KEY := Color(1.0, 0.93, 0.82)
const STAGE_RIM := Color(0.6, 0.82, 1.0)

var _vp: SubViewport
var _pivot: Node3D
var _cam: Camera3D
var _model: Node3D = null
var _key := ""
var _yaw := 0.0
var _zoom := 1.0
var _centre := Vector3(0.0, 0.9, 0.0)
var _height := 1.8
var _active := false
var _framing := "body"
# Pixels at the top and bottom of the view that text covers (set_margins).
var _margin_top := 0.0
var _margin_bottom := 0.0
var _lighting_name := "stage"
var _default_focus := Control.FOCUS_CLICK
var _turn_keys := false
## Frames every head from one distance and at one height over the neck joint, whatever its hair, so
## the faces of a row of portraits come out alike. Otherwise the measured head is fitted.
var same_head_view := false
# The head's box in the model's space, and whether the model has a head (else a cube at the hook).
var _head_box := AABB()
var _has_head := false
# The node the head hangs on and where the head box sits relative to it (model space), so the
# framing follows the idle clip: the pose moves the head away from where it was measured.
var _head_hook: Node3D = null
var _head_offset := Vector3.ZERO
var _head_settled := false
# What the last _frame() aimed at, for checks: the point and the camera distance.
var _aim := Vector3.ZERO
var _dist := 0.0
var _env: Environment
var _key_light: DirectionalLight3D
var _rim_light: DirectionalLight3D
# The modern blades of the shown model (fx_combat_saber.gd records) and the effects tier they and
# the environment were made for (modern_fx.gd `version`).
var _blades: Array = []
var _fx_version := -1
var _env_version := -1
var _floor: MeshInstance3D
var _floor_side := FLOOR_SIZE
var _floor_fit := false


func _init() -> void:
	stretch = true
	_default_focus = focus_mode
	mouse_filter = Control.MOUSE_FILTER_STOP
	_vp = SubViewport.new()
	_vp.own_world_3d = true
	_vp.transparent_bg = true
	_vp.msaa_3d = Viewport.MSAA_4X
	_vp.render_target_update_mode = SubViewport.UPDATE_DISABLED
	add_child(_vp)
	_env = Environment.new()
	_env.background_mode = Environment.BG_CLEAR_COLOR
	_env.reflected_light_source = Environment.REFLECTION_SOURCE_DISABLED   # see area_lighting.gd
	_env.ambient_light_source = Environment.AMBIENT_SOURCE_COLOR
	var we := WorldEnvironment.new()
	we.environment = _env
	_vp.add_child(we)
	_key_light = DirectionalLight3D.new()
	_vp.add_child(_key_light)
	_rim_light = DirectionalLight3D.new()
	_vp.add_child(_rim_light)
	set_lighting("stage")
	_floor = MeshInstance3D.new()
	var quad := PlaneMesh.new()
	quad.size = Vector2(FLOOR_SIZE, FLOOR_SIZE)
	_floor.mesh = quad
	_floor.material_override = UI.shader(UI.FLOOR)
	_floor.position = Vector3(0.0, 0.01, 0.0)
	_floor.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	_vp.add_child(_floor)
	_pivot = Node3D.new()
	_vp.add_child(_pivot)
	_cam = Camera3D.new()
	_cam.fov = FOV
	_cam.current = true
	_cam.near = 0.05
	_cam.far = 60.0
	_vp.add_child(_cam)
	gui_input.connect(_on_input)
	resized.connect(_frame)
	resized.connect(_update_edge_size)
	set_process(false)
	material = premul_material()
	_apply_tier()


## The plain view's material: the texture drawn premultiplied. The texture holds premultiplied colour
## (a 3D pass over the transparent clear writes colour times alpha, and saber blades add colour
## without alpha, fx_combat_saber_core.gdshader). Mixed plainly, an added glow over the clear
## vanished and a half-transparent pixel came out too dark.
static func premul_material() -> CanvasItemMaterial:
	var m := CanvasItemMaterial.new()
	m.blend_mode = CanvasItemMaterial.BLEND_MODE_PREMULT_ALPHA
	return m


## Gives every additive surface below `root` (a StandardMaterial3D with BLEND_MODE_ADD, the
## converter's glows after scripts/material_fixups.gd) a surface override that adds the same
## colour without alpha (shaders/see_through_add.gdshader): Godot's add blend adds alpha too, so in
## this transparent view a glow's dark texels drew black, a black star round a lit lightsaber
## Overrides only: the materials are shared with the world's copies of the
## model. Returns the number of surfaces changed.
static func see_through_additives(root: Node) -> int:
	var changed := 0
	var made := {}
	for found in root.find_children("*", "MeshInstance3D", true, false):
		var mi := found as MeshInstance3D
		if mi.mesh == null:
			continue
		for s in mi.mesh.get_surface_count():
			var std := mi.get_active_material(s) as StandardMaterial3D
			if std == null or std.blend_mode != BaseMaterial3D.BLEND_MODE_ADD:
				continue
			if not made.has(std):
				made[std] = _see_through(std)
			if mi.material_override == std:
				mi.material_override = made[std]
			else:
				mi.set_surface_override_material(s, made[std])
			changed += 1
	return changed


static func _see_through(std: StandardMaterial3D) -> ShaderMaterial:
	var m := ShaderMaterial.new()
	m.shader = SEE_THROUGH_ADD
	m.set_shader_parameter("use_tex", std.albedo_texture != null)
	if std.albedo_texture != null:
		m.set_shader_parameter("albedo_tex", std.albedo_texture)
	m.set_shader_parameter("albedo", std.albedo_color)
	m.set_shader_parameter("use_vertex_colour", std.vertex_color_use_as_albedo)
	m.set_shader_parameter("uv1_scale", std.uv1_scale)
	m.set_shader_parameter("uv1_offset", std.uv1_offset)
	var cull := 0
	if std.cull_mode == BaseMaterial3D.CULL_FRONT:
		cull = 1
	elif std.cull_mode == BaseMaterial3D.CULL_DISABLED:
		cull = 2
	m.set_shader_parameter("cull", cull)
	m.render_priority = std.render_priority
	return m


# The shown model drawn as the world draws it at the current effects tier: its held blades take the
# modern drawing (fx_combat_saber.gd) at tier 1 and up, as gear.gd gives the scene's weapons, and
# what is still a plain additive surface (the original blade at tier 0, other glows) adds without
# alpha (see_through_additives).
func _style_model() -> void:
	_drop_blades()
	_fx_version = MODERN_FX.version
	if _model != null and MODERN_FX.at_least(MODERN_FX.LOW):
		for found in _model.find_children("*", "Node3D", true, false):
			if (found as Node).has_meta(WEAPON_META):
				var rec := FX_SABER.attach(found as Node3D)
				if not rec.is_empty():
					_blades.append(rec)
	if _model != null:
		see_through_additives(_model)
	_update_process()


# Puts the original blade materials back and gives the blades' lights back.
func _drop_blades() -> void:
	for rec in _blades:
		FX_SABER.detach(rec)
	_blades.clear()


# The view's picture follows the world's at the current tier (area_lighting.gd `apply`): at tier 1 and
# up the AgX tone mapper, the saturation lift and the glow that blooms emission and
# blades; at 0 the original's linear picture.
func _apply_tier() -> void:
	_env_version = MODERN_FX.version
	var modern := MODERN_FX.at_least(MODERN_FX.LOW)
	AREA_LIGHTING.set_tone(_env, modern)
	_env.glow_enabled = modern
	_env.glow_hdr_threshold = 0.95
	_env.glow_intensity = 0.55
	_env.glow_strength = 1.0
	_env.glow_bloom = 0.04
	_env.glow_blend_mode = Environment.GLOW_BLEND_MODE_SCREEN

## Fades the view's edges over `pixels` (0, the default, draws the plain rectangle).
func set_edge_fade(pixels: float) -> void:
	if pixels <= 0.0:
		if not (material is CanvasItemMaterial):
			material = premul_material()
		return
	if not (material is ShaderMaterial):
		material = UI.shader(EDGE_FADE)
	(material as ShaderMaterial).set_shader_parameter("edge", pixels)
	_update_edge_size()


func _update_edge_size() -> void:
	if material is ShaderMaterial:
		(material as ShaderMaterial).set_shader_parameter("size", size)


func has_model() -> bool:
	return _model != null


func subject_key() -> String:
	return _key


## Frames the whole body ("body", the inventory's view) or the head ("head": the box of the head
## model on the body's `headhook`). Switching resets the zoom. In the head framing the wheel runs
## from a close face view out to the full body.
func set_framing(mode: String) -> void:
	var want := "head" if mode == "head" else "body"
	if want == _framing:
		return
	_framing = want
	_zoom = 1.0
	_head_settled = false
	_update_process()
	_frame()


## Keeps the top `top` and bottom `bottom` pixels of the view free in the body framing: the figure
## at zoom 1 stands between them. For a screen that draws text over the view.
func set_margins(top: float, bottom: float) -> void:
	if is_equal_approx(top, _margin_top) and is_equal_approx(bottom, _margin_bottom):
		return
	_margin_top = maxf(top, 0.0)
	_margin_bottom = maxf(bottom, 0.0)
	_frame()


# The per-frame work (following the head, the right stick) runs only when something needs it.
func _update_process() -> void:
	set_process(_turn_keys or _framing == "head" or not _blades.is_empty())


func framing() -> String:
	return _framing


## Resizes the floor ring (side of its square in metres): a narrow view, such as one of the
## creator's three figures, needs a smaller ring than the default to keep it whole.
func set_floor_size(side: float) -> void:
	_floor_side = side
	_size_floor()


## The side of the floor ring's square as it is drawn.
func floor_size() -> float:
	return (_floor.mesh as PlaneMesh).size.x


## With `on`, the ring is never bigger than the view shows whole round this model at the zoom the view
## opens with (a small card, a small droid); `set_floor_size` stays the most it can be.
func set_floor_fit(on: bool) -> void:
	_floor_fit = on
	_size_floor()


func _size_floor() -> void:
	var side := _floor_side
	if _floor_fit:
		side = minf(side, ring_room() * RING_ROOM / RING_REACH)
	if not is_equal_approx(side, floor_size()):
		(_floor.mesh as PlaneMesh).size = Vector2(side, side)


## The radius in metres of the biggest circle on the floor round the model that the body framing shows
## whole at zoom 1: held in by the view's sides, and by its bottom edge at the circle's front.
func ring_room() -> float:
	var dist := _body_distance()
	var rises := _body_rises(dist)
	var eye := _centre + Vector3(0.0, rises.y, dist)
	var half := tan(deg_to_rad(FOV * 0.5))
	var side := half * _aspect()
	# The side planes stand on the camera's line: the circle's middle to the plane.
	var across := (eye.z * side - absf(eye.x)) / sqrt(1.0 + side * side)
	# Where the view's bottom edge meets the floor in front of the model.
	var down := deg_to_rad(FOV * 0.5) + atan((rises.y - rises.x) / dist)
	var front := eye.z - eye.y / tan(down)
	return maxf(0.05, minf(across, front))


## "stage" (the inventory's warm key and cool rim) or "neutral" (white, even, colour-true: a key
## from the front, a soft fill from the other side, white ambient).
func set_lighting(mode: String) -> void:
	_lighting_name = "neutral" if mode == "neutral" else "stage"
	if _lighting_name == "neutral":
		_env.ambient_light_color = WHITE_LIGHT
		_env.ambient_light_energy = 0.55
		_key_light.light_color = WHITE_LIGHT
		_key_light.light_energy = 0.8
		_key_light.rotation_degrees = Vector3(-28.0, -28.0, 0.0)
		_rim_light.light_color = WHITE_LIGHT
		_rim_light.light_energy = 0.45
		_rim_light.rotation_degrees = Vector3(-12.0, 38.0, 0.0)
	else:
		_env.ambient_light_color = STAGE_AMBIENT
		_env.ambient_light_energy = 0.75
		_key_light.light_color = STAGE_KEY
		_key_light.light_energy = 1.35
		_key_light.rotation_degrees = Vector3(-32.0, -35.0, 0.0)
		# The cool light comes from the side, low. From behind and above it lit the up-facing
		# hair cards a viewer sees from the front, which showed as blue patches on the hair
		# (portrait pfhc1 the worst).
		_rim_light.light_color = STAGE_RIM
		_rim_light.light_energy = 1.1
		_rim_light.rotation_degrees = Vector3(-5.0, 100.0, 0.0)


func lighting_name() -> String:
	return _lighting_name


## Lets the view take focus and turn by Q/E, the left and right arrows (while it has focus) and
## the right stick, in addition to drag. Off by default, so the inventory's focus order is
## unchanged.
func set_turn_keys(on: bool) -> void:
	_turn_keys = on
	focus_mode = Control.FOCUS_ALL if on else _default_focus
	_update_process()


## Turns the model by `radians` (positive turns it to the viewer's left, as dragging left does).
func turn(radians: float) -> void:
	_yaw += radians
	_frame()


## What the last framing aimed at: {"framing", "zoom", "zoom_min", "zoom_max", "target",
## "distance", "focus"}; `focus` is the box the framing fits, in model space.
func frame_state() -> Dictionary:
	var limits := _zoom_limits()
	return {
		"framing": _framing,
		"zoom": _zoom,
		"zoom_min": limits.x,
		"zoom_max": limits.y,
		"target": _aim,
		"distance": _dist,
		"focus": _focus_box(),
	}


## The head's box in model space (measured from the head model's meshes, else a cube at the
## `headhook`); an empty AABB when the model has no head hook.
func head_bounds() -> AABB:
	return _head_box if _has_head else AABB()


## Shows (or stops showing) the model. Off: the model is freed and the viewport stops rendering.
func set_active(on: bool) -> void:
	if on == _active:
		return
	_active = on
	_vp.render_target_update_mode = SubViewport.UPDATE_ALWAYS if on else SubViewport.UPDATE_DISABLED
	if not on:
		clear()
	elif _env_version != MODERN_FX.version:
		_apply_tier()


func clear() -> void:
	if _model != null:
		_drop_blades()
		_pivot.remove_child(_model)
		_model.queue_free()
		_model = null
	_has_head = false
	_key = ""
	queue_redraw()


## Builds the subject `key` with `builder` (a Callable returning a Node3D, or null) unless it is
## already shown. Returns true when a model is shown.
func set_subject(key: String, builder: Callable) -> bool:
	if not _active:
		return false
	if key == _key and (_model != null or key == "none"):
		return _model != null
	if _model != null:
		_drop_blades()
		_pivot.remove_child(_model)
		_model.queue_free()
		_model = null
	_key = key
	var built = builder.call() if builder.is_valid() else null
	if built is Node3D:
		_model = built
		_pivot.add_child(_model)
		_style_model()
		# Measuring needs global transforms. A screen can build its model before its pane is in
		# the tree (the level-up wizard does): every transform then reads as identity, the head
		# lands at the floor and the framing fell back to the short skinned box, cutting the head
		# off. Fit once the model is in the tree.
		if _model.is_inside_tree():
			_fit()
		else:
			_model.tree_entered.connect(_fit_entered.bind(_model), CONNECT_ONE_SHOT)
		_idle(_model)
	queue_redraw()
	return _model != null


# The measured width of a model with no separate head; a split body's box is not reliable.
var _whole_width := 0.0


# `tree_entered` comes before the model's children enter: fit on the next idle step, and only if
# `model` is still the one shown.
func _fit_entered(model: Node3D) -> void:
	_fit_if_current.call_deferred(model)


func _fit_if_current(model: Node3D) -> void:
	if model == _model and is_instance_valid(model) and model.is_inside_tree():
		_fit()


func _fit() -> void:
	var have := false
	var box := AABB()
	for mi in _model.find_children("*", "MeshInstance3D", true, false):
		var m := mi as MeshInstance3D
		if not m.visible or m.mesh == null:
			continue
		if _is_held(m):
			continue
		var world := _model.global_transform.affine_inverse() * m.global_transform
		var b := world * m.get_aabb()
		box = b if not have else box.merge(b)
		have = true
	if have and box.size.y > 0.2:
		# Skinned meshes report a box without the feet: the model stands on the floor (y = 0).
		_height = clampf(box.end.y, 0.4, 4.0)
		_centre = Vector3(box.get_center().x, _height * 0.5, box.get_center().z)
	else:
		_height = 1.8
		_centre = Vector3(0.0, 0.9, 0.0)
	_measure_head()
	_whole_width = 0.0 if _has_head or not have else maxf(box.size.x, box.size.z) * 1.1
	# A skinned body's box does not end at its head: on most K1CP player bodies it runs well above
	# (25 to 60 per cent), on the large male body it stops at the chin, which cut the head off or
	# put it behind the name. A standing body ends at the top of its head: with a measured head,
	# the framing height is the head's top plus a little air.
	if _has_head:
		var top := _head_box.end.y + HEAD_AIR
		if top > 0.6:
			_height = top
			_centre = Vector3(_centre.x, top * 0.5, _centre.z)
	_frame()


# The head: the meshes of the model on the body's `headhook` (not the body's own neck, see
# ARMOUR_BODIES.head_on), with a mask or goggles on it; a cube at the hook when none can be
# measured (skinned meshes may report no box).
func _measure_head() -> void:
	_has_head = false
	_head_hook = null
	var head := ARMOUR_BODIES.head_on(_model)
	if head != null:
		var have := false
		var box := AABB()
		var meshes: Array = [head] if head is MeshInstance3D else []
		meshes.append_array(head.find_children("*", "MeshInstance3D", true, false))
		for mi in meshes:
			var m := mi as MeshInstance3D
			if not m.visible or m.mesh == null:
				continue
			var b := _model.global_transform.affine_inverse() * mesh_box(m)
			box = b if not have else box.merge(b)
			have = true
		if have and box.size.y > 0.08 and box.size.y < 0.8:
			_head_box = box
			_has_head = true
			_track(head.get_parent() as Node3D)
			return
	var hook := ARMOUR_BODIES.find_ci(_model, "headhook") as Node3D
	if hook != null:
		var at := (_model.global_transform.affine_inverse() * hook.global_transform).origin
		var half := HEAD_FALLBACK * 0.5
		_head_box = AABB(at + Vector3(-half, -0.04, -half), Vector3(HEAD_FALLBACK, HEAD_FALLBACK, HEAD_FALLBACK))
		_has_head = true
		_track(hook)


## The world box of `m` as it is drawn. A skinned mesh is drawn where its skeleton puts it, not
## where its node is: some heads are stored round another origin (pmhc01 lies 10 cm too low, most
## of the pmh* heads at the floor), and only the skin's binds bring them to the neck. At rest every
## bone moves the mesh by the same amount, so the first one that is found will do.
static func mesh_box(m: MeshInstance3D) -> AABB:
	var skeleton := m.get_node_or_null(m.skeleton) as Skeleton3D if m.skin != null else null
	if skeleton != null:
		for i in m.skin.get_bind_count():
			var bone := skeleton.find_bone(m.skin.get_bind_name(i)) if m.skin.get_bind_name(i) != &"" else m.skin.get_bind_bone(i)
			if bone >= 0 and bone < skeleton.get_bone_count():
				return (skeleton.global_transform * skeleton.get_bone_global_rest(bone) * m.skin.get_bind_pose(i)) * m.get_aabb()
	return m.global_transform * m.get_aabb()


# Remembers `node` (the hook the head hangs on) and the head box's offset from it.
func _track(node: Node3D) -> void:
	_head_hook = node
	_head_settled = false
	if node != null:
		_head_offset = _head_box.get_center() - _hook_origin()


# The hook's position in model space.
func _hook_origin() -> Vector3:
	return (_model.global_transform.affine_inverse() * _head_hook.global_transform).origin


# Eases the head box towards where the hook is now (the clip moved it). A jump to each new
# position in steps made the view shake.
func _follow_head(delta: float) -> bool:
	if _head_hook == null or not is_instance_valid(_head_hook) or not _head_hook.is_inside_tree():
		return false
	var want := _hook_origin() + _head_offset
	var centre := _head_box.get_center()
	if want.distance_to(centre) < 0.0001:
		return false
	# The first follow after a new model or framing jumps to the posed head (the box was measured
	# at rest); after that it eases.
	centre = centre.lerp(want, 1.0 - exp(-HEAD_FOLLOW * delta) if _head_settled else 1.0)
	_head_settled = true
	_head_box.position = centre - _head_box.size * 0.5
	return true


# A mesh hung on a hand hook (a held weapon): left out of the framing so a previewed weapon does
# not shift or rescale the model.
func _is_held(m: Node) -> bool:
	var n := m.get_parent()
	while n != null and n != _model:
		var low := String(n.name).to_lower()
		if low == "rhand" or low == "lhand":
			return true
		n = n.get_parent()
	return false


func _focus_box() -> AABB:
	if _framing == "head" and _has_head:
		return _head_box
	return AABB(_centre - Vector3(0.3, _height * 0.5, 0.3), Vector3(0.6, _height, 0.6))


# The camera distance that frames a subject of height `h` and width `w`, with the view `fit`
# times as high as the subject.
func _fit_distance(h: float, w: float, aspect: float, fit := BODY_FIT) -> float:
	var need := maxf(h * fit, w / aspect)
	return need * 0.5 / tan(deg_to_rad(FOV * 0.5))


# Is there text to keep clear of, with enough of the view left between the margins?
func _has_margins() -> bool:
	var covered := _margin_top + _margin_bottom
	return covered > 0.0 and covered < size.y * 0.6


# The camera distance of the body framing at zoom 1.
func _body_distance() -> float:
	var fit := BODY_FIT
	if _has_margins():
		fit = BODY_FIT_BETWEEN * size.y / (size.y - _margin_top - _margin_bottom)
	return _fit_distance(_height, maxf(_height * 0.62, _whole_width), _aspect(), fit)


func _aspect() -> float:
	return maxf(size.x, 1.0) / maxf(size.y, 1.0)


func _head_distance() -> float:
	var span := PORTRAIT_SPAN if _same_view() else _head_box.size.y
	return _fit_distance(span, span * 0.9, _aspect())


func _same_view() -> bool:
	return same_head_view and _head_hook != null


# What the head framing aims at: the middle of the head's box, or the point over the neck joint
# (where the eased box has it).
func _head_aim() -> Vector3:
	if _same_view():
		return _head_box.get_center() - _head_offset + Vector3(0.0, PORTRAIT_RISE, 0.0)
	return _head_box.get_center()


# The wheel's range: the body framing's (0.8 to 1.8 of the fitted view); in the head framing from
# the full-body distance (the smallest zoom, below 1) to a close face view (1.8 of the head fit).
func _zoom_limits() -> Vector2:
	if _framing == "head" and _has_head:
		return Vector2(minf(_head_distance() / maxf(_body_distance(), 0.001), 1.0), ZOOM_MAX)
	return Vector2(BODY_ZOOM_MIN, ZOOM_MAX)


# How far above the body's middle the camera aims (x) and stands (y) in the body framing, `dist` away.
func _body_rises(dist: float) -> Vector2:
	if not _has_margins():
		return Vector2(_height * BODY_AIM, _height * BODY_EYE)
	# The body's middle goes to the middle of the space between the margins.
	var metres_per_pixel := 2.0 * dist * tan(deg_to_rad(FOV * 0.5)) / size.y
	var rise := (_margin_top - _margin_bottom) * 0.5 * metres_per_pixel
	return Vector2(rise, rise + _height * (BODY_EYE - BODY_AIM))


func _frame() -> void:
	if _cam == null or not _cam.is_inside_tree():
		return
	_size_floor()
	var d_body := _body_distance()
	var dist := d_body / _zoom
	var rises := _body_rises(dist)
	var aim := _centre + Vector3(0.0, rises.x, 0.0)
	var from := _centre + Vector3(0.0, rises.y, dist)
	if _framing == "head" and _has_head:
		var limits := _zoom_limits()
		_zoom = clampf(_zoom, limits.x, limits.y)
		var d_head := _head_distance()
		dist = d_head / _zoom
		# The aim slides from the head to the middle of the body as the camera pulls back.
		var t := 1.0
		if d_body > d_head + 0.001:
			t = clampf((log(d_body) - log(dist)) / (log(d_body) - log(d_head)), 0.0, 1.0)
		var middle := _head_aim()
		aim = aim.lerp(middle, t)
		# Part way out the slide alone left the top of the head past the view's top edge (and
		# its fade): the aim rises until the head's top is inside, never above the head's middle.
		# The rise fades out towards the full-body end, whose own fit keeps the feet in view.
		var half := dist * tan(deg_to_rad(FOV * 0.5))
		var keep := maxf(aim.y, minf(_head_box.end.y + HEAD_AIR - half * HEAD_TOP_ROOM, middle.y))
		aim.y = lerpf(aim.y, keep, clampf(t * 3.5, 0.0, 1.0))
		# The model turns about the floor axis, so the aim turns with it: the head stays centred.
		aim = Basis(Vector3.UP, BASE_YAW + _yaw) * aim
		from = aim + Vector3(0.0, 0.0, dist)
	_aim = aim
	_dist = dist
	_cam.look_at_from_position(from, aim)
	_pivot.rotation.y = BASE_YAW + _yaw


# The standing idle: the first clip whose name says it, looped (the models keep their own
# clips; nothing is invented when there is none).
func _idle(root: Node) -> void:
	for p in root.find_children("*", "AnimationPlayer", true, false):
		var player := p as AnimationPlayer
		var pick := ""
		for want in ["pause1", "cpause1", "stand", "pause"]:
			for n in player.get_animation_list():
				if String(n).to_lower().ends_with(want) or (want == "pause" and String(n).to_lower().contains(want)):
					pick = n
					break
			if pick != "":
				break
		if pick != "":
			player.play(CLIP_SHARE.for_looping(player, pick, true))


# The right stick turns the model while the view is on screen (only with set_turn_keys).
func _process(delta: float) -> void:
	if not _active or not is_visible_in_tree():
		return
	if _env_version != MODERN_FX.version:
		_apply_tier()
	if _model != null and _fx_version != MODERN_FX.version:
		_style_model()
	for rec in _blades:
		FX_SABER.update(rec, true, delta, false)
	if _framing == "head" and _has_head and _model != null and _follow_head(delta):
		_frame()
	if not _turn_keys:
		return
	var axis := Input.get_joy_axis(0, JOY_AXIS_RIGHT_X)
	if absf(axis) > STICK_DEADZONE:
		turn(-axis * STICK_RATE * delta)


func _on_input(event: InputEvent) -> void:
	if event is InputEventMouseMotion and (event.button_mask & MOUSE_BUTTON_MASK_LEFT) != 0:
		_yaw -= event.relative.x * 0.011
		_frame()
		accept_event()
	elif _turn_keys and event is InputEventKey and event.pressed and has_focus():
		var dir := 0.0
		if event.keycode == KEY_Q or event.keycode == KEY_LEFT:
			dir = 1.0
		elif event.keycode == KEY_E or event.keycode == KEY_RIGHT:
			dir = -1.0
		if dir != 0.0:
			turn(dir * TURN_STEP)
			accept_event()
	elif event is InputEventMouseButton and event.pressed:
		if event.button_index == MOUSE_BUTTON_WHEEL_UP:
			_zoom = minf(_zoom * 1.07, _zoom_limits().y)
			_frame()
			accept_event()
		elif event.button_index == MOUSE_BUTTON_WHEEL_DOWN:
			_zoom = maxf(_zoom / 1.07, _zoom_limits().x)
			_frame()
			accept_event()


func _draw() -> void:
	# No model (not in the cache, or no content): a stylised silhouette.
	if _model == null and _active:
		var s := minf(size.x, size.y) * 0.5
		UI.draw_glyph(self, "body", Rect2((size - Vector2(s, s)) * 0.5, Vector2(s, s)), Color(UI.STEEL, 0.35), 2.0)
