# SPDX-License-Identifier: GPL-3.0-or-later
#
# `explosion` emitters as bursts (graphics effects, group A). A KotOR `explosion` emitter does
# nothing by itself: an animation event (`detonate`) lets it throw its birth-rate particles all
# at once, once. 474 of the 8,870 emitters of the content are such (105 models: placeables
# above all, then effect models, two creatures, a minigame model); until now `emitters.gd` drew
# none of them where a clip fires them (it drew only the sprite ones of a projectile, flash or
# script effect, as a still quad), and no chunk emitter of that kind anywhere.
#
# `attach` (a sprite emitter) and `add_chunks` (an emitter that names a chunk model) build, under
# the emitter's node, one idle view per tier group and nothing that draws until `fire`:
#   "Burst"     tier 0 and 1: CPUParticles3D, one shot, all particles at once. A sprite burst is
#               the quads of the fountain path (emitters.gd `_add_particles`); a chunk burst is
#               the chunk model as the particle mesh, thrown along the emitter's +Y in the
#               spread cone under gravity from `mass`, spinning, shrunk away at the end of its
#               life. Tier 1 adds the soft edge of the original quads.
#   Blast       tier 2 and up, on a model `root`: the grenade's parts (scripts/fx_blast.gd). Sparks
#               and chunks are the "BurstGpu" of their emitter; a fire or smoke emitter has no
#               view and starts a blast when it fires.
#   "BurstGpu"  tier 2 and up, elsewhere: the modern view of the same emitter, if it has one: GPU particles
#               for the sprite classes of fx_particles.gd (smoke, steam, cloud, fire, sparks,
#               glow; the class is read from the data as for a fountain, an `explosion` taken
#               for a fountain with one birth), and the chunk particles of
#               fx_particles_chunks.gd. Tier 2 draws 70 percent of the sprite particles and half
#               of the chunks.
# Placement and timing are the content's: the rectangle, the cone, velocity, life, the size,
# colour and alpha curves, the flipbook. The count is `birthrate` (at least one, at most
# MAX_BURST sprites and MAX_CHUNKS chunks) as in KotOR.js; reone fires one. Nothing here names
# a model or an area. Presentation only: no outcome and no timing authority.
extends RefCounted

const FX := preload("res://scripts/fx_particles.gd")
const CHUNKS_FX := preload("res://scripts/fx_particles_chunks.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const BLAST := preload("res://scripts/fx_blast.gd")

const NAME := "Burst"
const GPU_NAME := "BurstGpu"
const GROUP := "fx_bursts"
const CHUNK_META := &"cotoroid_burst_chunks"
const BLAST_ROOT_META := &"cotoroid_burst_blast_root"
const MAX_BURST := 64             # sprites of one burst
const MAX_CHUNKS := 48
const FADE_START := 0.85          # a chunk shrinks away over the last 15 percent of its life


## The modern view of burst `p` (a node named NAME), or null.
static func gpu_view(p: Node) -> GPUParticles3D:
	var parent := p.get_parent() if p != null else null
	return parent.get_node_or_null(GPU_NAME) as GPUParticles3D if parent != null else null


# One shot, all at once, idle until fired.
static func _one_shot(g: GPUParticles3D) -> void:
	g.name = GPU_NAME
	g.one_shot = true
	g.explosiveness = 1.0
	g.preprocess = 0.0
	g.emitting = false


## Gives the sprite burst `p` (CPUParticles3D, built by emitters.gd from `e` and `c` under
## `node`) its modern view and registers it. `count` is the number of particles of the burst.
## `stats` counts "bursts" and "burst_kind_<class>". Returns the class.
static func attach(node: Node3D, p: CPUParticles3D, e: Dictionary, c: Dictionary, texture: Texture2D,
		traits: Dictionary, count: float, stats: Dictionary, root: Node = null) -> String:
	var kind := FX.OTHER
	p.add_to_group(GROUP)
	var blast_kind: String = BLAST.kind_of(e, c) if root != null and not FX._disabled else BLAST.KEEP
	if blast_kind == BLAST.SPARKS:
		kind = FX.SPARKS
		var sparks := BLAST.spark_view(c, clampi(ceili(count), 1, MAX_BURST))
		_one_shot(sparks)
		sparks.set_meta("fx_kind", kind)
		node.add_child(sparks)
	elif blast_kind == BLAST.FIRE or blast_kind == BLAST.SMOKE:
		kind = FX.SMOKE if blast_kind == BLAST.SMOKE else FX.FIRE
		p.set_meta(BLAST_ROOT_META, root)
	elif not FX._disabled:
		var as_fountain := e.duplicate()
		as_fountain["update"] = "fountain"
		var info := FX.classify(as_fountain, c, traits)
		kind = info["kind"]
		var life := float(info["life"])
		if kind in FX.GPU_KINDS and life > 0.0:
			var view := FX._make_gpu(node, e, c, kind, texture, count / life, info)
			if view != null:
				_one_shot(view)
				view.set_meta("fx_kind", kind)
				node.add_child(view)
	stats["bursts"] = int(stats.get("bursts", 0)) + 1
	stats["burst_kind_" + kind] = int(stats.get("burst_kind_" + kind, 0)) + 1
	FX.ensure_watch()
	apply_tier(p, MODERN_FX.tier)
	return kind


## Builds the chunk burst of the emitter `node` (`e` names a chunk model next to `glb_path`):
## the CPU view for tiers 0 and 1 and the GPU view for tier 2 up. False when nothing is
## drawable (no model file, no mesh, no birth rate or life). `birthrate_max` is the highest rate
## a clip gives the emitter.
static func add_chunks(node: Node3D, e: Dictionary, c: Dictionary, glb_path: String,
		birthrate_max: float, stats: Dictionary, root: Node = null) -> bool:
	var chunk := str(e.get("chunk", "")).strip_edges().to_lower()
	if chunk == "" or glb_path == "":
		return false
	var birthrate := maxf(_value(c, "birthrate", 0.0), birthrate_max)
	var life := _value(c, "lifeexp", 0.0)
	if birthrate <= 0.0 or life <= 0.0:
		return false
	var mesh := CHUNKS_FX.chunk_mesh(glb_path.get_base_dir().path_join(chunk + ".glb"))
	if mesh == null:
		return false
	life = clampf(life, 0.3, 8.0)
	var count := clampi(ceili(birthrate), 1, MAX_CHUNKS)
	var seed_value := hash(String(node.name)) & 0x7fffffff

	var p := CPUParticles3D.new()
	p.name = NAME
	p.amount = count
	p.lifetime = life
	p.one_shot = true
	p.explosiveness = 1.0
	p.emitting = false
	p.local_coords = false
	p.mesh = mesh
	if "use_fixed_seed" in p:
		p.use_fixed_seed = true
		p.seed = seed_value
	p.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	var half_x := 0.005 * _value(c, "xsize", 0.0)
	var half_z := 0.005 * _value(c, "ysize", 0.0)
	p.emission_shape = CPUParticles3D.EMISSION_SHAPE_BOX
	p.emission_box_extents = Vector3(half_x, 0.0, half_z)
	p.direction = Vector3.UP
	p.spread = clampf(rad_to_deg(0.5 * _value(c, "spread", 0.0)), 0.0, 180.0)
	var velocity := maxf(_value(c, "velocity", 0.0), 0.0)
	var vmax := velocity + maxf(0.0, _value(c, "randvel", 0.0))
	p.initial_velocity_min = velocity
	p.initial_velocity_max = vmax
	var mass := _value(c, "mass", 0.0)
	var g := CHUNKS_FX.gravity_for(mass)
	p.gravity = Vector3(0.0, -g, 0.0)
	var spin := 360.0 * absf(_value(c, "particlerot", CHUNKS_FX.DEFAULT_REVOLUTIONS))
	p.angle_min = 0.0
	p.angle_max = 360.0
	p.angular_velocity_min = -spin
	p.angular_velocity_max = spin
	var s_mid := _value(c, "sizemid", 0.0)
	var base := clampf(s_mid, 0.02, 3.0) if s_mid > 0.0 else 1.0
	p.scale_amount_min = base
	p.scale_amount_max = base
	var curve := Curve.new()
	curve.add_point(Vector2(0.0, 1.0), 0.0, 0.0, Curve.TANGENT_LINEAR, Curve.TANGENT_LINEAR)
	curve.add_point(Vector2(FADE_START, 1.0), 0.0, 0.0, Curve.TANGENT_LINEAR, Curve.TANGENT_LINEAR)
	curve.add_point(Vector2(1.0, 0.0), 0.0, 0.0, Curve.TANGENT_LINEAR, Curve.TANGENT_LINEAR)
	p.scale_amount_curve = curve
	var reach := vmax * life + 0.5 * g * life * life + maxf(half_x, half_z) + 1.0
	p.visibility_aabb = AABB(Vector3(-reach, -reach, -reach), Vector3(2.0 * reach, 2.0 * reach, 2.0 * reach))
	p.set_meta(CHUNK_META, true)
	p.add_to_group(GROUP)
	node.add_child(p)

	var view: GPUParticles3D = null
	if root != null and not FX._disabled:
		view = BLAST.chunk_view(c, mesh, bool(BLAST.survey(root)["hot"]), count)
	else:
		view = CHUNKS_FX.make(e, c, glb_path, seed_value, birthrate_max)
	if view != null:
		_one_shot(view)
		view.amount = count
		node.add_child(view)
	stats["bursts"] = int(stats.get("bursts", 0)) + 1
	stats["burst_kind_chunk"] = int(stats.get("burst_kind_chunk", 0)) + 1
	FX.ensure_watch()
	apply_tier(p, MODERN_FX.tier)
	return true


static func _value(c: Dictionary, key: String, fallback: float) -> float:
	var v: Variant = c.get(key, null)
	if v is Array and not v.is_empty():
		return float(v[0])
	return fallback


## Shows the right view of burst `p` at `tier`: the GPU view from tier 2 when there is one, else
## the CPU one, which from tier 1 has the soft edge of the modern quads.
static func apply_tier(p: Node, tier: int) -> void:
	var cpu := p as CPUParticles3D
	if cpu == null or not is_instance_valid(cpu):
		return
	var view := gpu_view(cpu)
	var use_gpu := tier >= 2 and (view != null or cpu.has_meta(BLAST_ROOT_META))
	FX.set_soft(cpu.mesh as QuadMesh, tier >= 1)
	cpu.visible = not use_gpu
	if use_gpu and cpu.emitting:
		cpu.emitting = false
	if view != null:
		view.visible = use_gpu
		var chunks := bool(cpu.get_meta(CHUNK_META, false))
		view.amount_ratio = (0.5 if chunks else 0.7) if tier == 2 else 1.0
		if not use_gpu and view.emitting:
			view.emitting = false


## Throws burst `p` (a node named NAME) now, in the view its tier draws. False when `p` is null.
static func fire(p: Node) -> bool:
	var cpu := p as CPUParticles3D
	if cpu == null or not is_instance_valid(cpu):
		return false
	if MODERN_FX.tier >= 2 and cpu.has_meta(BLAST_ROOT_META):
		BLAST.ignite(cpu.get_parent() as Node3D, cpu.get_meta(BLAST_ROOT_META))
		return true
	var view := gpu_view(cpu)
	var target: Node = view if view != null and MODERN_FX.tier >= 2 else cpu
	if target.is_inside_tree():
		target.call("restart")
	target.set("emitting", true)
	return true


## Whether the burst's view for the current tier is still throwing.
static func is_firing(p: Node) -> bool:
	var cpu := p as CPUParticles3D
	if cpu == null:
		return false
	var view := gpu_view(cpu)
	return bool(cpu.emitting) or (view != null and bool(view.emitting))
