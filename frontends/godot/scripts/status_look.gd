# SPDX-License-Identifier: GPL-3.0-or-later
#
# One status look on one creature (ADR-0026 amendment 29; scripts/status_looks.gd owns it): a shell
# of the body's own meshes in the look's colour (body shell v2: shaders/status_body_v2.gdshader), with
# particles and extras by tier, and for a `refract` style a screen-warp pass
# (shaders/status_refract_v2.gdshader). The style is a row of status_looks.gd STYLES, so a new
# condition is a new row, not new code. (The first shell was removed with the pre-redesign looks.)
#
# Each visible mesh of the body gets a twin beside it (same mesh, skin and skeleton, so a skinned body
# moves it; scripts/body_twins.gd, shared with the Force aura), as scripts/prog_fx.gd does; the originals are not touched, so the hover halo's overlay
# and every other look on them stay as they were. When the body is rebuilt (an armour or disguise
# swap frees the old meshes) the twins are made again on the new ones.
extends Node3D

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const TWINS := preload("res://scripts/body_twins.gd")

## The shader's patterns (shaders/status_body.gdshader `mode`).
const BEAM_FX := preload("res://scripts/beam_fx.gd")
## The head hook sits about here below the top of the head (metres); the mask fades in round it.
const HALO_BELOW := 0.04       # the motes ring sits this far below the head hook
const REBUILD_CHECK := 0.5     # seconds between checks that the body's meshes are the same

var look := ""
var style: Dictionary = {}
var material: ShaderMaterial
var refract_material: ShaderMaterial   # the screen-warp next pass (tier 2 and up, `refract` styles), or null
var _top_rel := 0.0                    # fallback head height: the meshes' world top above the body origin, metres
var _hook_cache := {}
var head_y := 0.0                      # the head's height in WORLD metres (updated every frame)
var _body: Node3D
var _twins: Array = []          # [original MeshInstance3D, twin MeshInstance3D]
var _motes: GPUParticles3D
var _t := 0.0
var _flare := 0.0
var _check := 0.0
var _held := false
var rebuilds := 0

# ---- body shell v2 (MODERN_FX.redesign()) ----
# Style keys it reads on top of the first shell's: anchor ("whole" "head" "head_shoulders" "head_chest"
# "chest" "chest_down" "legs"), flow ("up": the shell appears from the feet, "down": from the top),
# idle (level while it idles), breath, pulse_to, rim, rim_pow, heart (Color, alpha = how much),
# grow, in_s / out_s (dissolve in and out), tick (a damage tick pulses it), end_flare, band_h and
# tighten (mode band), turns, band_period, cell, motes_at ("head" "chest" "feet" "body" "throat"),
# extras (frost, puddle, shatter, hand_sparks, hand_dust, orbit3, spiral, strands). Tier scaling:
# tier 1 the shell only, tier 2 half the particles, tier 3 all, tier 4 half as many again; at most
# MAX_PARTICLES per look (the brief's 8.3), a refusal is counted in `refused`.
const BODY_V2 := preload("res://shaders/status_body_v2.gdshader")
const REFRACT_V2 := preload("res://shaders/status_refract_v2.gdshader")
const RINGS := preload("res://scripts/fx_redesign/fx_rings.gd")
const DUST := preload("res://scripts/fx_redesign/fx_dust.gd")
const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const MODES_V2 := {"veins": 0, "facets": 1, "rings": 2, "ripple": 3, "band": 4, "tendrils": 5, "static": 6, "streaks": 7,
	"frost": 1, "crackle": 2, "spiral": 4}
const MAX_PARTICLES := 40
const FLARE_FALL_V2 := 4.0     # a tick pulse lasts 0.25 s
const STRAND_COUNT := 6

var refused := 0                       # particles the cap refused
var phase := "in"                      # v2: "in" (dissolving in), "idle", "out" (dissolving out)
var _dissolve := 0.0
var _dir := 1.0
var _in_s := 0.3
var _out_s := 0.4
var _linger := 0.0                     # seconds the node stays for particles after the dissolve out
var _particles := 0
var _feet_y := 0.0
var _body_h := 1.8
var _chest_y := 1.2
var _extras: Array = []                # {kind, node, ...}
var _tighten := 0.0


## Draws `look` with `new_style` on `body`. Returns how many meshes got a twin (0 when the body has
## nothing to draw).
func attach(body: Node3D, new_look: String, new_style: Dictionary) -> int:
	_body = body
	look = new_look
	style = new_style
	name = "Status_" + look
	return _attach_v2()


func twin_count() -> int:
	return _twins.size()


func has_motes() -> bool:
	return _motes != null


## A brief brightening: the condition bit (a poison tick).
func flare() -> void:
	_flare = 1.0


func set_held(held: bool) -> void:
	_held = held
	if _motes != null:
		_motes.speed_scale = 0.0 if held else 1.0
	for ex in _extras:
		var n: Variant = ex.get("node")
		if is_instance_valid(n) and n is GPUParticles3D:
			(n as GPUParticles3D).speed_scale = 0.0 if held else 1.0


## One frame. False when the body is gone (the look then ends).
func advance(delta: float) -> bool:
	if _body == null or not is_instance_valid(_body) or not _body.is_inside_tree():
		return false
	if _held:
		delta = 0.0
	return _advance_v2(delta)


func _make_twins() -> void:
	var top := TWINS.make(_body, material, "StatusTwin", "status_twin", _twins)
	if top > -INF:
		_top_rel = top - _body.global_position.y
	_update_height()


## The head height in world metres: the body's head hook, else the top of its meshes. Sets what
## depends on it (all in world space, every frame: bodies move and animate): the head focus mask and
## where the dark veins start.
func _update_height() -> void:
	if _body == null or not is_instance_valid(_body) or not _body.is_inside_tree():
		return
	var found := false
	for wanted in BEAM_FX.HOOKS[BEAM_FX.BODY_HEAD]:
		var h: Node3D = BEAM_FX.hook(_body, wanted, _hook_cache)
		if h != null and h.is_inside_tree():
			head_y = h.global_position.y
			found = true
			break
	if not found:
		head_y = _body.global_position.y + (_top_rel - 0.12 if _top_rel > 0.0 else BEAM_FX.HEIGHTS[BEAM_FX.BODY_HEAD].y)
	_update_anchors()


func _build_motes() -> void:
	var amount := _mote_amount()
	if amount <= 0:
		return
	var colour: Color = style.get("mote_color", style.get("colour", Color(0.45, 1.0, 0.25)))
	_motes = GPUParticles3D.new()
	_motes.name = "Motes"
	_motes.amount = maxi(amount, 1)
	_motes.lifetime = float(style.get("mote_life", 2.2))
	_motes.randomness = 0.5
	_motes.explosiveness = float(style.get("mote_bursts", 0.0))
	_motes.local_coords = false
	_motes.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	_motes.visibility_aabb = AABB(Vector3(-1.5, -1.0, -1.5), Vector3(3.0, 3.5, 3.0))
	var m := ParticleProcessMaterial.new()
	var ring := float(style.get("mote_ring", 0.0))
	if ring > 0.0:
		# A ring round the body (or the head): the motes circle it.
		m.emission_shape = ParticleProcessMaterial.EMISSION_SHAPE_RING
		m.emission_ring_axis = Vector3.UP
		m.emission_ring_radius = ring
		m.emission_ring_inner_radius = ring * 0.85
		m.emission_ring_height = 0.05
	else:
		m.emission_shape = ParticleProcessMaterial.EMISSION_SHAPE_BOX
		var box: Vector3 = style.get("mote_box", Vector3(0.2, 0.35, 0.2))
		m.emission_box_extents = box
	m.direction = Vector3.DOWN if bool(style.get("mote_down", false)) else Vector3.UP
	m.spread = float(style.get("mote_spread", 12.0))
	m.initial_velocity_min = float(style.get("mote_rise", 0.22)) * 0.6
	m.initial_velocity_max = float(style.get("mote_rise", 0.22))
	m.gravity = Vector3(0.0, float(style.get("mote_gravity", 0.0)), 0.0)
	var orbit := float(style.get("mote_orbit", 0.0))
	if orbit != 0.0:
		# Godot's 3D tangential pull is about the gravity's axis: it needs a gravity to have one.
		if absf(m.gravity.y) < 0.01:
			m.gravity = Vector3(0.0, -0.01, 0.0)
		m.tangential_accel_min = orbit
		m.tangential_accel_max = orbit
		m.radial_accel_min = -absf(orbit) * 0.5
		m.radial_accel_max = -absf(orbit) * 0.5
	m.damping_min = 0.05
	m.damping_max = 0.15
	m.scale_min = 0.6
	m.scale_max = 1.0
	var fade := Gradient.new()
	fade.set_color(0, Color(colour.r, colour.g, colour.b, 0.0))
	fade.set_color(1, Color(colour.r, colour.g, colour.b, 0.0))
	fade.add_point(0.2, Color(colour.r, colour.g, colour.b, 0.75))
	fade.add_point(0.7, Color(colour.r * 0.8, colour.g * 0.8, colour.b * 0.8, 0.35))
	var ramp := GradientTexture1D.new()
	ramp.gradient = fade
	m.color_ramp = ramp
	_motes.process_material = m
	var quad := QuadMesh.new()
	var size := float(style.get("mote_size", 0.06))
	quad.size = Vector2(size, size)
	var dot := StandardMaterial3D.new()
	dot.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	dot.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	dot.blend_mode = BaseMaterial3D.BLEND_MODE_ADD
	dot.billboard_mode = BaseMaterial3D.BILLBOARD_PARTICLES
	dot.vertex_color_use_as_albedo = true
	dot.disable_fog = true
	var soft := GradientTexture2D.new()
	soft.fill = GradientTexture2D.FILL_RADIAL
	soft.fill_from = Vector2(0.5, 0.5)
	soft.fill_to = Vector2(1.0, 0.5)
	var g := Gradient.new()
	g.set_color(0, Color(1, 1, 1, 1))
	g.set_color(1, Color(1, 1, 1, 0))
	soft.gradient = g
	soft.width = 32
	soft.height = 32
	dot.albedo_texture = soft
	quad.material = dot
	_motes.draw_pass_1 = quad
	add_child(_motes)
	_motes.emitting = true


func _free_twins() -> void:
	TWINS.free_all(_twins)


func _exit_tree() -> void:
	_free_twins()


# ---------------------------------------------------------------- body shell v2

## Starts the dissolve out. True: the node stays for it (the caller keeps ticking it until `advance`
## says false).
func begin_end() -> bool:
	if phase == "out":
		return true
	phase = "out"
	_linger = _out_s
	if bool(style.get("end_flare", false)):
		_flare = 1.0
	if _motes != null:
		_motes.emitting = false
	if "shatter" in style.get("extras", []):
		_shatter()
	for ex in _extras:
		var n: Variant = ex.get("node")
		if is_instance_valid(n) and n is GPUParticles3D and str(ex.kind) != "shatter":
			(n as GPUParticles3D).emitting = false
	return true


func _attach_v2() -> int:
	material = ShaderMaterial.new()
	material.shader = BODY_V2
	var colour: Color = style.get("colour", PALETTE.FORCE_CORE)
	material.set_shader_parameter("tint", colour)
	material.set_shader_parameter("heart", style.get("heart", Color(1.0, 1.0, 1.0, 0.0)))
	material.set_shader_parameter("edge_tint", style.get("edge_colour", Color(0.0, 0.0, 0.0, 0.0)))
	material.set_shader_parameter("dark_colour", style.get("dark_colour", Color(0.02, 0.04, 0.01)))
	material.set_shader_parameter("mode", int(MODES_V2.get(str(style.get("pattern", "veins")), 0)))
	for row in [["grow", "grow", 0.012], ["rim_gain", "rim", 0.75], ["rim_pow", "rim_pow", 2.2], ["idle", "idle", 0.35],
			["breath", "breath", 0.3], ["pulse_hz", "pulse_hz", 0.3], ["pulse_to", "pulse_to", 0.7],
			["strength", "strength", 1.0], ["veins", "veins", 1.0], ["creep", "creep", 0.12], ["fill", "fill", 0.0],
			["jumps", "jumps", 8.0], ["dark", "dark", 0.0], ["band_h", "band_h", 0.1], ["turns", "turns", 0.5],
			["band_period", "band_period", 3.0], ["cell", "cell", 7.0]]:
		material.set_shader_parameter(str(row[0]), float(style.get(str(row[1]), row[2])))
	_dir = 1.0 if str(style.get("flow", "down")) == "up" else -1.0
	_in_s = float(style.get("in_s", 0.3))
	_out_s = float(style.get("out_s", 0.4))
	material.set_shader_parameter("dissolve_dir", _dir)
	material.set_shader_parameter("dissolve", 0.0)
	if float(style.get("refract", 0.0)) > 0.0 and MODERN_FX.at_least(MODERN_FX.FULL):
		refract_material = ShaderMaterial.new()
		refract_material.shader = REFRACT_V2
		refract_material.set_shader_parameter("tint", colour)
		refract_material.set_shader_parameter("refract_strength", float(style.get("refract", 0.02)))
		refract_material.set_shader_parameter("grow", float(style.get("grow", 0.012)))
		if str(style.get("pattern", "")) == "band":
			refract_material.set_shader_parameter("band_h", float(style.get("band_h", 0.1)))
		refract_material.set_shader_parameter("presence", 0.0)
		material.next_pass = refract_material
	_make_twins()
	if MODERN_FX.at_least(MODERN_FX.FAST) and int(style.get("motes", 0)) > 0:
		_build_motes()
	_build_extras()
	return _twins.size()


func _update_anchors() -> void:
	_feet_y = _body.global_position.y
	_body_h = maxf(head_y - _feet_y + 0.14, 0.4)
	var s := _body_h / 1.8
	_chest_y = head_y - 0.25 * _body_h
	var lo := -1000.0
	var hi := 1000.0
	var soft := 0.15 * s
	match str(style.get("anchor", "whole")):
		"head":
			lo = head_y - 0.14 * s
			soft = 0.24 * s
		"head_shoulders":
			lo = head_y - 0.42 * s
			soft = 0.22 * s
		"head_chest":
			lo = _chest_y - 0.25 * s
			soft = 0.25 * s
		"chest_down":
			hi = _chest_y + 0.2 * s
			soft = 0.3 * s
		"legs":
			hi = _feet_y + 0.5 * _body_h
			soft = 0.2 * s
	for m in [material, refract_material]:
		if m == null:
			continue
		m.set_shader_parameter("mask_lo", lo)
		m.set_shader_parameter("mask_hi", hi)
		m.set_shader_parameter("mask_soft", soft)
		m.set_shader_parameter("band_y", _chest_y)
	material.set_shader_parameter("body_y0", _feet_y)
	material.set_shader_parameter("body_h", _body_h)
	if bool(style.get("dark_chest", false)):
		material.set_shader_parameter("dark_y", head_y - 0.45 * s)


func _advance_v2(delta: float) -> bool:
	_t += delta
	_flare = maxf(_flare - delta * FLARE_FALL_V2, 0.0)
	if phase == "in":
		_dissolve = minf(_dissolve + delta / maxf(_in_s, 0.05), 1.0)
		if _dissolve >= 1.0:
			phase = "idle"
	elif phase == "out":
		_dissolve = maxf(_dissolve - delta / maxf(_out_s, 0.05), 0.0)
		_linger -= delta
		if _dissolve <= 0.0 and _linger <= 0.0:
			return false
	material.set_shader_parameter("t", _t)
	material.set_shader_parameter("flare", _flare)
	material.set_shader_parameter("dissolve", _dissolve)
	if str(style.get("pattern", "")) == "band":
		var bh := maxf(float(style.get("band_h", 0.1)) - float(style.get("tighten", 0.05)) * _flare, 0.02)
		material.set_shader_parameter("band_h", bh)
		if refract_material != null:
			refract_material.set_shader_parameter("band_h", bh)
	if refract_material != null:
		refract_material.set_shader_parameter("t", _t)
		refract_material.set_shader_parameter("presence", smoothstep(0.0, 1.0, _dissolve))
	_check -= delta
	_update_height()
	var flags := TWINS.sync(_twins)
	var stale := (flags & TWINS.STALE) != 0
	var shown := (flags & TWINS.SHOWN) != 0
	if stale or (_check <= 0.0 and _twins.is_empty()):
		_free_twins()
		_make_twins()
		rebuilds += 1
	if _check <= 0.0:
		_check = REBUILD_CHECK
	if _motes != null:
		_motes.global_position = Vector3(_body.global_position.x, _mote_base_y(), _body.global_position.z)
		_motes.visible = shown
	_update_extras(delta, shown)
	return true


## Where the motes start, world metres: by `motes_at` (the creature's own height), else `mote_base`
## above the feet as the first shell does.
func _mote_base_y() -> float:
	match str(style.get("motes_at", "")):
		"head":
			return head_y - HALO_BELOW
		"throat":
			return head_y - 0.12 * _body_h
		"chest":
			return _chest_y
		"body":
			return _feet_y + 0.5 * _body_h
		"feet":
			return _feet_y + 0.05
	var base := _body.global_position.y + float(style.get("mote_base", 0.55))
	if str(style.get("focus", "")) == "head" or bool(style.get("mote_head", false)):
		base = head_y - HALO_BELOW
	return base


## The particles this tier gives a look (tier 1 none; 2 half; 3 all; 4 half as many again; `scale`
## false: the same at every modern tier above 1), within MAX_PARTICLES for the look; the refused
## are counted.
func _grant(n: int, scale := true) -> int:
	if MODERN_FX.tier < MODERN_FX.FAST or n <= 0:
		return 0
	var want := n
	if scale:
		if MODERN_FX.tier == MODERN_FX.FAST:
			want = ceili(float(n) * 0.5)
		elif MODERN_FX.tier >= MODERN_FX.ULTRA:
			want = int(float(n) * 1.5)
	var give := clampi(want, 0, maxi(MAX_PARTICLES - _particles, 0))
	if give < want:
		refused += want - give
	_particles += give
	return give


func _mote_amount() -> int:
	return _grant(int(style.get("motes", 0)))


func _hand_pos(left: bool) -> Vector3:
	var key: int = BEAM_FX.BODY_LEFT_HAND if left else BEAM_FX.BODY_RIGHT_HAND
	for wanted in BEAM_FX.HOOKS[key]:
		var h: Node3D = BEAM_FX.hook(_body, wanted, _hook_cache)
		if h != null and h.is_inside_tree():
			return h.global_position
	var side := _body.global_basis.x * (-0.25 if left else 0.25)
	return _body.global_position + side + Vector3(0.0, _feet_y - _body.global_position.y + 0.5 * _body_h, 0.0)


func _soft_dot(colour: Color, additive: bool) -> StandardMaterial3D:
	var dot := StandardMaterial3D.new()
	dot.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	dot.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	dot.blend_mode = BaseMaterial3D.BLEND_MODE_ADD if additive else BaseMaterial3D.BLEND_MODE_MIX
	dot.billboard_mode = BaseMaterial3D.BILLBOARD_PARTICLES
	dot.vertex_color_use_as_albedo = true
	dot.disable_fog = true
	dot.albedo_texture = DUST.soft_texture()
	dot.albedo_color = Color(1.0, 1.0, 1.0, 1.0)
	return dot


## A small one-style GPU emitter (the extras' sparks, dust and shards). `o`: box (half extents),
## dir, spread, vmin, vmax, gravity (y), damping, size, colour, add (bool), burst 0..1, one_shot.
func _emitter(amount: int, life: float, o: Dictionary) -> GPUParticles3D:
	var p := GPUParticles3D.new()
	p.amount = amount
	p.lifetime = life
	p.one_shot = bool(o.get("one_shot", false))
	p.explosiveness = float(o.get("burst", 0.0))
	p.randomness = 0.5
	p.local_coords = false
	p.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	p.visibility_aabb = AABB(Vector3(-2.0, -2.0, -2.0), Vector3(4.0, 5.0, 4.0))
	var colour: Color = o.get("colour", Color.WHITE)
	var m := ParticleProcessMaterial.new()
	m.emission_shape = ParticleProcessMaterial.EMISSION_SHAPE_BOX
	m.emission_box_extents = o.get("box", Vector3(0.05, 0.05, 0.05))
	m.direction = o.get("dir", Vector3.UP)
	m.spread = float(o.get("spread", 30.0))
	m.initial_velocity_min = float(o.get("vmin", 0.1))
	m.initial_velocity_max = float(o.get("vmax", 0.4))
	m.gravity = Vector3(0.0, float(o.get("gravity", 0.0)), 0.0)
	m.damping_min = float(o.get("damping", 0.0))
	m.damping_max = float(o.get("damping", 0.0)) * 1.5
	var fade := Gradient.new()
	fade.set_color(0, Color(colour.r, colour.g, colour.b, 0.0))
	fade.set_color(1, Color(colour.r, colour.g, colour.b, 0.0))
	fade.add_point(0.15, Color(colour.r, colour.g, colour.b, colour.a))
	fade.add_point(0.65, Color(colour.r, colour.g, colour.b, colour.a * 0.5))
	var ramp := GradientTexture1D.new()
	ramp.gradient = fade
	m.color_ramp = ramp
	p.process_material = m
	var quad := QuadMesh.new()
	var size := float(o.get("size", 0.04))
	quad.size = Vector2(size, size)
	quad.material = _soft_dot(colour, bool(o.get("add", true)))
	p.draw_pass_1 = quad
	add_child(p)
	p.emitting = true
	return p


func _build_extras() -> void:
	var colour: Color = style.get("colour", PALETTE.FORCE_CORE)
	for kind in style.get("extras", []):
		var k := str(kind)
		match k:
			"frost", "puddle":
				if MODERN_FX.at_least(MODERN_FX.FAST):
					var d := Decal.new()
					d.size = Vector3(1.2 if k == "frost" else 0.9, 0.35, 1.2 if k == "frost" else 0.9)
					d.texture_albedo = RINGS.decal_texture("frost" if k == "frost" else "ink")
					d.modulate = Color(colour.r, colour.g, colour.b, 0.0)
					add_child(d)
					_extras.append({"kind": k, "node": d, "alpha": 0.4 if k == "frost" else 0.5})
			"hand_sparks":
				var n := _grant(6)
				if n > 0:
					for left in [false, true]:
						var p := _emitter(maxi(int(n * 0.5), 1), 0.3, {"box": Vector3(0.03, 0.03, 0.03), "dir": Vector3.UP, "spread": 180.0,
							"vmin": 0.6, "vmax": 1.6, "gravity": -4.0, "burst": 0.6, "size": 0.025, "colour": PALETTE.STUN_WHITE, "add": true})
						_extras.append({"kind": k, "node": p, "left": left})
			"hand_dust":
				var n2 := _grant(6)
				if n2 > 0:
					for left2 in [false, true]:
						var p2 := _emitter(maxi(int(n2 * 0.5), 1), 1.4, {"box": Vector3(0.05, 0.02, 0.05), "dir": Vector3.DOWN, "spread": 25.0,
							"vmin": 0.05, "vmax": 0.2, "gravity": -0.8, "damping": 0.6, "size": 0.07, "colour": Color(0.5, 0.52, 0.57, 0.5),
							"add": false})
						_extras.append({"kind": k, "node": p2, "left": left2})
			"orbit3":
				for i in 3:
					var q := MeshInstance3D.new()
					var quad := QuadMesh.new()
					quad.size = Vector2(0.075, 0.075)
					var mat := StandardMaterial3D.new()
					mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
					mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
					mat.blend_mode = BaseMaterial3D.BLEND_MODE_ADD
					mat.billboard_mode = BaseMaterial3D.BILLBOARD_ENABLED
					mat.albedo_texture = DUST.soft_texture()
					mat.albedo_color = Color(colour.r, colour.g, colour.b, 0.0)
					mat.disable_fog = true
					quad.material = mat
					q.mesh = quad
					q.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
					add_child(q)
					_extras.append({"kind": k, "node": q, "i": i, "mat": mat})
			"spiral":
				if MODERN_FX.at_least(MODERN_FX.FAST):
					var s := MeshInstance3D.new()
					s.mesh = _spiral_mesh()
					var smat := StandardMaterial3D.new()
					smat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
					smat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
					smat.blend_mode = BaseMaterial3D.BLEND_MODE_ADD
					smat.cull_mode = BaseMaterial3D.CULL_DISABLED
					smat.albedo_color = Color(colour.r, colour.g, colour.b, 0.0)
					smat.disable_fog = true
					s.material_override = smat
					s.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
					add_child(s)
					_extras.append({"kind": k, "node": s, "mat": smat})
			"strands":
				if MODERN_FX.at_least(MODERN_FX.FAST):
					var mesh := _strand_mesh(colour)
					var smat2 := StandardMaterial3D.new()
					smat2.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
					smat2.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
					smat2.cull_mode = BaseMaterial3D.CULL_DISABLED
					smat2.vertex_color_use_as_albedo = true
					smat2.albedo_color = Color(1.0, 1.0, 1.0, 1.0)
					smat2.disable_fog = true
					for i2 in STRAND_COUNT:
						var st := MeshInstance3D.new()
						st.mesh = mesh
						st.material_override = smat2
						st.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
						add_child(st)
						_extras.append({"kind": k, "node": st, "i": i2, "mat": smat2})
			"shatter":
				_extras.append({"kind": k, "node": null})


## The shards of a stasis look breaking (tier 2 and up: 30, half at tier 2); tier 1 just fades.
func _shatter() -> void:
	var n := _grant(30, false)
	if MODERN_FX.tier == MODERN_FX.FAST:
		n = ceili(float(n) * 0.5)
	if n <= 0:
		return
	var s := _body_h / 1.8
	var p := _emitter(n, 0.5, {"box": Vector3(0.25 * s, 0.45 * _body_h, 0.25 * s), "dir": Vector3.UP, "spread": 180.0, "vmin": 0.1,
		"vmax": 0.7, "gravity": -9.8, "burst": 1.0, "one_shot": true, "size": 0.035, "colour": PALETTE.STASIS_ICE, "add": true})
	p.global_position = Vector3(_body.global_position.x, _feet_y + 0.5 * _body_h, _body.global_position.z)
	_linger = maxf(_linger, 0.55)
	_extras.append({"kind": "shatter", "node": p})


func _update_extras(delta: float, shown: bool) -> void:
	var presence := smoothstep(0.0, 1.0, _dissolve)
	var base := _body.global_position
	for ex in _extras:
		var node: Variant = ex.get("node")
		if not (is_instance_valid(node) and node is Node3D):
			continue
		var kind := str(ex.kind)
		match kind:
			"frost", "puddle":
				var d := node as Decal
				d.global_position = Vector3(base.x, _feet_y + 0.1, base.z)
				var c: Color = style.get("colour", PALETTE.STASIS_ICE)
				d.modulate = Color(c.r, c.g, c.b, float(ex.alpha) * presence)
				d.visible = shown
			"hand_sparks", "hand_dust":
				(node as GPUParticles3D).global_position = _hand_pos(bool(ex.left))
				(node as GPUParticles3D).visible = shown
			"orbit3":
				var a := _t * 1.6 * TAU + float(ex.i) * TAU / 3.0
				var tilt := 0.35 * sin(_t * TAU * 0.7)
				var local := Basis(Vector3.RIGHT, tilt) * Vector3(cos(a) * 0.28, 0.0, sin(a) * 0.28)
				(node as Node3D).global_position = Vector3(base.x, head_y + 0.1, base.z) + local
				var c2: Color = style.get("colour", Color.WHITE)
				(ex.mat as StandardMaterial3D).albedo_color = Color(c2.r, c2.g, c2.b, 0.9 * presence)
				(node as Node3D).visible = shown
			"spiral":
				var c3: Color = style.get("colour", Color.WHITE)
				(ex.mat as StandardMaterial3D).albedo_color = Color(c3.r, c3.g, c3.b, 0.3 * presence)
				(node as Node3D).global_position = Vector3(base.x, head_y + 0.12, base.z)
				(node as Node3D).rotation.y = _t * TAU * 0.8
				(node as Node3D).visible = shown
			"strands":
				var ang := TAU * float(ex.i) / float(STRAND_COUNT) + 0.4
				var st := node as Node3D
				st.global_position = Vector3(base.x + cos(ang) * 0.22, _feet_y, base.z + sin(ang) * 0.22)
				st.scale = Vector3(1.0, maxf(0.55 * 0.5 * _body_h * presence, 0.01), 1.0)
				st.rotation = Vector3(sin(_t * TAU * 0.3 + float(ex.i)) * 0.12, ang, cos(_t * TAU * 0.3 + float(ex.i) * 1.7) * 0.12)
				st.visible = shown and presence > 0.01


## A tapering spiral ribbon 0.25 m tall (two turns), for the confused look's swirl.
func _spiral_mesh() -> ArrayMesh:
	var st := SurfaceTool.new()
	st.begin(Mesh.PRIMITIVE_TRIANGLE_STRIP)
	var steps := 36
	for i in steps + 1:
		var f := float(i) / float(steps)
		var ang := f * TAU * 2.0
		var r := lerpf(0.05, 0.11, f)
		var y := f * 0.25
		var w := lerpf(0.012, 0.03, sin(f * PI))
		st.add_vertex(Vector3(cos(ang) * r, y - w, sin(ang) * r))
		st.add_vertex(Vector3(cos(ang) * r, y + w, sin(ang) * r))
	return st.commit()


## One adhesive strand: two crossed tapering strips 1 m tall (the node's y scale sets the height),
## curving over; the alpha falls toward the tip.
func _strand_mesh(colour: Color) -> ArrayMesh:
	var mesh := ArrayMesh.new()
	for axis in 2:
		var st := SurfaceTool.new()
		st.begin(Mesh.PRIMITIVE_TRIANGLE_STRIP)
		var steps := 8
		for i in steps + 1:
			var f := float(i) / float(steps)
			var lean := sin(f * PI * 0.9) * 0.1
			var w := lerpf(0.03, 0.006, f)
			var c := Color(colour.r, colour.g, colour.b, 0.85 * (1.0 - f * 0.7))
			st.set_color(c)
			st.add_vertex(Vector3(lean - w, f, 0.0) if axis == 0 else Vector3(lean, f, -w))
			st.set_color(c)
			st.add_vertex(Vector3(lean + w, f, 0.0) if axis == 0 else Vector3(lean, f, w))
		st.commit(mesh)
	return mesh
