# SPDX-License-Identifier: GPL-3.0-or-later
#
# Shared pieces of the light-side families (light_mind.gd, light_heal.gd, light_resist.gd,
# light_suppress.gd, light_speed.gd, light_valor.gd; 2.8,
# 2.10-2.13). Not a family (the leading "_" keeps the registry's scan off it).
#
#   PARTS.rim(look, entity, opts) -> RimShell     a glow on the body or a column (cylinder) in the
#       light-side colours; the look drives `level`, `low_m`, `high_m`.
#       opts: kind ("capsule" | "column"), radius, height, color_low, color_high, rim_power, fill,
#             flow, flow_amount, gain, lag_s (trails the body: the Master ghost), life_s
#       Section 10 rule 4: kind "capsule" no longer draws a capsule. It is a body aura on the creature's
#       own meshes (fx_body_aura.gd): color_low / color_high are its feet-to-head gradient, rim_power,
#       fill and gain as before, flow / flow_amount its flow bands, plus breakup (0.35), glints (0),
#       grow (0.015) and envelop_hide (true: it hides while something surrounds the creature, rule 2).
#       It has no mesh of its own (the RimShell node only drives the aura). A body shell cannot trail
#       the body, so `lag_s` (the Master Speed ghost) draws nothing: counted as `rim_ghost_unsupported`.
#   PARTS.lattice(look, entity, opts) -> Lattice  the resistance lattice sphere (sweep and hit patch)
#   PARTS.grow(look, node, from, to, dur, fade_tail) -> Grow   scales a distortion part and fades it
#   PARTS.flash(look, at, color, energy, range)    the one pooled light of a cast (tier rules in the pool)
#   PARTS.body_height(kit, entity) -> float        the creature's height from its hooks
# Every part has `tick(dt) -> bool` and `set_held(bool)` (fx_look.gd), is frozen while the clock is held
# and ends itself; nothing here runs at tier 0.
extends RefCounted

const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const RIM_SHADER := preload("res://scripts/fx_redesign/shaders/fx_light_rim.gdshader")
const LATTICE_SHADER := preload("res://scripts/fx_redesign/shaders/fx_light_lattice.gdshader")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const DUST := preload("res://scripts/fx_redesign/fx_dust.gd")
const AURA := preload("res://scripts/fx_redesign/fx_body_aura.gd")

## A shell's overall gain: level 1.0 is a bright rim, still below a lit blade (brief 1.5).
const RIM_GAIN := 1.4
const MIN_HEIGHT := 0.8
const MAX_HEIGHT := 5.0


static func body_height(kit: Node, entity: int) -> float:
	if kit == null or not kit.alive(entity):
		return 1.8
	var h: float = float(kit.point(entity, "head").y) - float(kit.feet(entity).y) + 0.2
	return clampf(h, MIN_HEIGHT, MAX_HEIGHT)


static func rim(look: Node, entity: int, opts := {}) -> MeshInstance3D:
	var r := RimShell.new()
	r.look = look
	look.add_part(r)
	r.setup(look.get("kit"), entity, opts)
	return r


static func lattice(look: Node, entity: int, opts := {}) -> MeshInstance3D:
	var l := Lattice.new()
	look.add_part(l)
	l.setup(look.get("kit"), entity, opts)
	return l


static func grow(look: Node, node: Node3D, from: float, to: float, dur: float, fade_tail := 0.5) -> Node:
	var g := Grow.new()
	g.node = node
	g.from = from
	g.to = to
	g.dur = maxf(dur, 0.01)
	g.tail = fade_tail
	look.add_part(g)
	g.tick(0.0)
	return g


static func flash(look: Node, at: Vector3, color: Color, energy: float, range_m: float, tau_s := 0.2, life_s := 0.8) -> int:
	var kit: Node = look.get("kit")
	if kit == null:
		return -1
	return int(kit.lights.flash(at, color, energy, range_m, 0.04, tau_s, life_s, bool((look.get("cast") as Dictionary).get("player", false))))




# ---------------------------------------------------------------- side accent (brief 1.2a)

## The colour a look's side adds to its Force blue: gold for light, crimson for dark, force_rim for
## universal (blue-white highlights, no accent). Read from `look.side()` (the game data), never a name.
static func accent_color(look: Node) -> Color:
	return PALETTE.accent(str(look.call("side")))["accent"]


## True when the power is light side (the gold of 1.2a belongs to it).
static func is_light(look: Node) -> bool:
	return str(look.call("side")) == "light"


## Accent sparkle at `at`: gold motes that rise (light) or crimson embers that sink (dark); nothing for
## universal unless `opts.universal` is true (then blue-white highlights). `by_tier` is the kit's
## particle budget table ({2: n, 3: n, 4: n}). Other opts go to DUST.burst. Returns the emitter or null.
static func sparkle(look: Node, at: Vector3, by_tier: Dictionary, opts := {}) -> Node:
	var side: String = str(look.call("side"))
	if side == "universal" and not bool(opts.get("universal", false)):
		return null
	var kit: Node = look.get("kit")
	if kit == null:
		return null
	var n: int = kit.particles(look, by_tier)
	if n <= 0:
		return null
	var acc: Dictionary = PALETTE.accent(side)
	var o := {"dir": Vector3.UP if float(acc.drift) >= 0.0 else Vector3.DOWN, "cone_deg": 40.0, "speed": Vector2(0.3, 0.7),
		"gravity": 0.0 if float(acc.drift) >= 0.0 else -0.5, "life_s": 1.0, "size": Vector2(0.015, 0.04), "blend": "add",
		"color": acc.accent if side != "universal" else PALETTE.FORCE_RIM}
	o.merge(opts, true)
	o.erase("universal")
	return DUST.burst(look, at, n, o)

# ---------------------------------------------------------------- body shell

class RimShell extends MeshInstance3D:
	var kit: Node
	var look: Node = null
	## Kind "capsule": the body aura it drives (fx_body_aura.gd, a child of this node), or null (no body
	## aura could be made: the cap, or a ghost with `lag_s`).
	var aura: Node3D = null
	var on_body := false
	var entity := -1
	## Brightness 0..1 (times the gain); the look drives it every frame.
	var level := 1.0
	## The shell shows only between feet.y + low_m and feet.y + high_m (world y window).
	var low_m := -1.0
	var high_m := 99.0
	var age := 0.0
	var held := false
	var life := 0.0
	var lag_s := 0.0
	var gain := 1.4
	var retired := false
	var _half := 0.9
	var _height := 1.8
	var _mat: ShaderMaterial
	var _hist: Array = []   # [age, feet]
	var _last_feet := Vector3.ZERO

	func setup(kit_node: Node, who: int, opts: Dictionary) -> void:
		kit = kit_node
		entity = who
		top_level = true
		cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		_height = float(opts.get("height", 0.0))
		if _height <= 0.0:
			_height = _body_height()
		gain = float(opts.get("gain", 1.4))
		life = float(opts.get("life_s", 0.0))
		lag_s = float(opts.get("lag_s", 0.0))
		var radius := float(opts.get("radius", clampf(_height * 0.24, 0.3, 1.2)))
		if str(opts.get("kind", "capsule")) != "column":
			_setup_aura(opts)
			tick(0.0)
			return
		# Kind "column" (left as it was; the families replacing their columns own that change).
		var c := CylinderMesh.new()
		c.top_radius = radius
		c.bottom_radius = radius
		c.height = _height
		c.radial_segments = 24
		c.rings = 1
		c.cap_top = false
		c.cap_bottom = false
		mesh = c
		_half = _height * 0.5
		_mat = ShaderMaterial.new()
		_mat.shader = RIM_SHADER
		_mat.set_shader_parameter("color_low", opts.get("color_low", PALETTE.FORCE_CORE))
		_mat.set_shader_parameter("color_high", opts.get("color_high", opts.get("color_low", PALETTE.FORCE_CORE)))
		_mat.set_shader_parameter("rim_power", float(opts.get("rim_power", 2.0)))
		_mat.set_shader_parameter("fill", float(opts.get("fill", 0.0)))
		_mat.set_shader_parameter("flow", float(opts.get("flow", 0.0)))
		_mat.set_shader_parameter("flow_amount", float(opts.get("flow_amount", 0.0)))
		_mat.set_shader_parameter("height", _height)
		material_override = _mat
		tick(0.0)

	## Kind "capsule" (section 10 rule 4): a glow on the body itself, the creature's own meshes, in the
	## shell's colours. No mesh of its own.
	func _setup_aura(opts: Dictionary) -> void:
		on_body = true
		mesh = null
		if lag_s > 0.0:
			# An after-image left behind a runner needs the body's pose of a moment ago; twins share the live
			# skeleton, so a body shell cannot lag. Drawn as nothing rather than as a capsule (counted).
			if kit != null and kit.has_method("count"):
				kit.count("rim_ghost_unsupported")
			return
		if look == null or AURA.live >= AURA.MAX_LIVE:
			if kit != null and kit.has_method("count"):
				kit.count("auras_refused")
			return
		var low: Color = opts.get("color_low", PALETTE.FORCE_CORE)
		var high: Color = opts.get("color_high", low)
		aura = AURA.new()
		add_child(aura)
		aura.setup(look, entity, {"mask": "whole", "color": low, "color_high": high, "rim_color": high,
			"rim_power": float(opts.get("rim_power", 2.0)), "fill": float(opts.get("fill", 0.0)), "gain": gain,
			"bands": float(opts.get("flow_amount", 0.0)), "band_speed": float(opts.get("flow", 0.0)),
			"breakup": float(opts.get("breakup", 0.35)), "glints": float(opts.get("glints", 0.0)), "ink": 0.0,
			"grow": float(opts.get("grow", 0.015)), "envelop_hide": bool(opts.get("envelop_hide", true)),
			"fade_in": 0.0, "fade_out": 0.1, "side": "universal", "intensity": level})

	# The shell is ending: its aura's twins and cap slot go now, not when the node is freed.
	func _drop_aura() -> void:
		if aura != null and is_instance_valid(aura):
			aura.release()

	func _exit_tree() -> void:
		_drop_aura()

	func _body_height() -> float:
		if kit == null or not is_instance_valid(kit) or not kit.alive(entity):
			return 1.8
		return clampf(float(kit.point(entity, "head").y) - float(kit.feet(entity).y) + 0.2, 0.8, 5.0)

	func set_held(h: bool) -> void:
		held = h
		if aura != null and is_instance_valid(aura):
			aura.set_held(h)

	## Ends the shell on the next tick.
	func retire() -> void:
		retired = true

	func set_color(low: Color, high: Color) -> void:
		if on_body:
			if aura != null and is_instance_valid(aura):
				aura.set_colors(low, high)
			return
		_mat.set_shader_parameter("color_low", low)
		_mat.set_shader_parameter("color_high", high)

	func tick(dt: float) -> bool:
		if held:
			dt = 0.0
		age += dt
		if retired or (life > 0.0 and age >= life):
			_drop_aura()
			return false
		if kit == null or not is_instance_valid(kit) or not kit.alive(entity):
			_drop_aura()
			return false
		if on_body:
			if aura != null and is_instance_valid(aura):
				aura.level = level
				aura.gain = gain
				aura.low_m = low_m
				aura.high_m = high_m
				if not aura.tick(dt):
					aura.queue_free()
					aura = null
			return true
		var feet: Vector3 = kit.feet(entity)
		if lag_s > 0.0:
			if dt > 0.0:
				_hist.append([age, feet])
			while _hist.size() > 2 and age - float(_hist[1][0]) >= lag_s:
				_hist.pop_front()
			feet = _hist[0][1] if not _hist.is_empty() else feet
		_last_feet = feet
		global_position = feet + Vector3(0.0, _half, 0.0)
		visible = level > 0.003
		_mat.set_shader_parameter("alpha", level * gain)
		_mat.set_shader_parameter("foot_y", feet.y)
		_mat.set_shader_parameter("clip_low", feet.y + low_m)
		_mat.set_shader_parameter("clip_high", feet.y + high_m)
		_mat.set_shader_parameter("time_s", age)
		return true


# ---------------------------------------------------------------- resistance lattice

class Lattice extends MeshInstance3D:
	const SWEEP_S := 0.4
	const TAIL_S := 0.5
	const HIT_S := 0.25
	var kit: Node
	var entity := -1
	var held := false
	var retired := false
	var sweeps_left := 0
	var gap_s := 0.45
	var _sweep_t := -1.0
	var _gap_left := 0.0
	var _hit_t := -1.0
	var _hit_at := Vector3.ZERO
	var base_line := Color.WHITE
	var _height := 1.8
	var _radius := 1.1
	var _mat: ShaderMaterial

	func setup(kit_node: Node, who: int, opts: Dictionary) -> void:
		kit = kit_node
		entity = who
		top_level = true
		cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		_height = clampf(float(kit.point(entity, "head").y) - float(kit.feet(entity).y) + 0.2, 0.8, 5.0) if kit != null else 1.8
		_radius = float(opts.get("radius", 1.1)) * maxf(1.0, _height / 1.8)
		var s := SphereMesh.new()
		s.radius = 1.0
		s.height = 2.0
		s.radial_segments = 24
		s.rings = 12
		mesh = s
		scale = Vector3.ONE * _radius
		_mat = ShaderMaterial.new()
		_mat.shader = LATTICE_SHADER
		base_line = opts.get("line", PALETTE.TECH_SHIELD)
		_mat.set_shader_parameter("line_color", base_line)
		_mat.set_shader_parameter("node_color", opts.get("node", PALETTE.FORCE_RIM))
		_mat.set_shader_parameter("node_amount", float(opts.get("node_amount", 0.0)))
		_mat.set_shader_parameter("alpha", float(opts.get("alpha", 1.1)))
		_mat.set_shader_parameter("cells", float(opts.get("cells", 3.2)))
		_mat.set_shader_parameter("seed", randf() * 20.0)
		material_override = _mat
		visible = false
		tick(0.0)

	func set_held(h: bool) -> void:
		held = h

	## `n` sweeps from the head to the feet, `gap_s` apart (Improved and Immunity run it twice).
	func start_sweeps(n: int, gap := 0.45) -> void:
		sweeps_left = maxi(n, 1) - 1
		gap_s = gap
		_sweep_t = 0.0
		_gap_left = gap_s

	## The patch of a soak, at a world point, for 0.25 s.
	## `colour` (alpha > 0) lights the patch in that colour (a damage type's, brief 9.13) over the lattice's own line.
	func hit(at: Vector3, colour := Color(0, 0, 0, 0)) -> void:
		_hit_t = 0.0
		_hit_at = at
		_mat.set_shader_parameter("line_color", base_line.lerp(colour, 0.7) if colour.a > 0.0 else base_line)

	func retire() -> void:
		retired = true

	func busy() -> bool:
		return _sweep_t >= 0.0 or _hit_t >= 0.0

	func tick(dt: float) -> bool:
		if held:
			dt = 0.0
		if kit == null or not is_instance_valid(kit) or not kit.alive(entity):
			return false
		var feet: Vector3 = kit.feet(entity)
		global_position = feet + Vector3(0.0, _height * 0.5, 0.0)
		var top := feet.y + _height * 0.5 + _radius
		var bottom := feet.y - 0.1
		var sweep_y := 1000.0
		if _sweep_t >= 0.0:
			_sweep_t += dt
			if sweeps_left > 0:
				_gap_left -= dt
				if _gap_left <= 0.0:
					sweeps_left -= 1
					_sweep_t = 0.0
					_gap_left = gap_s
			sweep_y = top - (top - bottom) * (_sweep_t / SWEEP_S)
			if _sweep_t > SWEEP_S + TAIL_S and sweeps_left == 0:
				_sweep_t = -1.0
				sweep_y = 1000.0
		var hit_amt := 0.0
		if _hit_t >= 0.0:
			_hit_t += dt
			hit_amt = clampf(1.0 - _hit_t / HIT_S, 0.0, 1.0)
			if _hit_t >= HIT_S:
				_hit_t = -1.0
				hit_amt = 0.0
				_mat.set_shader_parameter("line_color", base_line)
		_mat.set_shader_parameter("sweep_y", sweep_y)
		_mat.set_shader_parameter("hit", hit_amt)
		_mat.set_shader_parameter("hit_pos", _hit_at)
		visible = busy()
		return not (retired and not busy())


# ---------------------------------------------------------------- scale and fade of a distortion

class Grow extends Node:
	var node: Node3D
	var from := 0.3
	var to := 1.0
	var dur := 0.3
	var tail := 0.5
	var age := 0.0
	var held := false

	func set_held(h: bool) -> void:
		held = h

	func tick(dt: float) -> bool:
		if held:
			dt = 0.0
		age += dt
		if node == null or not is_instance_valid(node) or not node.is_inside_tree():
			return false
		var f := clampf(age / dur, 0.0, 1.0)
		var g := 1.0 - pow(1.0 - f, 2.0)
		var r := lerpf(from, to, g)
		node.scale = Vector3.ONE * r
		if node.has_method("set_fade"):
			node.set_fade(1.0 - smoothstep(1.0 - tail, 1.0, f))
		return f < 1.0


# ---------------------------------------------------------------- lasting self-buff looks

## The shared machinery of a light-side power that leaves a lasting effect (resistances, speeds,
## valors): a release beat on the cast's target (or the caster) at the impact tick, and a lasting
## look on every creature the core's effects hold (`on_hold`), which idles until the core ends the
## hold (`on_hold_end`) and then fades over `end_s`. A creature armed at release that no effect ever
## holds (a failed save, a refused stack) is let go 1 s after the release, so nothing idles for
## nothing. Subclasses implement `arm`, `step_state`, `leave_state`, `drop_state` and optionally
## `released_hook`.
class HoldLook extends "res://scripts/fx_redesign/fx_look.gd":
	var states := {}
	var pending: Array = []
	var early := {}
	var gather: Node3D
	var watch_s := 1.0
	var watched := false
	var end_s := 0.5

	func on_release() -> void:
		super.on_release()
		if gather != null and is_instance_valid(gather):
			gather.release()
		var t := int(cast.target) if int(cast.target) >= 0 else int(cast.caster)
		arm_once(t)
		for e in pending:
			arm_once(int(e))
		pending.clear()
		released_hook()
		after(watch_s, _watch)

	func on_cancel() -> void:
		if gather != null and is_instance_valid(gather):
			gather.cancel()
		finish()

	func on_hold(entity: int, _seconds: float) -> void:
		if not released:
			if not pending.has(entity):
				pending.append(entity)
			early[entity] = true
			return
		arm_once(entity)
		if states.has(entity):
			states[entity]["holding"] = true

	## The lasting look straight away, without `released_hook` (the cast's burst is long over).
	func on_resume(entity: int, _seconds: float) -> bool:
		if not released:
			released = true
			watched = true
		early[entity] = true
		arm_once(entity)
		if states.has(entity):
			states[entity]["holding"] = true
		return true

	func on_hold_end(entity: int) -> void:
		if states.has(entity) and float(states[entity].ending) < 0.0:
			states[entity]["ending"] = 0.0
			leave_state(entity, states[entity])

	func arm_once(entity: int) -> void:
		if entity < 0 or states.has(entity) or kit == null or not kit.alive(entity):
			return
		var st := {"t": 0.0, "ending": -1.0, "holding": bool(early.get(entity, false))}
		st.merge(arm(entity))
		states[entity] = st

	func _watch() -> void:
		watched = true
		for e in states.keys():
			var st: Dictionary = states[e]
			if not bool(st.holding) and float(st.ending) < 0.0:
				st["ending"] = 0.0
				leave_state(int(e), st)

	func update(dt: float) -> void:
		for e in states.keys():
			var st: Dictionary = states[e]
			st["t"] = float(st.t) + dt
			if float(st.ending) >= 0.0:
				st["ending"] = float(st.ending) + dt
			step_state(int(e), st, dt)
			if float(st.ending) >= end_s or not kit.alive(int(e)):
				drop_state(int(e), st)
				states.erase(e)
		if released and watched and states.is_empty() and not finished:
			finish()

	func kill() -> void:
		for e in states.keys():
			drop_state(int(e), states[e])
		states.clear()
		super.kill()

	## The fraction of the lasting look still shown (1 idle, falling to 0 over `end_s`).
	func fade_of(st: Dictionary) -> float:
		return 1.0 if float(st.ending) < 0.0 else clampf(1.0 - float(st.ending) / end_s, 0.0, 1.0)

	func released_hook() -> void:
		pass

	## Builds the creature's parts; returns extra state keys.
	func arm(_entity: int) -> Dictionary:
		return {}

	func step_state(_entity: int, _st: Dictionary, _dt: float) -> void:
		pass

	func leave_state(_entity: int, _st: Dictionary) -> void:
		pass

	## Retires every part of the state (the default retires nodes with `retire`).
	func drop_state(_entity: int, st: Dictionary) -> void:
		for v in st.values():
			if is_instance_valid(v) and v is Node and v.has_method("retire"):
				v.retire()
