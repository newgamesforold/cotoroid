# SPDX-License-Identifier: GPL-3.0-or-later
#
# The Force's hold on a body (rules 1, 2 and 4): a
# Force-blue aura drawn on the creature's OWN meshes, not a primitive round it. Each visible mesh of
# the body gets a twin with the aura material (scripts/body_twins.gd, the technique of the status
# looks: same mesh, skin and skeleton, so the aura follows the skinned body), drawn by
# shaders/fx_body_aura.gdshader: a fresnel shell with a slow flowing breakup, an anchor band (the
# whole body, or the head, neck, chest or legs only, a soft height band from the body's hooks),
# accent glints in the side's colour (1.2a), ink fouling the blue on the dark side, and optionally
# thin normal-blended `dark_ink` wisps curling off it (fx_ink.gd, with turbulence).
#
# Rule 2: nothing doubles up round a target. Every frame the aura asks the runner
# (`kit.envelops(entity, look)`, power_fx.gd) whether something already surrounds the creature (Stasis
# ice, a Force barrier, an energy shield, any look that says it envelops it); while it does the aura
# fades out (its smoke stops) and it comes back when that ends, if it is still held.
#
# A part of a look (fx_look.gd `add_part`): `tick(dt) -> bool`, `set_held(bool)`. API:
#   AURA.start(look, entity, opts) -> aura      added to `look`; null when the cap refused it (counted)
#       opts: mask ("whole" | "head" | "neck" | "chest" | "legs"), color (force_core), color_high
#             (= color), rim_color (force_rim), intensity (1.0), gain (1.0), rim_power (2.2), fill (0),
#             breakup (0.8), flow (m/s, 0.2; negative flows down), bands / band_speed (flow bands),
#             side ("light" | "dark" | "universal"; default the look's side()), accent (Color: the
#             glints; default the side's accent), glints (0.6; 0 none), ink (dark side 0.35),
#             smoke (wisps alive at once, 0 none), smoke_dir (Vector3.UP), fade_in (0.15),
#             fade_out (0.35), life_s (0: until end()), end_when_still (bool: ends once the body has
#             been thrown and come to rest: Push and Wave "until the victim lands"), still_max_s (1.6),
#             sweep_from / sweep_to / sweep_s / sweep_band (the shown band's top moves from one height
#             above the feet to another: a flush that sinks), envelop_hide (true), grow (0.015)
#   aura.set_intensity(x), aura.level           the brightness the look drives (0..1+)
#   aura.low_m / aura.high_m                    a window above the feet (metres) clipping the mask
#   aura.set_colors(low, high)
#   aura.end(fade_s = -1)                       fades out (fade_out) and ends; its smoke stops
#   aura.done()                                 ends on the next tick, no fade
#   aura.hidden                                 true while something envelops the creature
#   aura.twin_count(), aura.mask_band()        for the smoke and the board
# Tiers: 1 the fresnel shell only (no breakup, glints, ink or smoke); 2 and up all of it, the smoke
# within the cast's particle budget (`kit.particles`). At most MAX_LIVE auras at once over every look;
# a refusal is counted (`auras_refused` in the runner's stats).
extends Node3D

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const INK := preload("res://scripts/fx_redesign/fx_ink.gd")
const TWINS := preload("res://scripts/body_twins.gd")
const SHADER := preload("res://scripts/fx_redesign/shaders/fx_body_aura.gdshader")
const PATH := "res://scripts/fx_redesign/fx_body_aura.gd"

const MASKS := ["whole", "head", "neck", "chest", "legs"]
const MAX_LIVE := 16
const REBUILD_CHECK := 0.5     # seconds between checks that the body's meshes are the same
const HIDE_S := 0.15           # the fade while something envelops the creature
const STILL_MIN_S := 0.25      # end_when_still: never before this
const STILL_SPEED := 0.3       # m/s: below this the body has come to rest
const STILL_HOLD_S := 0.12
const STILL_MOVED := 0.2       # metres it must have moved to count as thrown
const UNMOVED_S := 0.6         # a body the core never moved ends this long after the start

## Auras live at once over every look (the cap).
static var live := 0

var look: Node
var kit: Node
var entity := -1
var mask := "whole"
var level := 1.0
var gain := 1.0
var low_m := -1000.0
var high_m := 1000.0
var hidden := false
var held := false
var age := 0.0
var ending := false
var rebuilds := 0
var material: ShaderMaterial
var smoke: GPUParticles3D = null
var _opts := {}
var _counted := false
var _gone := false
var _body: Node3D = null
var _twins: Array = []
var _check := 0.0
var _fade := 0.0
var _env := 1.0
var _fade_in := 0.15
var _fade_out := 0.35
var _life := 0.0
var _band := Vector3(-1000.0, 1000.0, 0.15)
var _still := false
var _last_feet := Vector3.ZERO
var _moved := 0.0
var _rest := 0.0
var _smoke_on := false
var _first := true
var _no_body_counted := false


static func start(owner_look: Node, who: int, opts := {}) -> Node3D:
	var kit_node: Node = owner_look.get("kit")
	if live >= MAX_LIVE:
		if kit_node != null and kit_node.has_method("count"):
			kit_node.count("auras_refused")
		return null
	var a: Node3D = load(PATH).new()
	owner_look.add_part(a)
	a.setup(owner_look, who, opts)
	return a


## Builds the aura on `who` for `owner_look` (start() calls it; an owner that ticks the aura itself,
## such as _light_parts.gd RimShell, adds it as its own child and calls this).
func setup(owner_look: Node, who: int, opts: Dictionary) -> void:
	look = owner_look
	kit = look.get("kit")
	entity = who
	_opts = opts
	if not _counted:
		_counted = true
		live += 1
	name = "BodyAura"
	mask = str(opts.get("mask", "whole"))
	if not mask in MASKS:
		mask = "whole"
	level = float(opts.get("intensity", 1.0))
	gain = float(opts.get("gain", 1.0))
	_fade_in = maxf(float(opts.get("fade_in", 0.15)), 0.0)
	_fade_out = maxf(float(opts.get("fade_out", 0.35)), 0.01)
	_life = float(opts.get("life_s", 0.0))
	_still = bool(opts.get("end_when_still", false))
	if float(opts.get("sweep_s", 0.0)) > 0.0 and _life <= 0.0:
		_life = float(opts.sweep_s)
	var side := str(opts.get("side", look.call("side") if look.has_method("side") else "universal"))
	var acc: Dictionary = PALETTE.accent(side)
	var rich := MODERN_FX.tier >= MODERN_FX.FAST
	var col: Color = opts.get("color", PALETTE.FORCE_CORE)
	material = ShaderMaterial.new()
	material.shader = SHADER
	material.set_shader_parameter("tint_low", col)
	material.set_shader_parameter("tint_high", opts.get("color_high", col))
	material.set_shader_parameter("rim_tint", opts.get("rim_color", PALETTE.FORCE_RIM))
	material.set_shader_parameter("accent", opts.get("accent", acc.accent))
	material.set_shader_parameter("ink", PALETTE.DARK_INK)
	material.set_shader_parameter("grow", float(opts.get("grow", 0.015)))
	material.set_shader_parameter("rim_pow", float(opts.get("rim_power", 2.2)))
	material.set_shader_parameter("fill", float(opts.get("fill", 0.0)))
	material.set_shader_parameter("flow", float(opts.get("flow", 0.2)))
	material.set_shader_parameter("bands", float(opts.get("bands", 0.0)))
	material.set_shader_parameter("band_speed", float(opts.get("band_speed", 0.0)))
	# Tier 1: the fresnel shell only.
	material.set_shader_parameter("breakup", float(opts.get("breakup", 0.8)) if rich else 0.0)
	material.set_shader_parameter("glints", float(opts.get("glints", 0.6)) if rich else 0.0)
	material.set_shader_parameter("ink_amount", float(opts.get("ink", 0.35 if side == "dark" else 0.0)) if rich else 0.0)
	material.set_shader_parameter("presence", 0.0)
	_fade = 1.0 if _fade_in <= 0.0 else 0.0
	_make_twins()
	var wisps := int(opts.get("smoke", 0))
	if wisps > 0 and rich and kit != null:
		_make_smoke(wisps)
	if kit != null and kit.alive(entity):
		_last_feet = kit.feet(entity)
	tick(0.0)


func set_held(h: bool) -> void:
	held = h
	if smoke != null and is_instance_valid(smoke) and smoke.has_method("set_held"):
		smoke.set_held(h)


func set_intensity(x: float) -> void:
	level = x


func set_colors(low: Color, high: Color) -> void:
	material.set_shader_parameter("tint_low", low)
	material.set_shader_parameter("tint_high", high)


## Fades out (over `fade_s`, default the aura's fade_out) and ends; the smoke stops at once.
func end(fade_s := -1.0) -> void:
	if ending:
		return
	ending = true
	if fade_s >= 0.0:
		_fade_out = maxf(fade_s, 0.01)
	_stop_smoke()


## Ends on the next tick, no fade.
func done() -> void:
	ending = true
	_fade = 0.0
	_fade_out = 0.01
	_stop_smoke()


func twin_count() -> int:
	return _twins.size()


## The shown band in world metres: (bottom, top, softness).
func mask_band() -> Vector3:
	return _band


## How much shows now (fade x envelop), 0..1.
func presence() -> float:
	return _fade * _env


func tick(dt: float) -> bool:
	if held:
		dt = 0.0
	age += dt
	if kit == null or not is_instance_valid(kit) or not kit.alive(entity):
		_release()
		return false
	if _life > 0.0 and age >= _life and not ending:
		end()
	if _still and not ending:
		_watch_landing(dt)
	# Rule 2: hide while something already surrounds the creature; come back after.
	hidden = bool(kit.envelops(entity, look)) if kit.has_method("envelops") and bool(_opts.get("envelop_hide", true)) else false
	if _first:
		_first = false
		_env = 0.0 if hidden else 1.0
	else:
		_env = move_toward(_env, 0.0 if hidden else 1.0, dt / HIDE_S)
	if ending:
		_fade = maxf(_fade - dt / _fade_out, 0.0)
		if _fade <= 0.0:
			_release()
			return false
	elif _fade_in > 0.0:
		_fade = minf(_fade + dt / _fade_in, 1.0)
	_update_smoke()
	# The body: rebuilt meshes (an armour swap) or a body that came late get new twins.
	var body: Node3D = _find_body()
	if body != _body:
		TWINS.free_all(_twins)
		_make_twins()
	_check -= dt
	var flags := TWINS.sync(_twins, presence() > 0.003)
	if (flags & TWINS.STALE) != 0 or (_check <= 0.0 and _twins.is_empty()):
		TWINS.free_all(_twins)
		_make_twins()
		rebuilds += 1
	if _check <= 0.0:
		_check = REBUILD_CHECK
	_update_band()
	material.set_shader_parameter("level", level * gain * presence())
	material.set_shader_parameter("presence", presence())
	material.set_shader_parameter("t", age)
	return true


func _find_body() -> Node3D:
	if kit != null and kit.has_method("body"):
		var b: Variant = kit.body(entity)
		if is_instance_valid(b) and b is Node3D:
			return b
	return null


func _make_twins() -> void:
	_body = _find_body()
	if _body != null:
		TWINS.make(_body, material, "AuraTwin", "aura_twin", _twins)
	if not _twins.is_empty() and kit != null and kit.has_method("count"):
		kit.count("aura_twins", _twins.size())
	if _twins.is_empty() and not _no_body_counted and kit != null and kit.has_method("count"):
		_no_body_counted = true
		kit.count("aura_no_body")


## The anchor band from the body's hooks (world metres), clipped by low_m / high_m (or the sweep).
func _update_band() -> void:
	var feet: Vector3 = kit.feet(entity)
	var head_y: float = float(kit.point(entity, "head").y)
	var body_h := maxf(head_y - feet.y + 0.14, 0.4)
	var s := body_h / 1.8
	var lo := -1000.0
	var hi := 1000.0
	var soft := 0.15 * s
	match mask:
		"head":
			lo = head_y - 0.12 * s
			soft = 0.14 * s
		"neck":
			var c: float = float(kit.point(entity, "throat").y) + 0.04 * s
			lo = c - 0.07 * s
			hi = c + 0.07 * s
			soft = 0.06 * s
		"chest":
			var c2: float = float(kit.point(entity, "chest").y)
			lo = c2 - 0.16 * s
			hi = c2 + 0.16 * s
			soft = 0.12 * s
		"legs":
			hi = feet.y + 0.5 * body_h
			soft = 0.2 * s
	var sweep_s := float(_opts.get("sweep_s", 0.0))
	if sweep_s > 0.0:
		var f := clampf(age / sweep_s, 0.0, 1.0)
		var top := lerpf(float(_opts.get("sweep_from", body_h)), float(_opts.get("sweep_to", 0.0)), f)
		high_m = top
		var band_h := float(_opts.get("sweep_band", 0.0))
		low_m = top - band_h if band_h > 0.0 else -1000.0
	lo = maxf(lo, feet.y + low_m)
	hi = minf(hi, feet.y + high_m)
	_band = Vector3(lo, hi, soft)
	material.set_shader_parameter("mask_lo", lo)
	material.set_shader_parameter("mask_hi", hi)
	material.set_shader_parameter("mask_soft", soft)
	material.set_shader_parameter("body_y0", feet.y)
	material.set_shader_parameter("body_h", body_h)


## Push and Wave: the aura holds from the impact until the thrown body comes to rest (the core's
## flight is over), or UNMOVED_S when the core never moved it, at most still_max_s.
func _watch_landing(dt: float) -> void:
	if dt <= 0.0:
		return
	var feet: Vector3 = kit.feet(entity)
	var step := feet.distance_to(_last_feet)
	_last_feet = feet
	_moved += step
	var speed := step / dt
	_rest = _rest + dt if speed < STILL_SPEED else 0.0
	if age < STILL_MIN_S:
		return
	if (_moved >= STILL_MOVED and _rest >= STILL_HOLD_S) or (_moved < 0.05 and age >= UNMOVED_S) or age >= float(_opts.get("still_max_s", 1.6)):
		end()


# ---------------------------------------------------------------- smoke (rule 3)

## The anchor's centre (world): where the wisps leave the body.
func _smoke_at() -> Vector3:
	match mask:
		"head":
			return kit.point(entity, "head")
		"neck":
			return kit.point(entity, "throat") + Vector3(0.0, 0.03, 0.0)
		"legs":
			return kit.feet(entity) + Vector3(0.0, 0.45, 0.0)
	return kit.point(entity, "chest")


## Thin black wisps curling off the held part: normal-blended dark_ink with a hair of Force blue at
## the edge, small and quick, with turbulence so they curl rather than rise straight.
func _make_smoke(wanted: int) -> void:
	var n: int = int(kit.particles(look, {2: maxi(wanted / 2, 1), 3: wanted, 4: wanted}))
	if n <= 0:
		return
	var neck := mask == "neck" or mask == "head"
	var o := INK.wisp_opts({"shape": "sphere", "radius": 0.08 if neck else 0.22, "dir": _opts.get("smoke_dir", Vector3.UP), "cone_deg": 70.0,
		"speed": Vector2(0.12, 0.35), "gravity": 0.08, "damping": 0.8, "life_s": 1.0, "size": Vector2(0.04, 0.1) if neck else Vector2(0.05, 0.13),
		"alpha": 0.5, "erode": 0.5, "edge": PALETTE.FORCE_CORE, "edge_amount": 0.35, "edge_hdr": 1.0, "edge2_amount": 0.0})
	if look.has_method("side") and str(look.call("side")) == "dark":
		o["edge2"] = PALETTE.DARK_CRIMSON
		o["edge2_amount"] = 0.5
	smoke = INK.stream(look, n, o)
	if smoke == null:
		return
	var pm := smoke.process_material as ParticleProcessMaterial
	if pm != null:
		pm.turbulence_enabled = true
		pm.turbulence_noise_strength = 1.6
		pm.turbulence_noise_scale = 1.2
		pm.turbulence_noise_speed = Vector3(0.0, 0.4, 0.0)
		pm.turbulence_influence_min = 0.05
		pm.turbulence_influence_max = 0.14
	smoke.set("follow", _smoke_at)
	smoke.global_position = _smoke_at()
	_smoke_on = true


func _update_smoke() -> void:
	if smoke == null or not is_instance_valid(smoke) or ending:
		return
	var on := not hidden
	if on != _smoke_on:
		_smoke_on = on
		smoke.emitting = on


func _stop_smoke() -> void:
	if smoke != null and is_instance_valid(smoke) and smoke.has_method("stop"):
		smoke.stop()
	smoke = null


## Frees the twins and the cap slot now (an owner that ends the aura without ticking it out).
func release() -> void:
	_release()


func _release() -> void:
	if _gone:
		return
	_gone = true
	_stop_smoke()
	TWINS.free_all(_twins)
	if _counted:
		_counted = false
		live = maxi(live - 1, 0)


func _exit_tree() -> void:
	_release()
