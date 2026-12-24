# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the lightning, hold, droid and saber-throw families of the effects redesign
# (scripts/fx_redesign/families/lightning.gd, holds.gd, droid.gd, saber_throw.gd), on a stub world
# and module with synthetic spell names. Feeds the power-look runner CastStarted / CastCompleted /
# EffectApplied / Damaged events and checks: the registry keys; tier 0 draws nothing; a
# Lightning cast has sparks while it gathers and a two-hand multi-channel strike after (channels
# per hand by tier, designed bolts, one light), claims its beams; Shock uses one hand; Storm gives
# every victim a bundle; the per-cast bolt cap refuses and counts; holds clamp their victims (the
# field after the front's travel time); droid powers burst ion on theirs (Destroy after the
# front); the saber throw reaches each creature it hits and comes back, follows the core's chain cue in
# its order (an extra it did not hurt too), takes the thrower's blade colour, the caster's main hand empty
# from the launch to the landing (and given back when the look is dropped); a held clock freezes the
# looks; tier 1 makes no GPU particles and reads no screen texture; every look ends.
# Prints FX_LIGHTNING_FAMILY_OK.
extends Node

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const REGISTRY := preload("res://scripts/fx_redesign/fx_registry.gd")
const POWER_FX := preload("res://scripts/fx_redesign/power_fx.gd")
const FOLLOWERS := preload("res://smoke/fx_followers.gd")
const VISUAL_FX := preload("res://scripts/visual_fx.gd")
const BOLT := preload("res://scripts/fx_lightning_bolt.gd")
const FX := preload("res://scripts/fx_lightning.gd")
const UTIL := preload("res://scripts/fx_redesign/families/_lightning_util.gd")
const INK_SHADER := preload("res://scripts/fx_redesign/shaders/fx_ink.gdshader")
const SCREEN_SHADER := preload("res://scripts/fx_redesign/shaders/fx_distortion.gdshader")

const DT := 1.0 / 60.0
const NAMES := {1: "FORCE_POWER_SHOCK", 2: "FORCE_POWER_LIGHTNING", 3: "FORCE_POWER_FORCE_STORM", 4: "FORCE_POWER_STUN",
	5: "FORCE_POWER_STASIS", 6: "FORCE_POWER_MASS_STASIS", 7: "FORCE_POWER_DROID_STUN", 8: "FORCE_POWER_DROID_DISABLE",
	9: "FORCE_POWER_DROID_DESTROY", 10: "FORCE_POWER_LIGHT_SABER_THROW", 11: "FORCE_POWER_LIGHT_SABER_THROW_ADVANCED"}
const EXPECT := {1: "shock", 2: "lightning", 3: "storm", 4: "stun", 5: "stasis", 6: "stasis_field", 7: "droid_stun", 8: "droid_disable",
	9: "droid_destroy", 10: "throw", 11: "throw_advanced"}

var _failures := 0
var _orphans := {}   # followers already reported
var _tick := 100
var _action := 0


class StubWorld extends Node:
	var positions := {1: Vector3(0, 0, 0), 2: Vector3(5, 0, 0), 3: Vector3(-4, 0, 3), 4: Vector3(3, 0, 4)}
	var held := false

	func entity_index_for_id(index: int, generation: int) -> int:
		return index if generation == 0 and positions.has(index) else -1

	func entity_index_for_slot(slot: int) -> int:
		return slot if positions.has(slot) else -1

	func entity_alive(i: int) -> bool:
		return positions.has(i)

	func interpolated_position(i: int) -> Vector3:
		return positions.get(i, Vector3.ZERO)

	func audio_clock_held() -> bool:
		return held

	func core_point_m(x: int, y: int, z: int) -> Vector3:
		return Vector3(x, z, -y) / 1000.0

	func spell_constant_name(spell: int) -> String:
		return str(NAMES.get(spell, ""))

	func visual_effect_name(_effect: int) -> String:
		return ""

	func visual_effect_model(_effect: int) -> String:
		return "stub_model"

	func kept_visuals() -> Array:
		return []


class StubModule extends Node3D:
	var holders := {}
	var thrown := {}   # entity -> how many throws hold its main-hand weapon

	func set_hand_thrown(i: int, out: bool) -> void:
		thrown[i] = int(thrown.get(i, 0)) + (1 if out else -1)

	func held_blade_colour(i: int) -> Variant:
		return Color(1.0, 0.1, 0.1) if i == 1 else null

	func get_entity_node(i: int) -> Node3D:
		return holders.get(i)

	func instance_model(_resref: String) -> Node3D:
		var root := Node3D.new()
		var mesh := MeshInstance3D.new()
		mesh.mesh = BoxMesh.new()
		root.add_child(mesh)
		return root


var world: StubWorld
var module: StubModule
var power: Node
var vfx: Node


func _ready() -> void:
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("fx_lightning_family FAIL: %s" % what)


func _id(i: int) -> Variant:
	return {"index": i, "generation": 0} if i >= 0 else null


func _cast(spell: int, caster: int, target: int, gather_ticks := 15) -> int:
	_action += 1
	vfx.ingest([{"CastStarted": {"tick": _tick, "action": _action, "caster": _id(caster), "spell": spell, "target": _id(target),
		"location": null, "cost": 5, "impact_tick": _tick + gather_ticks, "end_tick": _tick + gather_ticks + 30}}])
	return _action


func _complete(action: int, spell: int, caster: int, target: int) -> void:
	vfx.ingest([{"CastCompleted": {"tick": _tick, "action": action, "caster": _id(caster), "spell": spell, "target": _id(target),
		"location": null, "spent": 5, "force_points": 10, "impact_ran": true}}])


func _effect(spell: int, creator: int, target: int, duration := "Instant") -> void:
	vfx.ingest([{"EffectApplied": {"tick": _tick, "target": _id(target), "effect": 900 + target, "kind": "Damage", "values": [], "creator": _id(creator),
		"spell": spell, "duration": duration, "expires": null}}])


func _damaged(src: int, target: int) -> void:
	vfx.ingest([{"Damaged": {"tick": _tick, "target": _id(target), "source": _id(src), "cause": "Effect", "amount": 3, "damage_type": 8, "applied": 3, "prevented": 0, "hit_points": 10}}])


func _frames(n: int, held := false) -> void:
	for f in n:
		if not held:
			_tick += 1
		vfx.step(0.0 if held else DT, held)
		power.step(0.0 if held else DT, held)
		for line in FOLLOWERS.orphans(power):
			if not _orphans.has(line):
				_orphans[line] = true
				_check(false, line)


func _settle(limit := 900) -> int:
	for f in limit:
		if power.live_looks() == 0:
			return f
		_frames(1)
	return limit


func _look(id: String) -> Node:
	for n in power.get_children():
		if n.get("look_id") == id:
			return n
	return null


func _channels() -> Array:
	return power.find_children("Channel*", "MeshInstance3D", true, false).filter(func(n: Node) -> bool: return not n.is_queued_for_deletion())


func _stat(key: String) -> int:
	return int(power.stats().get(key, 0))


func _run() -> void:
	world = StubWorld.new()
	add_child(world)
	module = StubModule.new()
	add_child(module)
	for i in world.positions:
		var holder := Node3D.new()
		module.add_child(holder)
		holder.position = world.positions[i]
		module.holders[i] = holder
	var cam := Camera3D.new()
	add_child(cam)
	cam.position = Vector3(0, 2, 8)
	cam.current = true
	vfx = VISUAL_FX.new()
	add_child(vfx)
	vfx.set_process(false)
	vfx.setup(world, module)
	power = POWER_FX.new()
	add_child(power)
	power.set_process(false)
	power.setup(world, module)
	vfx.designed = power
	power.player = 1

	# Keys.
	REGISTRY.reload()
	_check(int(REGISTRY.stats().conflicts) == 0 and int(REGISTRY.stats().bad_files) == 0, "registry scan %s" % REGISTRY.stats())
	for s in NAMES:
		_check(str(REGISTRY.power_look_of(NAMES[s]).get("look", "")) == EXPECT[s], "%s is designed as %s" % [NAMES[s], EXPECT[s]])
	_check(REGISTRY.power_look_of("FORCE_POWER_FORCE_PUSH").get("family") != REGISTRY.power_look_of("FORCE_POWER_STUN").get("family"), "families are separate")

	# Tier 0 (the original's look): nothing designed.
	MODERN_FX.tier = MODERN_FX.OFF
	MODERN_FX.version += 1
	var a := _cast(2, 1, 2)
	_frames(15)
	_complete(a, 2, 1, 2)
	_effect(2, 1, 2)
	_check(_stat("casts") == 0 and power.live_looks() == 0 and _channels().is_empty(), "tier 0: nothing is drawn")
	_check(not power.claims_beam(1, 1, 2, 2, 1), "tier 0: beams are not claimed")
	vfx.reset()

	# Force Lightning, tier 3: sparks, then a two-hand strike; one light; claims the beam.
	MODERN_FX.tier = 3
	MODERN_FX.version += 1
	a = _cast(2, 1, 2, 20)
	_frames(8)
	var gather_channels := _channels().size()
	_check(_stat("casts") == 1 and gather_channels == 2, "lightning gathers with one spark bolt per hand (%d)" % gather_channels)
	_frames(12, true)
	var look := _look("lightning")
	var age0: float = look.age
	_frames(30, true)
	_check(is_equal_approx(look.age, age0), "a held clock freezes the look")
	_complete(a, 2, 1, 2)
	_effect(2, 1, 2)
	_frames(8)
	var ch := _channels()
	_check(ch.size() == 4, "tier 3: two channels per hand, about 60 percent of the earlier three (%d)" % ch.size())
	var designed_all := true
	for c in ch:
		designed_all = designed_all and bool(c.get("designed")) and c.get("beam_mode") == true
	_check(designed_all, "channels are designed beam-mode bolts")
	var crawlers := ch.filter(func(c: Node) -> bool: return int(c.get("crawl_count")) > 0).size()
	_check(crawlers == 1, "one channel crawls over the target (%d)" % crawlers)
	_check(power.claims_beam(1, 1, 2, 2, 1) and not power.claims_beam(1, 1, 2), "the lightning look takes its own script beam (ADR-0062), not one with no power")
	_check(int(power.lights.stats().lit) >= 1, "the cast has its light (%s)" % power.lights.stats())
	var via_ok := ch.filter(func(c: Node) -> bool: return (c.get("via") as Vector3).is_finite()).size()
	_check(via_ok >= 2, "channels splay through a control point (%d)" % via_ok)
	var strikes := power.find_children("*", "Node3D", true, false).filter(func(n: Node) -> bool: return n.has_method("extend_to"))
	_check(strikes.size() == 1 and absf(float(strikes[0].life) - look.arm_hold_s()) < 0.034, "the strike lasts the arm hold (%s of %.3f)" % [strikes[0].life if not strikes.is_empty() else -1.0, look.arm_hold_s()])
	_check(BOLT.over_cap() == 0, "no designed bolt is hidden by the cap")
	_check(_settle() < 900, "lightning ends")
	_frames(70)
	_check(_channels().is_empty() or _channels().all(func(c: Node) -> bool: return c.is_queued_for_deletion()), "its bolts are freed")
	vfx.reset()

	# Shock: one hand.
	a = _cast(1, 1, 2)
	_frames(15)
	_complete(a, 1, 1, 2)
	_effect(1, 1, 2)
	_frames(5)
	_check(_channels().size() == 1, "tier 3 shock: a single bolt from one hand (%d)" % _channels().size())
	_settle()
	_frames(70)

	# Storm: every victim has a bundle, within the cast's bolt cap.
	a = _cast(3, 1, -1, 20)
	_frames(20)
	_complete(a, 3, 1, -1)
	_damaged(1, 2)
	_damaged(1, 3)
	_damaged(1, 4)
	_frames(5)
	var storm_ch := _channels().size()
	_check(storm_ch >= 6 and storm_ch <= 12, "storm: a bundle per victim within the cap of 12 (%d)" % storm_ch)
	_settle()
	_frames(70)

	# Colour (1.2a): the bolts are blue-white; a dark-side cast (the side is
	# forced through the runner's cache: the stub world has no goodevil column) adds ink at the hands
	# and crimson embers; a universal one is the blue bolts alone.
	var tint: Color = FX.palette_tint("sith", 1.0)
	_check(tint.s > 0.3 and tint.h >= 0.55 and tint.h <= 0.70, "the lightning tint is Force blue (h %.2f s %.2f)" % [tint.h, tint.s])
	for side in ["universal", "dark"]:
		power._spell_sides[2] = side
		var ink_seen := 0
		var embers_seen := 0
		a = _cast(2, 1, 2, 20)
		for f in 60:
			if f == 16:
				_complete(a, 2, 1, 2)
				_effect(2, 1, 2)
			_frames(1)
			for p in power.find_children("*", "GPUParticles3D", true, false):
				var dp: Variant = (p as GPUParticles3D).draw_pass_1
				var mat: Variant = (dp as QuadMesh).material if dp is QuadMesh else null
				if mat is ShaderMaterial and (mat as ShaderMaterial).shader == INK_SHADER:
					ink_seen += 1
					var edge: Color = (mat as ShaderMaterial).get_shader_parameter("edge")
					_check(edge.h >= 0.55 and edge.h <= 0.70, "lightning ink is edged Force blue")
				elif mat is StandardMaterial3D or mat is ShaderMaterial:
					embers_seen += 1
		if side == "dark":
			_check(ink_seen > 0, "dark lightning sheds ink at the hands (%d)" % ink_seen)
			_check(embers_seen > 0, "dark lightning drops embers (%d)" % embers_seen)
		else:
			_check(ink_seen == 0 and embers_seen == 0, "universal lightning has no ink (%d) or embers (%d)" % [ink_seen, embers_seen])
		_settle()
		_frames(70)
	power._spell_sides.erase(2)

	# Brief 9: a saved victim has one channel and thinner bolts; the core's area moves the Storm ring and
	# draws Force Lightning's cone (synthetic answers forced through the runner's caches).
	power._spell_sides[2] = "dark"
	power._spell_sides[3] = "dark"
	a = _cast(2, 1, 2)
	_frames(15)
	_complete(a, 2, 1, 2)
	_effect(2, 1, 2)
	_frames(5)
	var full_ch := _channels()
	var full_w := float(full_ch[0].get("halo_width")) if not full_ch.is_empty() else 0.0
	_settle()
	vfx.reset()
	power.reset()
	_frames(2)
	a = _cast(2, 1, 2)
	_frames(6)
	power.ingest([{"SavingThrowRolled": {"tick": _tick, "creature": _id(2), "result": "Succeeded"}}])
	_frames(9)
	_complete(a, 2, 1, 2)
	_effect(2, 1, 2)
	_frames(5)
	var saved_ch := _channels()
	_check(full_ch.size() == 4 and saved_ch.size() == 2, "a saved lightning victim has one channel per hand (%d of %d)" % [saved_ch.size(), full_ch.size()])
	_check(not saved_ch.is_empty() and float(saved_ch[0].get("halo_width")) < full_w, "a saved lightning victim has thinner bolts")
	_settle()
	vfx.reset()
	power.reset()
	_frames(2)
	power._spell_areas[3] = {"radius": 6.0, "on_caster": false}
	a = _cast(3, 1, 2)
	_frames(15)
	_complete(a, 3, 1, 2)
	_effect(3, 1, 2)
	_frames(3)
	var storm_rings := power.find_children("*", "MeshInstance3D", true, false).filter(func(n: Node) -> bool:
		return n.get("radius_to") != null and absf(float(n.get("radius_to")) - 6.0) < 0.001)
	_check(not storm_rings.is_empty() and ((storm_rings[0].get("base") as Vector3).distance_to(world.positions[2]) < 0.3), "storm: the flash ring is under the aimed enemy with the core's radius (%d)" % storm_rings.size())
	var storm_areas := power.find_children("*", "Node3D", true, false).filter(func(n: Node) -> bool: return n.has_method("ripple") and n.has_method("pulse"))
	_check(storm_areas.size() == 1 and (storm_areas[0] as Node3D).global_position.distance_to(world.positions[2]) < 0.3 and absf(float(storm_areas[0].hold) - _look("storm").arm_hold_s()) < 0.034, "storm: a ground area under the aimed enemy for the arm hold (%d)" % storm_areas.size())
	_settle()
	vfx.reset()
	power.reset()
	_frames(2)
	power._spell_areas[2] = {"radius": 7.0, "on_caster": true}
	a = _cast(2, 1, 2)
	_frames(15)
	_complete(a, 2, 1, 2)
	_effect(2, 1, 2)
	_frames(3)
	var cones := power.find_children("*", "MeshInstance3D", true, false).filter(func(n: Node) -> bool:
		return n.mesh is ArrayMesh and n.get("_mat") != null)
	_check(cones.size() == 1 and absf((cones[0].mesh as ArrayMesh).get_aabb().size.x - 7.0) < 0.3, "lightning draws its floor cone to the core's reach (%d)" % cones.size())
	_settle()
	vfx.reset()
	power.reset()
	_frames(2)
	power._spell_areas.erase(2)
	power._spell_areas.erase(3)
	power._spell_sides.erase(2)
	power._spell_sides.erase(3)

	# Tier 4: the cap refuses and counts.
	MODERN_FX.tier = 4
	MODERN_FX.version += 1
	a = _cast(2, 1, 2)
	_frames(15)
	_complete(a, 2, 1, 2)
	_effect(2, 1, 2)
	_frames(5)
	_check(_channels().size() <= 12 and _channels().size() >= 8, "tier 4: up to the cap (%d)" % _channels().size())
	# The reduced Force Lightning (4 per hand) fits the cap; the cap itself still refuses and counts.
	_check(_stat("lightning_channels_refused") == 0, "tier 4 lightning stays inside the cap (%d)" % _stat("lightning_channels_refused"))
	var budget := Node.new()
	_check(UTIL.take(budget, 20) == UTIL.CHANNEL_CAP, "the cap grants no more than its budget")
	budget.free()
	_settle()
	_frames(70)

	# Holds (tier 3).
	MODERN_FX.tier = 3
	MODERN_FX.version += 1
	for spell in [4, 5]:
		a = _cast(spell, 1, 2)
		_frames(15)
		var parts_before: int = _look(EXPECT[spell]).part_count()
		_complete(a, spell, 1, 2)
		_check(_look(EXPECT[spell]).part_count() > parts_before - 3 and (_look(EXPECT[spell]).clamped as Dictionary).has(2), "%s clamps its target" % EXPECT[spell])
		_check(_settle() < 900, "%s ends" % EXPECT[spell])
		_frames(70)
	a = _cast(6, 1, -1, 20)
	_frames(20)
	_complete(a, 6, 1, -1)
	_effect(6, 1, 2)
	_effect(6, 1, 3)
	var fl := _look("stasis_field")
	_check(fl != null and fl.field_t >= 0.0, "the field's front is running")
	_frames(4)
	_check(not (fl.clamped as Dictionary).is_empty(), "victims are clamped as the front reaches them (%s)" % [fl.clamped])
	_check(power.claims_visual(1, 3, world.positions[3], 6, 1), "the field claims its own visuals on its victims")
	_check(_settle() < 900, "the field ends")
	_frames(70)

	# Droid powers.
	a = _cast(7, 1, 2)
	_frames(15)
	_complete(a, 7, 1, 2)
	_effect(7, 1, 2)
	_frames(3)
	_check(_channels().size() == 6, "droid stun: six ion filaments on the chassis (%d)" % _channels().size())
	_check(_settle() < 900, "droid stun ends")
	_frames(70)
	a = _cast(9, 1, -1, 20)
	_frames(20)
	_complete(a, 9, 1, -1)
	_effect(9, 1, 2)
	_effect(9, 1, 3)
	var ds := _look("droid_destroy")
	_check(ds != null and ds.front_t >= 0.0, "destroy droid sends its front")
	_frames(2)
	var early_channels := _channels().size()
	_frames(30)
	_check((ds.burst as Dictionary).size() == 2, "both droids are reached")
	_check(_channels().size() > early_channels or early_channels > 0, "the front's victims burst when it arrives")
	_check(_settle() < 900, "destroy droid ends")
	_frames(70)

	# Saber throw: out to the target, to the second creature, back.
	# The board's own hold: 1.92 s from the impact to the catch (115 ticks at 60 Hz).
	_action += 1
	a = _action
	vfx.ingest([{"CastStarted": {"tick": _tick, "action": a, "caster": _id(1), "spell": 11, "target": _id(2),
		"location": null, "cost": 5, "impact_tick": _tick + 24, "end_tick": _tick + 24 + 115}}])
	var tl := _look("throw_advanced")
	_frames(23)
	# The blade left the hand while the arm went out (the last third of the gather), before the impact tick.
	_check(tl != null and tl.launched and tl.launch_t >= 0.6 * 0.4 and tl.launch_t < 0.4, "the blade leaves the hand late in the gather (%.2f s)" % tl.launch_t)
	_check(tl.impact_t < 0.0, "the blade is still out at the impact tick")
	_check(int(module.thrown.get(1, 0)) == 1, "the caster's main hand is empty once the blade leaves it")
	_frames(1)
	_complete(a, 11, 1, 2)
	_damaged(1, 3)
	_frames(2)
	_check(tl != null and tl.launched and is_instance_valid(tl.blade), "the blade is in flight")
	_check(absf(tl.impact_t - 0.4) < 0.03 and tl.launch_t < tl.impact_t, "the first target is reached on the impact tick (%.3f s)" % tl.impact_t)
	_frames(40)
	_check(tl.get("_arrivals") >= 2, "the blade reached both creatures (%s)" % tl.get("_arrivals"))
	var due: float = tl.land_due
	var landed := -1.0
	var back_speed: float = 0.0
	for f in 900:
		if not is_instance_valid(tl) or tl.land_t >= 0.0:
			break
		back_speed = tl.back_speed
		_frames(1)
	if is_instance_valid(tl):
		landed = tl.land_t
	_check(landed >= 0.0 and absf(landed - due) < 0.04, "the blade lands in the hand when the catch starts (due %.3f, landed %.3f)" % [due, landed])
	_check(int(module.thrown.get(1, 0)) == 0, "the main hand has its weapon back when the blade lands")
	if is_instance_valid(tl):
		_check(absf((due - tl.impact_t) - 115.0 / 60.0) < 0.03 and back_speed > 0.0, "the hold is the cast's own (%.2f s) and the return speed follows from it (%.1f m/s)" % [due - tl.impact_t, back_speed])
	_check(_settle() < 900, "the throw comes back and ends")
	_frames(70)
	_check(not power.claims_visual(1, 2, world.positions[2]), "a visual with no power is not claimed after the throw")
	# A throw dropped in flight (an area change resets the runner) gives the hand back.
	_action += 1
	a = _action
	vfx.ingest([{"CastStarted": {"tick": _tick, "action": a, "caster": _id(1), "spell": 10, "target": _id(2),
		"location": null, "cost": 5, "impact_tick": _tick + 24, "end_tick": _tick + 24 + 115}}])
	_frames(24)
	_check(int(module.thrown.get(1, 0)) == 1, "a second throw empties the hand")
	power.reset()
	_frames(2)
	_check(int(module.thrown.get(1, 0)) == 0, "a dropped throw gives the hand back")
	_frames(70)

	# A chained throw: the core's cue names 2, then 3 and 4; 4 is hurt first and 3 not at all (it saved).
	# The blade takes the thrower's colour and reaches 2, 3, 4 in the cue's order, then lands on time.
	_action += 1
	a = _action
	vfx.ingest([{"CastStarted": {"tick": _tick, "action": a, "caster": _id(1), "spell": 11, "target": _id(2),
		"location": null, "cost": 5, "impact_tick": _tick + 24, "end_tick": _tick + 24 + 115}}])
	var cl := _look("throw_advanced")
	_frames(24)
	_check(cl != null and cl.launched and cl.colour.is_equal_approx(Color(1.0, 0.1, 0.1)), "the thrown blade is the thrower's colour")
	_damaged(1, 4)
	vfx.ingest([{"EffectApplied": {"tick": _tick, "target": _id(1), "effect": 950, "kind": "LightsaberThrow", "values": [2, 3, 4, 1],
		"creator": _id(1), "spell": 11, "duration": "Instant", "expires": null}}])
	_complete(a, 11, 1, 2)
	_damaged(1, 4)
	var cl_due := -1.0
	for f in 900:
		if not is_instance_valid(cl) or cl.land_t >= 0.0:
			break
		cl_due = cl.land_due
		_frames(1)
	if is_instance_valid(cl):
		_check(cl.reached == [2, 3, 4], "the blade follows the chain: 2, 3, 4 (%s)" % [cl.reached])
		_check(cl.land_t >= 0.0 and absf(cl.land_t - cl_due) < 0.04, "the chained throw lands when the catch starts (due %.3f, landed %.3f)" % [cl_due, cl.land_t])
	else:
		_check(false, "the chained throw's look is still there to land")
	_check(_settle() < 900, "the chained throw ends")
	_frames(70)

	# Tier 1: no GPU particles, no screen texture, one channel per hand.
	MODERN_FX.tier = 1
	MODERN_FX.version += 1
	a = _cast(2, 1, 2)
	_frames(15)
	_complete(a, 2, 1, 2)
	_effect(2, 1, 2)
	_frames(8)
	_check(_channels().size() == 2, "tier 1: one channel per hand (%d)" % _channels().size())
	a = _cast(6, 1, -1, 12)
	_frames(12)
	_complete(a, 6, 1, -1)
	_effect(6, 1, 2)
	a = _cast(11, 1, 2, 12)
	_frames(12)
	_complete(a, 11, 1, 2)
	_frames(30)
	var particles := power.find_children("*", "GPUParticles3D", true, false).size()
	var screen := 0
	for m in power.find_children("*", "GeometryInstance3D", true, false):
		var mat: Variant = (m as GeometryInstance3D).material_override
		if mat is ShaderMaterial and (mat as ShaderMaterial).shader == SCREEN_SHADER:
			screen += 1
	_check(particles == 0 and screen == 0, "tier 1: no particles (%d), no screen reads (%d)" % [particles, screen])
	_settle()
	MODERN_FX.tier = MODERN_FX.OFF
	MODERN_FX.version += 1
	_frames(2)
	_check(power.live_looks() == 0, "tier 0 clears the looks")

	if _failures == 0:
		print("FX_LIGHTNING_FAMILY_OK casts=%d designed=%s refused=%d" % [_stat("casts"), power.stats().designed, _stat("lightning_channels_refused")])
		get_tree().quit(0)
	else:
		printerr("FX_LIGHTNING_FAMILY_FAILED %d" % _failures)
		get_tree().quit(1)
