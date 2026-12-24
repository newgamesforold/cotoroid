# SPDX-License-Identifier: GPL-3.0-or-later
#
# Valor family of the effects redesign: Force Valor,
# Knight Valor and Master Valor. Release (the side's gather first): a Force-blue ring rises from the floor to above
# the head in 0.4 s over the caster and each creature the core's effects hold (the party), with thin rings trailing it up the body (and a ribbon winding up from tier 3)
# and, for a light-side cast, gold sparkles lifting off the ring. Idle (it stands in for the `strengthened` status
# look while live, brief 3): a Force-blue silhouette rim with slow upward-flowing light at 25 %, no column, plus a
# thin gold catch on it for a light-side power (`valor_gold`, 1.2a). Knight adds faint motes at the shoulders (gold
# if light side, tier 2+, about 4 live); Master a thin halo ring at chest height turning 0.1 turns/s (tier 3+).
# End: the rim fades in 0.5 s. A higher valor arming over a lower one on the same creature crossfades the rim (0.3 s, brief 9.12).
extends "res://scripts/fx_redesign/fx_family.gd"

const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const GATHER := preload("res://scripts/fx_redesign/fx_gather.gd")
const RINGS := preload("res://scripts/fx_redesign/fx_rings.gd")
const DUST := preload("res://scripts/fx_redesign/fx_dust.gd")
const RIBBON := preload("res://scripts/fx_redesign/fx_ribbon.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const PARTS := preload("res://scripts/fx_redesign/families/_light_parts.gd")

const RISE_S := 0.4
const RISE_HEIGHT := 2.4
const IDLE_RIM := 0.25
const MOTE_EVERY_S := 1.2
const HALO_TURNS_PER_S := 0.1


func id() -> String:
	return "light_valor"


func power_looks() -> Dictionary:
	return {
		"FORCE_POWER_FORCE_MIND": "valor",
		"FORCE_POWER_KNIGHT_MIND": "knight_valor",
		"FORCE_POWER_MIND_MASTERY": "master_valor",
	}


func replaces_status_looks(_look: String) -> PackedStringArray:
	return PackedStringArray(["strengthened"])


func row_looks() -> Dictionary:
	return {
		"VFX_IMP_MIND_FORCE": {"look": "valor", "power": "FORCE_POWER_FORCE_MIND"},
		"VFX_IMP_MIND_KINIGHT": {"look": "knight_valor", "power": "FORCE_POWER_KNIGHT_MIND"},
		"VFX_IMP_MIND_MASTERY": {"look": "master_valor", "power": "FORCE_POWER_MIND_MASTERY"},
	}


func make_cast_look(look: String, _kit: Node) -> Node3D:
	match look:
		"valor":
			return ValorLook.new(1)
		"knight_valor":
			return ValorLook.new(2)
		"master_valor":
			return ValorLook.new(3)
	return null


class ValorLook extends PARTS.HoldLook:
	var rank := 1
	## The valor looks standing on each creature (entity -> [look]); a higher rank arming over a lower one crossfades it
	## (brief 9.12). Presentation state only.
	static var live := {}

	func _init(r := 1) -> void:
		rank = r

	func on_gather(gather_s: float) -> void:
		gather = GATHER.start(self, int(cast.caster), gather_preset(), "both", gather_s, {"motes": 10})

	func released_hook() -> void:
		var c := int(cast.caster)
		PARTS.flash(self, kit.point(c, "chest"), PALETTE.FORCE_RIM, 1.0, 3.5, 0.2, 0.8)

	func arm(entity: int) -> Dictionary:
		var st := {"ring_y": 0.0, "mote_left": 0.3}
		var others: Array = live.get(entity, [])
		var crossing := false
		for o in others.duplicate():
			if not is_instance_valid(o):
				others.erase(o)
			elif o != self and o.rank < rank:
				o.end_s = 0.3
				crossing = true
		others.append(self)
		live[entity] = others
		st["crossing"] = crossing
		var ring: MeshInstance3D = RINGS.ring(self, kit.feet(entity), {"radius_from": 0.55, "radius_to": 0.55, "grow_s": 0.01, "life_s": 0.55,
			"width": 0.07, "color": PALETTE.FORCE_CORE, "alpha": 0.8, "tau": 0.0, "lift": 0.0})
		ring.follow = func() -> Vector3: return kit.feet(entity) + Vector3(0.0, float(states[entity].ring_y) if states.has(entity) else 0.0, 0.0)
		# The surge rising up the body: thin rings trail the floor ring up (one at tier 1, two above), and from tier 3 a
		# ribbon winds up the body behind it. No column (rule 4 of section 10).
		var trail: Array = []
		for k in (1 if MODERN_FX.tier <= MODERN_FX.LOW else 2):
			var tr: MeshInstance3D = RINGS.ring(self, kit.feet(entity), {"radius_from": 0.5 - 0.04 * float(k), "radius_to": 0.5 - 0.04 * float(k),
				"grow_s": 0.01, "life_s": 1.0, "width": 0.04, "color": PALETTE.FORCE_RIM if k == 0 else PALETTE.FORCE_CORE, "alpha": 0.7, "tau": 0.0, "lift": 0.0})
			tr.alpha_scale = 0.0
			trail.append(tr)
		st["trail"] = trail
		if MODERN_FX.tier >= MODERN_FX.FULL:
			var wind: MeshInstance3D = RIBBON.make(self, {"width": 0.06, "color": PALETTE.FORCE_RIM, "alpha": 0.0, "taper": "both", "facing": "side"})
			st["wind"] = wind
		# The body's rim is Force blue with light flowing up it; a light-side cast adds a thin gold catch riding the flow.
		var rim: MeshInstance3D = PARTS.rim(self, entity, {"kind": "capsule", "color_low": PALETTE.FORCE_CORE, "rim_power": 2.2, "flow": 0.5,
			"flow_amount": 0.45, "gain": 1.4})
		rim.level = 0.0
		st["rim"] = rim
		if PARTS.is_light(self):
			var catch_rim: MeshInstance3D = PARTS.rim(self, entity, {"kind": "capsule", "color_low": PALETTE.VALOR_GOLD, "color_high": PALETTE.LIGHT_HEART,
				"rim_power": 3.5, "flow": 0.7, "flow_amount": 0.9, "gain": 1.4})
			catch_rim.level = 0.0
			st["catch"] = catch_rim
		# Gold sparkles lift off the floor ring as it rises (light side only).
		PARTS.sparkle(self, kit.feet(entity), {2: 8, 3: 12, 4: 16}, {"shape": "ring", "radius": 0.5, "emit_s": 0.4, "cone_deg": 20.0,
			"speed": Vector2(1.5, 3.0), "life_s": 0.9})
		if rank >= 3 and MODERN_FX.tier >= MODERN_FX.FULL:
			var halo_col: Color = PALETTE.VALOR_GOLD if PARTS.is_light(self) else PALETTE.FORCE_RIM
			var halo: MeshInstance3D = RINGS.ring(self, kit.point(entity, "chest"), {"radius_from": 0.5, "radius_to": 0.5, "grow_s": 0.3, "life_s": 3600.0,
				"width": 0.02, "color": halo_col, "alpha": 0.5, "tau": 0.0, "breakup": 0.5, "lift": 0.0})
			halo.follow = func() -> Vector3: return kit.point(entity, "chest")
			st["halo"] = halo
		return st

	func step_state(entity: int, st: Dictionary, dt: float) -> void:
		var t := float(st.t)
		st["ring_y"] = RISE_HEIGHT * (1.0 - pow(1.0 - clampf(t / RISE_S, 0.0, 1.0), 2.0))
		var feet: Vector3 = kit.feet(entity)
		var trail: Array = st.get("trail", [])
		for k in trail.size():
			var tr: Variant = trail[k]
			if is_instance_valid(tr) and tr is MeshInstance3D:
				(tr as MeshInstance3D).global_position = feet + Vector3(0.0, maxf(float(st.ring_y) - 0.35 * float(k + 1), 0.0), 0.0)
				tr.alpha_scale = exp(-t / 0.25) * smoothstep(0.0, 0.05, t)
		var wind: Variant = st.get("wind")
		if is_instance_valid(wind) and wind is MeshInstance3D:
			if t > 0.9:
				wind.done()
				st.erase("wind")
			else:
				var h := maxf(float(st.ring_y), 0.05)
				var hx: Dictionary = RIBBON.helix(feet, 0.4, 0.3, h, 1.5, t * 6.0, 28)
				wind.set_points(hx.points, hx.sides)
				wind.set_alpha(0.6 * exp(-t / 0.35) * smoothstep(0.0, 0.05, t))
		var fade := fade_of(st)
		var rim: Variant = st.rim
		if is_instance_valid(rim) and rim is Node:
			rim.level = IDLE_RIM * (smoothstep(0.0, 0.3, t) if bool(st.get("crossing", false)) else smoothstep(0.3, 0.8, t)) * fade
		var catch_rim: Variant = st.get("catch")
		if is_instance_valid(catch_rim) and catch_rim is Node:
			catch_rim.level = IDLE_RIM * 0.35 * smoothstep(0.3, 0.8, t) * fade
		var halo: Variant = st.get("halo")
		if is_instance_valid(halo) and halo is MeshInstance3D:
			(halo as MeshInstance3D).global_basis = Basis(Vector3.UP, t * HALO_TURNS_PER_S * TAU)
			halo.alpha_scale = smoothstep(0.4, 1.0, t) * fade
		if rank >= 2 and MODERN_FX.tier >= MODERN_FX.FAST and float(st.ending) < 0.0 and t > 0.6:
			st["mote_left"] = float(st.mote_left) - dt
			if float(st.mote_left) <= 0.0:
				st["mote_left"] = MOTE_EVERY_S
				_motes(entity)

	func _motes(entity: int) -> void:
		var throat: Vector3 = kit.point(entity, "throat")
		var side := Vector3.RIGHT
		var cam: Camera3D = kit.camera()
		if cam != null:
			side = cam.global_basis.x
			side.y = 0.0
			side = side.normalized() if side.length() > 0.001 else Vector3.RIGHT
		for s in [-1.0, 1.0]:
			DUST.burst(self, throat + side * 0.22 * float(s), 2, {"dir": Vector3.UP, "cone_deg": 30.0, "speed": Vector2(0.1, 0.25), "gravity": 0.0,
				"life_s": 1.3, "size": Vector2(0.015, 0.03), "color": PALETTE.VALOR_GOLD if PARTS.is_light(self) else PALETTE.FORCE_RIM, "blend": "add"})

	func drop_state(entity: int, st: Dictionary) -> void:
		var others: Array = live.get(entity, [])
		others.erase(self)
		if others.is_empty():
			live.erase(entity)
		for key in ["rim", "catch"]:
			var n: Variant = st.get(key)
			if is_instance_valid(n) and n is Node:
				n.retire()
		for tr in st.get("trail", []):
			if is_instance_valid(tr) and tr is MeshInstance3D:
				tr.life = tr.age
		var wind: Variant = st.get("wind")
		if is_instance_valid(wind) and wind is MeshInstance3D:
			wind.done()
		var halo: Variant = st.get("halo")
		if is_instance_valid(halo) and halo is MeshInstance3D:
			halo.life = halo.age

	## Knight and Master Valor make the creature immune to poison (brief 9.12): when the core refuses a poison because of
	## it, a 0.25 s gold flare at the chest. The runner does not route that refusal yet (see the report).
	func on_poison_refused(entity: int) -> void:
		if rank < 2 or not kit.alive(entity):
			return
		PARTS.flash(self, kit.point(entity, "chest"), PALETTE.VALOR_GOLD if PARTS.is_light(self) else PALETTE.FORCE_RIM, 1.0, 2.5, 0.08, 0.25)
