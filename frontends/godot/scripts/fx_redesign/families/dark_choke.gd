# SPDX-License-Identifier: GPL-3.0-or-later
#
# Choke family of the effects redesign: Wound, Choke
# and Kill. In the films the choke is unseen and the hand is the cue, so there is no line between
# caster and target: the caster's hand holds a pinch point for as long as the effect lasts, and the
# target's throat gets the ring below. Design decision: the grip is Force blue; the dark side
# (from the data, `side() == "dark"`) adds ink drawn into the pinch, a crimson glint in it, a crimson strand
# in the ring, ink and embers that drop. A universal look is blue alone. Kill adds, at tier 4, a 0.1 s
# refraction snap. The body's lift is the core's; at tier 4 the target's feet kick a little dust as it begins.
#
# Section 11.5: the grip is a visible constricting ring (_choke_ring.gd): a twisted
# rope of Force at the throat (Wound: a halo round the chest; brief 13: a faint blue chest sheen instead) that closes in, creeps tighter and twists
# faster on each damage tick, with an ink band and thin black smoke on the dark side. Kill grips harder and
# ends in a final squeeze. The hand's pinch lasts the arm hold (rule 11.0.1), the ring the grip. Choke and
# Kill keep the neck body aura underneath (fx_body_aura.gd, mask "neck", no smoke of its own: the ring
# smokes); Kill's crimson flush and Choke's hand-over to the weakened look are body auras whose band sinks
# down the body.
#
# The designed hold stands in for the Force-blue `force_held` status look while it holds
# (`replaces_status_looks`) and takes the script beam of the cast (`replaces_beams`). Keyed by the
# profile's constant names; no row numbers.
extends "res://scripts/fx_redesign/fx_family.gd"

const LOOK := preload("res://scripts/fx_redesign/fx_look.gd")
const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const GATHER := preload("res://scripts/fx_redesign/fx_gather.gd")
const DISTORT := preload("res://scripts/fx_redesign/fx_distortion.gd")
const DUST := preload("res://scripts/fx_redesign/fx_dust.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const PARTS := preload("res://scripts/fx_redesign/families/_dark_parts.gd")
const AURA := preload("res://scripts/fx_redesign/fx_body_aura.gd")
const CHOKE := preload("res://scripts/fx_redesign/families/_choke_ring.gd")

## A cast whose effect never reports a length lets go this long after the release.
const NO_HOLD_S := 1.0
const MAX_COLLARS := 6


func id() -> String:
	return "dark_choke"


func power_looks() -> Dictionary:
	return {
		"FORCE_POWER_WOUND": "wound",
		"FORCE_POWER_CHOKE": "choke",
		"FORCE_POWER_KILL": "kill",
	}


## (ADR-0062 V4) A script choke with no cast behind it: the collar on the creature, no hand.
func row_looks() -> Dictionary:
	return {"VFX_IMP_CHOKE": {"look": "choke", "power": "FORCE_POWER_CHOKE"}}


## The collar stands in for the blue hold look on the held creature (1.5, 2.5).
func replaces_status_looks(_look: String) -> PackedStringArray:
	return PackedStringArray(["force_held"])


func replaces_beams(_look: String) -> bool:
	return true


func make_cast_look(look: String, _kit: Node) -> Node3D:
	if look == "wound" or look == "choke" or look == "kill":
		return ChokeLook.new()
	return null


class ChokeLook extends "res://scripts/fx_redesign/fx_look.gd":
	var gather: Node3D
	var curl: Node
	var pinch: Node
	var collars := {}      # entity -> Collar
	var holding := {}      # entity -> true while the core's effect holds it
	var ended := {}
	var snapped := {}      # entity -> true: the hold never landed (a save), 9.7
	var arm_down := false
	var auras := {}        # entity -> the neck aura (brief 10 rule 1)

	func on_gather(gather_s: float) -> void:
		var caster := int(cast.caster)
		gather = GATHER.start(self, caster, gather_preset(), "left", gather_s, {"blob_from": 0.1, "blob_to": 0.18, "motes": 8})
		curl = PARTS.hand_curl(self, caster, "lhand", gather_s, 8)

	func on_release() -> void:
		super.on_release()
		var caster := int(cast.caster)
		if gather != null and is_instance_valid(gather):
			gather.release()
		if curl != null and is_instance_valid(curl):
			curl.stop()
		if target_only():
			# No hand: the collar alone (ADR-0062 V4).
			arm_down = true
			after(NO_HOLD_S, _let_go_unheld)
			return
		pinch = PARTS.hand_pinch(self, caster, "lhand")
		# Nothing landed (a miss, or the effect never came): let go.
		# The hand drops when the arm does (brief 11 rule 1); the ring keeps the grip's own life.
		after(arm_hold_s(), _lower_arm)
		after(NO_HOLD_S, _let_go_unheld)

	## 9.7: a saved Kill takes no collar, only one crimson flash at the throat; a saved Wound or Choke forms
	## its collar and snaps it open at once.
	func on_save(entity: int, result: String) -> void:
		if result == "Failed" or entity == int(cast.caster) or snapped.has(entity) or not kit.alive(entity):
			return
		snapped[entity] = true
		if look_id == "kill":
			var flash_col: Color = PALETTE.DARK_CRIMSON if PARTS.dark(self) else PALETTE.FORCE_CORE
			PARTS.flash(self, flash_col, func() -> Vector3: return kit.point(entity, "throat"), 0.5, 0.25)
			if collars.has(entity):
				_snap(entity)
			return
		if not collars.has(entity) and collars.size() < MAX_COLLARS:
			collars[entity] = CHOKE.make(self, entity, look_id)
		_snap(entity)

	func _drop_aura(entity: int) -> void:
		var a: Variant = auras.get(entity)
		if a != null and is_instance_valid(a):
			a.end()
		auras.erase(entity)

	func _snap(entity: int) -> void:
		_drop_aura(entity)
		var c: Variant = collars.get(entity)
		if c != null and is_instance_valid(c):
			c.snap()
		holding.erase(entity)
		ended[entity] = true
		_try_finish()

	func on_victim(entity: int) -> void:
		if entity == int(cast.caster) and not target_only() or collars.has(entity) or snapped.has(entity) or not kit.alive(entity):
			return
		if collars.size() >= MAX_COLLARS:
			kit.count("collars_refused")
			return
		collars[entity] = CHOKE.make(self, entity, look_id)
		var a: Node3D = null
		if look_id == "wound":
			# Brief 13: a faint Force-blue sheen over the chest instead of a ring; the ring part keeps only
			# its black smoke.
			a = AURA.start(self, entity, {"mask": "chest", "intensity": 0.55, "fill": 0.25, "fade_in": 0.2, "fade_out": 0.35, "flow": -0.2,
				"breakup": 0.6, "smoke": 0, "ink": 0.0})
		else:
			a = AURA.start(self, entity, {"mask": "neck", "intensity": 1.0, "fade_in": 0.15, "fade_out": 0.3, "flow": -0.25,
				"breakup": 0.75, "smoke": 0})
		if a != null:
			# (The smoke is the dark side's: Choke and Kill are dark in the data; a universal grip stays blue, 1.2a.)
			auras[entity] = a
		PARTS.embers(self, kit.point(entity, "chest" if look_id == "wound" else "throat"), 8, {"radius": 0.2})
		if look_id == "kill":
			# One hard squeeze, the big blow as a single beat (9.7): a refraction snap and a crimson flush
			# through the body that sinks.
			collars[entity].slam()
			DISTORT.screen_pulse(self, kit.point(entity, "throat"), 1.2, 0.02, 0.1)
			if PARTS.dark(self):
				# The flush on the body itself (rule 4): a crimson aura whose top sinks from the head to the feet.
				var top: float = float(kit.point(entity, "head").y) - float(kit.feet(entity).y) + 0.2
				AURA.start(self, entity, {"color": PALETTE.DARK_CRIMSON, "rim_color": PALETTE.DARK_CRIMSON, "accent": PALETTE.DARK_CRIMSON,
					"intensity": 1.1, "fill": 0.3, "fade_in": 0.03, "fade_out": 0.12, "sweep_from": top, "sweep_to": 0.0, "sweep_s": 0.5,
					"sweep_band": 0.6, "flow": -0.6, "ink": 0.0})
		if MODERN_FX.tier >= MODERN_FX.ULTRA:
			DUST.burst(self, kit.feet(entity) + Vector3(0.0, 0.05, 0.0), int(kit.particles(self, {4: 10})), {"shape": "ring", "radius": 0.3, "dir": Vector3.UP,
				"cone_deg": 120.0, "speed": Vector2(0.5, 1.2), "gravity": -4.0, "life_s": 0.6, "size": Vector2(0.03, 0.06), "color": PALETTE.DUST})
		if not holding.has(entity):
			after(NO_HOLD_S, func() -> void:
				if not holding.has(entity):
					_end(entity))

	func on_hold(entity: int, _seconds: float) -> void:
		holding[entity] = true
		if not collars.has(entity):
			on_victim(entity)

	func on_hold_end(entity: int) -> void:
		holding.erase(entity)
		_end(entity)

	func on_pulse(entity: int) -> void:
		var c: Variant = collars.get(entity)
		if c != null and is_instance_valid(c):
			c.pulse()

	func _end(entity: int) -> void:
		if ended.has(entity):
			return
		ended[entity] = true
		_drop_aura(entity)
		var c: Variant = collars.get(entity)
		if c != null and is_instance_valid(c):
			c.end()
		# A lasting weakness remains after a choke: hand over to the weakened look, its red rim flowing down (9.7),
		# as a band of the body's own shell sinking from the neck to the feet (rule 4).
		if look_id == "choke" and PARTS.dark(self) and not snapped.has(entity) and kit.alive(entity):
			var neck: float = float(kit.point(entity, "throat").y) - float(kit.feet(entity).y)
			AURA.start(self, entity, {"color": PALETTE.WEAK_RED, "rim_color": PALETTE.WEAK_RED, "accent": PALETTE.WEAK_RED, "intensity": 0.7,
				"fade_in": 0.1, "fade_out": 0.15, "sweep_from": neck, "sweep_to": 0.0, "sweep_s": 0.8, "sweep_band": 0.25, "flow": -0.4,
				"glints": 0.0, "ink": 0.0})
		_try_finish()

	func _let_go_unheld() -> void:
		_try_finish()

	func _lower_arm() -> void:
		arm_down = true
		if pinch != null and is_instance_valid(pinch):
			pinch.end()
		_try_finish()

	func _try_finish() -> void:
		if released and arm_down and holding.is_empty() and ended.size() >= collars.size():
			finish()

	func on_cancel() -> void:
		if gather != null and is_instance_valid(gather):
			gather.cancel()
		if curl != null and is_instance_valid(curl):
			curl.stop()
		for e in auras.keys():
			_drop_aura(int(e))
		finish()
