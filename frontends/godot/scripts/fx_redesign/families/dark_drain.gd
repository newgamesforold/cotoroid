# SPDX-License-Identifier: GPL-3.0-or-later
#
# Drain family of the effects redesign: Drain Life and
# Death Field. Design decision: one beam of dark lightning runs from the caster's raised
# (left) hand to the victim: the Force-lightning bolt with a white-hot core, a small crimson inner glow
# and an ink sheath, so its outer glow is dark (brief 12); broken crimson life wisps tear off the
# victim and stream back along the same beam into the hand; both last the arm hold
# (`look.arm_hold_s()`, 11 rule 1), then fade within 0.15 s. Death Field is the same on every victim
# (the first is the lead: the most wisps, the hand glow, the flush on the caster's hand; the rest
# are leaner) plus the ground area (rule 11.0.2, fx_ground_area.gd: a disc of the core's radius
# centred as the core says, the caster or the aimed target) which stays for the arm hold; tier 4 adds
# faint ink wisps rising off the floor of it. The gather (0.3 s) is at the casting hand.
# Victims: up to 6 per cast; a saved drain takes half (9.8): half the wisps and a thinner bolt.
# Takes the cast's script beam (`replaces_beams`). Keyed by the profile's constant names. The
# parts: `_drain_parts.gd` (wisps, flush) and `_lightning_parts.gd` (the bolt and its sheath).
extends "res://scripts/fx_redesign/fx_family.gd"

const LOOK := preload("res://scripts/fx_redesign/fx_look.gd")
const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const GATHER := preload("res://scripts/fx_redesign/fx_gather.gd")
const GROUND := preload("res://scripts/fx_redesign/fx_ground_area.gd")
const INK := preload("res://scripts/fx_redesign/fx_ink.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const PARTS := preload("res://scripts/fx_redesign/families/_dark_parts.gd")
const DRAIN := preload("res://scripts/fx_redesign/families/_drain_parts.gd")
const BOLTS := preload("res://scripts/fx_redesign/families/_lightning_parts.gd")

const DEATH_RADIUS := 8.0
const NO_VICTIM_S := 0.6
const MAX_PULLS := 6
## A death field drawn by a script visual (no caster, no core area) marks this much floor round its victim.
const ROW_FIELD_RADIUS := 1.5
const END_PAD_S := 0.2   # past the arm hold: the 0.15 s fade and a frame
## Life wisps per victim by tier: Drain Life, Death Field's lead victim, the other victims of a Death Field.
const WHIPS := {"drain_life": {1: 4, 2: 8, 3: 12, 4: 16}, "lead": {1: 4, 2: 8, 3: 10, 4: 12}, "rest": {1: 2, 2: 3, 3: 4, 4: 4}}


func id() -> String:
	return "dark_drain"


func power_looks() -> Dictionary:
	return {
		"FORCE_POWER_DRAIN_LIFE": "drain_life",
		"FORCE_POWER_DEATH_FIELD": "death_field",
	}


## (ADR-0062 V4) Script visuals and beams with no cast behind them: the drain on the victim alone (a visual), or
## the ordinary beam from its source (a beam).
func row_looks() -> Dictionary:
	return {
		"VFX_PRO_DRAIN": {"look": "drain_life", "power": "FORCE_POWER_DRAIN_LIFE"},
		"VFX_BEAM_DRAIN_LIFE": {"look": "drain_life", "power": "FORCE_POWER_DRAIN_LIFE"},
		"VFX_PRO_DEATH_FIELD": {"look": "death_field", "power": "FORCE_POWER_DEATH_FIELD"},
		"VFX_BEAM_DEATH_FIELD_TENTACLE": {"look": "death_field", "power": "FORCE_POWER_DEATH_FIELD"},
	}


func claim_radius(look: String) -> float:
	return DEATH_RADIUS if look == "death_field" else 0.0


func replaces_beams(_look: String) -> bool:
	return true


func make_cast_look(look: String, _kit: Node) -> Node3D:
	if look == "drain_life" or look == "death_field":
		return DrainLook.new()
	return null


class DrainLook extends "res://scripts/fx_redesign/fx_look.gd":
	var gather: Node3D
	var curls: Array = []
	var area: Node3D
	var rising: Node
	var pulls := {}        # entity -> {drain: Victim, bolt: Strike}
	var pending: Array = []
	var since_release := 0.0
	var victims := 0
	var ending := false
	var field_radius := 0.0
	var light := -1
	var row_hold_s := -1.0   # a row look's lasting visual or beam: seconds (1e9: until on_hold_end), -1: none

	func _field() -> bool:
		return look_id == "death_field"

	func on_gather(gather_s: float) -> void:
		var caster := int(cast.caster)
		gather = GATHER.start(self, caster, gather_preset(), "left", gather_s, {"blob_from": 0.1, "blob_to": 0.2, "motes": 12})
		curls.append(PARTS.hand_curl(self, caster, "lhand", gather_s, 4))

	func on_release() -> void:
		super.on_release()
		if gather != null and is_instance_valid(gather):
			gather.release()
		for c in curls:
			if c != null and is_instance_valid(c):
				c.stop()
		if _field() and not from_beam():
			_field_area()
		for e in pending:
			_start(int(e))
		pending.clear()

	## Rule 11.0.2: the floor the field reaches, centred as the core says (normally the caster; the 8 m is only the
	## fallback), for the arm hold; tier 4 lets faint ink wisps rise off it.
	func _field_area() -> void:
		var caster := int(cast.caster)
		var radius := area_radius(DEATH_RADIUS) if not target_only() else ROW_FIELD_RADIUS
		var centre_entity := caster
		if not area_on_caster(true) and int(cast.target) >= 0:
			centre_entity = int(cast.target)
		var feet: Vector3 = kit.feet(centre_entity)
		field_radius = radius
		area = GROUND.area(self, feet, radius, {"side": "dark"})
		if MODERN_FX.tier >= MODERN_FX.ULTRA:
			var n: int = int(kit.particles(self, {4: 20}))
			rising = INK.stream(self, n, INK.wisp_opts(PARTS.ink_edge({"shape": "ring", "radius": radius * 0.9, "dir": Vector3.UP, "cone_deg": 30.0, "speed": Vector2(0.4, 0.8),
				"gravity": 0.0, "inward": 0.5, "life_s": 1.4, "size": Vector2(0.1, 0.24), "damping": 0.0})))
			if rising != null:
				rising.global_position = feet

	func on_victim(entity: int) -> void:
		if entity == int(cast.caster) and not target_only() or not kit.alive(entity) or pulls.has(entity) or ending:
			return
		if not released:
			if not pending.has(entity):
				pending.append(entity)
			return
		_start(entity)

	func _start(entity: int) -> void:
		if pulls.has(entity) or ending or not kit.alive(entity):
			return
		if pulls.size() >= MAX_PULLS:
			kit.count("pulls_refused")
			return
		var tier := clampi(MODERN_FX.tier, 1, 4)
		var lead := pulls.is_empty()
		var key := "drain_life" if not _field() else ("lead" if lead else "rest")
		var whips := int((WHIPS[key] as Dictionary).get(tier, 1))
		var thin := resisted(entity)   # a saved drain takes half (9.8)
		var hold := arm_hold_s()
		var caster := int(cast.caster)
		# One beam, from the raised casting hand (never one from each hand).
		var hands: Array = ["lhand"]
		victims += 1
		var bolt_opts := {"tint": DRAIN.BOLT_TINT, "white": DRAIN.BOLT_WHITE, "bloom": DRAIN.BOLT_BLOOM, "glow": lead,
			"glow_color": PALETTE.hdr(PALETTE.DARK_CRIMSON, PALETTE.HDR_DARK_CRIMSON), "width": DRAIN.BOLT_WIDTH * (0.7 if thin else 1.0),
			"forks": 2 if tier >= 2 and not thin else 0, "crawl": 2 if lead else 0, "sheath": DRAIN.BOLT_SHEATH}
		# No caster (a script visual): nothing travels from a hand, no bolt and no return to a hand.
		var bolt: Node = null if target_only() else BOLTS.strike(self, caster, entity, "sith", hands, 1, hold, bolt_opts)
		var drain: Node = DRAIN.victim(self, -1 if target_only() else caster, entity, {"whips": whips, "life_s": hold, "hand": str(hands[0]),
			"flush": lead and not target_only(), "thin": thin})
		pulls[entity] = {"drain": drain, "bolt": bolt}
		PARTS.embers(self, kit.point(entity, "chest"), 4 if thin else 8, {"radius": 0.3, "life_s": 0.9})
		if light < 0 and tier >= 2:
			light = kit.lights.hold(_light_point(entity), PALETTE.DARK_CRIMSON, 1.6, 5.0, bool(cast.get("player", false)))

	func _light_point(entity: int) -> Vector3:
		var caster := int(cast.caster)
		if target_only():
			return kit.point(entity, "chest")
		return (kit.point(caster, "chest") + kit.point(entity, "chest")) * 0.5

	func on_hold(entity: int, _seconds: float) -> void:
		if target_only() or from_beam():
			# A lasting visual or beam: the look stays that long, or until the kept effect goes (ADR-0062 V4).
			var s := _seconds if _seconds > 0.0 else 1.0e9
			row_hold_s = maxf(row_hold_s, s)
			for p in pulls.values():
				if p.drain != null and is_instance_valid(p.drain):
					p.drain.life = maxf(p.drain.life, s)
				if p.bolt != null and is_instance_valid(p.bolt):
					p.bolt.life = maxf(p.bolt.life, s)
		# The core's own hold of a victim does not set the length (11 rule 1); it only names a victim late.
		if released and not pulls.has(entity):
			on_victim(entity)

	func update(dt: float) -> void:
		if ending or not released:
			return
		since_release += dt
		if light >= 0 and not pulls.is_empty():
			kit.lights.move(light, _light_point(int(pulls.keys()[0])))
		if since_release >= maxf(arm_hold_s(), row_hold_s) + END_PAD_S or (victims == 0 and since_release > NO_VICTIM_S and not _field()):
			_end()

	func _end() -> void:
		if ending:
			return
		ending = true
		if light >= 0:
			kit.lights.release(light, 0.15)
			light = -1
		if rising != null and is_instance_valid(rising):
			rising.stop()
		finish()

	func on_hold_end(entity: int) -> void:
		if row_hold_s <= 0.0:
			return
		row_hold_s = -1.0
		var p: Variant = pulls.get(entity)
		if p != null:
			if p.drain != null and is_instance_valid(p.drain):
				p.drain.stop()
			if p.bolt != null and is_instance_valid(p.bolt):
				p.bolt.stop()
		_end()

	func on_cancel() -> void:
		if gather != null and is_instance_valid(gather):
			gather.cancel()
		for c in curls:
			if c != null and is_instance_valid(c):
				c.stop()
		for p in pulls.values():
			if p.drain != null and is_instance_valid(p.drain):
				p.drain.stop()
			if p.bolt != null and is_instance_valid(p.bolt):
				p.bolt.stop()
		if area != null and is_instance_valid(area):
			area.stop()
		_end()
