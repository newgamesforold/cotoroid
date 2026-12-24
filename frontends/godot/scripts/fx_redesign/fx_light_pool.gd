# SPDX-License-Identifier: GPL-3.0-or-later
#
# M9 light pool of the effects redesign.
# Shadowless OmniLight3Ds, specular 0.2, reused; at most MAX_LIVE lit at once. A light refused
# (pool full, or the tier allows none) is counted and warned about once, never dropped silently.
# The runner (power_fx.gd) owns one pool and ticks it; looks reach it as `kit.lights`.
#
# API:
#   var h := kit.lights.flash(at, color, energy, range_m, rise_s, tau_s, life_s, player_cast)
#       a light that rises over rise_s to `energy`, then decays exp(-t/tau) and goes out after
#       life_s; returns a handle >= 0, or -1 when refused. Tier 1 lights only the player's own
#       cast (`player_cast`); tier 0 none.
#   kit.lights.hold(at, color, energy, range_m, player_cast) -> handle   a steady light until
#       release(h); the same caps
#   kit.lights.move(h, at)                follow a point
#   kit.lights.set_energy(h, energy)      drive it yourself
#   kit.lights.release(h, fade_s := 0.1) fade out and return it to the pool
#   kit.lights.stats() -> {live, lit, refused, refused_tier}
#   One light per cast is the brief's rule; the pool does not know casts, so a look keeps to one.
extends Node

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const MAX_LIVE := 4
const SPECULAR := 0.2

var _free: Array[OmniLight3D] = []
var _live := {}   # handle -> {light, mode, t, rise, tau, life, energy, fade, fade_left}
var _next := 1
var _held := false
var _warned := false
var counts := {"lit": 0, "refused": 0, "refused_tier": 0}


func flash(at: Vector3, color: Color, energy: float, range_m: float, rise_s: float, tau_s: float, life_s: float, player_cast := false) -> int:
	var h := _take(at, color, range_m, player_cast)
	if h < 0:
		return h
	_live[h].merge({"mode": "flash", "rise": maxf(rise_s, 0.0), "tau": maxf(tau_s, 0.01), "life": life_s, "energy": energy}, true)
	_apply(h)
	return h


func hold(at: Vector3, color: Color, energy: float, range_m: float, player_cast := false) -> int:
	var h := _take(at, color, range_m, player_cast)
	if h < 0:
		return h
	_live[h].merge({"mode": "hold", "energy": energy}, true)
	_apply(h)
	return h


func move(h: int, at: Vector3) -> void:
	if _live.has(h):
		(_live[h].light as OmniLight3D).global_position = at


func set_energy(h: int, energy: float) -> void:
	if _live.has(h):
		_live[h]["energy"] = energy
		if str(_live[h].mode) == "hold":
			(_live[h].light as OmniLight3D).light_energy = energy


func release(h: int, fade_s := 0.1) -> void:
	if not _live.has(h):
		return
	var r: Dictionary = _live[h]
	r["mode"] = "fade"
	r["fade"] = maxf(fade_s, 0.001)
	r["fade_left"] = r.fade
	r["from"] = (r.light as OmniLight3D).light_energy


func live() -> int:
	return _live.size()


func stats() -> Dictionary:
	var out := counts.duplicate()
	out["live"] = _live.size()
	return out


func set_held(h: bool) -> void:
	_held = h


func clear() -> void:
	for h in _live.keys():
		_put_back(h)


func tick(dt: float) -> void:
	if _held:
		dt = 0.0
	for h in _live.keys():
		var r: Dictionary = _live[h]
		r["t"] = float(r.t) + dt
		match str(r.mode):
			"flash":
				if float(r.t) >= float(r.life):
					_put_back(h)
					continue
			"fade":
				r["fade_left"] = float(r.fade_left) - dt
				if float(r.fade_left) <= 0.0:
					_put_back(h)
					continue
		_apply(h)


func _apply(h: int) -> void:
	var r: Dictionary = _live[h]
	var light: OmniLight3D = r.light
	match str(r.mode):
		"flash":
			var t := float(r.t)
			var rise := float(r.rise)
			var e := float(r.energy)
			light.light_energy = e * (t / rise if rise > 0.0 and t < rise else exp(-(t - rise) / float(r.tau)))
		"hold":
			light.light_energy = float(r.energy)
		"fade":
			light.light_energy = float(r.from) * clampf(float(r.fade_left) / float(r.fade), 0.0, 1.0)


func _take(at: Vector3, color: Color, range_m: float, player_cast: bool) -> int:
	if MODERN_FX.tier <= MODERN_FX.OFF or (MODERN_FX.tier == MODERN_FX.LOW and not player_cast):
		counts["refused_tier"] += 1
		return -1
	if _live.size() >= MAX_LIVE:
		counts["refused"] += 1
		if not _warned:
			_warned = true
			push_warning("fx_light_pool: %d Force lights are lit; a further one is refused and counted in stats().refused" % MAX_LIVE)
		return -1
	var light: OmniLight3D = _free.pop_back() if not _free.is_empty() else null
	if light == null:
		light = OmniLight3D.new()
		light.shadow_enabled = false
		light.light_specular = SPECULAR
		light.top_level = true
		add_child(light)
	light.visible = true
	light.light_color = color
	light.omni_range = range_m
	light.omni_attenuation = 1.2
	light.light_energy = 0.0
	if light.is_inside_tree():
		light.global_position = at
	else:
		light.position = at
	var h := _next
	_next += 1
	_live[h] = {"light": light, "mode": "hold", "t": 0.0, "energy": 0.0}
	counts["lit"] += 1
	return h


func _put_back(h: int) -> void:
	var light: OmniLight3D = _live[h].light
	_live.erase(h)
	if is_instance_valid(light):
		light.visible = false
		light.light_energy = 0.0
		_free.append(light)
