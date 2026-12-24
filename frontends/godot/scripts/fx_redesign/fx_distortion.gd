# SPDX-License-Identifier: GPL-3.0-or-later
#
# M2 distortion volume of the effects redesign: a mesh
# (sphere, hemisphere, torus, cone, cylinder, or any mesh such as a ribbon) that bends the screen
# behind it, with a thin fresnel edge in a palette colour. Screen-texture refraction needs tier 3
# (tier 4 for a `large` one) and one of the cast's two distortion slots (8.3: 2 distortion meshes
# per cast); otherwise it is the edge-only variant (additive fresnel rim, no screen read), and the
# refusal is counted by the kit (`distortion_fallback`). Tier 1 is always edge-only.
#
# API:
#   var d := DISTORT.make(look, "sphere", {radius = 0.25})           a part, added to `look`
#       shapes: "sphere" {radius}, "hemisphere" {radius} (dome toward +y), "torus" {radius,
#       inner (minor radius)}, "cone" {top_radius, bottom_radius, height} (axis +y),
#       "cylinder" {radius, height}, "mesh" {mesh} (a ribbon: set uv_edge = 1)
#       common opts: large (bool), strength (0.03), edge (Color, default force_core),
#       edge_alpha (0.5), edge_width (0.025), body_glow (0.06), life (s, 0 = until freed),
#       tau (s, exp fade over the life's end; 0 = no auto fade)
#   d.set_fade(x)            0..1 overall (drive it from the look's curve)
#   d.set_param("lead", 1.0) any uniform of fx_distortion.gdshaderinc (lead, lead_axis, top_only,
#                            clip_low, clip_high, uv_edge, tint_amount, strength, edge_alpha ...)
#   d.screen                 true when it reads the screen (refraction), false edge-only
#   d.done()                 ends it on the next tick
#   DISTORT.screen_pulse(look, at, radius_m, strength, life_s)   tier 4 large screen pulse (a
#       camera-facing ring), or null when not allowed (tier, the cast's one screen effect, or not
#       the player's cast and farther than 4 m from the camera: 1.4 rule 5)
# A part's tick(dt) returns false after its life; parts follow nothing by themselves: set
# global_position / basis from the look.
extends MeshInstance3D

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const SCREEN_SHADER := preload("res://scripts/fx_redesign/shaders/fx_distortion.gdshader")
const EDGE_SHADER := preload("res://scripts/fx_redesign/shaders/fx_distortion_edge.gdshader")
const PULSE_SHADER := preload("res://scripts/fx_redesign/shaders/fx_screen_pulse.gdshader")
const PATH := "res://scripts/fx_redesign/fx_distortion.gd"

var screen := false
var life := 0.0
var tau := 0.0
var age := 0.0
var held := false
var _mat: ShaderMaterial
var _fade := 1.0
var _over := false
var _pulse := false
var _kit: Node = null
var _look: Node = null


static func make(look: Node, shape: String, opts := {}) -> MeshInstance3D:
	var d = load(PATH).new()
	d.mesh = _shape(shape, opts)
	var kit: Node = look.get("kit") if look != null else null
	var large := bool(opts.get("large", false))
	var want_screen := MODERN_FX.tier >= (MODERN_FX.ULTRA if large else MODERN_FX.FULL)
	if want_screen and kit != null and kit.has_method("grant_distortion"):
		want_screen = bool(kit.grant_distortion(look))
	elif want_screen and kit == null:
		want_screen = false
	d.screen = want_screen
	d._kit = kit
	d._look = look
	d._mat = ShaderMaterial.new()
	d._mat.shader = SCREEN_SHADER if want_screen else EDGE_SHADER
	d.material_override = d._mat
	d.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	d.top_level = true
	d._mat.set_shader_parameter("strength", float(opts.get("strength", 0.03)))
	d._mat.set_shader_parameter("edge_color", opts.get("edge", PALETTE.FORCE_CORE))
	d._mat.set_shader_parameter("edge_alpha", float(opts.get("edge_alpha", 0.5)))
	d._mat.set_shader_parameter("edge_width", float(opts.get("edge_width", 0.025)))
	d._mat.set_shader_parameter("body_glow", float(opts.get("body_glow", 0.06)))
	d._mat.set_shader_parameter("tint", PALETTE.FORCE_DEEP)
	d.life = float(opts.get("life", 0.0))
	d.tau = float(opts.get("tau", 0.0))
	if look != null:
		look.add_part(d)
	return d


## A tier 4 screen pulse at `at` (camera-facing ring growing to `radius_m`), or null.
static func screen_pulse(look: Node, at: Vector3, radius_m: float, strength: float, life_s: float) -> MeshInstance3D:
	var kit: Node = look.get("kit") if look != null else null
	if MODERN_FX.tier < MODERN_FX.ULTRA or kit == null or not bool(kit.grant_screen_effect(look, at)):
		return null
	var d = load(PATH).new()
	var quad := QuadMesh.new()
	quad.size = Vector2(2.0, 2.0)
	d.mesh = quad
	d.screen = true
	d._pulse = true
	d._mat = ShaderMaterial.new()
	d._mat.shader = PULSE_SHADER
	d._mat.set_shader_parameter("strength", strength)
	d.material_override = d._mat
	d.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	d.top_level = true
	d.scale = Vector3(radius_m, radius_m, 1.0)
	d.life = maxf(life_s, 0.01)
	look.add_part(d)
	d.global_position = at
	return d


static func _shape(shape: String, opts: Dictionary) -> Mesh:
	match shape:
		"sphere", "hemisphere":
			var s := SphereMesh.new()
			var r := float(opts.get("radius", 0.5))
			s.radius = r
			s.height = r * 2.0 if shape == "sphere" else r
			s.is_hemisphere = shape == "hemisphere"
			s.radial_segments = 32
			s.rings = 16
			return s
		"torus":
			var t := TorusMesh.new()
			var r := float(opts.get("radius", 1.0))
			var inner := float(opts.get("inner", 0.12))
			t.inner_radius = maxf(r - inner, 0.001)
			t.outer_radius = r + inner
			t.rings = 48
			t.ring_segments = 12
			return t
		"cone", "cylinder":
			var c := CylinderMesh.new()
			c.top_radius = float(opts.get("top_radius", opts.get("radius", 0.5)))
			c.bottom_radius = float(opts.get("bottom_radius", opts.get("radius", 0.5)))
			c.height = float(opts.get("height", 1.0))
			c.cap_top = false
			c.cap_bottom = false
			c.radial_segments = 32
			c.rings = 4
			return c
		"mesh":
			return opts.get("mesh")
	push_warning("fx_distortion: unknown shape %s (a sphere stands in)" % shape)
	return SphereMesh.new()


func set_fade(x: float) -> void:
	_fade = clampf(x, 0.0, 1.0)
	_apply_fade()


func set_param(name: String, value: Variant) -> void:
	if _mat != null:
		_mat.set_shader_parameter(name, value)


func set_held(h: bool) -> void:
	held = h


func done() -> void:
	_over = true


## Hands its distortion slot back now (a fading part): it draws edge-only from here on.
func give_back() -> void:
	if screen and not _pulse:
		if _kit != null and is_instance_valid(_kit) and _kit.has_method("return_distortion"):
			_kit.return_distortion(_look)
		screen = false
		_mat.shader = EDGE_SHADER


func tick(dt: float) -> bool:
	if held:
		dt = 0.0
	age += dt
	if _pulse:
		_mat.set_shader_parameter("progress", clampf(age / life, 0.0, 1.0))
		return age < life and not _over
	if life > 0.0 and age >= life:
		return false
	_apply_fade()
	return not _over


func _apply_fade() -> void:
	if _mat == null:
		return
	var k := _fade
	if tau > 0.0 and life > 0.0:
		k *= exp(-maxf(age - (life - tau * 3.0), 0.0) / tau)
	_mat.set_shader_parameter("fade", k)


func _exit_tree() -> void:
	if screen and not _pulse and _kit != null and is_instance_valid(_kit) and _kit.has_method("return_distortion"):
		_kit.return_distortion(_look)
		screen = false
