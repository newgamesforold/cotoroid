# SPDX-License-Identifier: GPL-3.0-or-later
#
# Speed family of the effects redesign (universal, blue only, brief
# 1.2a): Burst of Speed, Knight Speed and Master Speed. The only look bound to movement, drawn in the language other
# action games use for speed: streaks flowing back along the body, wind lines, a dust kick and a rush of air at the
# start, a glow at the legs, faint trails while moving, stronger at each tier.
#   Release (the cast's start of the haste): a rush of air (a refraction ring that sweeps out from the hips to 2.4 m
#   at Burst, further at Knight and Master; edge-only below tier 3), wind lines (thin Force-blue streaks that shoot
#   out round the runner and stretch as they go: 6 at Burst, 9, 12) and a dust kick off the floor (a ring of grit
#   thrown outward, tier 2+), a few Force-blue streaks and the pooled flash.
#   While held: the speed shell, Force-blue streaks flowing back along the body's own meshes (`_speed_parts.gd`,
#   fast scrolling streaks along the heading, mostly on the legs; one layer at Burst, two at Knight, three at
#   Master; dim while standing still), faint after-image trails (mesh ribbons sampled from the hands and head and
#   both ankles, plus hips and throat at tier 3+; 0.15 s Burst, 0.2 s Knight, 0.25 s Master) and dust kicked back at
#   each footfall (tier 2+, normal blend, at most 3 bursts live per creature, refusals counted as
#   `light_speed_dust_capped`). Knight and Master add a weapon-arm trail shown only during attack swings (one extra
#   after-image per swing for Knight, two staggered 0.05 s apart for Master; brief 9.6).
#   End: the trails shorten and the shell fades over 0.4 s. A light-side cast adds gold sparkles at the heels and
#   footfalls, rising (brief 1.2a); none for a power of no side. It stands in for the `haste` status look while live.
extends "res://scripts/fx_redesign/fx_family.gd"

const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const DISTORT := preload("res://scripts/fx_redesign/fx_distortion.gd")
const GATHER := preload("res://scripts/fx_redesign/fx_gather.gd")
const DUST := preload("res://scripts/fx_redesign/fx_dust.gd")
const RIBBON := preload("res://scripts/fx_redesign/fx_ribbon.gd")
const GROUND := preload("res://scripts/fx_redesign/fx_ground_area.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const PARTS := preload("res://scripts/fx_redesign/families/_light_parts.gd")
const SPEED := preload("res://scripts/fx_redesign/families/_speed_parts.gd")

const TRAIL_ALPHA := 0.28
const SWING_LOW := 2.5      # a hand moving this fast against the body is a swing (m/s)
const SWING_HIGH := 5.0
const ARM_LAG_S := 0.05     # Master's second after-image trails the first by this
const MOVE_LOW := 0.4
const MOVE_HIGH := 2.0
const MAX_DUST_BURSTS := 3
const STRIDE_M := 0.9
const WIND_LIFE_S := 0.35


func id() -> String:
	return "light_speed"


func power_looks() -> Dictionary:
	return {
		"FORCE_POWER_SPEED_BURST": "burst",
		"FORCE_POWER_KNIGHT_SPEED": "knight",
		"FORCE_POWER_SPEED_MASTERY": "master",
	}


func replaces_status_looks(_look: String) -> PackedStringArray:
	return PackedStringArray(["haste"])


func row_looks() -> Dictionary:
	return {
		"VFX_DUR_SPEED": {"look": "burst", "power": "FORCE_POWER_SPEED_BURST"},
		"VFX_DUR_KNIGHTS_SPEED": {"look": "knight", "power": "FORCE_POWER_KNIGHT_SPEED"},
	}


func make_cast_look(look: String, _kit: Node) -> Node3D:
	match look:
		"burst":
			return SpeedLook.new(0.15, 0)
		"knight":
			return SpeedLook.new(0.2, 1)
		"master":
			return SpeedLook.new(0.25, 2)
	return null


class SpeedLook extends PARTS.HoldLook:
	var trail_s := 0.15
	var end_len := 0.4
	## The tier of the power: 0 Burst, 1 Knight (one extra attack), 2 Master (two, staggered). Drives the weapon-arm
	## after-images, the shell's streak layers, the wind lines and the size of the start.
	var arm_trails := 0
	var winds: Array = []     # {rib, ang, y, spd, t}

	func _init(length_s := 0.15, tier_of_power := 0) -> void:
		trail_s = length_s
		arm_trails = tier_of_power
		end_s = end_len

	func on_gather(gather_s: float) -> void:
		gather = GATHER.start(self, int(cast.caster), gather_preset(), "both", gather_s, {"motes": 8})

	func released_hook() -> void:
		var c := int(cast.caster)
		var feet: Vector3 = kit.feet(c)
		var p := float(arm_trails)
		# The rush of air: a refraction ring sweeping out from the hips.
		var gust: MeshInstance3D = DISTORT.make(self, "torus", {"radius": 1.0, "inner": 0.1, "strength": 0.02 + 0.006 * p, "edge": PALETTE.FORCE_CORE,
			"edge_alpha": 0.4, "body_glow": 0.0, "life": 0.45})
		gust.global_position = feet + Vector3(0.0, 0.9, 0.0)
		PARTS.grow(self, gust, 0.4, 1.7 + 0.5 * p, 0.35, 0.5)
		# Wind lines: streaks that shoot out round the runner and stretch as they go.
		var n := (4 if MODERN_FX.tier <= MODERN_FX.LOW else 6) + 3 * arm_trails
		for k in n:
			var rib: Variant = RIBBON.make(self, {"blend": "add", "width": 0.04, "color": PALETTE.FORCE_RIM, "alpha": 0.0, "taper": "both"})
			winds.append({"rib": rib, "ang": float(k) * TAU / float(n) + randf() * 0.4, "y": randf_range(0.15, 1.5), "spd": randf_range(4.5, 7.0), "t": 0.0})
		# The dust kick: a ring of grit thrown off the floor.
		var d: int = kit.particles(self, {2: 8 + 4 * arm_trails, 3: 14 + 6 * arm_trails, 4: 20 + 8 * arm_trails})
		if d > 0:
			DUST.burst(self, feet + Vector3(0.0, 0.05, 0.0), d, {"shape": "ring", "radius": 0.3, "dir": Vector3.UP, "cone_deg": 100.0, "speed": Vector2(1.2, 2.6),
				"gravity": -2.5, "life_s": 0.6, "size": Vector2(0.08, 0.18), "color": PALETTE.DUST})
		PARTS.sparkle(self, feet + Vector3(0.0, 0.1, 0.0), {2: 6, 3: 10, 4: 14}, {"shape": "ring", "radius": 0.4, "cone_deg": 50.0, "speed": Vector2(0.5, 1.0), "life_s": 0.8})
		PARTS.flash(self, kit.point(c, "chest"), PALETTE.FORCE_RIM, 1.0 + 0.2 * p, 3.0, 0.15, 0.6)
		var r := area_radius(0.0)
		if r > 0.0:
			GROUND.area(self, feet, r)

	func update(dt: float) -> void:
		super.update(dt)
		if winds.is_empty():
			return
		var feet: Vector3 = kit.feet(int(cast.caster))
		var len_m := 0.8 + 0.25 * float(arm_trails)
		for w in winds:
			var rib: Variant = w.rib
			if not is_instance_valid(rib):
				continue
			w["t"] = float(w.t) + dt
			var t := float(w.t)
			if t >= WIND_LIFE_S:
				rib.done()
				w["rib"] = null
				continue
			var outer := 0.35 + float(w.spd) * t
			var inner := maxf(0.35, outer - len_m)
			var dir := Vector3(cos(float(w.ang)), 0.0, sin(float(w.ang)))
			var pts := PackedVector3Array()
			for i in 5:
				var rr := lerpf(inner, outer, float(i) / 4.0)
				pts.append(feet + dir * rr + Vector3(0.0, float(w.y) + 0.12 * (rr - 0.35) * 0.3, 0.0))
			rib.set_points(pts)
			rib.set_alpha(0.6 * (1.0 - t / WIND_LIFE_S))
		winds = winds.filter(func(w: Dictionary) -> bool: return w.rib != null)

	func _sources(_entity: int) -> Array:
		var out: Array = ["rhand", "lhand", "head"]
		if MODERN_FX.tier >= MODERN_FX.FULL:
			out.append("hips")
			out.append("throat")
		return out

	func arm(entity: int) -> Dictionary:
		var st_ref := {"heading": Vector2(1.0, 0.0)}
		var trails: Array = []
		for place in _sources(entity):
			var where := str(place)
			var src := func() -> Vector3:
				if where == "hips":
					return kit.feet(entity) + Vector3(0.0, 0.95, 0.0)
				return kit.point(entity, where)
			var tr: Variant = RIBBON.trail(self, src, trail_s, {"blend": "add", "width": 0.12 if where == "hips" else 0.07,
				"color": PALETTE.FORCE_RIM.lerp(PALETTE.FORCE_DEEP, 0.3), "alpha": 0.0, "taper": "tail"})
			trails.append(tr)
		# Both ankles: the legs carry the speed.
		var legs: Array = []
		for side_k in [-1.0, 1.0]:
			var sgn: float = side_k
			var asrc := func() -> Vector3:
				var hd: Vector2 = st_ref.heading
				return kit.feet(entity) + Vector3(-hd.y, 0.0, hd.x) * 0.12 * sgn + Vector3(0.0, 0.12, 0.0)
			var atr: Variant = RIBBON.trail(self, asrc, trail_s * 1.3, {"blend": "add", "width": 0.08, "color": PALETTE.FORCE_RIM.lerp(PALETTE.FORCE_DEEP, 0.2),
				"alpha": 0.0, "taper": "tail"})
			legs.append(atr)
		# The weapon-arm after-images: visible only while the hand swings (brief 9.6).
		var arm_hist: Array = []
		var arms: Array = []
		for k in arm_trails:
			var lag := ARM_LAG_S * float(k)
			var src := func() -> Vector3:
				if lag <= 0.0 or arm_hist.size() < 2:
					return kit.point(entity, "rhand")
				var want: float = float(arm_hist[arm_hist.size() - 1][0]) - lag
				for j in range(arm_hist.size() - 1, -1, -1):
					if float(arm_hist[j][0]) <= want:
						return arm_hist[j][1]
				return arm_hist[0][1]
			var atr2: Variant = RIBBON.trail(self, src, trail_s * 1.2, {"blend": "add", "width": 0.09, "color": PALETTE.FORCE_RIM.lerp(PALETTE.FORCE_DEEP, 0.3),
				"alpha": 0.0, "taper": "tail"})
			arms.append(atr2)
		# The streaks flowing back along the body: one layer at Burst, two at Knight, three at Master.
		var shell: Variant = SPEED.shell(self, entity, {"layers": 1 + arm_trails, "strength": 0.8 + 0.15 * float(arm_trails), "scroll": 7.0 + 2.0 * float(arm_trails)})
		return {"trails": trails, "legs": legs, "arms": arms, "arm_hist": arm_hist, "hand_prev": kit.point(entity, "rhand"), "fp": kit.feet(entity), "swing": 0.0, "shell": shell,
			"prev": kit.feet(entity), "speed": 0.0, "stride": 0.0, "dust": [], "ref": st_ref}

	func step_state(entity: int, st: Dictionary, dt: float) -> void:
		var feet: Vector3 = kit.feet(entity)
		if dt > 0.0:
			var dv := Vector2(feet.x - st.prev.x, feet.z - st.prev.z)
			st["speed"] = lerpf(float(st.speed), dv.length() / dt, 1.0 - exp(-dt / 0.1))
			# The heading follows the motion (a creature's own heading is not in the kit); it keeps its last value at rest.
			if dv.length() / dt > MOVE_LOW:
				var hd: Vector2 = st.ref.heading
				st.ref["heading"] = hd.lerp(dv.normalized(), 1.0 - exp(-dt / 0.08)).normalized()
		st["prev"] = feet
		var move := smoothstep(MOVE_LOW, MOVE_HIGH, float(st.speed))
		var fade := fade_of(st)
		for tr in st.trails:
			if is_instance_valid(tr):
				tr.set_alpha(TRAIL_ALPHA * move * fade)
				tr.length_s = trail_s * fade
		for lt in st.legs:
			if is_instance_valid(lt):
				lt.set_alpha(TRAIL_ALPHA * 1.2 * move * fade)
				lt.length_s = trail_s * 1.3 * fade
		# The weapon hand against the body: only a fast swing lights the arm after-images (brief 9.6).
		if not st.arms.is_empty():
			var hand: Vector3 = kit.point(entity, "rhand")
			st.arm_hist.append([float(st.t), hand])
			while st.arm_hist.size() > 2 and float(st.t) - float(st.arm_hist[1][0]) >= ARM_LAG_S * 2.0 + 0.05:
				st.arm_hist.pop_front()
			if dt > 0.0:
				var rel: Vector3 = (hand - st.hand_prev) - (feet - st.fp)
				st["swing"] = lerpf(float(st.swing), smoothstep(SWING_LOW, SWING_HIGH, rel.length() / dt), 1.0 - exp(-dt / 0.05))
			st["hand_prev"] = hand
			st["fp"] = feet
			for atr in st.arms:
				if is_instance_valid(atr):
					atr.set_alpha(TRAIL_ALPHA * float(st.swing) * fade)
					atr.length_s = trail_s * 1.2 * fade
		var shell: Variant = st.shell
		if is_instance_valid(shell):
			shell.drive(st.ref.heading, move, fade)
		if MODERN_FX.tier >= MODERN_FX.FAST and move > 0.5 and float(st.ending) < 0.0:
			st["stride"] = float(st.stride) + float(st.speed) * dt
			if float(st.stride) >= STRIDE_M:
				st["stride"] = 0.0
				_puff(st, feet)

	func _puff(st: Dictionary, feet: Vector3) -> void:
		var live: Array = []
		for p in st.dust:
			if is_instance_valid(p):
				live.append(p)
		st["dust"] = live
		if live.size() >= MAX_DUST_BURSTS:
			kit.count("light_speed_dust_capped")
			return
		var n := 2 if MODERN_FX.tier <= MODERN_FX.FAST else (3 if MODERN_FX.tier == MODERN_FX.FULL else 4)
		var hd: Vector2 = st.ref.heading
		# Kicked back and up, away from the way the runner goes.
		var b: Variant = DUST.burst(self, feet + Vector3(0.0, 0.05, 0.0), n, {"dir": Vector3(-hd.x, 0.7, -hd.y).normalized(), "cone_deg": 60.0, "speed": Vector2(0.6, 1.5),
			"gravity": -1.5, "life_s": 0.45, "size": Vector2(0.06, 0.12), "color": PALETTE.DUST})
		if b != null:
			live.append(b)
		PARTS.sparkle(self, feet + Vector3(0.0, 0.1, 0.0), {2: 2, 3: 3, 4: 4}, {"shape": "sphere", "radius": 0.2, "cone_deg": 60.0, "speed": Vector2(0.3, 0.7), "life_s": 0.7})

	func drop_state(_entity: int, st: Dictionary) -> void:
		for tr in st.trails:
			if is_instance_valid(tr):
				tr.stop()
		for lt in st.legs:
			if is_instance_valid(lt):
				lt.stop()
		for atr in st.arms:
			if is_instance_valid(atr):
				atr.stop()
		var shell: Variant = st.shell
		if is_instance_valid(shell):
			shell.end()
