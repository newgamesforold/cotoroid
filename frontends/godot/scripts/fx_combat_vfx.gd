# SPDX-License-Identifier: GPL-3.0-or-later
#
# Small script effects drawn from the model's data (graphics programme, group B). The
# content's impact, heal, buff and Force-power models are emitter-only (no meshes): their
# look is a few particle emitters that the original engine animates, and scripts/emitters.gd
# draws an `explosion` emitter as one held quad, so they show as a still square. Here the
# effect is rebuilt by class from Godot's particles, light and shaders; only the *data* of
# the model is read, never a name or a row number (scripts/explosion_fx.gd `classify_small`
# does the reading and decides the class):
#
#   burst    a one-off pop (an impact, a heal, a Force burst): a star flash that swells and
#            fades, a ring, a spray of soft puffs and sparks, and a light when the model has one
#   aura     a drifting emitter with little speed (a buff, a shield): a ring on the floor that
#            pulses and motes that rise about the body, for as long as the effect lasts
#   spiral   a fast narrow fountain (a Force power's stream): motes that wind upward round
#            a ring, for as long as the effect lasts
#
# What is taken from the content: the size (largest size controller -> radius), the colour
# (the tinted colormid of the additive emitters), the life, the light, the particle count (the
# birth rates). Unknown types are not ours: `classify_small` returns {} and the content path
# (EMITTERS.fx_attach) keeps the model.
#
# Tiers (scripts/modern_fx.gd): tier 1 draws the flash, ring and light only (no particles);
# tier 2 and up add the GPU particles. `advance(dt)` is the clock (a held game freezes it,
# `set_held`). The caller (visual_fx.gd) caps how many of these live at once.
extends Node3D

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const FLASH := preload("res://shaders/fx_combat_flash.gdshader")
const SPARK := preload("res://shaders/fx_combat_spark.gdshader")
const AURA := preload("res://shaders/fx_combat_aura.gdshader")
const RIBBON := preload("res://shaders/fx_combat_ribbon.gdshader")

const MIN_LIFE := 0.5
const BURST_LIFE := 1.2
const LOOP_LIFE := 2.0
const DEFAULT_COLOUR := Color(0.7, 0.85, 1.0)
const BODY_HEIGHT := 1.9          # a looping class is drawn around a body this tall, standing on the floor
const HELIX_TURNS := 1.6
const HELIX_SPEED := 2.4          # rad/s the helix turns (about 0.4 turns a second)

var spec: Dictionary = {}
var life := BURST_LIFE
var age := 0.0
var held := false
var kind := "burst"

var _rig: Node3D            # everything hangs here; a looping class is lowered from the body's middle to its feet
var _shell: MeshInstance3D
var _helix: MeshInstance3D
var _lifted := false
var _flash: MeshInstance3D
var _ring: MeshInstance3D
var _light: OmniLight3D
var _particles: Array[GPUParticles3D] = []
var _radius := 0.6
var _energy := 3.0
var _loop_end := 0.0
var _emit_stops := true


## Builds the effect from `spec` (EXPLOSION.classify_small's result).
func build(new_spec: Dictionary) -> void:
	spec = new_spec
	kind = str(spec.get("kind", "burst"))
	name = "ClassFx"
	_rig = Node3D.new()
	_rig.name = "Rig"
	add_child(_rig)
	_radius = float(spec.get("radius", 0.6))
	life = float(spec.get("life", BURST_LIFE))
	var colour: Color = spec.get("colour", DEFAULT_COLOUR)
	_build_flash(colour)
	_build_ring(colour)
	if bool(spec.get("light", false)):
		_build_light(colour)
	if MODERN_FX.at_least(MODERN_FX.FAST):
		match kind:
			"burst":
				_build_burst_particles(colour)
			"aura":
				_build_aura_particles(colour)
			"spiral":
				_build_spiral_particles(colour)
	advance(0.0)


## A looping class lasts as long as the caller says (the event's length, or permanent).
func set_life(seconds: float) -> void:
	life = maxf(seconds, MIN_LIFE)


func _centre() -> Vector3:
	return Vector3(0.0, _radius * 0.5, 0.0) if kind == "burst" else Vector3(0.0, BODY_HEIGHT * 0.5, 0.0)


func _build_flash(colour: Color) -> void:
	_flash = MeshInstance3D.new()
	_flash.name = "Flash"
	var quad := QuadMesh.new()
	quad.size = Vector2.ONE
	_flash.mesh = quad
	var m := ShaderMaterial.new()
	m.shader = FLASH
	m.set_shader_parameter("tint", Color(colour.r, colour.g, colour.b, 1.0))
	m.set_shader_parameter("angle", float(roundi(_radius * 977.0) % 628) / 100.0)
	m.set_shader_parameter("rays", 5.0 if kind != "aura" else 8.0)
	m.set_shader_parameter("energy", 2.4 if kind == "burst" else 1.2)
	_flash.material_override = m
	_flash.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	_flash.scale = Vector3.ONE * _radius * (3.2 if kind == "burst" else 1.8)
	_flash.position = _centre()
	_rig.add_child(_flash)


func _build_ring(colour: Color) -> void:
	var EXPLOSION := load("res://scripts/explosion_fx.gd")
	_ring = MeshInstance3D.new()
	_ring.name = "Ring"
	var plane := PlaneMesh.new()
	plane.size = Vector2.ONE
	_ring.mesh = plane
	var m := ShaderMaterial.new()
	m.shader = EXPLOSION._shader("ring", EXPLOSION._RING)
	m.set_shader_parameter("tint", Color(colour.r * 1.5, colour.g * 1.5, colour.b * 1.5, 0.7))
	m.set_shader_parameter("thickness", 0.12)
	_ring.material_override = m
	_ring.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	_ring.position = Vector3(0.0, 0.05, 0.0)
	_rig.add_child(_ring)


func _build_light(colour: Color) -> void:
	_energy = 3.0 if kind == "burst" else 1.2
	_light = OmniLight3D.new()
	_light.name = "Light"
	_light.light_color = colour.lerp(Color(1, 1, 1), 0.2)
	_light.omni_range = maxf(_radius * 5.0, 2.5)
	_light.omni_attenuation = 1.4
	_light.shadow_enabled = false
	_light.light_volumetric_fog_energy = 0.0
	_light.light_specular = 0.0
	_light.position = _centre()
	_light.light_energy = _energy
	_rig.add_child(_light)


func _particles_node(node_name: String, amount: int, lifetime: float, one_shot: bool) -> GPUParticles3D:
	var p := GPUParticles3D.new()
	p.name = node_name
	p.amount = amount
	p.lifetime = lifetime
	p.one_shot = one_shot
	p.explosiveness = 1.0 if one_shot else 0.0
	p.emitting = true
	p.local_coords = false
	p.fixed_fps = 0
	p.position = _centre()
	var reach := maxf(_radius * 5.0, 2.5)
	p.visibility_aabb = AABB(Vector3(-1, -1, -1) * reach, Vector3(1, 1, 1) * reach * 2.0)
	p.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	_particles.append(p)
	_rig.add_child(p)
	return p


func _ramp(colour: Color, hot: float, alpha := 0.9) -> GradientTexture1D:
	var g := Gradient.new()
	g.offsets = PackedFloat32Array([0.0, 0.2, 0.7, 1.0])
	g.colors = PackedColorArray([
		Color(colour.r * hot, colour.g * hot, colour.b * hot, 0.0),
		Color(colour.r * hot, colour.g * hot, colour.b * hot, alpha),
		Color(colour.r * hot * 0.6, colour.g * hot * 0.6, colour.b * hot * 0.6, alpha * 0.55),
		Color(colour.r * 0.3, colour.g * 0.3, colour.b * 0.3, 0.0)])
	var t := GradientTexture1D.new()
	t.gradient = g
	t.use_hdr = true
	t.width = 64
	return t


func _curve(points: Array) -> CurveTexture:
	var c := Curve.new()
	for p in points:
		c.add_point(p)
	var t := CurveTexture.new()
	t.curve = c
	return t


func _puff() -> QuadMesh:
	var EXPLOSION := load("res://scripts/explosion_fx.gd")
	var quad := QuadMesh.new()
	quad.size = Vector2.ONE
	quad.material = EXPLOSION._puff_material(true, 0.8, 0.4)
	return quad


func _build_burst_particles(colour: Color) -> void:
	var count := clampi(int(spec.get("count", 10)), 6, 28)
	var p := _particles_node("Puffs", count, 0.7, true)
	p.randomness = 0.3
	var m := ParticleProcessMaterial.new()
	m.emission_shape = ParticleProcessMaterial.EMISSION_SHAPE_SPHERE
	m.emission_sphere_radius = _radius * 0.1
	m.direction = Vector3.UP
	m.spread = 180.0
	m.lifetime_randomness = 0.2   # the puff shader's seed (explosion_fx.gd PUFF_LIFE_SPREAD)
	m.initial_velocity_min = _radius * 0.4
	m.initial_velocity_max = _radius * 1.8
	m.damping_min = _radius * 1.2
	m.damping_max = _radius * 2.0
	m.angle_min = -180.0
	m.angle_max = 180.0
	m.scale_min = _radius * 0.3
	m.scale_max = _radius * 0.6
	m.scale_curve = _curve([Vector2(0.0, 0.4), Vector2(0.3, 1.0), Vector2(1.0, 1.4)])
	m.color_ramp = _ramp(colour, 2.2)
	p.process_material = m
	p.draw_pass_1 = _puff()
	var s := _particles_node("Sparks", clampi(count, 8, 20), 0.5, true)
	var sm := ParticleProcessMaterial.new()
	sm.emission_shape = ParticleProcessMaterial.EMISSION_SHAPE_SPHERE
	sm.emission_sphere_radius = _radius * 0.06
	sm.direction = Vector3.UP
	sm.spread = 140.0
	sm.initial_velocity_min = _radius * 1.5
	sm.initial_velocity_max = _radius * 4.0
	sm.gravity = Vector3(0, -5.0, 0)
	sm.particle_flag_align_y = true
	var g := Gradient.new()
	g.offsets = PackedFloat32Array([0.0, 0.5, 1.0])
	g.colors = PackedColorArray([Color(1, 1, 1, 1), Color(1, 1, 1, 0.7), Color(1, 1, 1, 0)])
	var gt := GradientTexture1D.new()
	gt.gradient = g
	gt.width = 32
	sm.color_ramp = gt
	s.process_material = sm
	var quad := QuadMesh.new()
	quad.size = Vector2(0.018, 0.14)
	var mat := ShaderMaterial.new()
	mat.shader = SPARK
	mat.set_shader_parameter("tint", Color(colour.r, colour.g, colour.b, 1.0))
	quad.material = mat
	s.draw_pass_1 = quad


## The radius of the body a looping class is drawn around (the effect's own size says little).
func _body_r() -> float:
	return clampf(_radius * 1.4, 0.5, 0.85)


# An aura is a calm glowing cocoon that holds round the body and breathes: a soft shell, a few
# very slow big motes inside it. No lines, no beads, nothing that turns (the spiral has those).
func _build_aura_particles(colour: Color) -> void:
	var r := _body_r()
	_shell = MeshInstance3D.new()
	_shell.name = "Shell"
	var sphere := SphereMesh.new()
	sphere.radius = 1.0
	sphere.height = 2.0
	sphere.radial_segments = 32
	sphere.rings = 20
	_shell.mesh = sphere
	var sm := ShaderMaterial.new()
	sm.shader = AURA
	sm.set_shader_parameter("tint", Color(colour.r, colour.g, colour.b, 1.0))
	_shell.material_override = sm
	_shell.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	_shell.position = Vector3(0.0, BODY_HEIGHT * 0.5, 0.0)
	_shell.scale = Vector3(r, BODY_HEIGHT * 0.55, r)
	_rig.add_child(_shell)
	var count := clampi(int(spec.get("count", 10)) / 2, 5, 10)
	var p := _particles_node("Motes", count, 3.0, false)
	p.randomness = 0.6
	p.position = Vector3(0.0, 0.1, 0.0)
	var m := ParticleProcessMaterial.new()
	m.emission_shape = ParticleProcessMaterial.EMISSION_SHAPE_RING
	m.emission_ring_axis = Vector3.UP
	m.emission_ring_radius = r * 0.75
	m.emission_ring_inner_radius = r * 0.2
	m.emission_ring_height = 0.1
	m.direction = Vector3.UP
	m.spread = 6.0
	m.initial_velocity_min = 0.2
	m.initial_velocity_max = 0.45
	m.gravity = Vector3.ZERO
	m.angle_min = -180.0
	m.angle_max = 180.0
	m.scale_min = r * 0.55
	m.scale_max = r * 0.8
	m.scale_curve = _curve([Vector2(0.0, 0.7), Vector2(0.5, 1.0), Vector2(1.0, 0.8)])
	m.color_ramp = _ramp(colour, 1.1, 0.22)
	p.process_material = m
	p.draw_pass_1 = _puff()


# A spiral is a visible helix of bright motes and ribbons climbing round the body and turning:
# two thin ribbon strands (a bead of light runs up each) and motes that wind up between them.
func _build_spiral_particles(colour: Color) -> void:
	var r := _body_r()
	_helix = MeshInstance3D.new()
	_helix.name = "Helix"
	_helix.mesh = _helix_mesh(r * 0.95, colour)
	_helix.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	_helix.custom_aabb = AABB(Vector3(-r, 0.0, -r), Vector3(r * 2.0, BODY_HEIGHT + 0.2, r * 2.0))
	_rig.add_child(_helix)
	var count := clampi(int(spec.get("count", 10)) + 12, 16, 30)
	var p := _particles_node("Spiral", count, 1.3, false)
	p.randomness = 0.15
	p.position = Vector3(0.0, 0.05, 0.0)
	var m := ParticleProcessMaterial.new()
	m.emission_shape = ParticleProcessMaterial.EMISSION_SHAPE_RING
	m.emission_ring_axis = Vector3.UP
	m.emission_ring_radius = r * 0.9
	m.emission_ring_inner_radius = r * 0.85
	m.emission_ring_height = 0.02
	m.direction = Vector3.UP
	m.spread = 2.0
	m.initial_velocity_min = BODY_HEIGHT / 1.3 * 0.9
	m.initial_velocity_max = BODY_HEIGHT / 1.3 * 1.05
	m.orbit_velocity_min = 0.42
	m.orbit_velocity_max = 0.46
	m.gravity = Vector3.ZERO
	m.scale_min = 0.09
	m.scale_max = 0.13
	m.scale_curve = _curve([Vector2(0.0, 0.7), Vector2(0.5, 1.0), Vector2(1.0, 0.4)])
	m.color_ramp = _ramp(colour, 3.6)
	p.process_material = m
	p.draw_pass_1 = _puff()


## Two strands wound `HELIX_TURNS` times round a body of radius `r`, feet to head, each one a
## ribbon standing upright so it reads as a bright thread from outside.
func _helix_mesh(r: float, colour: Color) -> ArrayMesh:
	var mesh := ArrayMesh.new()
	var segs := 72
	for s in 2:
		var verts := PackedVector3Array()
		var uvs := PackedVector2Array()
		var norms := PackedVector3Array()
		var idx := PackedInt32Array()
		var rr := r * (1.0 if s == 0 else 0.82)
		for i in segs + 1:
			var u := float(i) / float(segs)
			var a := float(s) * PI + u * HELIX_TURNS * TAU
			var y := 0.1 + u * (BODY_HEIGHT - 0.1)
			var w := 0.035 + 0.035 * sin(u * PI)
			var dir := Vector3(cos(a), 0.0, sin(a))
			verts.append(dir * rr + Vector3(0.0, y - w, 0.0))
			verts.append(dir * rr + Vector3(0.0, y + w, 0.0))
			uvs.append(Vector2(u, 0.0))
			uvs.append(Vector2(u, 1.0))
			norms.append(dir)
			norms.append(dir)
			if i < segs:
				var b := i * 2
				idx.append_array(PackedInt32Array([b, b + 2, b + 1, b + 1, b + 2, b + 3]))
		var arrays := []
		arrays.resize(Mesh.ARRAY_MAX)
		arrays[Mesh.ARRAY_VERTEX] = verts
		arrays[Mesh.ARRAY_TEX_UV] = uvs
		arrays[Mesh.ARRAY_NORMAL] = norms
		arrays[Mesh.ARRAY_INDEX] = idx
		mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
		var m := ShaderMaterial.new()
		m.shader = RIBBON
		m.set_shader_parameter("tint", Color(colour.r, colour.g, colour.b, 1.0))
		m.set_shader_parameter("offset", 0.5 * float(s))
		m.set_shader_parameter("beads", 2.0 + float(s))
		mesh.surface_set_material(s, m)
	return mesh


# ---- clock ----

## Freezes (or releases) the effect: the particles stop, and `advance` ignores dt.
func set_held(on: bool) -> void:
	held = on
	for p in _particles:
		p.speed_scale = 0.0 if on else 1.0


## Moves the effect on by `dt` seconds. Returns false once it is over (the caller frees the
## node). A held effect does not move.
func advance(dt: float) -> bool:
	if not held:
		age += maxf(dt, 0.0)
	var t := age
	var looping := kind != "burst"
	if looping and not _lifted and is_inside_tree():
		# A body effect is made at the body's middle (visual_fx.gd lifts it by `lift`); the loops
		# are drawn from the feet up, so lower them back.
		_lifted = true
		_rig.position.y = -float(get_meta("lift", 0.0))
	# A looping class eases in and out at the ends of its life.
	var level := 1.0
	if looping:
		level = smoothstep(0.0, 0.5, t) * clampf((life - t) / 0.6, 0.0, 1.0)
	if _flash != null:
		var m := _flash.material_override as ShaderMaterial
		if looping:
			# The birth swell only: a pulsing star would blur an aura and a spiral together.
			m.set_shader_parameter("progress", clampf(t / 0.35, 0.0, 1.0))
		else:
			m.set_shader_parameter("progress", clampf(t / 0.35, 0.0, 1.0))
		_flash.visible = t < 0.35
	if _ring != null:
		var d := _radius * 0.6
		var f := 0.0
		if kind == "aura":
			# A calm pool on the floor that breathes with the shell.
			f = 0.12
			d = _body_r() * (1.05 + 0.06 * sin(t * TAU / 3.2))
		elif kind == "spiral":
			f = fmod(t, 1.1) / 1.1
			d = _body_r() * (0.7 + 0.5 * f)
		else:
			f = clampf(t / 0.6, 0.0, 1.0)
			d = _radius * (0.6 + 1.5 * f)
		_ring.scale = Vector3(d, 1.0, d)
		(_ring.material_override as ShaderMaterial).set_shader_parameter("progress", f)
		_ring.visible = looping or f < 1.0
	if _shell != null:
		var b := 0.5 + 0.5 * sin(t * TAU / 3.2 - 1.2)
		var sm := _shell.material_override as ShaderMaterial
		sm.set_shader_parameter("breathe", b)
		sm.set_shader_parameter("t", t)
		sm.set_shader_parameter("strength", level)
		var r := _body_r() * (1.0 + 0.05 * b)
		_shell.scale = Vector3(r, BODY_HEIGHT * 0.55 * (1.0 + 0.02 * b), r)
	if _helix != null:
		_helix.rotation.y = t * HELIX_SPEED
		for s in 2:
			var hm := _helix.mesh.surface_get_material(s) as ShaderMaterial
			hm.set_shader_parameter("t", t)
			hm.set_shader_parameter("strength", level)
	if _light != null:
		var f := clampf(1.0 - t / 0.5, 0.0, 1.0)
		if looping:
			var breath := 0.85 + 0.15 * sin(t * TAU / 3.2) if kind == "aura" else 0.75 + 0.25 * sin(t * 5.0)
			_light.light_energy = _energy * breath * level
		else:
			_light.light_energy = _energy * clampf(t / 0.03, 0.0, 1.0) * f * f
		_light.visible = _light.light_energy > 0.01
	if looping and _emit_stops:
		# The motes stop being born one particle-life before the end, so they finish with it.
		for p in _particles:
			if t >= maxf(life - p.lifetime, life * 0.5) and p.emitting:
				p.emitting = false
	return t < life


## What the smoke test counts.
func stats() -> Dictionary:
	return {
		"kind": kind, "particles": _particles.size(), "has_light": _light != null,
		"has_flash": _flash != null, "has_ring": _ring != null, "life": life, "age": age,
		"children": get_child_count(),
	}
