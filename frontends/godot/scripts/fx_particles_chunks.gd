# SPDX-License-Identifier: GPL-3.0-or-later
#
# "Chunk" fountain emitters as GPU mesh particles (modern graphics effects, group A). A KotOR
# fountain emitter whose `chunk` names a model flings that model out of its rectangle: debris
# and rocks that fly under gravity and tumble. emitters.gd leaves them undrawn (it has no
# texture sprite for them). `make` builds a GPUParticles3D named "Chunks" for one emitter from
# its data: born on the emitter's xsize x ysize rectangle (centimetres), launched along the
# emitter's local +Y in glTF (KotOR +Z) inside the spread cone at velocity + random(0, randvel),
# falling with gravity from the `mass` controller, spinning from `particlerot` (read as
# revolutions per second, random sign: a designed reading, the content gives no unit), scaled
# sizestart -> sizemid -> sizeend and shrunk to nothing over the last 15% of the life. The chunk
# is the first mesh of the converted model next to the emitter's own .glb, with its own
# materials, cached by path (the temporary scene is freed). Placement and timing stay what the
# content says. The rotation of ParticleProcessMaterial turns a chunk about one axis only, which
# is enough tumble for debris. Tiers (modern_fx.gd): below 2 nothing was drawn before and
# nothing is drawn now; 2 draws half the chunks; 3 and 4 all of them.
# Presentation only: nothing here decides an outcome.
extends RefCounted

const MAX_AMOUNT := 48
const FADE_START := 0.85
const NAME := "Chunks"
const BASE_SCALE_META := "cotoroid_chunk_scale"
const WANT_META := "cotoroid_chunk_emitting"
const DEFAULT_GRAVITY := 2.0
const DEFAULT_REVOLUTIONS := 0.5


## The pull (m/s², downward) on the chunks of an emitter with `mass`: the earth's times `mass` when positive (as
## reviewed), the default for 0, and with the review switch (`FxParticles.research_v04`) a negative
## `mass` lifts them, clamped to the same sanity limit. Looked up at run time: fx_particles.gd preloads this file.
static func gravity_for(mass: float) -> float:
	if mass < 0.0 and load("res://scripts/fx_particles.gd").research_v04:
		return maxf(mass, -50.0) * 9.81
	return 9.81 * mass if mass > 0.0 else DEFAULT_GRAVITY


# model path -> Mesh (or null when the file is missing or has no mesh)
static var _meshes := {}


static func _value(c: Dictionary, key: String, fallback: float) -> float:
	var v: Variant = c.get(key, null)
	if v is Array and not v.is_empty():
		return float(v[0])
	return fallback


static func _first_mesh(root: Node) -> Mesh:
	if root is MeshInstance3D and root.mesh != null:
		return root.mesh
	for n in root.find_children("*", "MeshInstance3D", true, false):
		if n.mesh != null:
			return n.mesh
	return null


# The chunk mesh of a converted model, cached by path (missing or meshless: null, also cached).
static func chunk_mesh(path: String) -> Mesh:
	if _meshes.has(path):
		return _meshes[path]
	var mesh: Mesh = null
	if FileAccess.file_exists(path):
		var doc := GLTFDocument.new()
		var state := GLTFState.new()
		if doc.append_from_file(path, state) == OK:
			var scene := doc.generate_scene(state)
			if scene != null:
				mesh = _first_mesh(scene)
				scene.free()
	_meshes[path] = mesh
	return mesh


# The particles for one chunk emitter `e` (emitter dictionary) with static controllers `c`,
# of the model at `glb_path`; null when nothing is drawable. `birthrate_max` is the highest
# rate a clip reaches (0: none).
static func make(e: Dictionary, c: Dictionary, glb_path: String, seed: int, birthrate_max: float = 0.0) -> GPUParticles3D:
	var chunk := str(e.get("chunk", "")).strip_edges().to_lower()
	if chunk == "":
		return null
	var birthrate := maxf(_value(c, "birthrate", 0.0), birthrate_max)
	var life := _value(c, "lifeexp", 0.0)
	if birthrate <= 0.0 or life <= 0.0:
		return null
	var mesh := chunk_mesh(glb_path.get_base_dir().path_join(chunk + ".glb"))
	if mesh == null:
		return null
	life = clampf(life, 0.3, 8.0)

	var p := GPUParticles3D.new()
	p.name = NAME
	p.amount = clampi(ceili(birthrate * life), 1, MAX_AMOUNT)
	p.lifetime = life
	p.one_shot = false
	p.explosiveness = 0.0
	p.local_coords = false
	p.draw_order = GPUParticles3D.DRAW_ORDER_INDEX
	p.fixed_fps = 30
	p.use_fixed_seed = true
	p.seed = seed & 0x7fffffff
	p.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	p.draw_pass_1 = mesh

	var m := ParticleProcessMaterial.new()
	m.emission_shape = ParticleProcessMaterial.EMISSION_SHAPE_BOX
	# KotOR local x and y (centimetres) are glTF local x and -z; the box takes half extents.
	var half_x := 0.005 * _value(c, "xsize", 0.0)
	var half_z := 0.005 * _value(c, "ysize", 0.0)
	m.emission_box_extents = Vector3(half_x, 0.0, half_z)
	m.direction = Vector3.UP
	m.spread = clampf(rad_to_deg(0.5 * _value(c, "spread", 0.0)), 0.0, 180.0)
	var velocity := maxf(_value(c, "velocity", 0.0), 0.0)
	var vmax := velocity + maxf(0.0, _value(c, "randvel", 0.0))
	m.initial_velocity_min = velocity
	m.initial_velocity_max = vmax
	var mass := _value(c, "mass", 0.0)
	var g := gravity_for(mass)
	m.gravity = Vector3(0.0, -g, 0.0)
	var spin := 360.0 * absf(_value(c, "particlerot", DEFAULT_REVOLUTIONS))
	m.angle_min = 0.0
	m.angle_max = 360.0
	m.angular_velocity_min = -spin
	m.angular_velocity_max = spin

	# Model scale: the middle size when the content has one, else 1.
	var s_start := _value(c, "sizestart", 0.0)
	var s_mid := _value(c, "sizemid", 0.0)
	var s_end := _value(c, "sizeend", 0.0)
	var base := clampf(s_mid, 0.02, 3.0) if s_mid > 0.0 else 1.0
	var curve := Curve.new()
	curve.min_value = 0.0
	curve.max_value = 4.0
	var r_start := clampf(s_start / s_mid, 0.0, 4.0) if s_mid > 0.0 and s_start > 0.0 else 1.0
	var r_end := clampf(s_end / s_mid, 0.0, 4.0) if s_mid > 0.0 and s_end > 0.0 else 1.0
	curve.add_point(Vector2(0.0, r_start), 0.0, 0.0, Curve.TANGENT_LINEAR, Curve.TANGENT_LINEAR)
	curve.add_point(Vector2(0.5 * FADE_START, 1.0), 0.0, 0.0, Curve.TANGENT_LINEAR, Curve.TANGENT_LINEAR)
	curve.add_point(Vector2(FADE_START, r_end), 0.0, 0.0, Curve.TANGENT_LINEAR, Curve.TANGENT_LINEAR)
	curve.add_point(Vector2(1.0, 0.0), 0.0, 0.0, Curve.TANGENT_LINEAR, Curve.TANGENT_LINEAR)
	var ramp := CurveTexture.new()
	ramp.curve = curve
	m.scale_curve = ramp
	m.scale_min = base
	m.scale_max = base
	p.set_meta(BASE_SCALE_META, base)
	p.process_material = m

	# Far enough for the flight: launch distance plus the drop, plus the rectangle.
	var reach := vmax * life + 0.5 * g * life * life + maxf(half_x, half_z) + 1.0
	p.visibility_aabb = AABB(Vector3(-reach, -reach, -reach), Vector3(2.0 * reach, 2.0 * reach, 2.0 * reach))
	return p


static func _chunks(view: Node) -> GPUParticles3D:
	if view == null:
		return null
	if view is GPUParticles3D:
		return view
	return view.find_child(NAME, true, false) as GPUParticles3D


# A clip keys the emitter: emitting = on. `size_scale` multiplies the model scale (cheap: it
# only sets scale_min/scale_max of the material, which belongs to this emitter alone).
static func drive(view: Node, on: bool, size_scale: float) -> void:
	var p := _chunks(view)
	if p == null:
		return
	p.set_meta(WANT_META, on)
	p.emitting = on and p.visible
	var m := p.process_material as ParticleProcessMaterial
	if m != null:
		var s := float(p.get_meta(BASE_SCALE_META, 1.0)) * maxf(size_scale, 0.0)
		m.scale_min = s
		m.scale_max = s


# Below tier 2 nothing is drawn (it never was); 2 draws half the chunks, 3 and up all.
static func apply_tier(view: Node, tier: int) -> void:
	var p := _chunks(view)
	if p == null:
		return
	if tier < 2:
		p.visible = false
		p.emitting = false
		return
	p.visible = true
	p.amount_ratio = 0.5 if tier == 2 else 1.0
	p.emitting = bool(p.get_meta(WANT_META, true))


## Drops the resources this script keeps in static variables (the game is quitting: they would outlive the renderer).
static func release_caches() -> void:
	_meshes.clear()
