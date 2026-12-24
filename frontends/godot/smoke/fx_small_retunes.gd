# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the small retunes of the effects redesign
# (sections 5 to 7 of its design): typed hits (scripts/combat_fx.gd), beams (scripts/fx_beam_styles.gd) and the
# sonic and cryo grenades (scripts/fx_grenade_families.gd), at the modern tiers: the sonic hit
# loses its violet, each typed hit adds its signature, the stun ray is the palette's white-cyan,
# flame and cold ray leave a floor mark, the sonic grenade bends the screen, the cryo orb wears
# the frost shell. Prints FX_SMALL_RETUNES_OK.
extends Node

const COMBAT_FX := preload("res://scripts/combat_fx.gd")
const SMOKE := preload("res://smoke/combat_fx_smoke.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const BEAM := preload("res://scripts/beam_fx.gd")
const EXPLOSION := preload("res://scripts/explosion_fx.gd")
const TYPES := ["fire", "cold", "electrical", "ion", "sonic", "acid", "dark_side", "light_side", ""]

var _failures := 0


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("FX_SMALL_RETUNES_FAIL: ", what)


func _ready() -> void:
	_run.call_deferred()


func _run() -> void:
	var was_tier: int = MODERN_FX.tier
	for tier in [MODERN_FX.LOW, MODERN_FX.ULTRA]:
		MODERN_FX.tier = tier
		MODERN_FX.version += 1
		_hits(tier)
	for tier in [MODERN_FX.LOW, MODERN_FX.FAST, MODERN_FX.ULTRA]:
		MODERN_FX.tier = tier
		MODERN_FX.version += 1
		_beams(tier)
	MODERN_FX.tier = MODERN_FX.ULTRA
	MODERN_FX.version += 1
	await _grenades()
	MODERN_FX.tier = was_tier
	if _failures == 0:
		print("FX_SMALL_RETUNES_OK: typed hits, beams and grenades")
	get_tree().quit(1 if _failures > 0 else 0)


# ---- typed hits ----

func _hits(tier: int) -> void:
	var tag := "hits tier %d" % tier
	var world := SMOKE.StubWorld.new()
	add_child(world)
	var module := SMOKE.StubModule.new()
	add_child(module)
	module.add_entity(0)
	module.add_entity(1)
	var fx: Node = COMBAT_FX.new()
	add_child(fx)
	fx.set_process(false)
	fx.setup(world, module)
	var number: Color = fx._number_tint("sonic")
	_check(number.is_equal_approx(PALETTE.SONIC), tag + ": the sonic number is the palette's sonic")
	_check(number.b - number.g < 0.2, tag + ": sonic has lost its violet (%s)" % number)
	for t in TYPES:
		var before := int(fx.stats().live)
		var small_before := int(fx.small_stats().made)
		fx._spawn_typed({"target": {"index": 1, "generation": 0}, "dtype": t})
		var live := int(fx.stats().live) - before
		_check(live >= 1, "%s: %s draws something (%d)" % [tag, t, live])
		var made := int(fx.small_stats().made) - small_before
		if t in ["ion", "sonic", "light_side"]:
			_check(made == 1, "%s: %s makes its ring look (%d)" % [tag, t, made])
		elif tier >= MODERN_FX.FAST and t in ["fire", "acid", "dark_side"]:
			_check(made == 1, "%s: %s makes its particle look (%d)" % [tag, t, made])
		if tier >= MODERN_FX.FAST and t == "electrical":
			var arcs := 0
			for e in fx._live:
				arcs += (e.node as Node).find_children("*", "MeshInstance3D", true, false).filter(
					func(n: Node) -> bool: return str((n.get_script() as Script).resource_path if n.get_script() != null else "").contains("fx_lightning")).size()
			_check(arcs == 3, "%s: electrical throws three arcs (%d)" % [tag, arcs])
	if tier >= MODERN_FX.FAST:
		_check(int(fx.small_stats().live) >= 4, "%s: the small looks are live" % tag)
	# Let everything end: the clock runs on, the small looks tick.
	for i in 40:
		if fx._small != null:
			fx._small.tick(0.1, false)
	fx.tick_frame(400, 0.0, false)
	fx.tick_frame(800, 0.0, false)
	_check(fx.stats().live == 0, "%s: every hit effect ends (%d live)" % [tag, int(fx.stats().live)])
	_check(int(fx.small_stats().live) == 0, "%s: every small look ends (%d live)" % [tag, int(fx.small_stats().live)])
	fx.queue_free()
	world.queue_free()
	module.queue_free()


# ---- beams ----

func _beams(tier: int) -> void:
	var tag := "beams tier %d" % tier
	var stun: Node3D = _beam("stun")
	var st = stun._look
	var cool: Vector3 = (st._ribbon_mat as ShaderMaterial).get_shader_parameter("body_cool") if st._ribbon_mat.get_shader_parameter("body_cool") != null else Vector3(0.45, 0.78, 1.4)
	var glow: Color = st._spec.glow_col
	_check(glow.is_equal_approx(PALETTE.STUN_WHITE), tag + ": the stun ray's glow is stun_white")
	_check(absf(cool.x - cool.z) < 0.5 and cool.x > 0.6, tag + ": the stun ray body is white-cyan, not blue (%s)" % cool)
	stun.queue_free()
	var drain: Node3D = _beam("drain")
	var dglow: Color = drain._look._spec.glow_col
	_check(dglow.is_equal_approx(PALETTE.DARK_CRIMSON), tag + ": the drain glow is crimson")
	drain.queue_free()
	for kind in ["flame", "cold"]:
		var b: Node3D = _beam(kind)
		for i in 5:
			b.set_ends(Vector3(0, 1, 0), Vector3(6, 1, 0))
			b.advance(0.05)
		var look = b._look
		var marks := look._small != null and int(look._small.counts.made) >= 1
		if tier >= MODERN_FX.FAST:
			_check(marks, tag + ": %s leaves a floor mark" % kind)
		else:
			_check(not marks, tag + ": %s leaves no mark (tier %d)" % [kind, tier])
		var haze: bool = look._haze != null
		_check(haze == (kind == "flame" and tier >= MODERN_FX.FULL), tag + ": %s heat haze is %s" % [kind, haze])
		b.queue_free()


func _beam(kind: String) -> Node3D:
	var b: Node3D = BEAM.new()
	b.build(null, 9, kind)
	add_child(b)
	b.set_ends(Vector3(0, 1, 0), Vector3(6, 1, 0))
	b.advance(0.016)
	return b


# ---- grenades ----

func _grenades() -> void:
	for family in ["sonic", "cryo", "ion", "stun"]:
		var tag := "grenade %s" % family
		var spec := EXPLOSION.default_spec()
		spec["family"] = family
		var fx = EXPLOSION.new()
		fx.build(spec)
		add_child(fx)
		var rig = fx._fam
		var facets := fx.find_children("Facets", "MeshInstance3D", true, false).size()
		var refr: int = rig._refr.size()
		_check(facets == (1 if family == "cryo" else 0), tag + ": frost shell count %d" % facets)
		_check(refr == (4 if family == "sonic" else 0), tag + ": %d refraction rings" % refr)
		if family == "sonic":
			var ring := fx.find_children("Ring", "MeshInstance3D", true, false)
			var tint: Color = ((ring[0] as MeshInstance3D).material_override as ShaderMaterial).get_shader_parameter("tint")
			_check(tint.is_equal_approx(PALETTE.hdr(PALETTE.SONIC, 0.8)), tag + ": the ring tint is the palette's sonic (%s)" % tint)
		var alive := true
		var steps := 0
		while alive and steps < 400:
			alive = fx.advance(1.0 / 30.0)
			steps += 1
			if family == "sonic" and steps == 12:
				var shown := 0
				for p in rig._refr:
					if is_instance_valid(p.node) and (p.node as Node3D).visible:
						shown += 1
				_check(shown >= 1, tag + ": a refraction ring runs with the pulse (%d)" % shown)
			await get_tree().process_frame
		_check(not alive, tag + ": ends")
		fx.queue_free()
		await get_tree().process_frame
