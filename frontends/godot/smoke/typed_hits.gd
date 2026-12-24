# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke test of the damage-type look of scripts/combat_fx.gd: a stub world that names
# damage-type bits, synthetic Damaged events, the clock driven by hand. Checks: fire effect
# damage -> typed burst and an orange number; universal-only effect damage -> no impact; blaster
# attack damage -> no extra burst; cold attack damage -> typed burst; physical effect damage ->
# the neutral impact; a world without damage_type_names -> today's behaviour (white number, no
# impact); the damage-numbers switch hides the number but not the burst. Run in both the classic
# and the modern tier. Prints TYPED_HITS_OK.
extends Node

const COMBAT_FX := preload("res://scripts/combat_fx.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")

const FIRE := 1 << 0
const COLD := 1 << 1
const UNIVERSAL := 1 << 2
const BLASTER := 1 << 3
const BLUDGEON := 1 << 4
const DARK := 1 << 5

var _failures := 0


class StubWorld extends Node:
	signal step_events(events_json: String)

	func audio_tick() -> int:
		return 0

	func audio_clock_held() -> bool:
		return false

	func audio_install_serial() -> int:
		return 0

	func entity_index_for_id(index: int, _generation: int) -> int:
		return index

	func entity_alive(_index: int) -> bool:
		return true

	func interpolated_position(_index: int) -> Vector3:
		return Vector3.ZERO


class StubNamed extends StubWorld:
	func damage_type_names(bits: int) -> PackedStringArray:
		var out := PackedStringArray()
		if bits & 16:
			out.append("bludgeoning")
		if bits & 4:
			out.append("universal")
		if bits & 8:
			out.append("blaster")
		if bits & 1:
			out.append("fire")
		if bits & 2:
			out.append("cold")
		if bits & 32:
			out.append("dark_side")
		return out


class StubModule extends Node3D:
	var holder: Node3D

	func _init() -> void:
		holder = Node3D.new()
		var mesh := MeshInstance3D.new()
		var box := BoxMesh.new()
		box.size = Vector3(0.5, 1.8, 0.5)
		mesh.mesh = box
		mesh.position = Vector3(0.0, 0.9, 0.0)
		holder.add_child(mesh)
		add_child(holder)

	func get_entity_node(_i: int) -> Node3D:
		return holder

	func get_entity_weapon_node(_i: int, _left: bool) -> Node3D:
		return null


func _ready() -> void:
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("typed_hits FAIL: %s" % what)


func _make(world: Node) -> Node:
	add_child(world)
	var module := StubModule.new()
	add_child(module)
	var fx: Node = COMBAT_FX.new()
	add_child(fx)
	fx.set_process(false)
	fx.setup(world, module)
	return fx


func _damaged(cause: Variant, bits: int, applied := 6) -> Array:
	return [{"Damaged": {
		"tick": 10, "target": {"index": 0, "generation": 0}, "source": null, "cause": cause,
		"amount": applied, "damage_type": bits, "applied": applied, "prevented": 0, "hit_points": 20,
	}}]


# Feeds one event, runs the clock past it; returns {hits, neutral, live, number_color}.
func _feed(fx: Node, events: Array) -> Dictionary:
	fx.reset()
	var before: Dictionary = fx.stats()
	fx.tick_frame(0, 0.0, false)
	fx.ingest(events)
	fx.tick_frame(12, 0.5, false)
	var s: Dictionary = fx.stats()
	var number_color := Color(-1, -1, -1)
	for label in fx.find_children("*", "Label3D", true, false):
		number_color = (label as Label3D).modulate
	return {
		"hits": int(s.typed_hits) - int(before.typed_hits),
		"neutral": int(s.neutral_impacts) - int(before.neutral_impacts),
		"live": int(s.live) - int(s.numbers), "numbers": int(s.numbers), "color": number_color,
	}


func _run() -> void:
	for tier in [MODERN_FX.OFF, MODERN_FX.OFF + 1]:
		MODERN_FX.tier = tier
		var tag := "tier %d: " % tier
		var fx := _make(StubNamed.new())
		var r := _feed(fx, _damaged("Effect", FIRE))
		_check(r.hits == 1 and r.live > 0, tag + "fire effect damage draws a typed burst %s" % [r])
		_check(r.numbers == 1 and r.color.r > 0.9 and r.color.g < 0.7 and r.color.b < 0.5, tag + "fire number is orange %s" % [r.color])
		r = _feed(fx, _damaged("Effect", UNIVERSAL))
		_check(r.hits == 0 and r.neutral == 0 and r.live == 0 and r.numbers == 1, tag + "universal effect damage: number, no impact %s" % [r])
		_check(r.color.is_equal_approx(Color(1, 1, 1)), tag + "universal number stays white")
		r = _feed(fx, _damaged({"Attack": 3}, BLASTER))
		_check(r.hits == 0 and r.neutral == 0 and r.live == 0, tag + "blaster attack damage adds no burst %s" % [r])
		r = _feed(fx, _damaged({"Attack": 3}, BLASTER | COLD))
		_check(r.hits == 1 and r.live > 0, tag + "cold attack damage draws a typed burst %s" % [r])
		_check(r.color.b > 0.9 and r.color.r < 0.8, tag + "cold number is icy %s" % [r.color])
		r = _feed(fx, _damaged("Effect", BLUDGEON))
		_check(r.neutral == 1 and r.hits == 0 and r.live > 0, tag + "physical effect damage gets the neutral impact %s" % [r])
		r = _feed(fx, _damaged({"Attack": 3}, BLUDGEON))
		_check(r.neutral == 0 and r.hits == 0 and r.live == 0, tag + "physical attack damage: nothing extra %s" % [r])
		fx.set_damage_numbers(false)
		r = _feed(fx, _damaged("Effect", FIRE))
		_check(r.numbers == 0 and r.hits == 1 and r.live > 0, tag + "numbers off hides the number, keeps the burst %s" % [r])
		fx.set_damage_numbers(true)
		r = _feed(fx, _damaged("Effect", FIRE, 0))
		_check(r.hits == 0 and r.numbers == 0, tag + "no applied damage: nothing")
		var old := _make(StubWorld.new())
		r = _feed(old, _damaged("Effect", FIRE))
		_check(r.hits == 0 and r.neutral == 0 and r.live == 0 and r.numbers == 1, tag + "world without names: today's look %s" % [r])
		_check(r.color.is_equal_approx(Color(1, 1, 1)), tag + "world without names: white number")
	for tier in [MODERN_FX.OFF + 1, MODERN_FX.FULL]:
		_dark_side(tier)
	if _failures == 0:
		print("TYPED_HITS_OK")
	get_tree().quit(0 if _failures == 0 else 1)


# The dark side hit: a crimson (not magenta) number that still reads, and the same burst the other
# typed hits have (the flash and the sparks of a fire or electrical hit, through `_burst`), plus at
# the GPU tiers one small, short black core blended normally (not additive); no big smoke puff.
func _dark_side(tier: int) -> void:
	MODERN_FX.tier = tier
	var tag := "dark side tier %d: " % tier
	var fx := _make(StubNamed.new())
	var r := _feed(fx, _damaged("Effect", DARK))
	_check(r.hits == 1 and r.live > 0, tag + "a typed burst %s" % [r])
	var c: Color = r.color
	_check(c.r > 0.5 and c.r > c.g * 2.0 and c.r > c.b * 2.0, tag + "the number is a dark crimson, not magenta %s" % [c])
	_check(COMBAT_FX.TYPE_COLORS["dark_side"].b < 0.15, tag + "no blue in the palette entry")
	var core := 0
	var sparks := 0
	for n in fx.find_children("*", "GPUParticles3D", true, false):
		var gp := n as GPUParticles3D
		if n.name == "DarkSideCore":
			core += 1
			var q := gp.draw_pass_1 as QuadMesh
			var code: String = ((q.material as ShaderMaterial).shader as Shader).code
			_check(not code.contains("blend_add"), tag + "the dark core is not additive")
			var ramp: Gradient = ((gp.process_material as ParticleProcessMaterial).color_ramp as GradientTexture1D).gradient
			_check(ramp.colors[1].r < 0.1 and ramp.colors[1].g < 0.1 and ramp.colors[1].b < 0.1, tag + "the core is black")
			_check(gp.amount <= 3 and gp.lifetime <= 0.4, tag + "the core is a few puffs and short (%d, %f s)" % [gp.amount, gp.lifetime])
		elif n.name == "SparksFx":
			sparks += 1
		elif n.name == "WispsFx":
			_check(gp.amount <= 3, tag + "only the common hit puff of wisps (%d)" % gp.amount)
		else:
			_check(false, tag + "unexpected particle system %s (no big smoke)" % n.name)
	if tier >= MODERN_FX.FAST:
		_check(core == 1, tag + "one small black core (%d)" % core)
		_check(sparks == 1, tag + "the common typed-burst sparks (%d)" % sparks)
	else:
		_check(core == 0 and sparks == 0, tag + "no particle systems at tier 1")
