# SPDX-License-Identifier: GPL-3.0-or-later
#
# Dark mind family of the effects redesign (dark half):
# Fear, Horror and Insanity. Design decision: the manipulation is Force blue, not
# violet. A wavering Force-blue tendril (M4 ribbon) leaps from the open hand to the head and a crown
# of short blue tendrils grips the head from above and dissolves downward; the dark side (from the
# data, `side() == "dark"`) fouls them with ink under the blue, a crimson edge, ink puffs edged blue
# and crimson (M5, from tier 2) and embers that drop. A universal look is blue alone. The
# lasting look stays the status look of the core's effect (`status_fear`); nothing here replaces it.
#
# The beam lasts the arm hold (look.arm_hold_s()) then fades in 0.15 s; the
# wisps are thin Force ribbons that curl in round the head and sink into the brain (_mind_wisps.gd), not a
# crown ending at the neck; Horror and Insanity add the ground area (fx_ground_area.gd). Their one
# beam runs from the casting hand to the centre of that circle for the arm hold (no fan, no beam per victim);
# only the wisps reach each victim's head.
#
# Timing: the hand gathers for the core's conjuration time (blue gather; the dark side adds ink curling into the hand, a
# crimson glint); for a single target the tendril starts 0.18 s before the impact tick so it lands
# on it; for an area the tendrils leap to each victim in turn, 0.05 s apart, as the core's effects
# land. Crown 0.6 s (Insanity 1.0 s, flickering). Horror and Insanity roll a low ink fog ring out
# from the caster at 6 m/s that fades in 1.2 s (tier 2 and up; particles at tier 4).
# Keyed by the profile's constant names; no row numbers.
extends "res://scripts/fx_redesign/fx_family.gd"

const LOOK := preload("res://scripts/fx_redesign/fx_look.gd")
const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const GATHER := preload("res://scripts/fx_redesign/fx_gather.gd")
const RINGS := preload("res://scripts/fx_redesign/fx_rings.gd")
const DUST := preload("res://scripts/fx_redesign/fx_dust.gd")
const INK := preload("res://scripts/fx_redesign/fx_ink.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const PARTS := preload("res://scripts/fx_redesign/families/_dark_parts.gd")
const WISPS := preload("res://scripts/fx_redesign/families/_mind_wisps.gd")
const GROUND := preload("res://scripts/fx_redesign/fx_ground_area.gd")
const RIBBON := preload("res://scripts/fx_redesign/fx_ribbon.gd")
const BEAM_FADE_S := 0.15
## The area beam ends this far above the centre of the circle (m).
const CENTRE_LIFT := 0.1

const TRAVEL_S := 0.18
const STAGGER_S := 0.05
const FOG_RADIUS := 8.0
const FOG_SPEED := 6.0
const FOG_FADE_S := 1.2
## Crowns drawn at once per cast (each is 2 ribbons per tendril); a refusal is counted.
const MAX_CROWNS := 6
## Grey ash of a resisted crown (9.4); not a dark accent, so any side may show it.
const ASH_GREY := Color("#8A8C92")


func id() -> String:
	return "dark_mind"


func power_looks() -> Dictionary:
	return {
		"FORCE_POWER_FEAR": "fear",
		"FORCE_POWER_HORROR": "horror",
		"FORCE_POWER_INSANITY": "insanity",
	}


## (ADR-0062 V4) The script visuals of these powers with no cast behind them: the crown at the head only.
func row_looks() -> Dictionary:
	return {
		"VFX_IMP_FEAR": {"look": "fear", "power": "FORCE_POWER_FEAR"},
		"VFX_IMP_HORROR": {"look": "horror", "power": "FORCE_POWER_HORROR"},
		"VFX_IMP_INSANITY": {"look": "insanity", "power": "FORCE_POWER_INSANITY"},
	}


func claim_radius(look: String) -> float:
	return FOG_RADIUS if look != "fear" else 0.0


func make_cast_look(look: String, _kit: Node) -> Node3D:
	if look == "fear" or look == "horror" or look == "insanity":
		return MindLook.new()
	return null


class MindLook extends "res://scripts/fx_redesign/fx_look.gd":
	var gather: Node3D
	var curl: Node
	var pre_target := -1
	var victims_seen := 0
	var crowns := 0
	var ground: Node3D
	var beam_end := Vector3.INF   # where the area beam ends (the smokes)
	var fog_ring: MeshInstance3D
	var fog_puffs: Node
	var fog_t := -1.0
	var fog_radius := FOG_RADIUS
	var resolved := {}    # entity -> true: the resisted read already played (9.4)

	func _area() -> bool:
		# A row look (a script visual, no caster) is the crown at the head alone: no ground, no fog, no beam.
		return look_id != "fear" and not target_only()

	func on_gather(gather_s: float) -> void:
		var caster := int(cast.caster)
		gather = GATHER.start(self, caster, gather_preset(), "left", gather_s, {"blob_from": 0.1, "blob_to": 0.18, "motes": 8})
		curl = PARTS.hand_curl(self, caster, "lhand", gather_s, 8)
		var t := int(cast.target)
		if not _area() and t >= 0:
			pre_target = t
			var travel := minf(TRAVEL_S, gather_s)
			after(maxf(gather_s - travel, 0.0), func() -> void:
				if not released and not finished and kit.alive(t):
					_leap(t, travel, 0.0, travel))

	## The beam lasts the arm hold from the release, then fades in 0.15 s (brief 11 rule 1). `lead` is how
	## much of the leap has already run before the release.
	func _leap(victim: int, travel: float, wob: float, lead := 0.0) -> void:
		var caster := int(cast.caster)
		PARTS.tendril(self, func() -> Vector3: return kit.point(caster, "lhand"),
			func() -> Vector3: return kit.point(victim, "head"), {"travel_s": travel, "width": 0.04, "amp": 0.1, "seed": wob + float(victim),
			"hold_s": maxf(arm_hold_s() - maxf(travel - lead, 0.0), 0.05), "fade_s": BEAM_FADE_S})

	func on_release() -> void:
		super.on_release()
		if gather != null and is_instance_valid(gather):
			gather.release()
		if curl != null and is_instance_valid(curl):
			curl.stop()
		if _area():
			_ground_and_beam()
			if MODERN_FX.tier >= MODERN_FX.FAST:
				_fog()
		after(maxf(1.6 if _area() else 0.9, arm_hold_s() + 0.6), finish)

	func on_victim(entity: int) -> void:
		if entity == int(cast.caster):
			return
		var idx := victims_seen
		victims_seen += 1
		var pre := entity == pre_target
		after(STAGGER_S * float(idx) if _area() else 0.0, func() -> void: _victim_fx(entity, pre))

	func _victim_fx(entity: int, pre: bool) -> void:
		if not kit.alive(entity):
			return
		if resolved.has(entity):
			return
		var lead := 0.0
		# An area power has its one beam to the centre of the circle; only the wisps reach each victim.
		if not pre and not _area() and not target_only():
			_leap(entity, TRAVEL_S, 0.0)
			if look_id == "insanity":
				_leap(entity, TRAVEL_S, 3.7)
			lead = TRAVEL_S
		if crowns >= MAX_CROWNS:
			kit.count("crowns_refused")
			return
		crowns += 1
		after(lead, func() -> void:
			if kit.alive(entity):
				_crown(entity))

	## Resisted (9.4): the tendril reaches the head, the crown starts and burns off upward as grey ash in
	## 0.2 s (the only dark motion allowed to rise, because it failed). Plays from the save, so a creature
	## the core never affected still shows it.
	func on_save(entity: int, result: String) -> void:
		if result == "Failed" or entity == int(cast.caster) or resolved.has(entity) or not kit.alive(entity):
			return
		resolved[entity] = true
		var lead := 0.0
		if entity != pre_target and not _area():
			_leap(entity, TRAVEL_S, 0.0)
			lead = TRAVEL_S
		after(lead, func() -> void:
			if not kit.alive(entity):
				return
			WISPS.into_head(self, entity, {"count": 6 if MODERN_FX.tier <= MODERN_FX.LOW else 8, "life_s": 0.2, "in_s": 0.1, "dark": PARTS.dark(self),
				"seed": float(entity)})
			var n: int = int(kit.particles(self, {2: 8, 3: 14, 4: 14}))
			DUST.burst(self, kit.point(entity, "head"), n, {"shape": "sphere", "radius": 0.2, "dir": Vector3.UP, "cone_deg": 50.0, "speed": Vector2(0.5, 1.1),
				"gravity": 1.5, "life_s": 0.2, "size": Vector2(0.02, 0.05), "color": ASH_GREY}))

	func _crown(entity: int) -> void:
		var insane := look_id == "insanity"
		WISPS.into_head(self, entity, {"count": 6 if MODERN_FX.tier <= MODERN_FX.LOW else 8, "life_s": maxf(1.0 if insane else 0.6, 0.6),
			"flicker": insane, "dark": PARTS.dark(self), "seed": float(entity)})
		# Dark side only: ink falls from the crown, edged Force blue with a crimson band, and embers drop.
		if PARTS.dark(self):
			var per := 20 if look_id == "fear" else 12
			var n: int = int(kit.particles(self, {2: per, 3: per, 4: per}))
			INK.puffs(self, kit.point(entity, "head"), n, INK.wisp_opts(PARTS.ink_edge({"shape": "sphere", "radius": 0.22, "speed": Vector2(0.05, 0.4), "gravity": -0.7,
				"dir": Vector3.DOWN, "life_s": 0.9, "size": Vector2(0.08, 0.18)})))
			PARTS.embers(self, kit.point(entity, "head"), 8, {"radius": 0.25})

	## The centre of the area: the caster, or the aimed enemy (the core's answer; else the caster).
	func _area_centre() -> Vector3:
		var centre_entity := int(cast.caster)
		if not area_on_caster(true) and int(cast.target) >= 0:
			centre_entity = int(cast.target)
		return kit.feet(centre_entity)

	## The ground disc of the core's radius, and one beam from the casting hand to the
	## centre of that circle for the arm hold (a fan, or a beam per victim, made too many beams).
	func _ground_and_beam() -> void:
		var r := area_radius(FOG_RADIUS)
		ground = GROUND.area(self, _area_centre(), r, {})
		var caster := int(cast.caster)
		var travel := 0.12
		PARTS.tendril(self, func() -> Vector3: return kit.point(caster, "lhand"),
			func() -> Vector3: return _area_centre() + Vector3(0.0, CENTRE_LIFT, 0.0), {"travel_s": travel, "width": 0.06, "amp": 0.12,
			"seed": float(caster), "hold_s": maxf(arm_hold_s() - travel, 0.05), "fade_s": BEAM_FADE_S})
		beam_end = _area_centre() + Vector3(0.0, CENTRE_LIFT, 0.0)

	func _fog() -> void:
		# The core's reach and centre (9.0, 9.4): the fog rolls from the aimed enemy for Horror and
		# Insanity, the wider ring being Insanity's; 8 m from the caster only when the core gives no answer.
		var centre_entity := int(cast.caster)
		if not area_on_caster(true) and int(cast.target) >= 0:
			centre_entity = int(cast.target)
		var feet: Vector3 = kit.feet(centre_entity)
		fog_radius = area_radius(FOG_RADIUS)
		fog_t = 0.0
		var span := fog_radius / FOG_SPEED
		# The wave itself is Force blue (a thin additive ring); the dark side rolls an ink fog under it.
		RINGS.ring(self, feet, {"radius_from": 0.5, "radius_to": fog_radius, "grow_s": span, "life_s": span + 0.4,
			"width": 0.35, "color": PALETTE.FORCE_CORE, "alpha": 0.55, "blend": "add", "tau": 0.25, "lift": 0.1})
		if not PARTS.dark(self):
			return
		fog_ring = RINGS.ring(self, feet, {"radius_from": 0.5, "radius_to": fog_radius, "grow_s": span, "life_s": span + FOG_FADE_S,
			"width": 1.6, "color": PALETTE.DARK_INK, "alpha": 0.5, "blend": "mix", "fill": 0.45, "breakup": 0.7, "tau": 0.4, "lift": 0.12})
		var n: int = int(kit.particles(self, {4: 60}))
		fog_puffs = INK.puffs(self, feet + Vector3(0.0, 0.15, 0.0), n, PARTS.ink_edge({"shape": "ring", "radius": 0.5, "emit_s": span, "dir": Vector3.UP, "cone_deg": 40.0,
			"speed": Vector2(0.1, 0.4), "gravity": -0.1, "life_s": FOG_FADE_S, "size": Vector2(0.35, 0.7), "alpha": 0.6}))

	func update(dt: float) -> void:
		if fog_t < 0.0:
			return
		fog_t += dt
		if fog_puffs != null and is_instance_valid(fog_puffs):
			fog_puffs.set_ring_radius(maxf(fog_radius * clampf(fog_t / (fog_radius / FOG_SPEED), 0.0, 1.0), 0.5))

	func on_cancel() -> void:
		if gather != null and is_instance_valid(gather):
			gather.cancel()
		if curl != null and is_instance_valid(curl):
			curl.stop()
		finish()
