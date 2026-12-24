# SPDX-License-Identifier: GPL-3.0-or-later
#
# Lightning family of the effects redesign (M8): Shock,
# Force Lightning and Force Storm. The layered lightning (board-approved) in the films' blue-white
# (1.2a: `sith_lightning_core` blue-white, the bloom Force blue), from the
# fingers of both hands (one hand for Shock): several channels per hand that splay 25 degrees and
# converge on the target's body at several points, with arcs crawling over the target. The caster's
# hands glow while it lasts; sparks dance between the fingers during the gather; one pooled light
# flickers (energy 1.5-3.5, range 6 m) from the caster's hands to the victim. Storm: one bundle per
# victim from the caster's hands and a blue floor ring at the release. The dark side (from the data,
# `side() == "dark"`) adds ink wisps at the caster's hands, edged blue with a crimson band, and crimson
# embers that drop where the bolts strike; a universal look is the blue bolts alone.
#
# The look replaces the script beams of the cast (`replaces_beams`), so the class-built beam of
# visual_fx does not draw the old blue bolt beside it. The beam's length is not an event the
# runner forwards, so the strike lasts as long as the instant beam it replaces (1 s, longer for
# Storm) and as long as a lasting effect the cast puts on the victim, up to 3 s.
# Droid and trap lightning (`elec`) is not this family: it stays blue-white from a device.
extends "res://scripts/fx_redesign/fx_family.gd"

const LOOK := preload("res://scripts/fx_redesign/fx_look.gd")
const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const RINGS := preload("res://scripts/fx_redesign/fx_rings.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const INK := preload("res://scripts/fx_redesign/fx_ink.gd")
const DUST := preload("res://scripts/fx_redesign/fx_dust.gd")
const DARK := preload("res://scripts/fx_redesign/families/_dark_parts.gd")
const GROUND := preload("res://scripts/fx_redesign/fx_ground_area.gd")
const PARTS := preload("res://scripts/fx_redesign/families/_lightning_parts.gd")

const STORM_RADIUS := 10.0
## Half-angle of Force Lightning's floor cone: the area gives its reach only, so the width is ours (9.9).
const CONE_HALF_DEG := 30.0
const CONE_FALLBACK_M := 10.0
const STORM_VICTIMS := 5
## Channels per hand by tier. Force Lightning was a little too dense, so about 60 % of the
## earlier 1 / 2 / 3 / 6 bolts (1 / 1 / 2 / 4) and of the forks (FORKS); Shock is one lighter bolt at every tier.
const PER_HAND := {"shock": {1: 1, 2: 1, 3: 1, 4: 1}, "lightning": {1: 1, 2: 1, 3: 2, 4: 4}, "storm": {1: 1, 2: 1, 3: 1, 4: 2}}
## Fork slots per bolt of the lead strike by tier (-1: the bolt's own by-tier default, 6 / 6 / 10 / 14); Lightning keeps
## about 60 % of those, Shock a single bolt with two small forks from tier 2. OTHER_FORKS: the strikes after the lead.
const FORKS := {"shock": {1: 0, 2: 2, 3: 2, 4: 2}, "lightning": {1: 3, 2: 4, 3: 6, 4: 8}, "storm": {1: -1, 2: -1, 3: -1, 4: -1}}
const OTHER_FORKS := {"shock": 0, "lightning": 1, "storm": 2}
const SHOCK_WIDTH := 0.1
## Target only (ADR-0062 V4): bolts crawling over a victim by tier, how long an unheld shell lasts, and a lasting one.
const SHELL_BOLTS := {"shock": {1: 2, 2: 2, 3: 3, 4: 4}, "lightning": {1: 3, 2: 4, 3: 6, 4: 8}}
const INSTANT_S := 1.5
const LASTING_S := 1.0e6
## A strike lasts as long as the arm is up (11 rule 1: look.arm_hold_s()), then fades in 0.15 s (the strike part's afterglow).


func id() -> String:
	return "lightning"


func power_looks() -> Dictionary:
	return {
		"FORCE_POWER_SHOCK": "shock",
		"FORCE_POWER_LIGHTNING": "lightning",
		"FORCE_POWER_FORCE_STORM": "storm",
	}


## (ADR-0062 V4) The shell of lightning a cutscene plays on a victim, and the beams between two creatures.
func row_looks() -> Dictionary:
	return {
		"VFX_PRO_LIGHTNING_L": {"look": "lightning", "power": "FORCE_POWER_LIGHTNING"},
		"VFX_PRO_LIGHTNING_S": {"look": "shock", "power": "FORCE_POWER_SHOCK"},
		"VFX_BEAM_LIGHTNING_DARK_L": {"look": "lightning", "power": "FORCE_POWER_LIGHTNING"},
		"VFX_BEAM_LIGHTNING_DARK_S": {"look": "shock", "power": "FORCE_POWER_SHOCK"},
		"VFX_BEAM_SHOCK": {"look": "shock", "power": "FORCE_POWER_SHOCK"},
		"VFX_BEAM_FORCE_STORM_ARC": {"look": "storm", "power": "FORCE_POWER_FORCE_STORM"},
	}


func claim_radius(look: String) -> float:
	return STORM_RADIUS if look == "storm" else 0.0


func replaces_beams(_look: String) -> bool:
	return true


func make_cast_look(_look: String, _kit: Node) -> Node3D:
	return LightningLook.new()


class LightningLook extends "res://scripts/fx_redesign/fx_look.gd":
	var sparks: Node3D
	var strikes := {}        # entity -> Strike
	var pending: Array = []  # victims that landed before the release
	var light := -1
	var hands: Array = ["rhand", "lhand"]
	var boost := 1.0
	var _rng := RandomNumberGenerator.new()
	var _flicker := 0.0
	var _ended := false
	var hand_ink: Array = []   # dark side: the ink drawn into the hands (gather) and shed from them (strike)
	var shells := {}           # target only: entity -> Crawl (lightning crawling over a victim)

	func on_gather(gather_s: float) -> void:
		_rng.seed = hash(Vector2i(int(cast.caster), int(cast.spell)))
		if look_id == "shock":
			hands = ["lhand"]
		sparks = PARTS.sparks(self, int(cast.caster), hands, gather_s)
		for h in hands:
			var c: Node = DARK.hand_curl(self, int(cast.caster), str(h), gather_s, 4)
			if c != null:
				hand_ink.append(c)

	func _per_hand() -> int:
		var by_tier: Dictionary = PER_HAND.get(look_id, PER_HAND.lightning)
		return int(by_tier.get(clampi(MODERN_FX.tier, 1, 4), 1))

	func on_release() -> void:
		super.on_release()
		if sparks != null and is_instance_valid(sparks):
			sparks.stop()
		if target_only():
			_release_shell()
			return
		var caster := int(cast.caster)
		if from_beam():
			pass   # a beam arc: the bolts alone, no floor ring or cone round the caster
		elif look_id == "storm":
			# The flash ring sits under the aimed enemy with the core's radius (9.0, 9.9); the caster only when the
			# core gives no answer.
			var centre := caster
			if not area_on_caster(true) and int(cast.target) >= 0:
				centre = int(cast.target)
			var radius := area_radius(3.0)
			# Rule 11.0.2: the floor the storm reaches stays marked for the arm hold.
			GROUND.area(self, kit.feet(centre), radius, {})
			RINGS.ring(self, kit.feet(centre), {"radius_from": 0.3, "radius_to": radius, "grow_s": 0.3, "life_s": 0.7, "width": 0.14 + 0.01 * radius,
				"color": PALETTE.SITH_LIGHTNING_BLOOM, "alpha": 0.8, "tau": 0.18})
		elif look_id == "lightning":
			_cone()
		light = kit.lights.hold(_light_point(), PALETTE.SITH_LIGHTNING_BLOOM.lerp(Color.WHITE, 0.3), 2.5, 6.0, bool(cast.get("player", false)))
		_hand_ink_strike()
		for e in pending:
			_start(int(e))
		pending.clear()
		after(0.35, _check_empty)

	## Force Lightning's reach (9.9): a faint ink haze on the floor ahead of the caster, shaped by the core's
	## reach, fading in 0.4 s. It points at the aimed enemy, or at the first creature hit.
	func _cone() -> void:
		if not DARK.dark(self):
			return
		var toward := int(cast.target)
		if toward < 0 and not pending.is_empty():
			toward = int(pending[0])
		if toward < 0:
			return
		var caster := int(cast.caster)
		var from: Vector3 = kit.feet(caster)
		PARTS.cone(self, from, kit.feet(toward) - from, area_radius(CONE_FALLBACK_M), CONE_HALF_DEG, arm_hold_s() + 0.2)

	## Dark side: ink sheds from each hand while the bolts run, edged Force blue with a crimson band, sinking.
	func _hand_ink_strike() -> void:
		for c in hand_ink:
			if c != null and is_instance_valid(c):
				c.stop()
		hand_ink.clear()
		if not DARK.dark(self):
			return
		var caster := int(cast.caster)
		for h in hands:
			var place := str(h)
			var n: int = int(kit.particles(self, {2: 3, 3: 4, 4: 5}))
			var e: Node = INK.stream(self, n, INK.wisp_opts(DARK.ink_edge({"shape": "sphere", "radius": 0.08, "dir": Vector3.DOWN, "cone_deg": 70.0,
				"speed": Vector2(0.1, 0.5), "gravity": -1.2, "life_s": 0.7, "size": Vector2(0.05, 0.11), "damping": 0.3})))
			if e != null:
				e.follow = func() -> Vector3: return kit.point(caster, place)
				hand_ink.append(e)

	func on_victim(entity: int) -> void:
		if target_only():
			_shell(entity)
			return
		if entity == int(cast.caster):
			return
		if not released:
			if not pending.has(entity):
				pending.append(entity)
			return
		_start(entity)

	func _start(entity: int) -> void:
		if strikes.has(entity) or finished:
			return
		if look_id == "storm" and strikes.size() >= STORM_VICTIMS:
			kit.count("lightning_victims_refused")
			return
		var life := arm_hold_s()
		var tier := clampi(MODERN_FX.tier, 1, 4)
		var lead := strikes.is_empty()
		var forks: int = int((FORKS.get(look_id, FORKS.lightning) as Dictionary).get(tier, -1)) if lead else int(OTHER_FORKS.get(look_id, 2))
		# A saved victim (9.9): one channel instead of three, thinner bolts, the crawl at half density for 0.2 s.
		var thin := resisted(entity)
		var opts := {"forks": forks, "glow": lead}
		if look_id == "shock":
			# One lighter bolt: thinner, a short crawl on the body.
			opts["width"] = SHOCK_WIDTH
			opts["crawl"] = 2
		if thin:
			opts["resisted"] = true
			opts["width"] = 0.09
			opts["crawl_s"] = 0.2
		strikes[entity] = PARTS.strike(self, int(cast.caster), entity, "sith", hands, 1 if thin else _per_hand(), life, opts)
		DARK.embers(self, kit.point(entity, "chest"), 5 if thin else 10, {"radius": 0.3, "life_s": 0.9})
		if look_id == "storm":
			_force_drain(entity)

	## Storm also drains Force points (9.9): a few Force-blue motes are torn off the body and snuffed into
	## ink as they leave (8, 0.5 s), the only cue that this power also hits the Force.
	func _force_drain(entity: int) -> void:
		var chest: Vector3 = kit.point(entity, "chest")
		var n: int = int(kit.particles(self, {2: 4, 3: 8, 4: 8}))
		DUST.burst(self, chest, n, {"shape": "sphere", "radius": 0.25, "dir": Vector3.UP, "cone_deg": 180.0, "speed": Vector2(0.8, 1.6), "gravity": 0.0,
			"damping": 1.2, "life_s": 0.5, "size": Vector2(0.02, 0.04), "color": PALETTE.FORCE_RIM, "blend": "add"})
		if DARK.dark(self):
			after(0.2, func() -> void:
				if kit.alive(entity):
					INK.puffs(self, kit.point(entity, "chest") + Vector3(0.0, 0.25, 0.0), n, DARK.ink_edge({"shape": "sphere", "radius": 0.3, "speed": Vector2(0.0, 0.2),
						"gravity": -0.3, "life_s": 0.3, "size": Vector2(0.04, 0.09)})))

	## A strike lasts the arm hold, not the core's hold of the victim (11 rule 1). A row look (ADR-0062 V4) lasts as
	## long as its visual or beam does: the shell for the hold's length, a kept beam until its effect leaves.
	func on_hold(entity: int, seconds: float) -> void:
		if target_only():
			var c: Variant = shells.get(entity)
			if c != null and is_instance_valid(c):
				c.hold(seconds if seconds > 0.0 else LASTING_S)
		elif from_beam() and seconds < 0.0:
			var s: Variant = strikes.get(entity)
			if s != null and is_instance_valid(s):
				s.extend_to(LASTING_S)

	func on_hold_end(entity: int) -> void:
		var c: Variant = shells.get(entity)
		if c != null and is_instance_valid(c):
			c.stop()
		var s: Variant = strikes.get(entity)
		if from_beam() and s != null and is_instance_valid(s):
			s.stop()

	## Target only (a script visual on a creature, no caster): the lightning crawls over the victim, and nothing is
	## drawn at any hand. It lasts INSTANT_S unless a hold (on_hold) says longer.
	func _shell(entity: int) -> void:
		if shells.has(entity) or finished or entity < 0:
			return
		_rng.seed = hash(Vector2i(entity, int(cast.spell)))
		var n: int = int(((SHELL_BOLTS.get(look_id, SHELL_BOLTS.lightning)) as Dictionary).get(clampi(MODERN_FX.tier, 1, 4), 3))
		shells[entity] = PARTS.crawl(self, entity, "sith", n, INSTANT_S)
		DARK.embers(self, kit.point(entity, "chest"), 8, {"radius": 0.3, "life_s": 0.9})

	func _release_shell() -> void:
		var at: Vector3 = kit.point(int(cast.target), "chest") if int(cast.target) >= 0 else Vector3.INF
		if at != Vector3.INF:
			light = kit.lights.hold(at, PALETTE.SITH_LIGHTNING_BLOOM.lerp(Color.WHITE, 0.3), 2.0, 5.0, bool(cast.get("player", false)))
		after(0.1, _check_empty)

	func on_pulse(_entity: int) -> void:
		_flicker = 1.0

	func on_cancel() -> void:
		if sparks != null and is_instance_valid(sparks):
			sparks.stop()
		_end()

	func _check_empty() -> void:
		if strikes.is_empty() and shells.is_empty():
			_end()

	func _light_point() -> Vector3:
		if target_only():
			return kit.point(int(cast.target), "chest")
		var caster := int(cast.caster)
		var a: Vector3 = (kit.point(caster, "rhand") + kit.point(caster, "lhand")) * 0.5
		var target := -1
		for e in strikes:
			target = int(e)
			break
		if target < 0:
			target = int(cast.target)
		if target >= 0:
			a = a.lerp(kit.point(target, "chest"), 0.35)
		return a - Vector3(0.0, 0.2, 0.0)

	func _end() -> void:
		if _ended:
			return
		_ended = true
		for c in hand_ink:
			if c != null and is_instance_valid(c):
				c.stop()
		if light >= 0:
			kit.lights.release(light, 0.15)
			light = -1
		finish()

	func update(dt: float) -> void:
		if _ended:
			return
		if target_only() and released:
			var live_shells := 0
			for e in shells:
				if is_instance_valid(shells[e]) and not bool((shells[e] as Node).ended):
					live_shells += 1
			if live_shells == 0 and not shells.is_empty():
				_end()
				return
		if light < 0:
			return
		_flicker = maxf(_flicker - dt * 6.0, 0.0)
		var live := 0
		for e in strikes:
			if is_instance_valid(strikes[e]) and float((strikes[e] as Node).age) < float((strikes[e] as Node).life):
				live += 1
		if live == 0 and released and not strikes.is_empty():
			_end()
			return
		kit.lights.move(light, _light_point())
		kit.lights.set_energy(light, (_rng.randf_range(1.5, 3.0) + 0.5 * _flicker) * boost)
