# SPDX-License-Identifier: GPL-3.0-or-later
#
# The constricting ring of the grip family (dark_choke.gd).
# Choke and Kill need a ring of Force that is visibly doing the choking, and
# Wound a halo gripping the chest. This is that ring: a twisted rope of Force on a torus (shader
# fx_choke_ring.gdshader: spiral stripes, a crimson strand on the dark side), a thin counter-twisting
# second strand (tier 2+) that makes it read as braided, and, for the dark side, a black ink band under
# it and thin ink smoke curling off it (rule 10.3). It closes in 0.25 s, then keeps creeping in; each
# damage tick (`pulse`) squeezes it tighter (a transient and a small permanent step), flashes it and
# spins the twist faster. Kill grips harder (more crimson, a bigger squeeze) and ends in a final
# squeeze: a sharp close with a flash, then it fades. A saved grip (`snap`) opens at once.
#
# Not a family (the leading "_" keeps the registry's scan off it). A part of a look: `tick(dt)` and
# `set_held(bool)`; `end()`, `snap()`, `pulse()`, `slam()` like the collar it replaces.
extends RefCounted

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const INK := preload("res://scripts/fx_redesign/fx_ink.gd")
const PARTS := preload("res://scripts/fx_redesign/families/_dark_parts.gd")
const SHADER := preload("res://scripts/fx_redesign/shaders/fx_choke_ring.gdshader")

## A ring at `entity` (throat for "choke" and "kill", chest for "wound"), added to `look`.
static func make(look: Node, entity: int, kind: String) -> Node:
	var r := Ring.new()
	r.setup(look, entity, kind)
	look.add_part(r)
	r.tick(0.0)
	return r


class Ring extends Node:
	static var _mesh: TorusMesh

	## A unit torus: ring radius 1.0, tube radius 0.2 (scaled per frame).
	static func torus() -> TorusMesh:
		if _mesh == null:
			var t := TorusMesh.new()
			t.inner_radius = 0.8
			t.outer_radius = 1.2
			t.rings = 28
			t.ring_segments = 10
			_mesh = t
		return _mesh

	const CLOSE_S := 0.25
	const PULSE_S := 0.28
	const SQUEEZE_S := 0.08
	## The narrowest a throat ring gets (m): just outside the neck.
	const R_MIN := 0.1
	var look: Node
	var kit: Node
	var entity := -1
	var kind := "choke"
	var anchor := "throat"
	var age := 0.0
	var held := false
	var pulse_t := 0.0
	var pulse_amp := 0.018
	var pulses := 0
	var creep := 0.0
	var spin := 0.0
	var spin2 := 0.0
	var phase := 0.0
	var ending := -1.0
	var end_s := 0.3
	var final_squeeze := false
	var big := false
	var is_dark := false
	var r_open := 0.2
	var r_shut := 0.09
	var tube := 0.085       # vertical tube scale in metres per 0.2 of tube radius: 0.085 -> 1.7 cm
	var tilt := 0.1
	var crimson := 0.0
	var idle := 0.55
	var main: MeshInstance3D
	var braid: MeshInstance3D
	var inkband: MeshInstance3D
	var smoke: Node
	var last_radius := 0.0
	var last_bright := 0.0

	func setup(owner_look: Node, who: int, which: String) -> void:
		look = owner_look
		kit = look.kit
		entity = who
		kind = which
		is_dark = str(look.call("side")) == "dark"
		if kind == "wound":
			# Brief 13: Wound shows no ring; a faint blue sheen on the chest (the look's body aura) and the
			# black smoke off it, which this part keeps.
			anchor = "chest"
			r_open = 0.46
			r_shut = 0.25
			tube = 0.15
			tilt = 0.18
			idle = 0.5
			crimson = 0.8 if is_dark else 0.0
			pulse_amp = 0.04
		else:
			# Brief 13: shut, the ring stays a little wider than the neck so it can still be seen (the
			# creep, the tick squeezes and Kill's final squeeze stop at R_MIN).
			r_open = 0.22
			r_shut = 0.115 if kind == "kill" else 0.12
			tube = 0.11 if kind == "kill" else 0.1
			idle = 0.75 if kind == "kill" else 0.55
			crimson = (0.95 if kind == "kill" else 0.55) if is_dark else 0.0
			pulse_amp = 0.015 if kind == "kill" else 0.01
			final_squeeze = kind == "kill"
		var ring := kind != "wound"
		if ring:
			main = _mesh_instance(_rope(1.0))
		if MODERN_FX.tier >= MODERN_FX.FAST:
			if ring:
				braid = _mesh_instance(_rope(0.7))
			if is_dark and ring:
				var m := StandardMaterial3D.new()
				m.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
				m.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
				m.albedo_color = Color(PALETTE.DARK_INK.r, PALETTE.DARK_INK.g, PALETTE.DARK_INK.b, 0.0)
				m.cull_mode = BaseMaterial3D.CULL_DISABLED
				m.render_priority = -1
				inkband = _mesh_instance(m)
			# Brief 14: with no ring, Wound's smoke is the dark mark itself: more of it, bigger, denser, slower to clear.
			var heavy := kind == "wound"
			var counts := {2: 10, 3: 16, 4: 22} if heavy else {2: 6, 3: 10, 4: 14}
			var n: int = int(kit.particles(look, counts)) if is_dark else 0
			if n > 0:
				var opts: Dictionary = PARTS.ink_edge({"shape": "ring", "ring_axis": Vector3.UP, "radius": r_open, "dir": Vector3.UP, "cone_deg": 70.0,
					"speed": Vector2(0.12, 0.4) if heavy else Vector2(0.08, 0.3), "gravity": 0.35, "life_s": 1.3 if heavy else 0.9,
					"size": Vector2(0.08, 0.17) if heavy else Vector2(0.035, 0.08), "alpha": 0.85 if heavy else 0.65, "damping": 0.5,
					"edge2_amount": 0.9 if kind != "choke" else 0.6})
				smoke = INK.stream(look, n, INK.wisp_opts(opts))
				if smoke != null:
					smoke.follow = _at()

	## Where the ring sits, for parts that outlive it (the smoke drifts on after the ring is freed): it holds
	## the runner and the creature, never this ring. A lambda that reads a member would hold the freed ring.
	func _at() -> Callable:
		var runner := kit
		var who := entity
		var place := anchor
		return func() -> Vector3: return runner.point(who, place)

	func _rope(k_bright: float) -> ShaderMaterial:
		var m := ShaderMaterial.new()
		m.shader = SHADER
		m.set_shader_parameter("color", PALETTE.FORCE_CORE)
		m.set_shader_parameter("rim_color", PALETTE.FORCE_RIM)
		m.set_shader_parameter("accent", PALETTE.DARK_CRIMSON)
		m.set_shader_parameter("accent_amount", crimson)
		m.set_shader_parameter("bright", 0.0)
		m.set_meta("k", k_bright)
		return m

	func _mesh_instance(mat: Material) -> MeshInstance3D:
		var m := MeshInstance3D.new()
		m.mesh = torus()
		m.material_override = mat
		m.top_level = true
		m.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		add_child(m)
		return m

	func set_held(h: bool) -> void:
		held = h
		if smoke != null and is_instance_valid(smoke) and smoke.has_method("set_held"):
			smoke.set_held(h)

	## A damage tick: squeeze tighter, flash, spin the twist faster, and a few black puffs.
	func pulse() -> void:
		pulse_t = PULSE_S
		pulses += 1
		creep = minf(creep + (0.04 if kind == "kill" else 0.03), 0.1)
		var n: int = int(kit.particles(look, {2: 2, 3: 4, 4: 6})) if is_dark else 0
		if n > 0:
			INK.puffs(look, kit.point(entity, anchor), n, INK.wisp_opts(PARTS.ink_edge({"shape": "ring", "ring_axis": Vector3.UP,
				"radius": maxf(last_radius, 0.05), "dir": Vector3.UP, "cone_deg": 60.0, "speed": Vector2(0.2, 0.5), "gravity": 0.3,
				"life_s": 0.7, "size": Vector2(0.08, 0.16) if kind == "wound" else Vector2(0.04, 0.09)})))

	## Kill's opening squeeze: the same, bigger.
	func slam() -> void:
		big = true
		pulse()
		pulse_amp *= 1.4

	## The hold never lands (a save): the ring forms and opens at once.
	func snap() -> void:
		final_squeeze = false
		end_s = 0.08
		end()

	func end() -> void:
		if ending >= 0.0:
			return
		ending = 0.0
		if smoke != null and is_instance_valid(smoke) and smoke.has_method("stop"):
			smoke.stop()
		if final_squeeze:
			end_s = 0.32
			var col: Color = PALETTE.DARK_CRIMSON if is_dark else PALETTE.FORCE_RIM
			PARTS.flash(look, col, _at(), 0.4, 0.25)
		elif is_dark:
			var n: int = int(kit.particles(look, {2: 8, 3: 12, 4: 12} if kind == "wound" else {2: 6, 3: 8, 4: 8}))
			INK.puffs(look, kit.point(entity, anchor), n, INK.wisp_opts(PARTS.ink_edge({"shape": "ring", "ring_axis": Vector3.UP,
				"radius": maxf(last_radius, 0.05), "dir": Vector3.UP, "cone_deg": 90.0, "speed": Vector2(0.2, 0.6), "gravity": 0.2,
				"life_s": 0.8 if kind == "wound" else 0.6, "size": Vector2(0.1, 0.2) if kind == "wound" else Vector2(0.06, 0.13)})))

	func tick(dt: float) -> bool:
		if held:
			dt = 0.0
		age += dt
		pulse_t = maxf(pulse_t - dt, 0.0)
		var env := sin(pulse_t / PULSE_S * PI) if pulse_t > 0.0 else 0.0
		var k := smoothstep(0.0, 0.08, age)
		var squeeze := 0.0
		if ending >= 0.0:
			ending += dt
			if final_squeeze:
				squeeze = smoothstep(0.0, SQUEEZE_S, ending)
				k *= 1.0 - smoothstep(SQUEEZE_S + 0.05, end_s, ending)
			else:
				k *= 1.0 - clampf(ending / end_s, 0.0, 1.0)
		var close := smoothstep(0.0, 1.0, clampf(age / CLOSE_S, 0.0, 1.0))
		var open := 0.0 if final_squeeze or ending < 0.0 else clampf(ending / end_s, 0.0, 1.0)
		var shut := r_shut * (1.0 - creep) * (1.0 - 0.15 * squeeze)
		var r := lerpf(r_open, shut, close) + open * 0.5 * r_open - pulse_amp * env
		if kind != "wound":
			r = maxf(r, R_MIN)
		r *= 1.0 + 0.012 * sin(age * 11.0)   # the strain
		last_radius = r
		var bright := lerpf(1.0, idle, clampf((age - CLOSE_S) / 0.3, 0.0, 1.0))
		bright = maxf(bright, 0.6 + 0.4 * env) + 0.8 * squeeze
		bright *= k
		last_bright = bright
		spin += dt * (1.4 + 6.0 * env + 0.9 * float(pulses) * 0.3)
		spin2 -= dt * (2.0 + 7.0 * env)
		phase += dt * (2.5 + 9.0 * env)
		var at: Vector3 = kit.point(entity, anchor)
		var wobble := tilt * (1.0 + 0.3 * sin(age * 3.1))
		_place(main, at, r, tube * (1.0 + 0.25 * env), Basis(Vector3.UP, spin) * Basis(Vector3.RIGHT, wobble * 0.4), bright)
		if braid != null:
			_place(braid, at, r * 1.01, tube * 0.55, Basis(Vector3.UP, spin2) * Basis(Vector3.FORWARD, wobble * 1.6), bright * 0.85)
		if inkband != null:
			_place(inkband, at, r * 1.03, tube * 1.45, Basis(Vector3.UP, spin) * Basis(Vector3.RIGHT, wobble * 0.4), 0.0)
			(inkband.material_override as StandardMaterial3D).albedo_color.a = 0.85 * k
		if smoke != null and is_instance_valid(smoke) and smoke.has_method("set_ring_radius"):
			smoke.set_ring_radius(r)
		if ending >= 0.0 and k <= 0.0:
			for m in [main, braid, inkband]:
				if m != null and is_instance_valid(m):
					m.visible = false
			return false
		return true

	func _place(m: MeshInstance3D, at: Vector3, r: float, tube_y: float, b: Basis, bright: float) -> void:
		if m == null or not is_instance_valid(m) or not m.is_inside_tree():
			return
		m.global_transform = Transform3D(b * Basis().scaled(Vector3(r, tube_y, r)), at)
		var mat := m.material_override as ShaderMaterial
		if mat != null:
			mat.set_shader_parameter("bright", bright * float(mat.get_meta("k", 1.0)))
			mat.set_shader_parameter("phase", phase if float(mat.get_meta("k", 1.0)) >= 1.0 else -phase * 1.4)
			mat.set_shader_parameter("accent_amount", crimson)
