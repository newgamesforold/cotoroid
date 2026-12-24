# SPDX-License-Identifier: GPL-3.0-or-later
#
# The look of a script beam (`EffectBeam`) that is not lightning (scripts/beam_fx.gd picks it by
# the effect's VFX_* name): a flamethrower spray, a cold ray, an ion ray, a stun ray, a drain.
# Designed, not read from the original: the data names only the kind. The
# "Rays" review reworked three of them:
#   * ion: separate cyan-teal packets and corkscrew filaments on a straight line, no core; on
#     arrival an EMP ring (shaders/fx_beam_ring.gdshader) and short bolts crawling over the target;
#   * stun: irregular, twisting pulses (slow, source to target only) on a thin tube, a volume from any angle
#     (shaders/fx_beam_tube.gdshader);
#   * drain: no beam; wisps from a volume round the victim stream back to the caster along curved
#     paths (shaders/fx_beam_flow.gdshader), drawn as soft tapering streaks stretched along their
#     path (shaders/fx_beam_wisp.gdshader), a very faint thread under them.
# Every style is
#   * a ribbon from source to target that faces the camera (shaders/fx_beam_ribbon.gdshader),
#   * a soft glow at the end where the effect lands (the source, for a drain),
#   * a light (effects tier 1 and up),
#   * GPU particles (tier 2 and up): fire, smoke and embers; frosty mist and ice glints; sparks
#     at the impact; dark motes streaming from the target to the source.
# Tier 0 and 1 draw the ribbon, the glow and the light only (a beam is shown at every tier: the
# original draws it). `set_ends` is called every frame with the two body points; `tick` runs the
# beam's own clock, which stands still while the game's clock is held. Presentation only.
extends RefCounted

const RIBBON_SHADER := preload("res://shaders/fx_beam_ribbon.gdshader")
const PARTICLE_SHADER := preload("res://shaders/fx_beam_particle.gdshader")
const SPARK_SHADER := preload("res://shaders/fx_combat_spark.gdshader")
const TUBE_SHADER := preload("res://shaders/fx_beam_tube.gdshader")
const RING_SHADER := preload("res://shaders/fx_beam_ring.gdshader")
const FLOW_SHADER := preload("res://shaders/fx_beam_flow.gdshader")
const WISP_SHADER := preload("res://shaders/fx_beam_wisp.gdshader")
const LIGHTNING_FX := preload("res://scripts/fx_lightning.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const RINGS := preload("res://scripts/fx_redesign/fx_rings.gd")
const DISTORT := preload("res://scripts/fx_redesign/fx_distortion.gd")
const SMALL := preload("res://scripts/fx_small.gd")
const FLOOR_MASK := (1 << 19) | (1 << 20)   # module.gd CAMERA_LAYER_ROOM | CAMERA_LAYER_DOOR (as combat_fx.gd WALL_MASK)
const DECAL_PERIOD := 1.6                  # seconds between the floor marks of a flame or cold ray

# The ion family's colour, cyan-teal. The ion ray, its impact and the ion grenade
# (scripts/fx_grenade_families.gd) share it, so they read as one weapon.
const ION_COLOUR := Color(0.3, 0.95, 0.9)

const MODES := {"flame": 0, "cold": 1, "ion": 2, "stun": 3, "drain": 4}
# Per style: ribbon width (metres; a flame's is its length times `cone`, clamped), the glow's
# size and colour, the light's colour, energy and place along the beam (0 source, 1 target; a
# negative place is no light).
const SPECS := {
	"flame": {"width": 0.6, "cone": 0.22, "wmax": 1.7, "glow": 0.9, "glow_col": Color(1.0, 0.55, 0.15), "light": Color(1.0, 0.55, 0.2), "energy": 1.6, "place": 0.08, "range": 4.5},
	"cold": {"width": 0.5, "glow": 0.5, "glow_col": Color(0.6, 0.85, 1.0), "light": Color(0.6, 0.85, 1.0), "energy": 0.8, "place": 0.5, "range": 3.5},
	"ion": {"width": 0.5, "glow": 0.6, "glow_col": ION_COLOUR, "light": ION_COLOUR, "energy": 1.0, "place": 0.5, "range": 3.5},
	"stun": {"width": 0.36, "glow": 0.7, "glow_col": Color(0.7, 0.85, 1.0), "light": Color(0.7, 0.85, 1.0), "energy": 1.0, "place": 0.9, "range": 3.5},
	"drain": {"width": 0.4, "glow": 0.4, "glow_col": Color(0.9, 0.05, 0.08), "light": Color(0.9, 0.05, 0.08), "energy": 0.0, "place": -1.0, "range": 2.0},
}
const MIN_LENGTH := 0.05

# The stun ray's pulse travel (shaders/fx_beam_tube.gdshader, `travel`): a steady drift of STUN_RATE
# cells a second plus two bounded wobbles (amplitude, angular rate). The slope never reaches zero, so
# every pulse runs from the source to the target and none stands still or goes back.
const STUN_RATE := 1.1
const STUN_WOBBLES := [[0.4, 0.7], [0.15, 1.9]]

static var _ribbon_mesh: ArrayMesh = null
static var _glow_mesh: QuadMesh = null
static var _tube_mesh: ArrayMesh = null

var style := ""
var rig: Node3D = null
var ribbon: MeshInstance3D = null
var glow: MeshInstance3D = null
var light: OmniLight3D = null
var particles: Array[GPUParticles3D] = []
var _ribbon_mat: ShaderMaterial = null
var _glow_mat: ShaderMaterial = null
var _spec: Dictionary = {}
var _parts: Array = []        # {node, kind}
var _len := -1.0
var _t := 0.0
var _age := 0.0
var _held := false
var _tier := -1
var _flicker := 0.0
var ring: MeshInstance3D = null           # ion: the EMP ring at the target end
var crawl: Array[MeshInstance3D] = []     # ion: bolts crawling over the target
var _ring_mat: ShaderMaterial = null
var _crawl_clock := 0.0
var _crawl_roll := 0
var _crawl_seed := 0
var _thread := 1.0
var _wisp_mat: ShaderMaterial = null
var _redesign := false         # the redesign's look is applied (MODERN_FX.redesign())
var _a := Vector3.ZERO           # the beam's two ends, world metres (set_ends)
var _b := Vector3.ZERO
var _small: Node = null          # flame, cold: the small kit of the floor mark and the heat haze
var _decal_left := 0.0
var _haze: MeshInstance3D = null
var _haze_tried := false


static func _ribbon_shape() -> ArrayMesh:
	if _ribbon_mesh == null:
		var arrays := []
		arrays.resize(Mesh.ARRAY_MAX)
		arrays[Mesh.ARRAY_VERTEX] = PackedVector3Array([Vector3(-0.5, 0, 0), Vector3(0.5, 0, 0), Vector3(0.5, 0, -1), Vector3(-0.5, 0, -1)])
		arrays[Mesh.ARRAY_TEX_UV] = PackedVector2Array([Vector2(0, 0), Vector2(1, 0), Vector2(1, 1), Vector2(0, 1)])
		arrays[Mesh.ARRAY_INDEX] = PackedInt32Array([0, 1, 2, 0, 2, 3])
		_ribbon_mesh = ArrayMesh.new()
		_ribbon_mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
		_ribbon_mesh.custom_aabb = AABB(Vector3(-0.7, -0.7, -1.05), Vector3(1.4, 1.4, 1.1))
	return _ribbon_mesh


static func _glow_shape() -> QuadMesh:
	if _glow_mesh == null:
		_glow_mesh = QuadMesh.new()
		_glow_mesh.size = Vector2.ONE
	return _glow_mesh


static func _tube_shape() -> ArrayMesh:
	# An open tube of radius 0.5 along -Z from 0 to -1 (the ribbon's scale sizes it): UV.x runs
	# round it, UV.y along it.
	if _tube_mesh == null:
		var sides := 14
		var rings := 8
		var pos := PackedVector3Array()
		var nor := PackedVector3Array()
		var uv := PackedVector2Array()
		var idx := PackedInt32Array()
		for j in rings + 1:
			for i in sides + 1:
				var a := float(i) / float(sides) * TAU
				pos.append(Vector3(cos(a) * 0.5, sin(a) * 0.5, -float(j) / float(rings)))
				nor.append(Vector3(cos(a), sin(a), 0.0))
				uv.append(Vector2(float(i) / float(sides), float(j) / float(rings)))
		for j in rings:
			for i in sides:
				var k := j * (sides + 1) + i
				idx.append_array([k, k + 1, k + sides + 1, k + 1, k + sides + 2, k + sides + 1])
		var arrays := []
		arrays.resize(Mesh.ARRAY_MAX)
		arrays[Mesh.ARRAY_VERTEX] = pos
		arrays[Mesh.ARRAY_NORMAL] = nor
		arrays[Mesh.ARRAY_TEX_UV] = uv
		arrays[Mesh.ARRAY_INDEX] = idx
		_tube_mesh = ArrayMesh.new()
		_tube_mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
		_tube_mesh.custom_aabb = AABB(Vector3(-0.7, -0.7, -1.05), Vector3(1.4, 1.4, 1.1))
	return _tube_mesh


static func release_caches() -> void:
	_tube_mesh = null
	_ribbon_mesh = null
	_glow_mesh = null


## Builds the look under `parent` (the beam node). `seed` offsets the clock so two beams differ.
func setup(parent: Node3D, style_name: String, seed: int) -> void:
	style = style_name
	_spec = SPECS.get(style_name, SPECS.cold)
	_t = float(absi(seed) % 97) * 0.37
	rig = Node3D.new()
	rig.name = "BeamRig"
	parent.add_child(rig)

	_ribbon_mat = ShaderMaterial.new()
	_ribbon_mat.shader = TUBE_SHADER if style_name == "stun" else RIBBON_SHADER
	_ribbon_mat.set_shader_parameter("mode", int(MODES.get(style_name, 1)))
	if style_name == "ion":
		_ribbon_mat.set_shader_parameter("tint", Color(ION_COLOUR.r * 1.2, ION_COLOUR.g * 1.2, ION_COLOUR.b * 1.2, 1.0))
	ribbon = MeshInstance3D.new()
	ribbon.name = "Ribbon"
	ribbon.mesh = _tube_shape() if style_name == "stun" else _ribbon_shape()
	ribbon.material_override = _ribbon_mat
	ribbon.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	ribbon.extra_cull_margin = 2.0
	rig.add_child(ribbon)

	_glow_mat = ShaderMaterial.new()
	_glow_mat.shader = PARTICLE_SHADER
	var gc: Color = _spec.glow_col
	_glow_mat.set_shader_parameter("tint", Color(gc.r, gc.g, gc.b, 0.85))
	_glow_mat.set_shader_parameter("energy", 1.6)
	_glow_mat.set_shader_parameter("softness", 2.2)
	glow = MeshInstance3D.new()
	glow.name = "Glow"
	glow.mesh = _glow_shape()
	glow.material_override = _glow_mat
	glow.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	rig.add_child(glow)

	if float(_spec.place) >= 0.0:
		light = OmniLight3D.new()
		light.name = "BeamLight"
		light.light_color = _spec.light
		light.light_energy = float(_spec.energy)
		light.omni_range = float(_spec.range)
		light.shadow_enabled = false
		rig.add_child(light)

	if style_name == "ion":
		_crawl_seed = seed
		_build_ion_impact(seed)


# The ion ray's arrival: an EMP ring opening at the target end and a few short bolts that crawl
# over the target (the same lightning drawer, in the ion colour with no white core).
func _build_ion_impact(seed: int) -> void:
	_ring_mat = ShaderMaterial.new()
	_ring_mat.shader = RING_SHADER
	_ring_mat.set_shader_parameter("tint", ION_COLOUR)
	_ring_mat.set_shader_parameter("strength", 0.0)
	ring = MeshInstance3D.new()
	ring.name = "EmpRing"
	ring.mesh = _glow_shape()
	ring.material_override = _ring_mat
	ring.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	ring.scale = Vector3.ONE * 2.2
	rig.add_child(ring)
	var c := {"sizemid": [0.03], "alphamid": [0.95], "lightningzigzag": [8.0], "lightningsubdiv": [2.0],
		"lightningradius": [0.15], "colormid": [ION_COLOUR.r, ION_COLOUR.g, ION_COLOUR.b]}
	for i in 4:
		var bolt: MeshInstance3D = LIGHTNING_FX.make({"branch_count": 0}, c, seed + i * 977)
		if bolt == null:
			continue
		bolt.delay = 0.05
		bolt.set_instance_shader_parameter("whiteness", 0.1)     # no white core
		bolt.set_on(false)
		rig.add_child(bolt)
		bolt.remove_from_group("fx_particle_extras")
		crawl.append(bolt)


## The tier changed (or first set): the light from tier 1, the particles from tier 2.
func apply_tier(tier: int) -> void:
	var was_particles := _tier >= 2
	_tier = tier
	var rd := MODERN_FX.redesign()
	if rd != _redesign:
		_redesign = rd
		_apply_look()
		if was_particles:
			_clear_particles()
			was_particles = false
	if light != null:
		light.visible = tier >= 1
	var wants := tier >= 2
	if wants and not was_particles:
		_build_particles()
	elif not wants and was_particles:
		_clear_particles()
	if style == "drain":
		# Below tier 2 there are no wisps: the ribbon carries the flow (faintly, back to the source).
		_thread = 0.15 if wants else 0.5
		_ribbon_mat.set_shader_parameter("thread", _thread)
	if style == "ion":
		var n := 0 if tier < 1 else (2 if tier < 2 else 4)
		for i in crawl.size():
			LIGHTNING_FX.apply_tier(crawl[i], clampi(tier, 1, 2))
			crawl[i].set_on(i < n)
	_len = -1.0     # retune the particles to the current length on the next set_ends


func has_particles() -> bool:
	return not _parts.is_empty()


## Whether the beam has a white-hot core (the ion and the drain have none).
func has_core() -> bool:
	return style != "ion" and style != "drain"


## Ion: how many separate energy packets ride the ray at its current length (0 for the others).
func packet_count() -> int:
	return int(maxf(_len, 0.0) / 0.6) if style == "ion" else 0


## How much of the ribbon shows (1 plain; a drain draws only a faint thread, its wisps are the flow).
func ribbon_opacity() -> float:
	return _thread if style == "drain" else 1.0


## Stun: the slope of the pulse travel at the beam clock `t` (cells a second; positive toward the target).
static func stun_pulse_speed(t: float) -> float:
	var s := STUN_RATE
	for w in STUN_WOBBLES:
		s += float(w[0]) * float(w[1]) * cos(t * float(w[1]))
	return s


## Drain: the number of wisp particles (0 below effects tier 2).
func wisp_count() -> int:
	for p in _parts:
		if str(p.kind) == "wisps":
			return (p.node as GPUParticles3D).amount
	return 0


## Drain: whether the wisps are streaks (stretched along their path, a velocity-aligned draw) and not dots.
func wisps_are_streaks() -> bool:
	for p in _parts:
		if str(p.kind) == "wisps":
			var q := ((p.node as GPUParticles3D).draw_pass_1 as QuadMesh)
			return (q.material as ShaderMaterial).shader == WISP_SHADER
	return false


## Whether the ribbon is the open tube of the stun ray (a volume) and not a flat strip.
func is_volume() -> bool:
	return style == "stun"


func _clear_particles() -> void:
	for p in _parts:
		if is_instance_valid(p.node):
			(p.node as Node).free()
	_parts.clear()
	particles.clear()


## Points the look from `a` to `b` (world metres); the beam node sits at `a`.
func set_ends(a: Vector3, b: Vector3) -> void:
	_a = a
	_b = b
	var d := b - a
	var length := d.length()
	if length < MIN_LENGTH:
		length = MIN_LENGTH
	else:
		var dir := d / length
		var up := Vector3.UP if absf(dir.y) < 0.99 else Vector3.RIGHT
		rig.basis = Basis.looking_at(dir, up)
	var width: float = float(_spec.width)
	if _spec.has("cone"):
		width = clampf(length * float(_spec.cone), width, float(_spec.wmax))
	ribbon.scale = Vector3(width, width, length)
	_ribbon_mat.set_shader_parameter("reach", length)
	if style == "drain":
		glow.position = Vector3.ZERO
	else:
		glow.position = Vector3(0.0, 0.0, -length)
	if ring != null:
		ring.position = Vector3(0.0, 0.0, -length)
	for c in crawl:
		c.position = Vector3(0.0, 0.0, -length)
	if light != null:
		light.position = Vector3(0.0, 0.0, -length * float(_spec.place))
	if absf(length - _len) > maxf(0.04 * _len, 0.02):
		_len = length
		_retune(length)


## The beam's own clock and the flicker; `held` is the game's clock being held.
func tick(delta: float, held: bool) -> void:
	_held = held
	if _small != null:
		_small.tick(0.0 if held else delta, held)
	if _redesign and not held and (style == "flame" or style == "cold"):
		_tick_marks(delta)
	for p in particles:
		p.speed_scale = 0.0 if held else 1.0
	if held:
		return
	_t += delta
	_age += delta
	var fade := clampf(_age / 0.08, 0.0, 1.0)
	_ribbon_mat.set_shader_parameter("t", _t)
	_ribbon_mat.set_shader_parameter("strength", fade)
	if _wisp_mat != null:
		_wisp_mat.set_shader_parameter("clock", _t)
		_wisp_mat.set_shader_parameter("fade", fade)
	for p in _parts:
		if str(p.kind) == "helix":
			((p.node as GPUParticles3D).process_material as ShaderMaterial).set_shader_parameter("clock", _t)
	if ring != null:
		_tick_ion_impact(delta, fade)
	var pulse := 1.0 + 0.1 * sin(_t * 23.0)
	if style == "flame":
		_flicker = 0.8 + 0.2 * sin(_t * 41.0) + 0.1 * sin(_t * 17.0 + 1.0)
		pulse = 1.0 + 0.18 * sin(_t * 31.0) + 0.08 * sin(_t * 13.0)
	else:
		_flicker = 0.85 + 0.15 * sin(_t * 19.0)
	glow.scale = Vector3.ONE * float(_spec.glow) * pulse * fade
	if light != null:
		light.light_energy = float(_spec.energy) * _flicker * fade


# ---- particles (tier 2 and up) ----

static func _ramp(stops: Array) -> GradientTexture1D:
	var g := Gradient.new()
	var offsets := PackedFloat32Array()
	var colours := PackedColorArray()
	for s in stops:
		offsets.append(float(s[0]))
		colours.append(s[1])
	g.offsets = offsets
	g.colors = colours
	var tex := GradientTexture1D.new()
	tex.gradient = g
	tex.use_hdr = true
	tex.width = 64
	return tex


static func _curve(points: Array) -> CurveTexture:
	var c := Curve.new()
	for p in points:
		c.add_point(p)
	var tex := CurveTexture.new()
	tex.curve = c
	return tex


static func _puff_quad(tint: Color, softness: float, star := 0.0, twinkle := 0.0) -> QuadMesh:
	var quad := QuadMesh.new()
	quad.size = Vector2.ONE
	var m := ShaderMaterial.new()
	m.shader = PARTICLE_SHADER
	m.set_shader_parameter("tint", tint)
	m.set_shader_parameter("softness", softness)
	m.set_shader_parameter("star", star)
	m.set_shader_parameter("twinkle", twinkle)
	quad.material = m
	return quad


static func _streak_quad(tint: Color, size: Vector2) -> QuadMesh:
	var quad := QuadMesh.new()
	quad.size = size
	var m := ShaderMaterial.new()
	m.shader = SPARK_SHADER
	m.set_shader_parameter("tint", tint)
	quad.material = m
	return quad


func _add(kind: String, amount: int, life: float, local: bool, mat: ParticleProcessMaterial, quad: Mesh) -> GPUParticles3D:
	var p := GPUParticles3D.new()
	p.name = kind.capitalize()
	p.amount = amount
	p.lifetime = life
	p.one_shot = false
	p.explosiveness = 0.0
	p.randomness = 0.3
	p.emitting = true
	p.local_coords = local
	p.fixed_fps = 0
	p.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	if mat != null:
		p.process_material = mat
	p.draw_pass_1 = quad
	p.visibility_aabb = AABB(Vector3(-4, -4, -10), Vector3(8, 8, 20))
	rig.add_child(p)
	_parts.append({"node": p, "kind": kind, "life": life})
	particles.append(p)
	return p


func _build_particles() -> void:
	match style:
		"flame":
			# The spray: roiling fire along the cone, dark smoky puffs behind its head, embers.
			var m := ParticleProcessMaterial.new()
			m.emission_shape = ParticleProcessMaterial.EMISSION_SHAPE_SPHERE
			m.emission_sphere_radius = 0.05
			m.direction = Vector3(0, 0, -1)
			m.spread = 11.0
			m.angle_min = -180.0
			m.angle_max = 180.0
			m.scale_min = 0.5
			m.scale_max = 0.8
			m.scale_curve = _curve([Vector2(0.0, 0.35), Vector2(0.6, 1.3), Vector2(1.0, 1.9)])
			m.gravity = Vector3(0, 0.5, 0)
			m.color_ramp = _ramp([[0.0, Color(3.0, 2.4, 1.2, 0.0)], [0.12, Color(2.6, 1.9, 0.8, 0.8)], [0.5, Color(2.0, 0.65, 0.1, 0.55)], [0.85, Color(0.45, 0.06, 0.03, 0.3)], [1.0, Color(0.2, 0.03, 0.02, 0.0)]])
			_add("fire", 48, 0.55, true, m, _puff_quad(Color.WHITE, 1.2))
			var sm := ParticleProcessMaterial.new()
			sm.emission_shape = ParticleProcessMaterial.EMISSION_SHAPE_SPHERE
			sm.emission_sphere_radius = 0.1
			sm.direction = Vector3(0, 0, -1)
			sm.spread = 18.0
			sm.scale_min = 0.7
			sm.scale_max = 1.1
			sm.scale_curve = _curve([Vector2(0.0, 0.4), Vector2(1.0, 1.8)])
			sm.gravity = Vector3(0, 0.9, 0)
			sm.color_ramp = _ramp([[0.0, Color(0.5, 0.08, 0.04, 0.0)], [0.3, Color(0.45, 0.07, 0.04, 0.35)], [1.0, Color(0.15, 0.03, 0.03, 0.0)]])
			_add("smoke", 16, 0.8, true, sm, _puff_quad(Color.WHITE, 1.0))
			var em := ParticleProcessMaterial.new()
			em.emission_shape = ParticleProcessMaterial.EMISSION_SHAPE_SPHERE
			em.emission_sphere_radius = 0.12
			em.direction = Vector3(0, 0, -1)
			em.spread = 30.0
			em.initial_velocity_min = 2.0
			em.initial_velocity_max = 5.0
			em.gravity = Vector3(0, 1.2, 0)
			em.particle_flag_align_y = true
			em.color_ramp = _ramp([[0.0, Color(3.0, 2.0, 0.8, 1.0)], [0.6, Color(2.0, 0.6, 0.1, 0.7)], [1.0, Color(0.6, 0.1, 0.02, 0.0)]])
			_add("embers", 14, 0.7, false, em, _streak_quad(Color(1.0, 0.6, 0.2, 1.0), Vector2(0.012, 0.09)))
		"cold":
			var m := ParticleProcessMaterial.new()
			m.emission_shape = ParticleProcessMaterial.EMISSION_SHAPE_BOX
			m.emission_box_extents = Vector3(0.1, 0.1, 1.0)
			m.direction = Vector3(0, 1, 0)
			m.spread = 180.0
			m.initial_velocity_min = 0.1
			m.initial_velocity_max = 0.4
			m.gravity = Vector3(0, -0.25, 0)
			m.scale_min = 0.25
			m.scale_max = 0.45
			m.scale_curve = _curve([Vector2(0.0, 0.5), Vector2(1.0, 1.5)])
			m.angle_min = -180.0
			m.angle_max = 180.0
			m.color_ramp = _ramp([[0.0, Color(0.7, 0.9, 1.2, 0.0)], [0.25, Color(0.6, 0.85, 1.1, 0.28)], [1.0, Color(0.4, 0.65, 0.9, 0.0)]])
			_add("mist", 30, 0.9, false, m, _puff_quad(Color.WHITE, 1.4))
			var c := ParticleProcessMaterial.new()
			c.emission_shape = ParticleProcessMaterial.EMISSION_SHAPE_BOX
			c.emission_box_extents = Vector3(0.12, 0.12, 1.0)
			c.direction = Vector3(0, 1, 0)
			c.spread = 180.0
			c.initial_velocity_min = 0.15
			c.initial_velocity_max = 0.5
			c.gravity = Vector3(0, -0.6, 0)
			c.scale_min = 0.05
			c.scale_max = 0.11
			c.color_ramp = _ramp([[0.0, Color(1.6, 2.0, 2.4, 0.0)], [0.2, Color(1.6, 2.0, 2.4, 1.0)], [1.0, Color(0.7, 1.0, 1.5, 0.0)]])
			_add("crystals", 18, 0.8, false, c, _puff_quad(Color.WHITE, 1.0, 1.0, 0.8))
		"ion":
			# Small energy motes riding thin corkscrews round the axis (no sparks, no core).
			_add_flow("helix", 36, 1.0, 1, ION_COLOUR, 1.3)
		"stun":
			if _redesign:
				_build_impact_sparks(PALETTE.STUN_WHITE, PALETTE.hdr(PALETTE.STUN_WHITE, 2.4), 10)
			else:
				_build_impact_sparks(Color(0.8, 0.9, 1.0, 1.0), Color(2.0, 2.2, 2.6, 1.0), 10)
		"drain":
			# Wisps torn from a volume round the victim, streaming back to the caster along
			# separate curved paths (shaders/fx_beam_flow.gdshader), dark red.
			_add_flow("wisps", 84, 1.0, 0, PALETTE.hdr(PALETTE.DARK_CRIMSON, 1.1) if _redesign else Color(0.85, 0.03, 0.06), 1.6)
			_thread = 0.15
			_ribbon_mat.set_shader_parameter("thread", _thread)


# A particle layer driven by shaders/fx_beam_flow.gdshader (`kind` 0 the drain's wisps, 1 the ion's
# helix motes): every path is a function of the beam's clock, so a held game holds them.
func _add_flow(kind: String, amount: int, life: float, flow_kind: int, colour: Color, energy: float) -> void:
	var sm := ShaderMaterial.new()
	sm.shader = FLOW_SHADER
	sm.set_shader_parameter("kind", flow_kind)
	sm.set_shader_parameter("reach", maxf(_len, 1.0))
	sm.set_shader_parameter("clock", _t)
	sm.set_shader_parameter("tint", colour)
	var quad := QuadMesh.new()
	quad.size = Vector2.ONE
	var dm := ShaderMaterial.new()
	dm.shader = WISP_SHADER if flow_kind == 0 else PARTICLE_SHADER
	dm.set_shader_parameter("tint", Color(1, 1, 1, 1))
	dm.set_shader_parameter("energy", energy)
	if flow_kind != 0:
		dm.set_shader_parameter("softness", 1.1)
	quad.material = dm
	var p := _add(kind, amount, life, true, null, quad)
	p.process_material = sm
	if flow_kind == 0:
		_wisp_mat = sm


func _build_impact_sparks(tint: Color, hot: Color, amount: int) -> void:
	var m := ParticleProcessMaterial.new()
	m.emission_shape = ParticleProcessMaterial.EMISSION_SHAPE_SPHERE
	m.emission_sphere_radius = 0.06
	m.direction = Vector3(0, 0, 1)
	m.spread = 70.0
	m.initial_velocity_min = 1.5
	m.initial_velocity_max = 4.0
	m.gravity = Vector3(0, -5.0, 0)
	m.particle_flag_align_y = true
	m.color_ramp = _ramp([[0.0, hot], [0.5, Color(hot.r * 0.6, hot.g * 0.6, hot.b * 0.6, 0.7)], [1.0, Color(hot.r * 0.3, hot.g * 0.3, hot.b * 0.3, 0.0)]])
	_add("sparks", amount, 0.45, false, m, _streak_quad(tint, Vector2(0.014, 0.11)))


# Re-aims the particles to the beam's length: how far they fly, where they start.
func _retune(length: float) -> void:
	for p in _parts:
		var node := p.node as GPUParticles3D
		if not is_instance_valid(node):
			continue
		var m := node.process_material as ParticleProcessMaterial
		var life: float = p.life
		match str(p.kind):
			"fire":
				m.initial_velocity_min = length / life * 0.85
				m.initial_velocity_max = length / life * 1.1
				node.position = Vector3.ZERO
			"smoke":
				m.initial_velocity_min = length / life * 0.5
				m.initial_velocity_max = length / life * 0.8
				node.position = Vector3.ZERO
			"embers":
				node.position = Vector3(0, 0, -length * 0.15)
			"mist", "crystals":
				m.emission_box_extents = Vector3(m.emission_box_extents.x, m.emission_box_extents.y, length * 0.5)
				node.position = Vector3(0, 0, -length * 0.5)
			"sparks":
				node.position = Vector3(0, 0, -length)
			"wisps", "helix":
				(node.process_material as ShaderMaterial).set_shader_parameter("reach", length)
				node.position = Vector3.ZERO
		node.visibility_aabb = AABB(Vector3(-3, -3, -3 - length), Vector3(6, 6, 6 + length * 2.0))


# The ion ray's arrival: once the packets have crossed (12 m/s) an EMP ring opens every 0.9 s, and
# the crawling filaments take a new heading every 0.1 to 0.2 s and flicker on and off.
func _tick_ion_impact(delta: float, fade: float) -> void:
	var arrive := maxf(_len, 0.0) / 12.0
	var since := _age - arrive
	_ring_mat.set_shader_parameter("strength", fade if since > 0.0 else 0.0)
	_ring_mat.set_shader_parameter("phase", fposmod(maxf(since, 0.0) / 0.9, 1.0))
	if since <= 0.0:
		for c in crawl:
			c.set_on(false)
		return
	_crawl_clock -= delta
	if _crawl_clock > 0.0:
		return
	var r := RandomNumberGenerator.new()
	r.seed = hash(Vector2i(_crawl_seed, _crawl_roll))
	_crawl_roll += 1
	_crawl_clock = r.randf_range(0.1, 0.2)
	var n := 0 if _tier < 1 else (2 if _tier < 2 else 4)
	for i in crawl.size():
		var c := crawl[i]
		var on := i < n and r.randf() < 0.8
		c.set_on(on)
		if on and c.is_inside_tree():
			var v := Vector3(r.randf_range(-1.0, 1.0), r.randf_range(-1.0, 1.0), r.randf_range(-0.3, 1.0))
			c.set_target(v.normalized() * r.randf_range(0.28, 0.5))


# ---- the redesign ----

# The stun ray's white-cyan and the drain's crimson from the palette, or the board-approved
# colours again when the style goes back to "current".
func _apply_look() -> void:
	var spec: Dictionary = SPECS.get(style, SPECS.cold)
	if _redesign and (style == "stun" or style == "drain"):
		spec = spec.duplicate()
		var c: Color = PALETTE.STUN_WHITE if style == "stun" else PALETTE.DARK_CRIMSON
		spec["glow_col"] = c
		spec["light"] = c
	_spec = spec
	if _glow_mat != null:
		var gc: Color = _spec.glow_col
		_glow_mat.set_shader_parameter("tint", Color(gc.r, gc.g, gc.b, 0.85))
	if light != null:
		light.light_color = _spec.light
	if style == "stun" and _ribbon_mat != null:
		if _redesign:
			var lin: Color = PALETTE.STUN_WHITE.srgb_to_linear()
			_ribbon_mat.set_shader_parameter("body_cool", Vector3(lin.r, lin.g, lin.b))
			_ribbon_mat.set_shader_parameter("body_hot", Vector3(lin.r, lin.g, lin.b) * 2.4)
		else:
			_ribbon_mat.set_shader_parameter("body_cool", Vector3(0.45, 0.78, 1.4))
			_ribbon_mat.set_shader_parameter("body_hot", Vector3(1.7, 2.0, 2.5))
	if style != "flame" and style != "cold":
		return
	if not _redesign:
		_haze_tried = false
		if _haze != null and is_instance_valid(_haze):
			_haze.done()
		_haze = null


# Flame: a scorch mark at the target's feet (tier 2 and up) and a heat haze over the spray (tier 3
# and up); cold: a frost mark. A mark is a decal that lives 2 s and is renewed while the ray holds.
func _tick_marks(delta: float) -> void:
	if rig == null or not rig.is_inside_tree() or _len < MIN_LENGTH * 2.0:
		return
	if MODERN_FX.tier < MODERN_FX.FAST:
		return     # marks are decals (tier 2 and up) and the haze needs tier 3
	if _small == null:
		_small = SMALL.new()
		_small.name = "RedesignMarks"
		rig.add_child(_small)
	_decal_left -= delta
	if _decal_left <= 0.0:
		_decal_left = DECAL_PERIOD
		var look: Node3D = _small.look()
		if look != null:
			var flame := style == "flame"
			RINGS.decal(look, _floor_under(_b), {"kind": "scorch" if flame else "frost", "size": 1.3 if flame else 1.1,
				"alpha": 0.45 if flame else 0.3, "life_s": 2.0, "yaw": fmod(_t * 7.0, TAU)})
	if style == "flame" and not _haze_tried and MODERN_FX.tier >= MODERN_FX.FULL:
		_haze_tried = true
		var look2: Node3D = _small.look()
		if look2 != null:
			var d: MeshInstance3D = DISTORT.make(look2, "cone", {"top_radius": 0.55, "bottom_radius": 0.3, "height": 1.0,
				"strength": 0.012, "edge_alpha": 0.0, "body_glow": 0.0})
			if d.screen:
				_haze = d
				look2.drive(func(_age: float, _dt: float) -> bool:
					if not is_instance_valid(d):
						return false
					d.global_position = _a.lerp(_b, 0.6) + Vector3(0.0, 0.6, 0.0)
					return true)
			else:
				d.done()


func _floor_under(p: Vector3) -> Vector3:
	var space := rig.get_world_3d().direct_space_state
	if space != null:
		var hit := space.intersect_ray(PhysicsRayQueryParameters3D.create(p + Vector3(0.0, 0.2, 0.0), p + Vector3(0.0, -3.0, 0.0), FLOOR_MASK))
		if not hit.is_empty():
			return hit["position"]
	return p + Vector3(0.0, -1.0, 0.0)
