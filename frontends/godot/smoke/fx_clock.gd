# SPDX-License-Identifier: GPL-3.0-or-later
#
# Smoke test of the effects clock (scripts/fx_clock.gd) and of the smoke density rules of
# scripts/fx_particles.gd (puff_demand, is_fill, tier_ratio, the short vent's class). Synthetic data only.
extends Node

const CLOCK := preload("res://scripts/fx_clock.gd")
const FX := preload("res://scripts/fx_particles.gd")
const GFX := preload("res://scripts/settings_graphics.gd")

var _failed := false


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failed = true
		printerr("fx_clock_smoke FAIL: ", what)


func _ready() -> void:
	CLOCK.reset()
	CLOCK.override = -1
	var tree := get_tree()
	var gpu := GPUParticles3D.new()
	var cpu := CPUParticles3D.new()
	var slow := GPUParticles3D.new()
	slow.speed_scale = 0.4
	var own := GPUParticles3D.new()
	own.set_meta(CLOCK.EXEMPT_META, true)
	for n in [gpu, cpu, slow, own]:
		add_child(n)

	# A running clock advances and writes the uniform.
	CLOCK.sync(tree, false, 0.5)
	_check(is_equal_approx(CLOCK.time, 0.5), "time runs")
	_check(is_equal_approx(gpu.speed_scale, 1.0) and is_equal_approx(cpu.speed_scale, 1.0), "running nodes untouched")

	# Held: time does not advance, every particle node stops, the uniform keeps its value.
	CLOCK.sync(tree, true, 0.5)
	CLOCK.sync(tree, true, 0.5)
	_check(is_equal_approx(CLOCK.time, 0.5), "held time does not advance (%f)" % CLOCK.time)
	_check(gpu.speed_scale == 0.0 and cpu.speed_scale == 0.0 and slow.speed_scale == 0.0, "held nodes stop")
	_check(is_equal_approx(own.speed_scale, 1.0), "an exempt node is left alone")
	_check(CLOCK.step(0.016) == 0.0, "step is 0 while held")
	var late := CPUParticles3D.new()
	add_child(late)
	_check(CLOCK.adopt(late) and late.speed_scale == 0.0, "a node built while held starts held")

	# Released: the same speeds come back, time carries on from where it was.
	CLOCK.sync(tree, false, 0.25)
	_check(is_equal_approx(CLOCK.time, 0.75), "time continues after release (%f)" % CLOCK.time)
	_check(is_equal_approx(gpu.speed_scale, 1.0) and is_equal_approx(cpu.speed_scale, 1.0) and is_equal_approx(late.speed_scale, 1.0), "released nodes run")
	_check(is_equal_approx(slow.speed_scale, 0.4), "a node's own speed comes back (%f)" % slow.speed_scale)
	_check(is_equal_approx(CLOCK.step(0.016), 0.016), "step is the delta when running")

	# The override stands in for a world (a gallery, a tool).
	CLOCK.override = 1
	_check(CLOCK.world_held(tree), "override holds")
	CLOCK.override = -1
	_check(not CLOCK.world_held(tree), "no scene, no world: running")

	_density()
	_fill_look()
	CLOCK.reset()
	if _failed:
		print("FX_CLOCK_SMOKE FAILED")
		get_tree().quit(1)
	else:
		print("FX_CLOCK_SMOKE_OK")
		get_tree().quit(0)


func _density() -> void:
	# demand: the original's count, as puffs.
	_check(FX.puff_demand(FX.SMOKE, 40.0, 6.0) == 640, "smoke demand (%d)" % FX.puff_demand(FX.SMOKE, 40.0, 6.0))
	_check(FX.puff_demand(FX.SMOKE, 0.0, 6.0) == 0, "no birth rate, no demand")
	# fill: big and long-lived, or stationary; never a plume or other classes.
	_check(FX.is_fill(FX.SMOKE, {"size": 5.0, "life": 6.0}), "big long puffs fill")
	_check(FX.is_fill(FX.CLOUD, {"size": 5.0, "life": 6.0}), "a cloud fills")
	_check(FX.is_fill(FX.SMOKE, {"size": 0.5, "life": 2.0, "stationary": true}), "stationary smoke fills")
	_check(not FX.is_fill(FX.SMOKE, {"size": 0.5, "life": 2.0}), "a small plume does not")
	_check(not FX.is_fill(FX.STEAM, {"size": 5.0, "life": 6.0}), "steam does not")
	_check(not FX.is_fill(FX.FIRE, {"size": 5.0, "life": 6.0}), "fire does not")
	# faint smoke (a vent's wisp) is drawn as it is, never thickened into a haze, however big and long-lived.
	_check(not FX.is_fill(FX.SMOKE, {"size": 3.0, "life": 5.0, "alpha": 0.15}), "a faint vent does not")
	_check(not FX.is_fill(FX.SMOKE, {"size": 0.5, "life": 4.0, "stationary": true, "alpha": 0.1}), "nor faint stationary smoke")
	_check(FX.is_fill(FX.SMOKE, {"size": 3.0, "life": 5.0, "alpha": FX.FILL_ALPHA_MIN}), "smoke at the threshold fills")
	# classify reports the most opaque of the three keys.
	var vent := FX.classify({"update": "fountain", "render": "normal", "blend": "normal"},
		{"lifeexp": [4.0], "sizestart": [1.0], "sizemid": [1.5], "sizeend": [3.0], "velocity": [0.3],
		"alphastart": [0.0], "alphamid": [0.15], "alphaend": [0.0],
		"colormid": [0.48, 0.56, 0.6], "birthrate": [25.0]}, {})
	_check(is_equal_approx(float(vent.get("alpha", -1.0)), 0.15), "classify: peak alpha (%s)" % vent.get("alpha"))
	_check((vent.kind == FX.SMOKE or vent.kind == FX.CLOUD) and not FX.is_fill(vent.kind, vent), "classify: a faint vent is smoke or cloud, not fill (%s)" % vent.kind)
	# tier ratios: the caps and densities come from settings_graphics.gd.
	var fill := GPUParticles3D.new()
	var plain := GPUParticles3D.new()
	for pair in [[fill, true], [plain, false]]:
		var v: GPUParticles3D = pair[0]
		v.set_meta("fx_kind", FX.SMOKE)
		v.set_meta("fx_demand", 150)
		v.set_meta("fx_fill", pair[1])
		v.amount = ceili(150.0 * GFX.fill_density_max()) if pair[1] else 150
	_check(is_equal_approx(FX.tier_ratio(plain, 3), 1.0), "data count at tier 3")
	_check(is_equal_approx(FX.tier_ratio(plain, 2), 0.7), "tier 2 draws 70 percent")
	var drawn3 := FX.tier_ratio(fill, 3) * fill.amount
	_check(absf(drawn3 - 150.0 * GFX.fill_density(3)) < 2.0, "fill smoke is thickened at tier 3 (%f)" % drawn3)
	var drawn4 := FX.tier_ratio(fill, 4) * fill.amount
	_check(drawn4 > drawn3, "and more at tier 4")
	fill.set_meta("fx_demand", 2000)
	_check(FX.tier_ratio(fill, 3) * fill.amount <= GFX.smoke_cap(3) + 1.0, "the tier's cap holds")
	fill.free()
	plain.free()
	# the short vent: a jet that plays its sheet and nothing pulls down is a puff; spray and rings are not.
	var vent_c := {"lifeexp": [0.35], "sizestart": [0.3], "sizemid": [1.0], "sizeend": [1.0], "velocity": [3.0], "randvel": [0.3],
		"colorstart": [0.8, 0.8, 0.8], "colormid": [0.8, 0.8, 0.8], "framestart": [0.0], "frameend": [15.0], "mass": [0.0]}
	var vent_e := {"update": "fountain", "blend": "normal", "render": "normal", "x_grid": 4, "y_grid": 4}
	var kind: String = FX.classify(vent_e, vent_c, {})["kind"]
	_check(kind == FX.STEAM or kind == FX.SMOKE, "a short sheet-playing jet is a puff (%s)" % kind)
	var ring_c := vent_c.duplicate()
	ring_c["mass"] = [1.5]
	ring_c["framestart"] = [2.0]
	ring_c["frameend"] = [2.0]
	_check(FX.classify(vent_e, ring_c, {})["kind"] == FX.OTHER, "a falling single-frame spurt stays spray")


# Fill smoke is thickened and enlarged by tier (settings_graphics.gd), the others are not.
func _fill_look() -> void:
	_check(GFX.fill_gain(3) > 1.0 and GFX.fill_scale(3) > 1.0, "fill puffs are thicker and bigger at tier 3")
	_check(GFX.fill_gain(4) >= GFX.fill_gain(3) and GFX.fill_scale(4) >= GFX.fill_scale(3), "and no less at tier 4")
	var v := GPUParticles3D.new()
	var pm := ParticleProcessMaterial.new()
	v.process_material = pm
	v.set_meta("fx_scale_spread", Vector2(0.7, 1.3))
	v.set_meta("fx_scale_k", 1.5)
	v.set_meta("fx_size_scale", 2.0)
	FX.apply_size(v)
	_check(is_equal_approx(pm.scale_min, 2.1) and is_equal_approx(pm.scale_max, 3.9), "puff scale = size x fill x spread (%f %f)" % [pm.scale_min, pm.scale_max])
	v.free()
