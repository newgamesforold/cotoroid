# SPDX-License-Identifier: GPL-3.0-or-later
#
# Barrier family of the effects redesign: Force
# Aura, Force Shield and Force Armour. Light and air, never technology (energy shields are the
# hexagon looks): a body-hugging aura (body shell v2, scripts/status_look.gd, grown 4 cm, a Force-blue
# fresnel rim with an inner heart in the side's accent (gold light, crimson dark, blue-white universal; brief 1.2a) and light streaks flowing up), and for Shield and Armour an egg
# of bent air round the body (M2 distortion: a fresnel edge at alpha 0.15, refraction at tier 3 and
# up); Armour adds a slow ring at the feet (and, at tier 4, motes rising from it).
#
# Beats (brief 4.1): gather G-light 0.3 s on the casting hands drawn in to the chest; release: the
# shell sweeps up the body in 0.3 s and the egg forms from a bright ring at the waist in 0.25 s; idle
# at 25-35 %; a hit on the holder (the core's damage tick on a held creature, `on_pulse`) sends a
# ripple across the egg (the shell for Aura) and pulses the shell; the end contracts the egg and the
# shell dissolves downward in 0.4 s.
#
# Second pass (brief 9.11): the barriers absorb no damage; they add defence and saving throws. So the ripple belongs to
# what the barrier actually did: an attack that MISSES the holder (`on_miss`) or a save the holder MAKES (`on_save`,
# "Succeeded"); damage that lands (`on_pulse`) shows no ripple, the rim dips to 15 % for 0.2 s instead (beaten). The
# runner routes neither miss nor a caster's own save yet (see the report): until then the ripples wait. The length is the cast's own effect on the holder; the look
# ends when the last held effect does (or 1 s after the release if no effect came).
#
# Tiers: 1 the rim shell and the egg as a ring at the waist; 2 hit ripples, particles at half; 3 the
# egg's refraction and streaks (the shell's pattern); 4 Armour's floor motes.
# Brief 12: no barrier draws the egg ("get rid of the oval"); SHELLS[*].egg is false for all
# three, so the hits ripple across the body shell. The egg code stays for a row that turns it back on.
# The look `envelops` its holder while the barrier stands (brief 10 rule 2: another power's Force aura on
# the holder hides meanwhile; power_fx.gd `envelops`).
# Keyed by the profile's constant names; no row numbers. The cast's script visuals and `progfx`
# shell on its caster, target and victims are claimed by the runner (designed_replaced).
extends "res://scripts/fx_redesign/fx_family.gd"

const LOOK := preload("res://scripts/fx_redesign/fx_look.gd")
const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const DISTORT := preload("res://scripts/fx_redesign/fx_distortion.gd")
const GATHER := preload("res://scripts/fx_redesign/fx_gather.gd")
const RINGS := preload("res://scripts/fx_redesign/fx_rings.gd")
const DUST := preload("res://scripts/fx_redesign/fx_dust.gd")
const STATUS_LOOK := preload("res://scripts/status_look.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const PARTS := preload("res://scripts/fx_redesign/families/_light_parts.gd")
const SHELL := preload("res://scripts/fx_redesign/families/_barrier_shell.gd")
const CACHE_TEXTURES := preload("res://scripts/cache_textures.gd")

const EGG_HALF_WIDTH := 0.55     # metres, for a 1.8 m body
const EGG_HALF_HEIGHT := 1.1
const EGG_FORM_S := 0.25
const EGG_END_S := 0.4
const NO_HOLD_S := 1.0           # a cast whose effect never came ends this long after its release
const RIPPLE_S := 0.3
const RIPPLE_R := 0.4
const DIP_S := 0.2              # a landed hit dips the rim to 15 % this long
const DIP_EASE_S := 0.1
const DIP_LEVEL := 0.15

## Shell rows of the three looks (keys: status_look.gd v2). The streaks flow up at 0.15 m/s.
## `vfx`: the VFX_* names whose procedural shell (progfx) the look draws (the content's own barrier shell,
## brief 11.8). `gain`: its brightness (the original's is 0.85; Aura is 1.25 times that, the others more) and
## `grow`: how far it stands off the body, metres (the original's is 0.01): Aura < Shield < Armour.
const SHELLS := {
	"aura": {"idle": 0.25, "ring": false, "egg": false, "vfx": ["VFX_PRO_FORCE_AURA"], "gain": 1.06, "grow": 0.013},
	"shield": {"idle": 0.3, "ring": false, "egg": false, "vfx": ["VFX_PRO_FORCE_SHIELD"], "gain": 1.2, "grow": 0.016},
	"armour": {"idle": 0.35, "ring": true, "egg": false, "vfx": ["VFX_PRO_FORCE_ARMOR", "VFX_PRO_FORCE_SHIELD"], "gain": 1.36, "grow": 0.02},
}


func id() -> String:
	return "barrier"


func power_looks() -> Dictionary:
	return {
		"FORCE_POWER_FORCE_AURA": "aura",
		"FORCE_POWER_FORCE_SHIELD": "shield",
		"FORCE_POWER_FORCE_ARMOR": "armour",
	}


## (ADR-0062 V4) The lasting shells a script puts on a creature (kept effects), drawn target only.
func row_looks() -> Dictionary:
	return {
		"VFX_PRO_FORCE_AURA": {"look": "aura", "power": "FORCE_POWER_FORCE_AURA"},
		"VFX_PRO_FORCE_SHIELD": {"look": "shield", "power": "FORCE_POWER_FORCE_SHIELD"},
		"VFX_PRO_FORCE_ARMOR": {"look": "armour", "power": "FORCE_POWER_FORCE_ARMOR"},
	}


func make_cast_look(look: String, _kit: Node) -> Node3D:
	return BarrierLook.new() if SHELLS.has(look) else null


class BarrierLook extends "res://scripts/fx_redesign/fx_look.gd":
	var gather: Node3D
	var holders := {}        # entity -> {shell, egg, ring, motes, form, ending, end_t, hits}
	var _no_hold := -1.0
	## The shell texture of each look, by the world that answered (instance id) -> {look id: Texture2D or null}.
	static var _textures := {}

	## The shell row (status_look.gd v2 keys) of a look id.
	static func shell_style(look: String, side := "universal") -> Dictionary:
		var row: Dictionary = SHELLS.get(look, SHELLS.aura)
		var acc: Color = PALETTE.accent(side)["accent"]
		var heart := Color(acc.r, acc.g, acc.b, 0.45 if side != "universal" else 0.5)
		return {
			"colour": PALETTE.FORCE_CORE, "heart": heart,
			"pattern": "streaks", "anchor": "whole", "flow": "up", "grow": 0.04, "idle": float(row.idle), "breath": 0.2,
			"pulse_hz": 0.3, "pulse_to": 0.7, "veins": 1.0, "creep": 0.15, "fill": 0.6, "rim": 0.9, "rim_pow": 2.0,
			"in_s": 0.3, "out_s": 0.4, "motes": 0, "extras": [],
		}

	## The texture of the shell the content's barrier effect draws (progfx, the first `shell` entry of the
	## named VFX_* rows), or null when the data has none. Found by name through the runner (`kit.vfx_name`),
	## drawn from the world's own effect table; cached per world.
	static func shell_texture(runner: Node, look: String) -> Texture2D:
		var world: Object = runner.get("world")
		if world == null or not world.has_method("visual_effect_phases") or not world.has_method("effect_texture_path"):
			return null
		var cache: Dictionary = _textures.get(world.get_instance_id(), {})
		if cache.has(look):
			return cache[look]
		var found: Texture2D = null
		var wanted: Array = SHELLS[look].vfx
		for effect in _effects_named(runner, wanted):
			var phases: Variant = world.visual_effect_phases(effect, -1)
			if not phases is Dictionary:
				continue
			for ref in phases.get("prog", []):
				if ref is Dictionary and str(ref.get("kind", "")) == "shell" and str(ref.get("phase", "impact")) != "cessation":
					var path := str(world.effect_texture_path(str(ref.get("texture", ""))))
					found = CACHE_TEXTURES.texture(path, true, true)
					if found != null:
						break
			if found != null:
				break
		if found != null:
			cache[look] = found
			_textures[world.get_instance_id()] = cache
		return found

	## The effect numbers whose VFX_* name is one of `names`, ascending. The world finds them in one call; asking a
	## stand-in world for the name of every number took 70 ms at the first barrier.
	static func _effects_named(runner: Node, names: Array) -> Array:
		var out: Array = []
		var world: Object = runner.get("world")
		if world != null and world.has_method("visual_effects_named"):
			for n in names:
				var numbers: PackedInt64Array = world.visual_effects_named(n)
				if not numbers.is_empty():
					out.append(int(numbers[0]))
			out.sort()
			return out
		var left: Array = names.duplicate()
		for effect in 6000:
			if left.is_empty():
				break
			var n := str(runner.call("vfx_name", effect))
			if n != "" and n in left:
				out.append(effect)
				left.erase(n)
		return out

	func on_gather(gather_s: float) -> void:
		gather = GATHER.start(self, int(cast.caster), gather_preset(), "chest", gather_s, {"motes": 12})

	func on_release() -> void:
		super.on_release()
		if gather != null and is_instance_valid(gather):
			gather.release()
		_no_hold = NO_HOLD_S if holders.is_empty() else -1.0
		var c := int(cast.caster)
		if kit.lights != null and c >= 0:
			kit.lights.flash(kit.point(c, "chest"), PALETTE.FORCE_RIM, 0.7, 3.0, 0.03, 0.12, 0.4, bool(cast.player))

	func on_hold(entity: int, _seconds: float) -> void:
		if holders.has(entity):
			return
		_no_hold = -1.0
		_raise(entity)

	func on_victim(_entity: int) -> void:
		pass

	## The barrier stands on its holder again, without the cast's flash.
	func on_resume(entity: int, seconds: float) -> bool:
		released = true
		on_hold(entity, seconds)
		return true

	## The barrier surrounds its holder until it starts to come down (brief 10 rule 2: a Force aura on the
	## holder hides meanwhile).
	func envelops(entity: int) -> bool:
		var h: Variant = holders.get(entity)
		return h is Dictionary and not bool(h.ending)

	## Damage landed on the holder: the barrier was beaten, so its rim dips to 15 % for 0.2 s (brief 9.11); no ripple.
	func on_pulse(entity: int) -> void:
		var h: Variant = holders.get(entity)
		if not h is Dictionary or bool(h.ending):
			return
		h["dip"] = DIP_S + DIP_EASE_S

	## An attack missed the holder: the barrier did its work, so a ripple crosses it.
	func on_miss(entity: int) -> void:
		var h: Variant = holders.get(entity)
		if not h is Dictionary or bool(h.ending):
			return
		var shell: Variant = h.shell
		if is_instance_valid(shell) and shell is Node:
			shell.flare()
		h["hits"] = int(h.hits) + 1
		if MODERN_FX.tier >= MODERN_FX.FAST:
			_ripple(entity, h)

	## A save the holder made (against a Force power as much as anything): the same ripple. The runner
	## calls it for every save a holder rolls (`_held_call`).
	func on_held_save(entity: int, result: String) -> void:
		if result == "Succeeded":
			on_miss(entity)

	func on_hold_end(entity: int) -> void:
		var h: Variant = holders.get(entity)
		if h is Dictionary and not bool(h.ending):
			_lower(h)

	func on_cancel() -> void:
		if gather != null and is_instance_valid(gather):
			gather.cancel()
		for e in holders.keys():
			_lower(holders[e])
		finish()

	# The holder's shell, egg and ring.
	func _raise(entity: int) -> void:
		var row: Dictionary = SHELLS.get(look_id, SHELLS.aura)
		var h := {"shell": null, "egg": null, "ring": null, "motes": null, "form": 0.0, "ending": false, "end_t": 0.0, "hits": 0,
			"torus": false, "dip": 0.0, "rim_gain": 0.9}
		var module: Variant = kit.get("module")
		var body: Variant = module.get_entity_node(entity) if module != null and module.has_method("get_entity_node") else null
		if is_instance_valid(body) and body is Node3D:
			var tex := shell_texture(kit, look_id)
			var shell: Node3D = null
			if tex != null:
				# The content's own barrier shell, held for the whole life of the barrier (brief 11.8).
				shell = SHELL.new()
				add_child(shell)
				if int(shell.attach(body as Node3D, tex, row)) == 0:
					shell.queue_free()
					shell = null
			if shell == null:
				# No shell texture in the data (a stub world): the redesign's own fresnel shell.
				shell = STATUS_LOOK.new()
				add_child(shell)
				shell.attach(body as Node3D, look_id, shell_style(look_id, side()))
			shell.set_held(held)
			h.shell = shell
		var feet: Vector3 = kit.feet(entity)
		if bool(row.egg):
			var tall := _height(entity)
			var k := tall / 1.8
			if MODERN_FX.tier <= MODERN_FX.LOW:
				# Tier 1: the egg as a rim ring at the waist.
				h.egg = DISTORT.make(self, "torus", {"radius": EGG_HALF_WIDTH * k, "inner": 0.015, "strength": 0.0, "edge": PALETTE.FORCE_CORE,
					"edge_alpha": 0.35, "edge_width": 0.03, "body_glow": 0.0})
				h.torus = true
			else:
				h.egg = DISTORT.make(self, "sphere", {"radius": 1.0, "strength": 0.008, "edge": PALETTE.FORCE_CORE, "edge_alpha": 0.15,
					"edge_width": 0.06, "body_glow": 0.0})
			if h.egg != null:
				h.egg.set_fade(0.0)
			# The bright ring at the waist the egg forms from.
			RINGS.ring(self, feet + Vector3(0.0, tall * 0.5, 0.0), {"radius_from": 0.1, "radius_to": EGG_HALF_WIDTH * k, "grow_s": EGG_FORM_S,
				"life_s": EGG_FORM_S + 0.15, "width": 0.05, "color": PALETTE.hdr("force_rim", 1.2), "alpha": 0.9, "tau": 0.12, "blend": "add", "lift": 0.0})
		if bool(row.ring):
			var r: Variant = RINGS.ring(self, feet, {"radius_from": 0.0, "radius_to": 0.7, "grow_s": 0.4, "life_s": 36000.0, "width": 0.04,
				"color": PALETTE.FORCE_CORE, "alpha": 0.5, "tau": 0.0, "blend": "add"})
			if r != null:
				r.follow = func() -> Vector3: return kit.feet(entity) + Vector3(0.0, 0.02, 0.0)
				h.ring = r
			if MODERN_FX.tier >= MODERN_FX.ULTRA:
				var n: int = kit.particles(self, {4: 10})
				if n > 0:
					var drift: float = PALETTE.accent(side())["drift"]
					h.motes = DUST.burst(self, feet, n, {"dir": Vector3.UP if drift >= 0.0 else Vector3.DOWN, "cone_deg": 15.0, "speed": Vector2(0.2, 0.45), "gravity": 0.0, "life_s": 1.6,
						"size": Vector2(0.03, 0.05), "color": PARTS.accent_color(self), "blend": "add", "shape": "ring", "radius": 0.7, "emit_s": 0.0})
					if h.motes != null:
						h.motes.follow = func() -> Vector3: return kit.feet(entity)
		# The side's sparkle climbing the shell (gold for light, crimson sinking for dark; none for universal).
		PARTS.sparkle(self, feet, {2: 6, 3: 10, 4: 14}, {"shape": "ring", "radius": 0.5, "emit_s": 0.4, "cone_deg": 20.0, "speed": Vector2(0.8, 1.6), "life_s": 1.0})
		holders[entity] = h

	func _lower(h: Dictionary) -> void:
		h["ending"] = true
		h["end_t"] = 0.0
		var shell: Variant = h.shell
		if is_instance_valid(shell) and shell is Node:
			shell.begin_end()
		if h.motes != null and is_instance_valid(h.motes):
			h.motes.stop()

	func _height(entity: int) -> float:
		return maxf(kit.point(entity, "head").y - kit.feet(entity).y + 0.14, 0.6)

	# A ripple on the egg (or the shell for Aura) in the direction of the hit: the core says only that
	# the holder took damage, so the side turns by the golden angle each hit, round the body.
	func _ripple(entity: int, h: Dictionary) -> void:
		var tall := _height(entity)
		var k := tall / 1.8
		var a := float(int(h.hits)) * 2.399963 + 0.7
		var n := Vector3(cos(a) * 0.9, 0.25, sin(a) * 0.9).normalized()
		var centre: Vector3 = kit.feet(entity) + Vector3(0.0, tall * 0.5, 0.0)
		var half_w := (EGG_HALF_WIDTH if bool(SHELLS[look_id].egg) else 0.3) * k
		var half_h := (EGG_HALF_HEIGHT if bool(SHELLS[look_id].egg) else 0.8) * k
		var at := centre + Vector3(n.x * half_w, n.y * half_h, n.z * half_w)
		var y_axis := n
		var x_axis := y_axis.cross(Vector3.UP if absf(y_axis.y) < 0.95 else Vector3.RIGHT).normalized()
		var z_axis := x_axis.cross(y_axis).normalized()
		RINGS.ring(self, at, {"radius_from": 0.0, "radius_to": RIPPLE_R, "grow_s": RIPPLE_S, "life_s": RIPPLE_S + 0.1, "width": 0.05,
			"color": PALETTE.FORCE_RIM, "alpha": 0.8, "tau": 0.15, "blend": "add", "lift": 0.0, "basis": Basis(x_axis, y_axis, z_axis)})

	func update(dt: float) -> void:
		var all_done := true
		for e in holders.keys():
			var h: Dictionary = holders[e]
			var dip := _dip_factor(h, dt)
			var shell: Variant = h.shell
			var shell_alive := false
			if is_instance_valid(shell) and shell is Node:
				shell.set_held(held)
				if shell.has_method("set_dip"):
					shell.set_dip(dip)
				else:
					var mat: Variant = shell.get("material")
					if mat is ShaderMaterial:
						(mat as ShaderMaterial).set_shader_parameter("rim_gain", float(h.rim_gain) * dip)
				shell_alive = shell.advance(dt)
				if not shell_alive:
					(shell as Node).queue_free()
					h.shell = null
			_update_egg(e, h, dt, dip)
			var egg_alive: bool = h.egg != null and is_instance_valid(h.egg)
			if bool(h.ending) and not shell_alive and not egg_alive:
				_drop_ring(h)
				holders.erase(e)
			else:
				all_done = false
		if released and holders.is_empty():
			if _no_hold >= 0.0:
				_no_hold -= dt
				if _no_hold <= 0.0:
					finish()
			elif all_done:
				finish()

	func _update_egg(entity: int, h: Dictionary, dt: float, dip := 1.0) -> void:
		var egg: Variant = h.egg
		if not (is_instance_valid(egg) and egg is Node3D):
			return
		var tall := _height(entity)
		var k := tall / 1.8
		var centre: Vector3 = kit.feet(entity) + Vector3(0.0, tall * 0.5, 0.0)
		var f: float
		if bool(h.ending):
			h["end_t"] = float(h.end_t) + dt
			f = clampf(1.0 - float(h.end_t) / EGG_END_S, 0.0, 1.0)
			var ring: Variant = h.ring
			if ring != null and is_instance_valid(ring):
				ring.alpha_scale = f
		else:
			h["form"] = minf(float(h.form) + dt / EGG_FORM_S, 1.0)
			f = float(h.form)
		var ease_f := 1.0 - pow(1.0 - f, 2.0)
		(egg as Node3D).global_position = centre
		if bool(h.torus):
			(egg as Node3D).scale = Vector3(1.0, 1.0, 1.0) * maxf(ease_f, 0.05)
			(egg as Node3D).global_position = kit.feet(entity) + Vector3(0.0, tall * 0.5, 0.0)
		else:
			# The egg grows from the waist and contracts to the body on the way out.
			(egg as Node3D).scale = Vector3(EGG_HALF_WIDTH * k * lerpf(0.4, 1.0, ease_f), EGG_HALF_HEIGHT * k * maxf(ease_f, 0.05),
				EGG_HALF_WIDTH * k * lerpf(0.4, 1.0, ease_f))
		egg.set_fade(f * dip)
		if bool(h.ending) and f <= 0.0:
			egg.done()
			h.egg = null

	func _drop_ring(h: Dictionary) -> void:
		var ring: Variant = h.ring
		if ring != null and is_instance_valid(ring):
			ring.life = ring.age
		h.ring = null

	func kill() -> void:
		super.kill()
		for e in holders.keys():
			var shell: Variant = holders[e].shell
			if is_instance_valid(shell) and shell is Node:
				(shell as Node).queue_free()
		holders.clear()


	## 1 normally; 15 % for 0.2 s after a landed hit, easing back over 0.1 s (brief 9.11). Counts game seconds.
	func _dip_factor(h: Dictionary, dt: float) -> float:
		var left := float(h.dip)
		if left <= 0.0:
			return 1.0
		left = maxf(left - dt, 0.0)
		h["dip"] = left
		if left > DIP_EASE_S:
			return DIP_LEVEL
		return lerpf(1.0, DIP_LEVEL, left / DIP_EASE_S)
