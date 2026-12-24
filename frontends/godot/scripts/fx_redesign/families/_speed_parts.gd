# SPDX-License-Identifier: GPL-3.0-or-later
#
# Parts of the Speed family (light_speed.gd). Not a family (the
# leading "_" keeps the registry's scan off it).
#
#   SPEED.shell(look, entity, opts) -> Shell   Force-blue streaks flowing back along the runner's body, drawn on
#       twins of the creature's own meshes (scripts/body_twins.gd; shaders/fx_speed_shell.gdshader): the streaks
#       live in world space along the heading and scroll backwards, mostly on the legs; more layers at the higher
#       tiers of the power. It hides while something else surrounds the creature (brief 10 rule 2).
#       opts: layers (1..3), strength (1.0), scroll (m/s, 7), leg_bias (0.65), grow (0.016)
#       shell.drive(heading: Vector2, move: 0..1, fade: 0..1)   every frame from the look
#       shell.end()                                              fades out and frees the twins
# Has `tick(dt) -> bool` and `set_held(bool)` (fx_look.gd), is frozen with the clock and ends itself.
extends RefCounted

const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const TWINS := preload("res://scripts/body_twins.gd")
const SHELL_SHADER := preload("res://scripts/fx_redesign/shaders/fx_speed_shell.gdshader")

const TWIN_META := "aura_twin"
const HIDE_S := 0.15
const REBUILD_CHECK := 0.5
## The shell's brightness standing still, against running flat out.
const IDLE_LEVEL := 0.4


static func shell(look: Node, entity: int, opts := {}) -> Node3D:
	var s := Shell.new()
	look.add_part(s)
	s.setup(look, entity, opts)
	return s


class Shell extends Node3D:
	var look: Node
	var kit: Node
	var entity := -1
	var material: ShaderMaterial
	var held := false
	var ending := false
	var age := 0.0
	var rebuilds := 0
	var strength := 1.0
	var _twins: Array = []
	var _body: Node3D = null
	var _heading := Vector2(1.0, 0.0)
	var _move := 0.0
	var _drive_fade := 1.0
	var _fade := 0.0
	var _env := 1.0
	var _check := 0.0
	var _gone := false
	var _first := true

	func setup(owner_look: Node, who: int, opts: Dictionary) -> void:
		look = owner_look
		kit = look.get("kit")
		entity = who
		name = "SpeedShell"
		strength = float(opts.get("strength", 1.0))
		material = ShaderMaterial.new()
		material.shader = SHELL_SHADER
		material.set_shader_parameter("tint_deep", PALETTE.FORCE_DEEP.lerp(PALETTE.FORCE_CORE, 0.35))
		material.set_shader_parameter("tint_core", PALETTE.FORCE_CORE)
		material.set_shader_parameter("tint_rim", PALETTE.FORCE_RIM)
		material.set_shader_parameter("grow", float(opts.get("grow", 0.016)))
		material.set_shader_parameter("layers", float(opts.get("layers", 1)))
		material.set_shader_parameter("scroll", float(opts.get("scroll", 7.0)))
		material.set_shader_parameter("leg_bias", float(opts.get("leg_bias", 0.65)))
		# Tier 1: the plain rim, no streaks.
		material.set_shader_parameter("streaks", 1.0 if MODERN_FX.tier >= MODERN_FX.FAST else 0.0)
		_make_twins()
		tick(0.0)

	func drive(heading: Vector2, move: float, fade: float) -> void:
		if heading.length() > 0.001:
			_heading = heading.normalized()
		_move = clampf(move, 0.0, 1.0)
		_drive_fade = clampf(fade, 0.0, 1.0)

	func set_held(h: bool) -> void:
		held = h

	func end() -> void:
		ending = true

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
			TWINS.make(_body, material, "SpeedTwin", TWIN_META, _twins)
		if not _twins.is_empty() and kit != null and kit.has_method("count"):
			kit.count("speed_twins", _twins.size())

	func tick(dt: float) -> bool:
		if held:
			dt = 0.0
		age += dt
		if kit == null or not is_instance_valid(kit) or not kit.alive(entity):
			_release()
			return false
		var hidden: bool = bool(kit.envelops(entity, look)) if kit.has_method("envelops") else false
		if _first:
			_first = false
			_env = 0.0 if hidden else 1.0
		else:
			_env = move_toward(_env, 0.0 if hidden else 1.0, dt / HIDE_S)
		if ending:
			_fade = maxf(_fade - dt / 0.25, 0.0)
			if _fade <= 0.0:
				_release()
				return false
		else:
			_fade = minf(_fade + dt / 0.2, 1.0)
		var body := _find_body()
		if body != _body:
			TWINS.free_all(_twins)
			_make_twins()
		_check -= dt
		var show := _fade * _env * _drive_fade
		var flags := TWINS.sync(_twins, show > 0.003)
		if (flags & TWINS.STALE) != 0 or (_check <= 0.0 and _twins.is_empty()):
			TWINS.free_all(_twins)
			_make_twins()
			rebuilds += 1
		if _check <= 0.0:
			_check = REBUILD_CHECK
		var feet: Vector3 = kit.feet(entity)
		var head_y: float = float(kit.point(entity, "head").y)
		material.set_shader_parameter("level", strength * lerpf(IDLE_LEVEL, 1.0, _move) * show)
		material.set_shader_parameter("heading", _heading)
		material.set_shader_parameter("t", age)
		material.set_shader_parameter("body_y0", feet.y)
		material.set_shader_parameter("body_h", maxf(head_y - feet.y + 0.14, 0.4))
		return true

	func _release() -> void:
		if _gone:
			return
		_gone = true
		TWINS.free_all(_twins)

	func _exit_tree() -> void:
		_release()
