# SPDX-License-Identifier: GPL-3.0-or-later
#
# What a detonation shows at tier 2 and up ("none of the explosion debris
# looks right", the grenade looks great): the grenade's parts (scripts/explosion_fx.gd) in place of
# the sprites and small models of the emitters a clip fires. Tiers 0 and 1 keep the content's own
# view (scripts/fx_burst.gd). Each `explosion` emitter is read for what it stands for:
#   chunk   it names a chunk model
#   spark   motion-blurred, or additive, small and thrown
#   fire    additive and big or short-lived; or a few bright sprites that stay where they are
#   smoke   any other sprite big enough to be a cloud
#   keep    a small sprite that is none of these: the sprite view stays
# Where a part goes and how fast comes from the emitter (its place, rectangle, velocity, cone and
# count); how it looks comes from the grenade, a designed reading. A chunk's size controllers are
# not used: in the content they are 0.01 to 0.1, and at that scale a thrown model cannot be seen.
#   `survey`       what the model's emitters add up to: hot (anything fire or spark), the radius
#                  of its fireball (from the largest cloud size) and the colour of its smoke
#   `spark_view`   grenade sparks with the emitter's count, speed and cone
#   `chunk_view`   on a hot model the grenade's hot shards; on a cold one (a rockfall) the chunk
#                  model, under real gravity, at most MAX_CHUNK metres long
#   `ignite`       a fire or smoke emitter's detonation: one ExplosionFx with no sparks or debris
#                  of its own (the spark and chunk emitters throw those), or on a cold model a dust
#                  cloud with no fire. Many emitters fire at one moment, and a raymarched volume
#                  is not cheap: one within MERGE_S seconds and MERGE_M metres of another of the
#                  same model is dropped, and a model has at most MAX_LIVE at once.
# This node is the clock of one ignited blast. Presentation only: nothing here decides an outcome.
extends Node3D

const EXPLOSION := preload("res://scripts/explosion_fx.gd")
const SHARD := preload("res://shaders/fx_explosion_shard.gdshader")
const SPARK := preload("res://shaders/fx_explosion_spark.gdshader")

const SURVEY_META := &"cotoroid_blast_survey"
const CHUNK := "chunk"
const SPARKS := "spark"
const FIRE := "fire"
const SMOKE := "smoke"
const KEEP := "keep"
const MIN_CLOUD := 0.5            # content size: a smaller sprite is no cloud
const SPARK_SIZE := 0.5           # content size: an additive sprite up to here can be a spark
const GRAVITY := 9.8
const MAX_SPARK_CONE := 120.0     # degrees: a machine's sparks do not go into the floor
const MAX_CHUNK := 0.6            # metres
const LIFE := 2.4
const MERGE_S := 0.4
const MERGE_M := 1.8
const MAX_LIVE := 2

## The core's clock is held: every blast stands still (scripts/detonation.gd sets it each frame).
static var clock_held := false
static var _recent: Array = []    # [model instance id, position, msec]

var _fx: Node3D


static func _value(c: Dictionary, key: String, fallback := 0.0) -> float:
	var v: Variant = c.get(key, null)
	if v is Array and not v.is_empty():
		return float(v[0])
	return fallback


static func _peak_size(c: Dictionary) -> float:
	return maxf(_value(c, "sizestart"), maxf(_value(c, "sizemid"), _value(c, "sizeend")))


static func _brightness(c: Dictionary) -> float:
	var v: Variant = c.get("colorstart", null)
	if v is Array and v.size() >= 3:
		return maxf(float(v[0]), maxf(float(v[1]), float(v[2])))
	return 1.0


## What an `explosion` emitter stands for.
static func kind_of(e: Dictionary, c: Dictionary) -> String:
	if str(e.get("chunk", "")).strip_edges() != "":
		return CHUNK
	var additive := str(e.get("blend", "")) == "lighten"
	var size := _peak_size(c)
	var speed := _value(c, "velocity")
	if str(e.get("render", "")) == "motion_blur" or (additive and size <= SPARK_SIZE and speed >= 1.0):
		return SPARKS
	if size < MIN_CLOUD:
		return KEEP
	if additive or (speed <= 0.0 and _value(c, "birthrate") <= 5.0 and _brightness(c) >= 0.4):
		return FIRE
	return SMOKE


static func _kotor(node: Node) -> Dictionary:
	var extras: Variant = node.get_meta("extras", {})
	var kotor: Variant = extras.get("kotor", {}) if extras is Dictionary else {}
	return kotor if kotor is Dictionary else {}


## What the `explosion` emitters of `root` add up to; read once, kept on the root.
static func survey(root: Node) -> Dictionary:
	if root.has_meta(SURVEY_META):
		return root.get_meta(SURVEY_META)
	var hot := false
	var peak := 0.0
	var smoke := Color(0, 0, 0, 0)
	var weight := 0.0
	for node in _explosion_emitters(root, []):
		var kotor := _kotor(node)
		var e: Dictionary = kotor.get("emitter", {})
		var c: Dictionary = kotor.get("static_controllers", {})
		var kind := kind_of(e, c)
		if kind == SPARKS or kind == FIRE:
			hot = true
		if kind == FIRE or kind == SMOKE:
			peak = maxf(peak, _peak_size(c))
		var v: Variant = c.get("colorstart", null)
		if kind == SMOKE and v is Array and v.size() >= 3:
			smoke += Color(float(v[0]), float(v[1]), float(v[2]), 0.0)
			weight += 1.0
	var out := {"hot": hot, "radius": clampf(0.2 + 0.2 * peak, 0.5, 2.0),
		"smoke": Color(smoke.r / weight, smoke.g / weight, smoke.b / weight) if weight > 0.0 else EXPLOSION.DEFAULT_SMOKE}
	root.set_meta(SURVEY_META, out)
	return out


static func _explosion_emitters(node: Node, out: Array) -> Array:
	var kotor := _kotor(node)
	if str(kotor.get("type", "")) == "emitter" and str(kotor.get("emitter", {}).get("update", "")) == "explosion":
		out.append(node)
	for child in node.get_children():
		_explosion_emitters(child, out)
	return out


static func _one_shot_particles(amount: int, life: float, reach: float) -> GPUParticles3D:
	var p := GPUParticles3D.new()
	p.amount = amount
	p.lifetime = life
	p.one_shot = true
	p.explosiveness = 1.0
	p.emitting = false
	p.local_coords = false
	p.randomness = 0.5
	p.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	p.visibility_aabb = AABB(-Vector3.ONE * reach, Vector3.ONE * reach * 2.0)
	return p


static func _thrown(c: Dictionary, cone: float) -> ParticleProcessMaterial:
	var m := ParticleProcessMaterial.new()
	m.emission_shape = ParticleProcessMaterial.EMISSION_SHAPE_BOX
	m.emission_box_extents = Vector3(0.005 * _value(c, "xsize"), 0.0, 0.005 * _value(c, "ysize"))
	m.direction = Vector3.UP
	m.spread = minf(rad_to_deg(0.5 * _value(c, "spread")), cone)
	var velocity := maxf(_value(c, "velocity"), 0.5)
	m.initial_velocity_min = velocity
	m.initial_velocity_max = velocity + maxf(_value(c, "randvel"), 0.0)
	m.gravity = Vector3(0.0, -GRAVITY, 0.0)
	return m


## Grenade sparks with the emitter's count, speed and cone.
static func spark_view(c: Dictionary, count: int) -> GPUParticles3D:
	var life := clampf(_value(c, "lifeexp"), 0.5, 1.2)
	var m := _thrown(c, MAX_SPARK_CONE)
	m.damping_min = 0.4
	m.damping_max = 1.2
	m.particle_flag_align_y = true
	m.scale_min = 0.6
	m.scale_max = 1.25
	m.scale_curve = EXPLOSION._curve([Vector2(0.0, 1.0), Vector2(0.7, 0.85), Vector2(1.0, 0.0)])
	m.color_ramp = EXPLOSION._ramp([0.0, 0.18, 0.55, 1.0], [
		Color(6.0, 4.8, 2.4, 1.0), Color(4.2, 1.6, 0.25, 1.0),
		Color(2.2, 0.4, 0.04, 0.85), Color(0.6, 0.06, 0.0, 0.0)])
	var p := _one_shot_particles(count, life, m.initial_velocity_max * life + 2.0)
	p.process_material = m
	var quad := QuadMesh.new()
	quad.size = Vector2(0.05, 0.6)
	var sm := ShaderMaterial.new()
	sm.shader = SPARK
	quad.material = sm
	p.draw_pass_1 = quad
	return p


## On a hot model the grenade's hot shards, else the chunk model `mesh`.
static func chunk_view(c: Dictionary, mesh: Mesh, hot: bool, count: int) -> GPUParticles3D:
	var life := clampf(_value(c, "lifeexp"), 1.3, 2.0) if hot else clampf(_value(c, "lifeexp"), 0.3, 8.0)
	var m := _thrown(c, 180.0)
	m.angle_min = -180.0
	m.angle_max = 180.0
	m.angular_velocity_min = -720.0
	m.angular_velocity_max = 720.0
	m.scale_curve = EXPLOSION._curve([Vector2(0.0, 1.0), Vector2(0.85, 1.0), Vector2(1.0, 0.0)])
	var p := _one_shot_particles(count, life, m.initial_velocity_max * life + 0.5 * GRAVITY * life * life + 2.0)
	if hot:
		m.scale_min = 0.5
		m.scale_max = 1.4
		# Glowing red-orange as it leaves the blast, dark in a few tenths of a second.
		m.color_ramp = EXPLOSION._ramp([0.0, 0.2, 0.45, 1.0], [
			Color(2.2, 0.55, 0.08, 1.0), Color(0.9, 0.12, 0.02, 1.0), Color(0.12, 0.015, 0.0, 1.0), Color(0, 0, 0, 1.0)])
		var material := ShaderMaterial.new()
		material.shader = SHARD
		var shard := EXPLOSION._shard_mesh().duplicate() as ArrayMesh
		shard.surface_set_material(0, material)
		p.draw_pass_1 = shard
	else:
		var longest := mesh.get_aabb().get_longest_axis_size()
		var s := minf(1.0, MAX_CHUNK / longest) if longest > 0.0 else 1.0
		m.scale_min = 0.7 * s
		m.scale_max = s
		p.draw_pass_1 = mesh
	p.process_material = m
	return p


# A blast of this model that is near enough in place and time, or too many alive: no new one.
static func _admit(root: Node, at: Vector3, now: int) -> bool:
	var id := root.get_instance_id()
	var live := 0
	var kept: Array = []
	var admit := true
	for r in _recent:
		if now - int(r[2]) > int(LIFE * 1000.0):
			continue
		kept.append(r)
		if int(r[0]) != id:
			continue
		live += 1
		if now - int(r[2]) <= int(MERGE_S * 1000.0) and (r[1] as Vector3).distance_to(at) <= MERGE_M:
			admit = false
	_recent = kept
	if not admit or live >= MAX_LIVE:
		return false
	_recent.append([id, at, now])
	return true


## A fire or smoke emitter `node` of the model `root` has detonated. The new blast, or null when
## this one merges into another.
static func ignite(node: Node3D, root: Node) -> Node3D:
	if not node.is_inside_tree() or root == null:
		return null
	var at := node.global_position
	if not _admit(root, at, Time.get_ticks_msec()):
		return null
	var info := survey(root)
	var radius := float(info["radius"])
	var hot := bool(info["hot"])
	var smoke: Color = info["smoke"]
	# The content's colour, darkened as the grenade's is.
	var tint := Color(0.13, 0.12, 0.11).lerp(smoke * 0.5, 0.4 if hot else 0.8)
	var fx: Node3D = EXPLOSION.new()
	fx.build({"kind": "explosion", "radius": radius, "fire": EXPLOSION.DEFAULT_FIRE, "smoke": smoke, "light": hot,
		"life": LIFE, "scorch": false, "smoke_tint": tint,
		"parts": {"fire": hot, "sparks": false, "debris": false, "dust": true, "wave": false}})
	var blast: Node3D = load("res://scripts/fx_blast.gd").new()
	blast.name = "Blast"
	blast.add_child(fx)
	blast._fx = fx
	var parent: Node = root.get_parent() if root.get_parent() != null else root
	parent.add_child(blast)
	blast.global_position = at - Vector3(0.0, radius * 0.6, 0.0)
	return blast


func _process(delta: float) -> void:
	_fx.call("set_held", clock_held)
	if not _fx.call("advance", delta):
		queue_free()


## Drops the resources this script keeps in static variables (the game is quitting).
static func release_caches() -> void:
	_recent.clear()
