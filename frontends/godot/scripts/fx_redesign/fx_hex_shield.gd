# SPDX-License-Identifier: GPL-3.0-or-later
#
# M7 hex shield of the effects redesign: the look an
# energy shield (a `forceshields.2da` row) draws instead of its content model while
# MODERN_FX.redesign() is true. Cyan hexagon cells (shaders/fx_hex_shield.gdshader) wrapped round
# the holder's body: each visible mesh of the body gets a twin drawn a few centimetres off it
# (same mesh, skin and skeleton, so it moves with the body; "around the body
# rather than a sphere"). With no body to wrap (a stub world) it is a sphere round the chest: edges, rim, scan line, raise from the emitter, hit ripples where
# the holder is hit, a cascade collapse when it ends. visual_fx.gd builds and owns it (the same
# record as a content visual: `advance(dt)`, `set_held(held)`, plus `begin_end()` for the collapse).
# Presentation only; nothing here decides an outcome.
#
# API:
#   build(spec)          spec: radius (m), centre_y (m above the feet), dense (bool: an all-damage
#                        shield: white-cyan, denser cells), emitter (Vector3, local), mask (int, the
#                        damage types it soaks; 0 = unknown, soaks every hit), lights (the M9 pool or null),
#                        body (the holder's Node3D: the shield wraps it; absent or meshless: the sphere),
#                        exclude (Array of Node3D under the body left out of the wrap: the held weapons;
#                        added for the body mode)
#   advance(dt) -> bool  false when finished (the collapse is over)
#   set_held(held)       frozen while the game clock is held
#   hit(from_dir)        a ripple where `from_dir` (a world direction from the centre) strikes it;
#                        false when the hit was not drawn (a cap; counted)
#   soaks(damage_type)   whether a hit of that type ripples (mask 0 soaks every type)
#   begin_end() -> s     starts the collapse; returns how long until the node may be freed
#   stats() / counts     the numbers the board and the smoke read
#   envelops_point(p)    whether the raised sphere surrounds world point `p` (brief 10 rule 2: the
#                        shield joins power_fx.gd ENVELOP_GROUP, and a Force aura on the creature
#                        inside hides while it stands)
# Tiers (4.2): 1 sphere, edges, rim, soak flash; 2 + sparks; 3 + scan line and twinkle; 4 + the ripple
# travelling across the sphere and the collapse sparks at full count. Every cap counts what it refuses.
extends Node3D

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const SHADER := preload("res://scripts/fx_redesign/shaders/fx_hex_shield.gdshader")
## power_fx.gd ENVELOP_GROUP (the same name; a preload of the runner here would be circular).
const ENVELOP_GROUP := &"fx_envelops"

const CELL_M := 0.09
const DENSE_CELL_M := 0.065
## Body mode: smaller cells (the body is a smaller surface than the sphere), how far the twins stand
## off the body, and the radius the cells wrap round its upright axis at.
const BODY_CELL_M := 0.06
const BODY_DENSE_CELL_M := 0.045
const BODY_GROW_M := 0.035
const BODY_WRAP_R := 0.2
const BODY_HIT_R := 0.25     # a hit ripples this far from the body's axis, towards the attacker
## The soaks-everything tint of 4.2 (white-cyan); energy-only shields use tech_shield.
const ALL_DAMAGE_TINT := Color("#C8F6FF")
const RAISE_S := 0.3
const COLLAPSE_S := 0.4
const END_TAIL_S := 0.35     # the collapse sparks and light finish
const MAX_HITS := 4
const MAX_SPARK_BURSTS := 24 # live at once over every shield; a burst refused is counted
const SPARK_LIFE := 0.5
const HIT_LIFE := 0.8

## Counted over every shield (read by the smoke and the board).
static var counts := {"built": 0, "hits": 0, "hits_unsoaked": 0, "hits_recycled": 0, "sparks": 0, "sparks_refused": 0, "pops": 0}
static var _warned := false
static var _live_bursts := 0

## kept by visual_fx.gd: marks this record as a lasting aura for the board's stand-in check.
var kind := "aura"
var spec := {}
var lights: Node = null
var age := 0.0
var held := false
var ended := false
var _t := 0.0
var _raise := 0.0
var _collapse := -1.0
var _end_left := 0.0
var _radius := 0.85
var _mat: ShaderMaterial
var _mesh: MeshInstance3D
var _body: Node3D = null
var _twins: Array = []               # [original MeshInstance3D, twin MeshInstance3D]
## The same shader drawing front faces only: the twins hug the body, so their back faces would
## double the cells on the far side.
static var _body_shader: Shader = null
var _hits: Array[Dictionary] = []    # {local: Vector3, age: float}
var _bursts: Array[Dictionary] = []  # {node, left}


func build(wanted: Dictionary) -> void:
	spec = wanted
	_radius = float(spec.get("radius", 0.85))
	var dense := bool(spec.get("dense", false))
	var body: Variant = spec.get("body", null)
	if is_instance_valid(body) and body is Node3D and _wrap(body as Node3D, dense):
		lights = spec.get("lights", null)
		counts["built"] += 1
		add_to_group(ENVELOP_GROUP)
		_push()
		return
	var sphere := SphereMesh.new()
	sphere.radius = _radius
	sphere.height = _radius * 2.0
	sphere.radial_segments = 24 if MODERN_FX.tier >= 3 else 16
	sphere.rings = 12 if MODERN_FX.tier >= 3 else 8
	_mat = ShaderMaterial.new()
	_mat.shader = SHADER
	var tint: Color = ALL_DAMAGE_TINT if dense else PALETTE.TECH_SHIELD
	_mat.set_shader_parameter("tint", tint)
	_mat.set_shader_parameter("cell_scale", 1.0 / (DENSE_CELL_M if dense else CELL_M))
	_mat.set_shader_parameter("edge_alpha", 0.14 if dense else 0.1)
	_mat.set_shader_parameter("radius", _radius)
	_mat.set_shader_parameter("clip_y", -float(spec.get("centre_y", 1.0)) + 0.05)
	_mat.set_shader_parameter("emitter", spec.get("emitter", Vector3(0.0, -0.3 * _radius, 0.45 * _radius)))
	_mat.render_priority = 1
	_mesh = MeshInstance3D.new()
	_mesh.mesh = sphere
	_mesh.material_override = _mat
	_mesh.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	add_child(_mesh)
	lights = spec.get("lights", null)
	counts["built"] += 1
	add_to_group(ENVELOP_GROUP)
	_push()


## Body mode: the shield's twins on every visible mesh of `body`. False when it has none.
func _wrap(body: Node3D, dense: bool) -> bool:
	if _body_shader == null:
		_body_shader = Shader.new()
		_body_shader.code = SHADER.code.replace("cull_disabled", "cull_back")
	_mat = ShaderMaterial.new()
	_mat.shader = _body_shader
	_mat.set_shader_parameter("tint", ALL_DAMAGE_TINT if dense else PALETTE.TECH_SHIELD)
	_mat.set_shader_parameter("cell_scale", 1.0 / (BODY_DENSE_CELL_M if dense else BODY_CELL_M))
	_mat.set_shader_parameter("edge_alpha", 0.16 if dense else 0.12)
	_mat.set_shader_parameter("radius", _radius)
	_mat.set_shader_parameter("clip_y", -100.0)
	_mat.set_shader_parameter("emitter", spec.get("emitter", Vector3(0.0, -0.3 * _radius, 0.2)))
	_mat.set_shader_parameter("body_mode", 1.0)
	_mat.set_shader_parameter("grow", BODY_GROW_M * (_radius / 0.85))
	_mat.set_shader_parameter("wrap_r", BODY_WRAP_R)
	_mat.set_shader_parameter("contact_on", 0.0)
	_mat.render_priority = 1
	var excluded: Array = []
	for n in spec.get("exclude", []):
		if is_instance_valid(n) and n is Node3D:
			excluded.append(n)
	for found in body.find_children("*", "MeshInstance3D", true, false):
		var mi := found as MeshInstance3D
		if mi == null or mi.mesh == null or not (mi.mesh is ArrayMesh) or mi.get_parent() == null or mi.has_meta("shell_twin"):
			continue
		if not mi.is_visible_in_tree() or _under_any(mi, excluded):
			continue
		var twin := MeshInstance3D.new()
		twin.name = "HexShieldTwin"
		twin.set_meta("shell_twin", true)
		twin.mesh = mi.mesh
		twin.skin = mi.skin
		twin.skeleton = mi.skeleton
		twin.transform = mi.transform
		twin.layers = mi.layers
		twin.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		twin.material_override = _mat
		mi.get_parent().add_child(twin)
		_twins.append([mi, twin])
	if _twins.is_empty():
		_mat = null
		return false
	_body = body
	return true


## Whether `node` is one of `roots` or under one.
static func _under_any(node: Node, roots: Array) -> bool:
	for r in roots:
		if node == r or (r as Node).is_ancestor_of(node):
			return true
	return false


## "body" when the shield wraps its holder, "sphere" otherwise.
func mode() -> String:
	return "body" if not _twins.is_empty() else "sphere"


## The holder's mid-body frame (body mode): at this node, turned with the body, unscaled.
func _frame() -> Transform3D:
	var basis := Basis()
	if _body != null and is_instance_valid(_body) and _body.is_inside_tree():
		basis = _body.global_basis.orthonormalized()
	return Transform3D(basis, global_position if is_inside_tree() else position)


## Whether the shield, raised and not collapsing, surrounds world point `p` (the creature's chest).
func envelops_point(p: Vector3) -> bool:
	if ended or _collapse >= 0.0 or _raise <= 0.0 or not is_inside_tree():
		return false
	return global_position.distance_to(p) <= _radius


func set_held(h: bool) -> void:
	held = h


func soaks(damage_type: int) -> bool:
	var mask := int(spec.get("mask", 0))
	return mask == 0 or (mask & damage_type) != 0 or damage_type == 0


## A ripple where a hit from world direction `from_dir` strikes the sphere.
func hit(from_dir: Vector3) -> bool:
	if ended or _collapse >= 0.0:
		return false
	var dir := from_dir.normalized() if from_dir.length() > 0.001 else Vector3.FORWARD
	var local := dir * _radius
	var at_world := to_global(local) if is_inside_tree() else local
	if not _twins.is_empty():
		# Body mode: on the body's side the hit came from, in the body's frame.
		var f := _frame()
		local = (f.basis.inverse() * dir) * BODY_HIT_R
		at_world = f * local
	if _hits.size() >= MAX_HITS:
		_hits.remove_at(0)
		counts["hits_recycled"] += 1
	_hits.append({"local": local, "age": 0.0})
	counts["hits"] += 1
	if MODERN_FX.tier >= 2:
		_spark(at_world, 6 if MODERN_FX.tier == 2 else (9 if MODERN_FX.tier == 3 else 12), 1.6)
	_push()
	return true


## Starts the collapse (the cells drop out top to bottom in 0.4 s, a pop of sparks, a flash).
func begin_end() -> float:
	if _collapse >= 0.0:
		return _end_left
	_collapse = 0.0
	_end_left = COLLAPSE_S + END_TAIL_S
	counts["pops"] += 1
	if MODERN_FX.tier >= 2:
		var shell_r := BODY_HIT_R if not _twins.is_empty() else _radius
		_spark(global_position, 10 if MODERN_FX.tier == 2 else (14 if MODERN_FX.tier == 3 else 20), 2.4, shell_r)
	if lights != null and is_instance_valid(lights) and lights.has_method("flash"):
		lights.flash(global_position, PALETTE.TECH_SHIELD, 1.5, 3.0, 0.0, 0.03, 0.05, false)
	return _end_left


func advance(delta: float) -> bool:
	if held:
		delta = 0.0
	age += delta
	_t += delta
	_raise = minf(1.0, _raise + delta / RAISE_S)
	for i in range(_hits.size() - 1, -1, -1):
		_hits[i]["age"] = float(_hits[i]["age"]) + delta
		if float(_hits[i]["age"]) > HIT_LIFE:
			_hits.remove_at(i)
	for i in range(_bursts.size() - 1, -1, -1):
		var b: Dictionary = _bursts[i]
		b["left"] = float(b["left"]) - delta
		if float(b["left"]) <= 0.0:
			_free_burst(b)
			_bursts.remove_at(i)
	if _collapse >= 0.0:
		_collapse += delta
		_end_left -= delta
		if _end_left <= 0.0:
			ended = true
			return false
	if not _twins.is_empty():
		if _body == null or not is_instance_valid(_body) or not _body.is_inside_tree():
			ended = true
			return false
		# A twin follows its original's visibility (Variant first: a freed mesh errors on a typed read).
		for pair in _twins:
			var original: Variant = pair[0]
			var twin: Variant = pair[1]
			if is_instance_valid(original) and is_instance_valid(twin):
				(twin as MeshInstance3D).visible = (original as MeshInstance3D).is_visible_in_tree()
	_push()
	return true


func stats() -> Dictionary:
	return {"hits_live": _hits.size(), "bursts": _bursts.size(), "raise": _raise, "collapse": _collapse, "radius": _radius,
		"mode": mode(), "twins": _twins.size()}


func _exit_tree() -> void:
	for b in _bursts:
		_free_burst(b)
	_bursts.clear()
	for pair in _twins:
		var twin: Variant = pair[1]
		if is_instance_valid(twin):
			if twin.get_parent() != null:
				twin.get_parent().remove_child(twin)
			twin.free()
	_twins.clear()


func _push() -> void:
	if _mat == null:
		return
	_mat.set_shader_parameter("t", _t)
	if not _twins.is_empty():
		_mat.set_shader_parameter("frame", Projection(_frame().affine_inverse()))
	_mat.set_shader_parameter("raise", _raise)
	_mat.set_shader_parameter("collapse", clampf(_collapse / COLLAPSE_S, 0.0, 1.0) if _collapse >= 0.0 else 0.0)
	_mat.set_shader_parameter("scan_on", 1.0 if MODERN_FX.tier >= 3 else 0.0)
	_mat.set_shader_parameter("wave_on", 1.0 if MODERN_FX.tier >= 4 else 0.0)
	for i in MAX_HITS:
		var v := Vector4(0.0, 0.0, 0.0, -1.0)
		if i < _hits.size():
			var l: Vector3 = _hits[i]["local"]
			v = Vector4(l.x, l.y, l.z, float(_hits[i]["age"]))
		_mat.set_shader_parameter("hit%d" % i, v)


# A short spray of sparks off the shield surface at world `at` (CPU particles: no GPU particles at
# tier 1, and this runs only from tier 2). `spread` is the radius it is thrown from (0: a point).
func _spark(at: Vector3, amount: int, speed: float, shell := 0.0) -> void:
	if _live_bursts >= MAX_SPARK_BURSTS or not is_inside_tree():
		counts["sparks_refused"] += 1
		if not _warned:
			_warned = true
			push_warning("fx_hex_shield: the cap on live spark bursts is reached; what it turns away is counted in counts.sparks_refused")
		return
	var p := CPUParticles3D.new()
	p.one_shot = true
	p.amount = maxi(amount, 1)
	p.lifetime = SPARK_LIFE
	p.explosiveness = 1.0
	p.direction = Vector3.UP
	p.spread = 180.0
	p.initial_velocity_min = speed * 0.5
	p.initial_velocity_max = speed
	p.gravity = Vector3(0.0, -2.0, 0.0)
	p.damping_min = 1.0
	p.damping_max = 2.0
	p.scale_amount_min = 0.5
	p.scale_amount_max = 1.0
	if shell > 0.0:
		p.emission_shape = CPUParticles3D.EMISSION_SHAPE_SPHERE_SURFACE
		p.emission_sphere_radius = shell
	var quad := QuadMesh.new()
	quad.size = Vector2(0.025, 0.025)
	var m := StandardMaterial3D.new()
	m.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	m.blend_mode = BaseMaterial3D.BLEND_MODE_ADD
	m.billboard_mode = BaseMaterial3D.BILLBOARD_ENABLED
	m.albedo_color = PALETTE.TECH_SHIELD * 1.6
	quad.material = m
	p.mesh = quad
	p.top_level = true
	add_child(p)
	p.global_position = at
	p.emitting = true
	_live_bursts += 1
	counts["sparks"] += amount
	_bursts.append({"node": p, "left": SPARK_LIFE + 0.1})


func _free_burst(b: Dictionary) -> void:
	_live_bursts = maxi(_live_bursts - 1, 0)
	var n: Variant = b.get("node")
	if is_instance_valid(n) and n is Node:
		(n as Node).queue_free()
