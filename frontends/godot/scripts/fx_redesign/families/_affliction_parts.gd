# SPDX-License-Identifier: GPL-3.0-or-later
#
# Parts of the sickness family (families/dark_affliction.gd):
# things drawn on a creature's own skin and floor while Slow, Affliction or Plague lasts. Each is a part
# of a look (fx_look.gd `add_part`): `tick(dt) -> bool`, `set_held(bool)`.
#
#   PARTS.veins(look, entity, opts) -> VeinShell    black-crimson veins creeping over the body
#       opts: creep_s (1.6: time to cover the body), strength (1.0; Plague 1.6), fade_in (0.2), fade_out
#             (0.6), intensity (1.0)
#       shell.pulse()                               a damage tick: veins brighten and thicken for 0.3 s
#       shell.end()                                 fades out and ends
#   PARTS.ghost(look, entity, opts) -> GhostShell   a late, pale-blue copy of the body trailing its motion
#       opts: scale (1.0: how far it lags; a second one at 2.0 is fainter), intensity (1.0), fade_in, fade_out
#   PARTS.clock(look, entity, hold_s, opts) -> ClockRing   a ring of tick marks on the floor that winds down
#       over hold_s (<= 0: unknown, it winds over `fallback_s`, 12)
# Both body shells are twins of the creature's own meshes (scripts/body_twins.gd, meta "aura_twin" so the
# Force aura never twins them) and hide while something envelops the creature (rule 10.2:
# `kit.envelops(entity, look)`). At most MAX_SHELLS live at once over every look (a refusal is counted as
# `affliction_refused` in the runner's stats).
extends RefCounted

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const TWINS := preload("res://scripts/body_twins.gd")
const VEIN_SHADER := preload("res://scripts/fx_redesign/shaders/fx_veins.gdshader")
const GHOST_SHADER := preload("res://scripts/fx_redesign/shaders/fx_slow_ghost.gdshader")
const CLOCK_SHADER := preload("res://scripts/fx_redesign/shaders/fx_slow_clock.gdshader")
const RIBBON := preload("res://scripts/fx_redesign/fx_ribbon.gd")
const DARK := preload("res://scripts/fx_redesign/families/_dark_parts.gd")

const MAX_SHELLS := 12
const HIDE_S := 0.15
const REBUILD_CHECK := 0.5


static func veins(look: Node, entity: int, opts := {}) -> Node3D:
	return _shell(VeinShell.new(), look, entity, opts)


static func ghost(look: Node, entity: int, opts := {}) -> Node3D:
	if MODERN_FX.tier < MODERN_FX.FAST:
		return null   # tier 1: the muted shell and the clock only
	return _shell(GhostShell.new(), look, entity, opts)


static func _shell(s: Node3D, look: Node, entity: int, opts: Dictionary) -> Node3D:
	var kit_node: Node = look.get("kit")
	if TwinShell.live >= MAX_SHELLS:
		if kit_node != null and kit_node.has_method("count"):
			kit_node.count("affliction_refused")
		s.free()
		return null
	look.add_part(s)
	s.setup(look, entity, opts)
	return s


static func clock(look: Node, entity: int, hold_s: float, opts := {}) -> Node3D:
	var c := ClockRing.new()
	look.add_part(c)
	c.setup(look, entity, hold_s, opts)
	return c


## A dark tendril from `from` that sinks into `to` (a chest): an ink ribbon with a crimson core and a faint
## crimson edge, leaping out in `travel_s`, holding until `hold_s` after it, then its tail runs into the body
## in `fade_s` (brief 11 rule 1: it lasts as long as the arm is up). The head ends `sink` metres past `to`,
## inside the body, so it reads as going in. Returns the driver.
static func sink_tendril(look: Node, from: Callable, to: Callable, hold_s: float, opts := {}) -> Node:
	var w := float(opts.get("width", 0.045))
	var is_dark: bool = DARK.dark(look)   # a universal power draws the same shape in Force blue alone
	var ink: MeshInstance3D = RIBBON.make(look, {"blend": "mix", "width": w, "color": PALETTE.DARK_INK if is_dark else PALETTE.FORCE_DEEP, "alpha": 0.95, "soft": 0.7})
	var core: MeshInstance3D = RIBBON.make(look, {"blend": "add", "width": w * 0.4, "color": PALETTE.DARK_CRIMSON if is_dark else PALETTE.FORCE_RIM, "alpha": 0.85, "soft": 0.7})
	var edge: MeshInstance3D = RIBBON.make(look, {"blend": "mix", "width": w * 2.2, "color": PALETTE.DARK_CRIMSON if is_dark else PALETTE.FORCE_CORE, "alpha": 0.3, "soft": 0.95})
	DARK.order(edge, -2)
	DARK.order(ink, -1)
	var ribbons: Array = [ink, core, edge]
	var travel := maxf(float(opts.get("travel_s", 0.18)), 0.02)
	var fade_s := maxf(float(opts.get("fade_s", 0.15)), 0.02)
	var sink := float(opts.get("sink", 0.07))
	var amp := float(opts.get("amp", 0.08))
	var wob := float(opts.get("seed", 0.0))
	var n := 20
	var d := DARK.Driver.new()
	d.fn = func(age: float, _dt: float) -> bool:
		for r in ribbons:
			if not is_instance_valid(r):
				return false
		var head := clampf(age / travel, 0.0, 1.0)
		var tail := clampf((age - travel - hold_s) / fade_s, 0.0, 1.0)
		if tail >= 1.0:
			for r in ribbons:
				r.done()
			return false
		var a: Vector3 = from.call()
		var b: Vector3 = to.call()
		var dir := (b - a).normalized() if b.distance_to(a) > 0.01 else Vector3.FORWARD
		b += dir * sink * head
		var pts: PackedVector3Array = RIBBON.waver(a, b, amp * (1.0 - 0.6 * head), 2.0, age, wob, n)
		var hi := int(round(head * float(n - 1)))
		var lo := int(round(tail * float(n - 1)))
		if head < 1.0:
			lo = maxi(lo, hi - int(float(n) * 0.6))
		var sub := pts.slice(lo, hi + 1) if hi - lo >= 1 else PackedVector3Array()
		for r in ribbons:
			r.set_points(sub)
		return true
	look.add_part(d)
	return d


## A shell of twins of the creature's meshes with one shader material; subclasses set the uniforms.
class TwinShell extends Node3D:
	static var live := 0
	var look: Node
	var kit: Node
	var entity := -1
	var material: ShaderMaterial
	var held := false
	var age := 0.0
	var ending := false
	var fade_in := 0.2
	var fade_out := 0.5
	var intensity := 1.0
	var hidden := false
	var rebuilds := 0
	var _fade := 0.0
	var _env := 1.0
	var _first := true
	var _gone := false
	var _counted := false
	var _body: Node3D = null
	var _twins: Array = []
	var _check := 0.0

	func _shader() -> Shader:
		return null

	func _init_material(_opts: Dictionary) -> void:
		pass

	func _update_uniforms(_dt: float) -> void:
		pass

	func setup(owner_look: Node, who: int, opts: Dictionary) -> void:
		look = owner_look
		kit = look.get("kit")
		entity = who
		name = "AfflictionShell"
		if not _counted:
			_counted = true
			TwinShell.live += 1
		fade_in = maxf(float(opts.get("fade_in", fade_in)), 0.0)
		fade_out = maxf(float(opts.get("fade_out", fade_out)), 0.01)
		intensity = float(opts.get("intensity", 1.0))
		material = ShaderMaterial.new()
		material.shader = _shader()
		_init_material(opts)
		_fade = 1.0 if fade_in <= 0.0 else 0.0
		_make_twins()
		tick(0.0)

	func set_held(h: bool) -> void:
		held = h

	func end(fade_s := -1.0) -> void:
		if ending:
			return
		ending = true
		if fade_s >= 0.0:
			fade_out = maxf(fade_s, 0.01)

	func presence() -> float:
		return _fade * _env

	func twin_count() -> int:
		return _twins.size()

	func _find_body() -> Node3D:
		if kit != null and kit.has_method("body"):
			var b: Variant = kit.body(entity)
			if is_instance_valid(b) and b is Node3D:
				return b
		return null

	func _make_twins() -> void:
		_body = _find_body()
		if _body != null:
			TWINS.make(_body, material, "AfflictionTwin", "aura_twin", _twins)
		if not _twins.is_empty() and kit != null and kit.has_method("count"):
			kit.count("affliction_twins", _twins.size())

	func tick(dt: float) -> bool:
		if held:
			dt = 0.0
		age += dt
		if kit == null or not is_instance_valid(kit) or not kit.alive(entity):
			_release()
			return false
		# Rule 10.2: hide while something already surrounds the creature; come back after.
		hidden = bool(kit.envelops(entity, look)) if kit.has_method("envelops") else false
		if _first:
			_first = false
			_env = 0.0 if hidden else 1.0
		else:
			_env = move_toward(_env, 0.0 if hidden else 1.0, dt / HIDE_S)
		if ending:
			_fade = maxf(_fade - dt / fade_out, 0.0)
			if _fade <= 0.0:
				_release()
				return false
		elif fade_in > 0.0:
			_fade = minf(_fade + dt / fade_in, 1.0)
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
		material.set_shader_parameter("level", intensity * presence())
		material.set_shader_parameter("t", age)
		_update_uniforms(dt)
		return true

	func release() -> void:
		_release()

	func _release() -> void:
		if _gone:
			return
		_gone = true
		TWINS.free_all(_twins)
		if _counted:
			_counted = false
			TwinShell.live = maxi(TwinShell.live - 1, 0)

	func _exit_tree() -> void:
		_release()


## Veins creeping outward from the chest over the body, pulsing on each damage tick.
class VeinShell extends TwinShell:
	const PULSE_S := 0.3
	var creep_s := 1.6
	var strength := 1.0
	var creep := 0.0
	var pulse_left := 0.0

	func _shader() -> Shader:
		return VEIN_SHADER

	func _init_material(opts: Dictionary) -> void:
		creep_s = maxf(float(opts.get("creep_s", creep_s)), 0.1)
		strength = float(opts.get("strength", 1.0))
		var dark: bool = DARK.dark(look)
		material.set_shader_parameter("vein_col", opts.get("color", PALETTE.DARK_CRIMSON if dark else PALETTE.FORCE_CORE))
		material.set_shader_parameter("ink", PALETTE.DARK_INK if dark else PALETTE.FORCE_DEEP)
		material.set_shader_parameter("strength", strength)
		material.set_shader_parameter("lite", 0.0 if MODERN_FX.tier >= MODERN_FX.FAST else 1.0)
		material.set_shader_parameter("creep", 0.0)

	## A damage tick: the veins brighten and thicken for PULSE_S.
	func pulse() -> void:
		pulse_left = PULSE_S

	func _update_uniforms(dt: float) -> void:
		pulse_left = maxf(pulse_left - dt, 0.0)
		creep = minf(age / creep_s, 1.0)
		var eased := 1.0 - pow(1.0 - creep, 2.0)
		var feet: Vector3 = kit.feet(entity)
		var head_y: float = float(kit.point(entity, "head").y)
		var body_h := maxf(head_y - feet.y + 0.14, 0.4)
		material.set_shader_parameter("creep", eased * 1.4)
		material.set_shader_parameter("origin_y", float(kit.point(entity, "chest").y))
		material.set_shader_parameter("reach", body_h * 0.6)
		material.set_shader_parameter("pulse", sin(pulse_left / PULSE_S * PI) if pulse_left > 0.0 else 0.0)


## A late copy of the body, trailing where it has just been.
class GhostShell extends TwinShell:
	var lag_scale := 1.0
	var _last_feet := Vector3.ZERO
	var _vel := Vector3.ZERO
	var _lag := Vector3.ZERO

	func _shader() -> Shader:
		return GHOST_SHADER

	func _init_material(opts: Dictionary) -> void:
		lag_scale = float(opts.get("scale", 1.0))
		material.set_shader_parameter("tint", opts.get("color", PALETTE.FORCE_RIM.lerp(PALETTE.SLOW_SLATE, 0.45)))
		material.set_shader_parameter("fill", float(opts.get("fill", 0.35)))
		if kit != null and kit.alive(entity):
			_last_feet = kit.feet(entity)

	func _update_uniforms(dt: float) -> void:
		if dt <= 0.0:
			return
		var feet: Vector3 = kit.feet(entity)
		var v := (feet - _last_feet) / dt
		_last_feet = feet
		_vel = _vel.lerp(v, clampf(dt * 6.0, 0.0, 1.0))
		# Trails the motion. A body that stands still drags its copy slowly from one side to the other and back,
		# so the blue shows on both sides (it showed on one side only); the fainter second
		# copy swings opposite to the first.
		var back := -_vel * 0.2
		if back.length() > 0.3:
			back = back.normalized() * 0.3
		var idle := Vector3.ZERO
		if _vel.length() < 0.2:
			var cast_info: Dictionary = look.get("cast")
			var f: Vector3 = kit.facing(entity, int(cast_info.get("caster", entity)))
			var swing := 0.06 * sin(age * 1.1) * (-1.0 if lag_scale > 1.5 else 1.0)
			idle = f.cross(Vector3.UP).normalized() * swing
		var want := back * lag_scale + idle
		_lag = _lag.lerp(want, clampf(dt * 4.0, 0.0, 1.0))
		material.set_shader_parameter("lag", _lag)


## A ring of tick marks on the floor that winds down.
class ClockRing extends Node3D:
	const SIZE := 1.7
	var look: Node
	var kit: Node
	var entity := -1
	var hold_s := 0.0
	var fallback_s := 12.0
	var age := 0.0
	var held := false
	var ending := false
	var _fade := 0.0
	var _fade_in := 0.3
	var _fade_out := 0.5
	var _mesh: MeshInstance3D
	var _mat: ShaderMaterial

	func setup(owner_look: Node, who: int, hold: float, opts: Dictionary) -> void:
		look = owner_look
		kit = look.get("kit")
		entity = who
		hold_s = hold
		fallback_s = float(opts.get("fallback_s", fallback_s))
		_fade_out = float(opts.get("fade_out", _fade_out))
		top_level = true
		name = "ClockRing"
		var q := QuadMesh.new()
		q.size = Vector2(SIZE, SIZE)
		q.orientation = PlaneMesh.FACE_Y
		_mat = ShaderMaterial.new()
		_mat.shader = CLOCK_SHADER
		_mat.set_shader_parameter("tint", PALETTE.FORCE_RIM)
		_mat.set_shader_parameter("rim_col", PALETTE.FORCE_CORE)
		_mat.set_shader_parameter("ticks", 12.0)
		_mesh = MeshInstance3D.new()
		_mesh.mesh = q
		_mesh.material_override = _mat
		_mesh.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		add_child(_mesh)
		tick(0.0)

	func set_held(h: bool) -> void:
		held = h

	## The effect's length became known (or changed).
	func set_hold(seconds: float) -> void:
		if seconds > 0.0:
			hold_s = seconds + age

	func end() -> void:
		ending = true

	func remaining() -> float:
		var total := hold_s if hold_s > 0.0 else fallback_s
		return clampf(1.0 - age / maxf(total, 0.1), 0.0, 1.0)

	func tick(dt: float) -> bool:
		if held:
			dt = 0.0
		age += dt
		if kit == null or not is_instance_valid(kit) or not kit.alive(entity):
			return false
		if ending:
			_fade -= dt / maxf(_fade_out, 0.01)
			if _fade <= 0.0:
				return false
		else:
			_fade = minf(_fade + dt / _fade_in, 1.0)
		var env := 0.0 if bool(kit.envelops(entity, look)) else 1.0
		global_position = kit.feet(entity) + Vector3(0.0, 0.03, 0.0)
		_mat.set_shader_parameter("remaining", remaining())
		_mat.set_shader_parameter("t", age)
		_mat.set_shader_parameter("level", clampf(_fade, 0.0, 1.0) * env * 0.9)
		return true
