# SPDX-License-Identifier: GPL-3.0-or-later
#
# The looks of the grenade families (ADR-0026 am. 30): scripts/explosion_fx.gd draws one fireball for
# every explosion; a grenade is told apart here by its family, which visual_fx.gd takes from the
# effect's VFX_FNF_GRENADE_* name (`explosion_fx.gd family_of`). Presentation only: nothing here
# decides an outcome, and nothing reads game content.
#
#   frag      today's fireball (this file is not used)
#   thermal   the fireball, bigger and hotter: a white-hot orb in the core, a hard shock ring on the
#             floor, a second throw of debris, a longer flash
#   plasma    the fireball in blue, violet and blue-white (shaders/fx_grenade_plasma.gdshader), little
#             smoke, an electric orb, a few arcs, blue sparks
#   cryo      no fire: a white-blue flash and orb, a burst of ice shards, a cold mist along the floor
#             that lingers, a few puffs of mist, frost glints, cool light
#   ion       no fire, no lightning: a cyan-teal EMP dome and ground ring, a soft pop, short curly filaments
#             crawling over the ground, a few teal sparks
#   stun      a flash-bang: a white strobe of three flickers, a pressure ring and a dust kick, a short haze
#   sonic     no fire: pulses of rings along the floor, a faint banded shell, dust kicked up from the
#             floor, muted colours
#   gas       a dull pop, then a murky olive-green cloud with dark cores (normal blending, not additive)
#             and a dark haze on the floor for about five seconds
#   adhesive  an amber splat: blobs that fly out and arc down, strands, a goo puddle on the floor that
#             spreads and fades
#
# `prepare` (fire-based families, before explosion_fx.gd builds its parts) and `make` (all families,
# after) are called by explosion_fx.gd; `drive(t)` runs from its `advance`. Tiers: below FULL
# (`cheap`) every family draws about half the particles, fewer arcs and a cheaper mist; the build never
# needs a tier above LOW (tier 0 never reaches here). Particles go through the host's `_particles_node`,
# so `set_held` freezes them with the rest.
extends RefCounted

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const FX_LIGHTNING := preload("res://scripts/fx_lightning.gd")
const GLARE := preload("res://shaders/fx_explosion_glare.gdshader")
const SPARK := preload("res://shaders/fx_explosion_spark.gdshader")
const RING := preload("res://shaders/fx_grenade_ring.gdshader")
const ORB := preload("res://shaders/fx_grenade_orb.gdshader")
const PUDDLE := preload("res://shaders/fx_grenade_puddle.gdshader")
const SOLID := preload("res://shaders/fx_grenade_solid.gdshader")
const GLINT := preload("res://shaders/fx_grenade_glint.gdshader")
const PLASMA_VOLUME := preload("res://shaders/fx_grenade_plasma.gdshader")
const FILAMENT := preload("res://shaders/fx_grenade_filament.gdshader")
const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const DISTORT := preload("res://scripts/fx_redesign/fx_distortion.gd")
const SMALL := preload("res://scripts/fx_small.gd")
## The stasis look's shell shader (mode 1, crystal facets): the cryo orb wears it in the redesign.
const FROST := preload("res://shaders/status_body.gdshader")

## The ion colour: cyan-teal, the same as ION_COLOUR in scripts/fx_beam_styles.gd (the ion ray).
const ION_COLOUR := Color(0.3, 0.95, 0.9)

## Families that replace the fireball. They leave no burn mark (`spec.no_scorch`).
const SPECIAL := ["cryo", "ion", "stun", "sonic", "gas", "adhesive"]
## Families that keep the fireball and change it.
const FIRE_BASED := ["thermal", "plasma"]
## Seconds each family lasts (the effect is kept this long).
const LIFE := {
	"thermal": 3.0, "plasma": 2.4, "cryo": 3.4, "ion": 1.9, "stun": 1.6,
	"sonic": 2.2, "gas": 5.8, "adhesive": 3.6,
}

var host
var family := ""
var r := 1.0
var cheap := false

var _lights: Array[Dictionary] = []
var _glares: Array[Dictionary] = []
var _orbs: Array[Dictionary] = []
var _rings: Array[Dictionary] = []
var _bolts: Array[Dictionary] = []
var _fils: Array[Dictionary] = []
var _mist := {}
var _puddle := {}
var _refr: Array[Dictionary] = []       # sonic, redesign: screen-bending rings that follow the floor pulses
var _small: Node = null
var _last_t := 0.0
var _rng := RandomNumberGenerator.new()

static var _ex_script = null


static func is_special(name: String) -> bool:
	return SPECIAL.has(name)


static func is_fire_based(name: String) -> bool:
	return FIRE_BASED.has(name)


static func _ex():
	if _ex_script == null:
		_ex_script = load("res://scripts/explosion_fx.gd")
	return _ex_script


static func release_caches() -> void:
	_ex_script = null


# ---- entry points ----

## Before the host builds a fire-based family: sets its colours, size and which parts it draws.
static func prepare(h, name: String) -> void:
	if name == "thermal":
		h._radius = minf(h._radius * 1.3, 4.0)
		h.spec["radius"] = h._radius
		h._energy = 9.0
		h._glare_k = 1.5
		h._lights = [Color(1.0, 0.97, 0.88), Color(1.0, 0.5, 0.12), Color(0.8, 0.14, 0.02)]
		h._glare_cols = [Color(1.0, 0.98, 0.9), Color(1.0, 0.8, 0.4)]
	elif name == "plasma":
		h._energy = 8.0
		h._glare_k = 1.2
		h._smoke_k = 0.2
		h.spec["fire"] = Color(0.55, 0.6, 1.0)
		h.spec["smoke_tint"] = Color(0.06, 0.05, 0.12)
		h.spec["parts"] = {"sparks": false, "dust": false}
		h._lights = [Color(0.8, 0.85, 1.0), Color(0.45, 0.35, 1.0), Color(0.2, 0.1, 0.6)]
		h._glare_cols = [Color(0.85, 0.9, 1.0), Color(0.5, 0.45, 1.0)]
	if LIFE.has(name):
		h.life = maxf(h.life, float(LIFE[name])) if name == "thermal" else float(LIFE[name])
		h.spec["life"] = h.life


## Builds the family's own parts on `h` (after `prepare` and, for a fire-based family, after the
## host's own parts). Returns the rig the host drives.
static func make(h, name: String, radius: float, is_cheap: bool):
	var rig := new()
	rig.host = h
	rig.family = name
	rig.r = radius
	rig.cheap = is_cheap
	rig._rng.seed = int(h._seed * 1000.0)
	if name == "thermal":
		rig._thermal()
	elif name == "plasma":
		rig._plasma()
	elif name == "cryo":
		rig._cryo()
	elif name == "ion":
		rig._ion()
	elif name == "stun":
		rig._stun()
	elif name == "sonic":
		rig._sonic()
	elif name == "gas":
		rig._gas()
	elif name == "adhesive":
		rig._adhesive()
	return rig


## What the smoke test counts.
func stats() -> Dictionary:
	return {
		"family": family, "lights": _lights.size(), "glares": _glares.size(), "orbs": _orbs.size(),
		"rings": _rings.size(), "bolts": _bolts.size(), "filaments": _fils.size(), "strobe": _strobed(), "mist": not _mist.is_empty(), "puddle": not _puddle.is_empty(),
	}


# ---- families ----

func _thermal() -> void:
	# The core of a thermal detonator is white-hot for longer than the plain fireball's.
	_add_orb(Color(1.0, 0.95, 0.8), 0.25, 0.85, 0.0, 0.35, 1.5, 0.0, 0.0, 0.6)
	_add_ring(Color(1.6, 1.05, 0.55, 1.0), r * 5.0, 0.02, 0.7, 1.0, 0.0, 0.07, 0.0)
	host._build_debris()
	host._build_sparks(Color(1.0, 0.8, 0.5))


func _plasma() -> void:
	host._fire_mat.shader = PLASMA_VOLUME
	_add_orb(Color(0.55, 0.5, 1.5), 0.3, 1.0, 0.0, 0.7, 1.2, 1.0, 0.0, 0.6)
	_add_ring(Color(0.5, 0.55, 1.6, 1.0), r * 4.4, 0.02, 0.6, 1.0, 0.0, 0.06, 0.5)
	_add_sparks(24 if cheap else 52, 0.9, r * 3.0, r * 9.0, 110.0, -6.0, [
		Color(4.0, 4.4, 6.0, 1.0), Color(1.2, 1.0, 4.0, 1.0), Color(0.5, 0.3, 2.2, 0.85), Color(0.15, 0.05, 0.6, 0.0)], 0.8, 0.6)
	_add_bolts(2 if cheap else 4, Color(0.55, 0.6, 1.6), 0.7, r * 1.5)
	_add_puffs(6 if cheap else 10, 1.6, 0.9, r * 0.3, r * 1.0, 180.0, r * 1.5, r * 0.5, r * 0.9, [
		Color(0.12, 0.08, 0.25, 0.0), Color(0.16, 0.1, 0.32, 0.3), Color(0.08, 0.06, 0.16, 0.0)], 0.7, 0.5, 0.6, 0.2)


func _cryo() -> void:
	_add_light(Color(0.65, 0.88, 1.0), 6.0, r * 5.0, 9.0, 0.5, 1.0, 0.0)
	_add_glare(5.0, 1.3, 24.0, Color(0.8, 0.93, 1.0))
	_add_orb(Color(0.75, 0.92, 1.5), 0.2, 0.95, 0.0, 0.3, 1.1, 0.0, 0.0, 0.6)
	_add_ring(Color(0.7, 0.9, 1.4, 1.0), r * 4.0, 0.0, 0.6, 1.0, 0.0, 0.06, 0.0)
	_add_facets()
	# Ice shards: stretched, cold-rimmed, thrown out and falling; they fade as they land.
	var shard := _shard_mesh()
	shard.surface_set_material(0, _solid_material(Vector3(2.4, 1.0, 1.0), Color(0.75, 0.95, 1.0), 2.0))
	_add_solid("Shards", shard, 16 if cheap else 34, 1.3, r * 2.5, r * 6.5, 70.0, -9.8, [
		Color(1.3, 1.5, 1.7, 1.0), Color(0.7, 0.9, 1.2, 0.95), Color(0.5, 0.75, 1.0, 0.0)], 1.0, 2.2, 720.0, 0.5)
	_add_glints(10 if cheap else 24)
	# The mist: a cold ring of fog that hugs the floor and lingers.
	_add_mist(Color(0.55, 0.74, 0.92, 1.0), {
		"r0": 0.3, "r1": 1.5, "grow": 1.9, "hw0": 0.3, "hw1": 0.12, "height": 0.3,
		"in0": 0.05, "in1": 0.35, "out0": 1.9, "out1": 3.2, "peak": 0.85})
	_add_puffs(6 if cheap else 12, 2.4, 0.6, r * 0.2, r * 0.7, 80.0, r * 1.2, r * 0.5, r * 0.9, [
		Color(0.65, 0.82, 0.95, 0.0), Color(0.7, 0.86, 0.98, 0.28), Color(0.62, 0.8, 0.95, 0.0)], 0.9, 0.55, 0.25, 0.1)


func _ion() -> void:
	# Not lightning: an electromagnetic pulse. A soft pop, an expanding
	# dome and a ground ring, and short thin filaments crawling over the ground.
	_add_light(ION_COLOUR, 5.0, r * 5.0, 6.0, 0.6, 1.2, 0.2)
	_add_glare(3.5, 0.7, 18.0, Color(0.6, 1.0, 0.97))
	# The dome: a banded half sphere standing on the ground that swells and thins.
	_add_orb(Color(0.3, 0.95, 0.9, 1.0), 0.15, 1.15, 0.0, 0.8, 1.0, 0.0, 9.0, 0.0)
	_add_orb(Color(0.8, 1.6, 1.5), 0.1, 0.5, 0.0, 0.22, 1.1, 0.0, 0.0, 0.5)
	_add_ring(Color(0.3, 1.5, 1.4, 1.0), r * 4.4, 0.0, 0.8, 2.0, 0.22, 0.045, 0.2)
	_add_filaments(10 if cheap else 22, ION_COLOUR, 1.5)
	_add_sparks(14 if cheap else 30, 0.8, r * 1.5, r * 6.0, 150.0, -6.0, [
		Color(1.5, 5.0, 4.8, 1.0), Color(0.3, 1.8, 1.7, 1.0), Color(0.1, 0.7, 0.65, 0.7), Color(0.02, 0.2, 0.2, 0.0)], 0.5, 0.5)


func _stun() -> void:
	# A flash-bang (no lightning in a stun grenade): a blinding white strobe
	# of three quick flashes, a pressure ring and a kick of dust along the ground, then a short haze.
	_add_light(Color(1.0, 1.0, 1.0), 14.0, r * 6.0, 7.0, 0.6, 0.9, 0.0, true)
	_add_glare(7.0, 2.4, 12.0, Color(1.0, 1.0, 1.0), true)
	_add_orb(Color(1.6, 1.6, 1.7), 0.2, 0.9, 0.0, 0.2, 1.8, 0.0, 0.0, 0.6)
	_add_ring(Color(1.5, 1.55, 1.7, 1.0), r * 5.4, 0.0, 0.55, 1.0, 0.0, 0.07, 0.0)
	_add_ring(Color(1.0, 1.0, 1.1, 1.0), r * 3.0, 0.12, 0.5, 1.0, 0.0, 0.05, 0.0)
	_add_mist(Color(0.62, 0.58, 0.52, 1.0), {
		"r0": 0.25, "r1": 1.5, "grow": 0.9, "hw0": 0.25, "hw1": 0.15, "height": 0.4,
		"in0": 0.03, "in1": 0.2, "out0": 0.9, "out1": 1.5, "peak": 0.8})
	_add_puffs(5 if cheap else 9, 1.4, 0.9, r * 0.4, r * 1.3, 180.0, r * 1.6, r * 0.5, r * 0.9, [
		Color(0.7, 0.68, 0.64, 0.0), Color(0.66, 0.64, 0.6, 0.22), Color(0.55, 0.54, 0.5, 0.0)], 0.75, 0.5, 0.4, 0.2)


func _sonic() -> void:
	# The redesign's sonic is the palette's `sonic` (almost colourless), as the sonic hit (combat_fx.gd).
	var ring_tint := PALETTE.hdr(PALETTE.SONIC, 0.8)
	var orb_tint := PALETTE.hdr(PALETTE.SONIC, 0.75)
	_add_light(PALETTE.SONIC, 2.2, r * 4.0, 4.0, 0.5, 1.2, 0.5)
	# Rings of pressure, one after another, along the floor, and a faint banded shell about the blast.
	_add_ring(ring_tint, r * 6.0, 0.0, 1.3, 4.0, 0.13, 0.05, 0.0)
	if MODERN_FX.tier >= MODERN_FX.FULL:
		_add_refraction(4, 1.3, 0.13, r * 3.0)
	_add_orb(orb_tint, 0.3, 1.5, 0.0, 0.9, 0.55, 0.0, 14.0, 0.6)
	_add_mist(Color(0.55, 0.5, 0.44, 1.0), {
		"r0": 0.35, "r1": 1.9, "grow": 0.95, "hw0": 0.22, "hw1": 0.16, "height": 0.4,
		"in0": 0.03, "in1": 0.2, "out0": 0.5, "out1": 1.8, "peak": 0.75})
	_add_puffs(7 if cheap else 14, 1.5, 0.85, r * 0.8, r * 2.2, 60.0, r * 2.0, r * 0.4, r * 0.8, [
		Color(0.55, 0.5, 0.44, 0.0), Color(0.58, 0.53, 0.47, 0.3), Color(0.5, 0.46, 0.4, 0.0)], 0.8, 0.6, 0.2, 0.1)


func _gas() -> void:
	# A small dull pop...
	_add_light(Color(0.55, 0.75, 0.2), 1.8, r * 3.5, 8.0, 0.25, 3.5, 0.0)
	_add_glare(2.2, 0.35, 22.0, Color(0.6, 0.75, 0.3))
	_add_orb(Color(0.4, 0.55, 0.1), 0.15, 0.6, 0.0, 0.3, 0.5, 0.0, 0.0, 0.6)
	# ...then a murky bile cloud (more evil, less bright). The puffs blend
	# normally (not additively), so they can be dark: a lighter olive-yellow body and dark cores.
	_add_puffs(10 if cheap else 18, 5.2, 0.3, r * 0.35, r * 1.1, 120.0, r * 0.9, r * 0.9, r * 1.5, [
		Color(0.34, 0.36, 0.06, 0.0), Color(0.4, 0.42, 0.07, 0.34), Color(0.34, 0.35, 0.06, 0.3), Color(0.22, 0.24, 0.04, 0.0)], 0.85, 0.7, 0.12, 0.1)
	_add_puffs(8 if cheap else 14, 5.4, 0.3, r * 0.2, r * 0.8, 100.0, r * 0.8, r * 0.7, r * 1.2, [
		Color(0.05, 0.07, 0.01, 0.0), Color(0.07, 0.09, 0.015, 0.5), Color(0.05, 0.065, 0.01, 0.45), Color(0.03, 0.04, 0.005, 0.0)], 0.8, 0.8, 0.08, 0.1)
	_add_mist(Color(0.2, 0.23, 0.04, 1.0), {
		"r0": 0.3, "r1": 1.4, "grow": 2.5, "hw0": 0.3, "hw1": 0.12, "height": 0.45,
		"in0": 0.05, "in1": 0.5, "out0": 4.2, "out1": 5.6, "peak": 0.65})


func _adhesive() -> void:
	_add_light(Color(1.0, 0.7, 0.2), 3.5, r * 4.0, 8.0, 0.4, 2.0, 0.0)
	_add_glare(3.0, 0.8, 22.0, Color(1.0, 0.85, 0.5))
	_add_orb(Color(1.2, 0.7, 0.15), 0.15, 0.55, 0.0, 0.25, 1.0, 0.0, 0.0, 0.5)
	# Blobs: round, glossy, thrown out and falling.
	var blob := SphereMesh.new()
	blob.radius = 0.07
	blob.height = 0.14
	blob.radial_segments = 8
	blob.rings = 4
	blob.material = _solid_material(Vector3.ONE, Color(1.0, 0.85, 0.5), 2.0)
	_add_solid("Blobs", blob, 14 if cheap else 30, 1.1, r * 2.0, r * 5.5, 75.0, -11.0, [
		Color(1.1, 0.62, 0.1, 1.0), Color(0.85, 0.46, 0.06, 1.0), Color(0.6, 0.32, 0.04, 0.0)], 0.7, 2.2, 0.0, 0.7)
	# Strands: thin streaks that trail behind the blobs.
	_add_sparks(10 if cheap else 22, 0.9, r * 2.0, r * 5.0, 80.0, -9.0, [
		Color(1.4, 0.8, 0.15, 1.0), Color(1.0, 0.55, 0.08, 0.9), Color(0.7, 0.35, 0.04, 0.5), Color(0.4, 0.2, 0.02, 0.0)], 0.9, 0.7, 0.04)
	# The puddle that is left.
	var mi := MeshInstance3D.new()
	mi.name = "Puddle"
	var plane := PlaneMesh.new()
	plane.size = Vector2.ONE
	mi.mesh = plane
	var m := ShaderMaterial.new()
	m.shader = PUDDLE
	m.set_shader_parameter("seed", fmod(host._seed * 3.1, 20.0))
	mi.material_override = m
	mi.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	mi.position = Vector3(0.0, 0.04, 0.0)
	mi.scale = Vector3(r * 2.6, 1.0, r * 2.6)
	mi.visible = false
	host.add_child(mi)
	_puddle = {"node": mi, "mat": m}


# ---- clock ----

## Drives every part of the family at age `t` of `life` seconds.
func drive(t: float, life: float) -> void:
	for l in _lights:
		var n := l.node as OmniLight3D
		var e: float = float(l.e) * exp(-t * float(l.decay)) + float(l.tail) * (1.0 - smoothstep(0.05, float(l.tail_t), t))
		e *= 1.0 + float(l.flicker) * sin(t * 83.0 + float(l.e)) * sin(t * 37.0)
		if bool(l.strobe):
			e *= _strobe(t)
		n.light_energy = maxf(e, 0.0)
		n.visible = e > 0.01
	for g in _glares:
		var strength: float = float(g.s) * exp(-t * float(g.decay))
		if bool(g.strobe):
			strength *= _strobe(t)
		var gm := (g.node as MeshInstance3D).material_override as ShaderMaterial
		gm.set_shader_parameter("strength", strength)
		(g.node as MeshInstance3D).visible = strength > 0.01
	for o in _orbs:
		var p := clampf((t - float(o.start)) / float(o.dur), 0.0, 1.0)
		var node := o.node as MeshInstance3D
		node.visible = t >= float(o.start) and p < 1.0
		var ease_out := 1.0 - pow(1.0 - p, 2.5)
		node.scale = Vector3.ONE * lerpf(float(o.r0), float(o.r1), ease_out) * r
		var om := node.material_override as ShaderMaterial
		om.set_shader_parameter("strength", float(o.s) * pow(1.0 - p, 1.4) * smoothstep(0.0, 0.06, p + 0.03))
		om.set_shader_parameter("age", t)
		if bool(o.get("facet", false)):
			om.set_shader_parameter("t", t)
	for g in _rings:
		var p2 := clampf((t - float(g.start)) / float(g.dur), 0.0, 1.0)
		var rn := g.node as MeshInstance3D
		rn.visible = t >= float(g.start) and p2 < 1.0
		(rn.material_override as ShaderMaterial).set_shader_parameter("progress", p2)
	for b in _bolts:
		var on := t < float(b.until)
		if on != bool(b.on):
			b["on"] = on
			(b.node as Node).call("set_on", on)
		(b.node as Node3D).visible = on
	for fl in _fils:
		var q := clampf((t - float(fl.start)) / float(fl.dur), 0.0, 1.0)
		var fnode := fl.node as MeshInstance3D
		fnode.visible = t >= float(fl.start) and q < 1.0
		(fl.mat as ShaderMaterial).set_shader_parameter("progress", q)
	if not _mist.is_empty():
		_drive_mist(t)
	if not _refr.is_empty():
		_drive_refraction(t)
	if not _puddle.is_empty():
		var pm := _puddle.mat as ShaderMaterial
		var pn := _puddle.node as MeshInstance3D
		pn.visible = t > 0.12
		pm.set_shader_parameter("spread", clampf((t - 0.12) / 0.7, 0.0, 1.0))
		pm.set_shader_parameter("fade", 1.0 - smoothstep(life * 0.45, life * 0.95, t))


func _drive_mist(t: float) -> void:
	var c: Dictionary = _mist
	var spread := 1.0 - pow(1.0 - clampf(t / float(c.grow), 0.0, 1.0), 2.2)
	var ring_r: float = r * (float(c.r0) + (float(c.r1) - float(c.r0)) * spread)
	var half_w: float = r * (float(c.hw0) + float(c.hw1) * clampf(t / float(c.grow), 0.0, 1.5))
	var height: float = r * float(c.height)
	var amount: float = smoothstep(float(c.in0), float(c.in1), t) * (1.0 - smoothstep(float(c.out0), float(c.out1), t)) * float(c.peak)
	var bound := ring_r + half_w * 1.8
	var d: MeshInstance3D = host._dust
	var dm: ShaderMaterial = host._dust_mat
	d.visible = amount > 0.001
	d.scale = Vector3(bound, height * 1.6, bound)
	dm.set_shader_parameter("ring", Vector4(ring_r, half_w, height, amount))
	dm.set_shader_parameter("radii", Vector3(bound, height * 1.6, bound))
	dm.set_shader_parameter("age", t)
	dm.set_shader_parameter("glow", 0.0)


# ---- strobe and filaments ----

## The flash-bang's three quick flickers (on, off, on, off, on), then a dim afterglow.
static func _strobe(t: float) -> float:
	if t < 0.07 or (t >= 0.13 and t < 0.2) or (t >= 0.27 and t < 0.42):
		return 1.0
	return 0.12 if t < 0.5 else 0.3


func _strobed() -> bool:
	for l in _lights:
		if bool(l.strobe):
			return true
	return false


## Thin, curly filaments crawling out over the ground from the blast (the ion grenade), each a pair of
## crossed ribbons that a bright head runs along for a fraction of a second. Not forked lightning.
func _add_filaments(count: int, tint: Color, window: float) -> void:
	for i in count:
		var pts: Array[Vector3] = []
		var pos := Vector3(0.0, 0.06, 0.0)
		var heading := _rng.randf() * TAU
		var curl := _rng.randf_range(2.5, 6.0) * (1.0 if _rng.randf() < 0.5 else -1.0)
		var phase := _rng.randf() * TAU
		var step := r * _rng.randf_range(0.05, 0.08)
		var segs := 14 + _rng.randi() % 8
		var start_at := _rng.randf_range(0.0, 0.5) * r
		pos += Vector3(cos(heading), 0.0, sin(heading)) * start_at
		for k in segs:
			pts.append(pos)
			heading += sin(float(k) * 0.9 + phase) * curl * 0.28
			pos += Vector3(cos(heading), 0.0, sin(heading)) * step
			pos.y = 0.06 + 0.06 * (0.5 + 0.5 * sin(float(k) * 1.7 + phase))
		var mi := MeshInstance3D.new()
		mi.name = "Filament"
		mi.mesh = _ribbons(pts, r * 0.012 + 0.012)
		var m := ShaderMaterial.new()
		m.shader = FILAMENT
		m.set_shader_parameter("tint", Color(tint.r, tint.g, tint.b, 1.0))
		m.set_shader_parameter("seed", float(i) * 3.7)
		m.set_shader_parameter("strength", 1.6)
		mi.material_override = m
		mi.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		mi.extra_cull_margin = r * 3.0
		mi.visible = false
		host.add_child(mi)
		_fils.append({"node": mi, "mat": m, "start": _rng.randf_range(0.0, window), "dur": _rng.randf_range(0.18, 0.4)})


# A flat ribbon and an upright one along `pts`, UV.x along the length and UV.y across.
func _ribbons(pts: Array[Vector3], half_w: float) -> ArrayMesh:
	var verts := PackedVector3Array()
	var uvs := PackedVector2Array()
	var idx := PackedInt32Array()
	var n := pts.size()
	for flat in [true, false]:
		var base := verts.size()
		for k in n:
			var a: Vector3 = pts[maxi(k - 1, 0)]
			var b: Vector3 = pts[mini(k + 1, n - 1)]
			var tan_v := (b - a).normalized()
			var side := Vector3.UP.cross(tan_v).normalized() if flat else Vector3.UP
			if side.length() < 0.1:
				side = Vector3.RIGHT
			var u := float(k) / float(n - 1)
			verts.append(pts[k] - side * half_w)
			verts.append(pts[k] + side * half_w)
			uvs.append(Vector2(u, 0.0))
			uvs.append(Vector2(u, 1.0))
		for k in n - 1:
			var i0 := base + k * 2
			idx.append_array([i0, i0 + 1, i0 + 2, i0 + 1, i0 + 3, i0 + 2])
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = verts
	arrays[Mesh.ARRAY_TEX_UV] = uvs
	arrays[Mesh.ARRAY_INDEX] = idx
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	return mesh


# ---- parts ----

func _centre() -> Vector3:
	return Vector3(0.0, r * 0.6, 0.0)


func _add_light(col: Color, energy: float, range_m: float, decay: float, tail: float, tail_t: float, flicker: float, strobe := false) -> void:
	var l := OmniLight3D.new()
	l.name = "Flash"
	l.light_color = col
	l.omni_range = range_m
	l.omni_attenuation = 1.3
	l.shadow_enabled = false
	l.light_volumetric_fog_energy = 0.0
	l.position = _centre()
	l.light_energy = 0.0
	host.add_child(l)
	_lights.append({"node": l, "e": energy, "decay": decay, "tail": tail, "tail_t": tail_t, "flicker": flicker, "strobe": strobe})


func _add_glare(size_k: float, strength: float, decay: float, tint: Color, strobe := false) -> void:
	var g := MeshInstance3D.new()
	g.name = "Glare"
	var quad := QuadMesh.new()
	quad.size = Vector2.ONE
	g.mesh = quad
	var m := ShaderMaterial.new()
	m.shader = GLARE
	m.set_shader_parameter("clear_m", r * 1.2)
	m.set_shader_parameter("tint", tint)
	g.material_override = m
	g.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	g.position = _centre()
	g.scale = Vector3.ONE * r * size_k
	g.extra_cull_margin = r * 4.0
	host.add_child(g)
	_glares.append({"node": g, "s": strength, "decay": decay, "strobe": strobe})


func _add_orb(tint: Color, r0: float, r1: float, start: float, dur: float, strength: float, crackle: float, bands: float, y_k: float) -> void:
	var mi := MeshInstance3D.new()
	mi.name = "Orb"
	var sphere := SphereMesh.new()
	sphere.radius = 1.0
	sphere.height = 2.0
	sphere.radial_segments = 20 if cheap else 28
	sphere.rings = 10 if cheap else 14
	mi.mesh = sphere
	var m := ShaderMaterial.new()
	m.shader = ORB
	m.set_shader_parameter("tint", tint)
	m.set_shader_parameter("crackle", crackle)
	m.set_shader_parameter("bands", bands)
	m.set_shader_parameter("seed", fmod(host._seed, 13.0))
	mi.material_override = m
	mi.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	mi.position = Vector3(0.0, r * y_k, 0.0)
	mi.scale = Vector3.ONE * r0 * r
	mi.extra_cull_margin = r * 2.0
	host.add_child(mi)
	_orbs.append({"node": mi, "r0": r0, "r1": r1, "start": start, "dur": dur, "s": strength})


func _add_ring(tint: Color, diameter: float, start: float, dur: float, pulses: float, gap: float, thickness: float, crackle: float) -> void:
	var mi := MeshInstance3D.new()
	mi.name = "Ring"
	var plane := PlaneMesh.new()
	plane.size = Vector2.ONE
	mi.mesh = plane
	var m := ShaderMaterial.new()
	m.shader = RING
	m.set_shader_parameter("tint", tint)
	m.set_shader_parameter("pulses", pulses)
	m.set_shader_parameter("gap", gap)
	m.set_shader_parameter("thickness", thickness)
	m.set_shader_parameter("crackle", crackle)
	m.set_shader_parameter("seed", fmod(host._seed * 1.7, 17.0))
	mi.material_override = m
	mi.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	mi.position = Vector3(0.0, 0.05, 0.0)
	mi.scale = Vector3(diameter, 1.0, diameter)
	mi.visible = false
	host.add_child(mi)
	_rings.append({"node": mi, "start": start, "dur": dur})


func _add_mist(tint: Color, cfg: Dictionary) -> void:
	host._build_dust()
	(host._dust_mat as ShaderMaterial).set_shader_parameter("tint", tint)
	(host._dust as MeshInstance3D).visible = false
	_mist = cfg


func _add_bolts(count: int, tint: Color, until: float, reach: float) -> void:
	for i in count:
		var c := {
			"sizemid": [0.05], "lightningradius": [reach * 0.28], "lightningzigzag": [3.0], "lightningsubdiv": [2.0],
			"lightningdelay": [0.07], "colormid": [tint.r, tint.g, tint.b], "alphamid": [1.0],
		}
		var bolt: MeshInstance3D = FX_LIGHTNING.make({"branch_count": 1}, c, i + 1 + int(host._seed))
		if bolt == null:
			continue
		bolt.position = _centre()
		host.add_child(bolt)
		var dir := Vector3(_rng.randf_range(-1.0, 1.0), _rng.randf_range(-0.5, 1.0), _rng.randf_range(-1.0, 1.0))
		if dir.length() < 0.2:
			dir = Vector3.UP
		bolt.call("set_target", dir.normalized() * reach * _rng.randf_range(0.7, 1.1))
		_bolts.append({"node": bolt, "until": until, "on": true})


func _pm(v0: float, v1: float, spread: float, gravity: float, ramp: GradientTexture1D) -> ParticleProcessMaterial:
	var m := ParticleProcessMaterial.new()
	m.emission_shape = ParticleProcessMaterial.EMISSION_SHAPE_SPHERE
	m.emission_sphere_radius = r * 0.12
	m.direction = Vector3.UP
	m.spread = spread
	m.initial_velocity_min = v0
	m.initial_velocity_max = v1
	m.gravity = Vector3(0.0, gravity, 0.0)
	m.color_ramp = ramp
	return m


func _add_sparks(amount: int, lifetime: float, v0: float, v1: float, spread: float, gravity: float, colours: Array, quad_k: float, speed_k: float, width := 0.07) -> void:
	var p: GPUParticles3D = host._particles_node("Sparks", amount, lifetime)
	p.randomness = 0.6
	var m := _pm(v0, v1, spread, gravity, _ex()._ramp([0.0, 0.18, 0.55, 1.0], colours))
	m.initial_velocity_min = v0 * 0.5
	m.damping_min = 0.2
	m.damping_max = 1.8
	m.particle_flag_align_y = true
	m.scale_min = 0.3
	m.scale_max = 1.7
	m.scale_curve = _ex()._curve([Vector2(0.0, 1.0), Vector2(0.7, 0.85), Vector2(1.0, 0.0)])
	p.process_material = m
	var quad := QuadMesh.new()
	quad.size = Vector2(width, 0.85 * quad_k)
	var sm := ShaderMaterial.new()
	sm.shader = SPARK
	quad.material = sm
	p.draw_pass_1 = quad
	# Low skimmers along the ground, so the throw is not one fan.
	var low: GPUParticles3D = host._particles_node("SparksLow", maxi(3, amount / 4), lifetime * 0.8)
	low.randomness = 0.6
	var lm := m.duplicate() as ParticleProcessMaterial
	lm.spread = 90.0
	lm.flatness = 0.9
	low.process_material = lm
	low.draw_pass_1 = quad


func _add_puffs(amount: int, lifetime: float, explosiveness: float, v0: float, v1: float, spread: float, damp: float, s0: float, s1: float, colours: Array, softness: float, churn: float, up: float, y_k: float) -> void:
	var p: GPUParticles3D = host._particles_node("Puffs", amount, lifetime)
	p.explosiveness = explosiveness
	p.randomness = 0.3
	p.position = Vector3(0.0, r * maxf(y_k, 0.3) * 1.6, 0.0)
	var offsets: Array = []
	for i in colours.size():
		offsets.append(float(i) / float(colours.size() - 1))
	var m := _pm(v0, v1, spread, up, _ex()._ramp(offsets, colours))
	m.lifetime_randomness = _ex().PUFF_LIFE_SPREAD
	m.damping_min = damp
	m.damping_max = damp * 1.5
	m.angle_min = -180.0
	m.angle_max = 180.0
	m.scale_min = s0
	m.scale_max = s1
	m.scale_curve = _ex()._curve([Vector2(0.0, 0.5), Vector2(0.4, 1.0), Vector2(1.0, 1.35)])
	p.process_material = m
	var quad := QuadMesh.new()
	quad.size = Vector2.ONE
	quad.material = _ex()._puff_material(false, softness, churn)
	p.draw_pass_1 = quad


func _add_glints(amount: int) -> void:
	var p: GPUParticles3D = host._particles_node("Glints", amount, 1.7)
	p.explosiveness = 0.5
	p.randomness = 0.5
	var m := _pm(r * 0.2, r * 1.2, 180.0, 0.0, _ex()._ramp([0.0, 0.2, 0.35, 0.55, 0.75, 1.0], [
		Color(0, 0, 0, 0), Color(2.0, 2.6, 3.2, 1.0), Color(0.5, 0.8, 1.2, 0.3), Color(2.0, 2.6, 3.2, 1.0), Color(0.6, 0.85, 1.2, 0.3), Color(0, 0, 0, 0)]))
	m.emission_sphere_radius = r * 0.9
	m.damping_min = 0.8
	m.damping_max = 1.6
	m.scale_min = 0.6
	m.scale_max = 1.3
	p.process_material = m
	var quad := QuadMesh.new()
	quad.size = Vector2(0.22, 0.22)
	var sm := ShaderMaterial.new()
	sm.shader = GLINT
	quad.material = sm
	p.draw_pass_1 = quad


func _add_solid(node_name: String, mesh: Mesh, amount: int, lifetime: float, v0: float, v1: float, spread: float, gravity: float, colours: Array, s0: float, s1: float, spin: float, hold: float) -> void:
	var p: GPUParticles3D = host._particles_node(node_name, amount, lifetime)
	p.randomness = 0.5
	var offsets: Array = []
	for i in colours.size():
		offsets.append(float(i) / float(colours.size() - 1))
	var m := _pm(v0, v1, spread, gravity, _ex()._ramp(offsets, colours))
	m.emission_sphere_radius = r * 0.15
	m.initial_velocity_min = v0 * 0.5
	m.spread = maxf(spread, 85.0)
	m.damping_min = 0.1
	m.damping_max = 1.2
	m.angle_min = -180.0
	m.angle_max = 180.0
	var tumble := maxf(spin, 300.0)
	m.angular_velocity_min = -tumble
	m.angular_velocity_max = tumble
	# Sizes from small to large (many small, a few large through the throw's random draw).
	m.scale_min = s0 * 0.4
	m.scale_max = s1 * 1.5
	m.scale_curve = _ex()._curve([Vector2(0.0, 1.0), Vector2(hold + 0.35, 1.0), Vector2(1.0, 0.0)])
	p.process_material = m
	p.draw_pass_1 = mesh
	# A few big pieces: slow, heavy, falling sooner.
	var big: GPUParticles3D = host._particles_node(node_name + "Big", maxi(2, amount / 8), lifetime)
	big.randomness = 0.5
	var bm := m.duplicate() as ParticleProcessMaterial
	bm.initial_velocity_min = v0 * 0.3
	bm.initial_velocity_max = v1 * 0.55
	bm.gravity = Vector3(0.0, gravity * 1.7, 0.0)
	bm.scale_min = s1 * 1.6
	bm.scale_max = s1 * 2.6
	bm.angular_velocity_min = -tumble * 0.4
	bm.angular_velocity_max = tumble * 0.4
	big.process_material = bm
	big.draw_pass_1 = mesh


# One elongated, irregular shard (a copy of the explosion's, whose material is replaced).
func _shard_mesh() -> ArrayMesh:
	return (_ex()._shard_mesh() as ArrayMesh).duplicate() as ArrayMesh


func _solid_material(stretch: Vector3, rim: Color, rim_power: float) -> ShaderMaterial:
	var m := ShaderMaterial.new()
	m.shader = SOLID
	m.set_shader_parameter("stretch", stretch)
	m.set_shader_parameter("rim_tint", rim)
	m.set_shader_parameter("rim_power", rim_power)
	return m


# ---- the redesign ----

# Cryo: the stasis look's crystal-facet shell (shaders/status_body.gdshader mode 1, stasis_ice) round
# the orb, so cryo and stasis read as one ice family. It swells and fades with the orb.
func _add_facets() -> void:
	var mi := MeshInstance3D.new()
	mi.name = "Facets"
	var sphere := SphereMesh.new()
	sphere.radius = 1.0
	sphere.height = 2.0
	sphere.radial_segments = 20 if cheap else 28
	sphere.rings = 10 if cheap else 14
	mi.mesh = sphere
	var m := ShaderMaterial.new()
	m.shader = FROST
	m.set_shader_parameter("tint", PALETTE.STASIS_ICE)
	m.set_shader_parameter("mode", 1)
	m.set_shader_parameter("grow", 0.0)
	m.set_shader_parameter("pulse_hz", 0.3)
	m.set_shader_parameter("veins", 1.0)
	m.set_shader_parameter("creep", -0.25)
	m.set_shader_parameter("fill", 0.35)
	mi.material_override = m
	mi.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	mi.position = Vector3(0.0, r * 0.6, 0.0)
	mi.scale = Vector3.ONE * 0.22 * r
	mi.extra_cull_margin = r * 2.0
	host.add_child(mi)
	_orbs.append({"node": mi, "r0": 0.22, "r1": 1.05, "start": 0.0, "dur": 0.7, "s": 1.0, "facet": true})


# Sonic, tier 3 and up: one screen-bending ring per floor pulse, running out with it (the ring
# shader's own pulse timing, fx_grenade_ring.gdshader). `dur` is the ring's life, `gap` the
# progress between pulses, `max_r` the radius the pulse reaches.
func _add_refraction(pulses: int, dur: float, gap: float, max_r: float) -> void:
	if _small == null:
		_small = SMALL.new()
		_small.name = "RedesignKit"
		host.add_child(_small)
	for k in pulses:
		var look: Node3D = _small.look()
		if look == null:
			return
		var d: MeshInstance3D = DISTORT.make(look, "torus", {"radius": 1.0, "inner": 0.05, "strength": 0.02, "edge_alpha": 0.0, "body_glow": 0.0})
		if not d.screen:
			d.done()
			continue
		d.visible = false
		_refr.append({"node": d, "k": k, "dur": dur, "gap": gap, "span": maxf(1.0 - float(pulses - 1) * gap, 0.2), "max_r": max_r})


func _drive_refraction(t: float) -> void:
	if not host.is_inside_tree():
		return
	var dt := maxf(t - _last_t, 0.0)
	_last_t = t
	_small.tick(dt, false)
	for p in _refr:
		var d: Variant = p.node
		if not is_instance_valid(d):
			continue
		var q := clampf((t / float(p.dur) - float(p.k) * float(p.gap)) / float(p.span), 0.0, 1.0)
		d.visible = q > 0.0 and q < 1.0
		if q >= 1.0:
			d.done()
			continue
		var radius := float(p.max_r) * 0.96 * (1.0 - pow(1.0 - q, 2.2))
		d.global_position = host.global_position + Vector3(0.0, 0.06, 0.0)
		d.scale = Vector3.ONE * maxf(radius, 0.01)
		d.set_fade(pow(1.0 - q, 1.5) * smoothstep(0.0, 0.05, q))
