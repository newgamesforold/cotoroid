# SPDX-License-Identifier: GPL-3.0-or-later
#
# Saber throw of the effects redesign (M4): Throw
# Lightsaber and Advanced Throw Lightsaber. Today nothing flies; this draws the blade in flight
# from the cast's own timing. The blade leaves the hand so that it reaches the first target on the
# core's impact tick (CastCompleted), hops to each further creature the cast hits as the core's
# effects land on it, then loops back to the hand. It turns lazily (2.5 times a second) about its centre
# (a disc of motion blur under it, in the blade's colour), carries its light, and a thin Force-blue
# thread joins it to the hand (the Force carries it). At each target a few sparks, the throw's own
# stand-in for the standard saber hit.
#
# Timing (brief 11.9): the throw clip IS the gather (the core's impact tick is where
# the clip ends), and its arm goes out in the last third of it. The blade leaves the hand then (the
# hand's reach from the chest is watched; the fallback is 70 % of the gather), reaches the first
# target on the impact tick, hops to each further creature as its effect lands (a hop runs at
# HOP_SPEED, 0.12-0.35 s), then (brief 12: a lazy loop that cuts through the target and back) carries on
# through the last one without stopping, swings round wide on the far side (LOOP_ON, LOOP_WIDE) and comes
# into the hand exactly `arm_hold_s()` after the impact: the tick the caster's catch
# clip starts (powers/sequence.rs `release_tick`). The flight speeds follow from those times; the
# return takes whatever is left of the hold (at least MIN_BACK_S).
#
# The path follows the core's chain: the cast's LightsaberThrow cue on the caster names
# the primary and the extras the engine kept, in order, and the blade hops to each of them whether or not
# it hurt them (a save, an immunity). A creature the cast hurt that the cue does not name is reached after
# them, as before; no creature is reached twice.
#
# The blade's colour is the thrower's main-hand blade (module.gd `held_blade_colour`: fx_combat_saber.gd
# reads it from the blade's texture), read at the launch; BLADE_COLOUR when it holds none. Tiers: 1 blade and disc; 2 adds the
# light, the thread and the sparks; 4 adds floor sparks when the blade passes under 0.3 m.
#
# The hand is empty while the blade flies: the caster's main-hand weapon is hidden from the launch
# until the blade lands back in the hand (module.gd `set_hand_thrown`), and given back however the
# look ends (landed, cancelled, or dropped by the runner).
extends "res://scripts/fx_redesign/fx_family.gd"

const LOOK := preload("res://scripts/fx_redesign/fx_look.gd")
const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const RIBBON := preload("res://scripts/fx_redesign/fx_ribbon.gd")
const DUST := preload("res://scripts/fx_redesign/fx_dust.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const PARTS := preload("res://scripts/fx_redesign/families/_saber_throw_parts.gd")

const BLADE_COLOUR := Color(0.3, 0.55, 1.0)
const OUT_MIN_S := 0.08          # the shortest outward flight (a release that comes before the arm went out)
const ARM_WATCH_FROM := 0.5      # of the gather: from here a reach of the hand ARM_OUT_M past its rest launches
const ARM_REST_FROM := 0.25      # of the gather: the rest reach is the smallest reach seen from here
const ARM_OUT_M := 0.07
const ARM_FALLBACK := 0.7        # of the gather: the launch when the hand's reach never says
const HOP_SPEED := 12.0          # m/s between targets
const HOP_MIN_S := 0.12
const HOP_MAX_S := 0.35
const DWELL_FRAC := 0.0          # of the arm hold: the blade cuts through, it does not rest (brief 12)
## The return loop (brief 12: a lazy loop that cuts through the target and comes back): it carries on
## past the last target LOOP_ON m along its flight, swings LOOP_WIDE m out to the other side from the
## outward bulge, and comes round into the hand.
const LOOP_ON := 2.2
const LOOP_WIDE := 1.6
const MIN_BACK_S := 0.3
const BULGE := 0.5
const FLOOR_M := 0.3


func id() -> String:
	return "saber_throw"


func power_looks() -> Dictionary:
	return {
		"FORCE_POWER_LIGHT_SABER_THROW": "throw",
		"FORCE_POWER_LIGHT_SABER_THROW_ADVANCED": "throw_advanced",
	}


func make_cast_look(_look: String, _kit: Node) -> Node3D:
	return ThrowLook.new()


class ThrowLook extends "res://scripts/fx_redesign/fx_look.gd":
	var blade: Node3D
	var thread: MeshInstance3D
	var light := -1
	var colour := BLADE_COLOUR
	var queue: Array = []    # entities still to reach
	var seg := {}            # {from: Vector3, to: Callable, dur, t, bulge: Vector3, kind}
	var pos := Vector3.ZERO
	var launched := false
	var linger := -1.0
	var returning := false
	var over := false
	## The look's own game clock (s since the cast started; frozen while held) and the moments the blade's
	## flight is checked against: the launch, the impact (first arrival), the landing in the hand and the
	## time it was due (`land_due`, the impact plus the arm hold).
	var clock := 0.0
	var launch_t := -1.0
	var impact_t := -1.0
	var land_t := -1.0
	var land_due := -1.0
	var out_speed := 0.0     # m/s of the outward flight
	var back_speed := 0.0    # m/s of the return
	var _gather := 0.5
	var _rest := INF
	var _floor_t := 0.0
	var _arrivals := 0
	var heading := Vector3.ZERO   # the blade's flight into its last target (the loop carries on along it)
	var hand_empty := false       # the caster's main-hand weapon is hidden while the blade is out
	var seen := {}                # entities queued or reached (none twice)
	var chain: Array = []         # the extras of the core's chain cue, in order
	var reached: Array = []       # the creatures the blade reached, in order

	func on_gather(gather_s: float) -> void:
		_gather = maxf(gather_s, 0.1)

	func _first_point() -> Vector3:
		var t := int(cast.target)
		if t >= 0:
			return kit.point(t, "chest")
		if cast.location is Vector3:
			return (cast.location as Vector3) + Vector3(0.0, 1.0, 0.0)
		var c := int(cast.caster)
		return kit.point(c, "chest") + kit.facing(c, c) * 4.0

	func _hand() -> Vector3:
		return kit.point(int(cast.caster), "rhand")

	func _side() -> Vector3:
		var d := _first_point() - _hand()
		d.y = 0.0
		var s := d.cross(Vector3.UP)
		return s.normalized() if s.length() > 0.001 else Vector3.RIGHT

	## The throw clip's arm goes out: the hand's reach from the chest grows ARM_OUT_M past the smallest seen
	## since ARM_REST_FROM of the gather, or ARM_FALLBACK of the gather has passed.
	func _watch_arm() -> void:
		var caster := int(cast.caster)
		var reach := _hand().distance_to(kit.point(caster, "chest"))
		if clock >= ARM_REST_FROM * _gather:
			_rest = minf(_rest, reach)
		if (clock >= ARM_WATCH_FROM * _gather and reach > _rest + ARM_OUT_M) or clock >= ARM_FALLBACK * _gather:
			_launch(maxf(_gather - clock, OUT_MIN_S))

	func _launch(flight: float) -> void:
		if launched or finished:
			return
		launched = true
		launch_t = clock
		colour = _held_colour()
		_take_hand(true)
		blade = PARTS.blade(self, colour)
		pos = _hand()
		var t := int(cast.target)
		var end: Callable = _first_point
		if t >= 0:
			end = func() -> Vector3: return kit.point(t, "chest")
		seg = {"from": pos, "to": end, "dur": flight, "t": 0.0, "bulge": _side() * BULGE, "kind": "out", "entity": t}
		out_speed = pos.distance_to(end.call()) / maxf(flight, 0.001)
		if MODERN_FX.tier >= MODERN_FX.FAST:
			thread = RIBBON.make(self, {"width": 0.012, "color": PALETTE.FORCE_CORE, "alpha": 0.25, "taper": "both"})
			light = kit.lights.hold(pos, colour.lerp(Color.WHITE, 0.2), 1.2, 3.0, bool(cast.get("player", false)))
		_apply()

	func on_release() -> void:
		super.on_release()
		impact_t = clock
		land_due = clock + arm_hold_s(MIN_BACK_S)
		if not launched:
			_launch(OUT_MIN_S)
		# The core's impact tick is now, so the blade is there.
		if str(seg.get("kind", "")) == "out":
			seg["t"] = float(seg.dur)

	func on_victim(entity: int) -> void:
		if entity == int(cast.caster) or seen.has(entity):
			return
		if entity == int(cast.target):
			return   # the first target is the outbound leg's own
		seen[entity] = true
		queue.append(entity)
		linger = -1.0

	## The core's chain cue (on the caster: `values` are the three targets' core slots, then the advanced
	## flag): its extras go to the front of the queue in its order, ahead of creatures only hurt.
	func on_effect(entity: int, kind: String, values: Array) -> void:
		if kind != "LightsaberThrow" or entity != int(cast.caster) or values.size() < 3:
			return
		var extras: Array = []
		for n in range(1, 3):
			var e: int = kit.slot_entity(int(values[n])) if int(values[n]) >= 0 else -1
			if e >= 0 and e != int(cast.caster) and e != int(cast.target) and not extras.has(e):
				extras.append(e)
		if extras.is_empty():
			return
		chain = extras
		var rest: Array = queue.filter(func(q: int) -> bool: return not extras.has(q))
		var ahead: Array = extras.filter(func(q: int) -> bool: return not seen.has(q) or queue.has(q))
		for e in ahead:
			seen[e] = true
		queue = ahead + rest
		linger = -1.0

	## The thrower's main-hand blade colour, else BLADE_COLOUR.
	func _held_colour() -> Color:
		var module: Object = kit.module if kit != null else null
		if module != null and is_instance_valid(module) and module.has_method("held_blade_colour"):
			var c: Variant = module.held_blade_colour(int(cast.caster))
			if c is Color:
				return c
		return BLADE_COLOUR

	func on_cancel() -> void:
		_end()

	func _arrive() -> void:
		_arrivals += 1
		var at := pos
		DUST.burst(self, at, kit.particles(self, {2: 6, 3: 10, 4: 16}), {"dir": Vector3.UP, "cone_deg": 160.0, "speed": Vector2(1.5, 3.5),
			"gravity": -6.0, "life_s": 0.3, "size": Vector2(0.012, 0.03), "color": colour, "blend": "add"})

	func _start_return(heading := Vector3.ZERO) -> void:
		returning = true
		# It is in the hand at `land_due`, the moment the catch clip starts.
		var dur := maxf(land_due - clock, MIN_BACK_S)
		var flat := heading
		flat.y = 0.0
		if flat.length() < 0.001:
			flat = pos - _hand()
			flat.y = 0.0
		flat = flat.normalized() if flat.length() > 0.001 else Vector3.FORWARD
		# A loop: on through the target along the flight, round wide on the far side, into the hand (a cubic
		# Bezier whose first leg keeps the flight's heading, so the blade cuts through without a stop).
		var p1 := pos + flat * LOOP_ON + Vector3(0.0, 0.15, 0.0)
		var p2 := _hand() - _side() * LOOP_WIDE + flat * (LOOP_ON * 0.5) + Vector3(0.0, 0.3, 0.0)
		seg = {"from": pos, "to": func() -> Vector3: return _hand(), "dur": dur, "t": 0.0, "bulge": Vector3.ZERO, "kind": "back",
			"p1": p1, "p2": p2}
		back_speed = _loop_length(seg) / dur

	func _loop_length(s: Dictionary) -> float:
		var l := 0.0
		var prev: Vector3 = s.from
		for i in range(1, 17):
			var q := _bezier(s, float(i) / 16.0)
			l += prev.distance_to(q)
			prev = q
		return l

	func _bezier(s: Dictionary, u: float) -> Vector3:
		var p0: Vector3 = s.from
		var p3: Vector3 = (s.to as Callable).call()
		var v := 1.0 - u
		return p0 * (v * v * v) + (s.p1 as Vector3) * (3.0 * v * v * u) + (s.p2 as Vector3) * (3.0 * v * u * u) + p3 * (u * u * u)

	func _point_on(s: Dictionary) -> Vector3:
		var u := clampf(float(s.t) / maxf(float(s.dur), 0.001), 0.0, 1.0)
		if s.has("p1"):
			# Unhurried: it leaves the target at the flight's pace and slows into the hand.
			return _bezier(s, u * (1.6 - 0.6 * u))
		var to: Vector3 = (s.to as Callable).call()
		var ease_u := 1.0 - pow(1.0 - u, 2.0) if str(s.kind) != "back" else u * u * (3.0 - 2.0 * u)
		return (s.from as Vector3).lerp(to, ease_u) + (s.bulge as Vector3) * sin(PI * u)

	func _apply() -> void:
		if blade == null or not is_instance_valid(blade):
			return
		pos = _point_on(seg) if not seg.is_empty() else pos
		var a := 1.0
		if over:
			a = 0.0
		blade.place(pos, a)
		if thread != null and is_instance_valid(thread):
			var hand := _hand()
			thread.set_points(RIBBON.sag(hand, pos, 0.05, 12))
		if light >= 0:
			kit.lights.move(light, pos)

	func update(dt: float) -> void:
		clock += dt
		if not launched and not over and not released:
			_watch_arm()
		if not launched or over:
			return
		if not seg.is_empty():
			seg["t"] = float(seg.t) + dt
			if float(seg.t) >= float(seg.dur):
				var kind := str(seg.kind)
				seg["t"] = float(seg.dur)
				pos = _point_on(seg)
				if kind == "out" or kind == "hop":
					var came: Vector3 = pos - (seg.from as Vector3)
					if int(seg.get("entity", -1)) >= 0:
						reached.append(int(seg.entity))
					_arrive()
					seg = {}
					linger = 0.0
					heading = came
				elif kind == "back":
					land_t = clock
					_end()
					return
		if seg.is_empty():
			if not queue.is_empty() and released:
				var e: int = queue.pop_front()
				if kit.alive(e):
					var hop := clampf(pos.distance_to(kit.point(e, "chest")) / HOP_SPEED, HOP_MIN_S, HOP_MAX_S)
					seg = {"from": pos, "to": func() -> Vector3: return kit.point(e, "chest"), "dur": hop, "t": 0.0,
						"bulge": _side() * BULGE * 0.5, "kind": "hop", "entity": e}
					linger = -1.0
			elif released and not returning:
				linger += dt
				if linger >= DWELL_FRAC * arm_hold_s(MIN_BACK_S):
					_start_return(heading)
		_apply()
		_floor_sparks(dt)

	# Tier 4: sparks when the blade's arc passes under 0.3 m.
	func _floor_sparks(dt: float) -> void:
		if MODERN_FX.tier < MODERN_FX.ULTRA:
			return
		_floor_t -= dt
		var floor_y: float = kit.feet(int(cast.caster)).y
		if _floor_t <= 0.0 and pos.y - floor_y < FLOOR_M:
			_floor_t = 0.12
			DUST.burst(self, Vector3(pos.x, floor_y + 0.02, pos.z), kit.particles(self, {4: 4}), {"dir": Vector3.UP, "cone_deg": 70.0,
				"speed": Vector2(1.0, 2.5), "gravity": -7.0, "life_s": 0.25, "size": Vector2(0.01, 0.025), "color": colour, "blend": "add"})

	## Hides (`empty`) or gives back the caster's main-hand weapon; once each way.
	func _take_hand(empty: bool) -> void:
		if hand_empty == empty:
			return
		var module: Object = kit.module if kit != null else null
		if module != null and is_instance_valid(module) and module.has_method("set_hand_thrown"):
			module.set_hand_thrown(int(cast.caster), empty)
		hand_empty = empty

	func _exit_tree() -> void:
		_take_hand(false)

	func kill() -> void:
		_take_hand(false)
		super.kill()

	func _end() -> void:
		if over:
			return
		over = true
		_take_hand(false)
		if blade != null and is_instance_valid(blade):
			blade.stop()
		if thread != null and is_instance_valid(thread):
			thread.done()
		if light >= 0:
			kit.lights.release(light, 0.1)
			light = -1
		finish()
