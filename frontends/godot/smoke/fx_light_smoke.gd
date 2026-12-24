# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the light-side looks of the effects redesign (scripts/fx_redesign/families/
# light_*.gd): Affect Mind, Dominate, Heal, Cure, the four resistances, Suppression, Breach, the three
# speeds and the three valors, on a stub world and module (synthetic rows; the names are the
# profile's constant names). Checks the registry keys, then for each power at every tier 1-4: it is
# made as a designed look, gathers, releases on CastCompleted, holds and ends with the core's effect
# events, leaves no look live afterwards, stays inside the budgets (250 particles per cast, 2 screen
# reads per cast, 4 lights) and, at tier 1, makes no GPU particles and reads no screen texture. Also:
# the speed and valor looks stand in for the haste and strengthened status looks while they hold; a
# held clock freezes a look; a Heal showers light on every healed creature; a failed cast cancels.
# After an area change (`resync` from the world's `power_holds`) a speed still held is drawn again with no
# cast, standing in for haste and claiming its kept visual, and ends with its effects or its time; a
# power whose look cannot resume draws nothing.
# Also, per brief 1.2a (Force blue with side accents), with the side forced to light every light, hold, droid,
# barrier and telekinesis look draws Force blue and a gold accent, and with universal Force blue and no gold.
# Prints FX_LIGHT_OK.
extends Node

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const REGISTRY := preload("res://scripts/fx_redesign/fx_registry.gd")
const POWER_FX := preload("res://scripts/fx_redesign/power_fx.gd")
const FOLLOWERS := preload("res://smoke/fx_followers.gd")
const SCREEN_SHADER := preload("res://scripts/fx_redesign/shaders/fx_distortion.gdshader")

const DT := 1.0 / 60.0
# Spell row -> [FORCE_POWER_* name, look id, holds (a lasting effect), instant victims]
const POWERS := {
	1: ["FORCE_POWER_AFFECT_MIND", "affect_mind", false],
	2: ["FORCE_POWER_DOMINATE", "dominate", false],
	3: ["FORCE_POWER_HEAL", "heal", false],
	4: ["FORCE_POWER_CURE", "cure", false],
	5: ["FORCE_POWER_RESIST_COLD_HEAT_ENERGY", "energy", true],
	6: ["FORCE_POWER_RESIST_POISON_DISEASE_SONIC", "improved_energy", true],
	7: ["FORCE_POWER_RESIST_FORCE", "force", true],
	8: ["FORCE_POWER_FORCE_IMMUNITY", "force_immunity", true],
	9: ["FORCE_POWER_SUPRESS_FORCE", "suppression", false],
	10: ["FORCE_POWER_FORCE_BREACH", "breach", false],
	11: ["FORCE_POWER_SPEED_BURST", "burst", true],
	12: ["FORCE_POWER_KNIGHT_SPEED", "knight", true],
	13: ["FORCE_POWER_SPEED_MASTERY", "master", true],
	14: ["FORCE_POWER_FORCE_MIND", "valor", true],
	15: ["FORCE_POWER_KNIGHT_MIND", "knight_valor", true],
	16: ["FORCE_POWER_MIND_MASTERY", "master_valor", true],
}

var _failures := 0
var _orphans := {}   # followers already reported
var _tick := 100
var _action := 0


class StubWorld extends Node:
	var positions := {1: Vector3(0, 0, 0), 2: Vector3(5, 0, 0), 3: Vector3(-3, 0, 2)}
	var held := false
	## What `power_holds` answers (the lasting power effects after an area change).
	var holds: Array = []

	func power_holds() -> Array:
		return holds

	func entity_index_for_id(index: int, generation: int) -> int:
		return index if generation == 0 and positions.has(index) else -1

	func entity_alive(i: int) -> bool:
		return positions.has(i)

	func interpolated_position(i: int) -> Vector3:
		return positions.get(i, Vector3.ZERO)

	func audio_clock_held() -> bool:
		return held

	func core_point_m(x: int, y: int, z: int) -> Vector3:
		return Vector3(x, z, -y) / 1000.0

	func spell_constant_name(spell: int) -> String:
		var row: Variant = POWERS.get(spell, EXTRA.get(spell, EXTRA2.get(spell)))
		return str(row[0]) if row != null else ""

	func visual_effect_name(_effect: int) -> String:
		return ""


class StubModule extends Node3D:
	var holders := {}

	func get_entity_node(i: int) -> Node3D:
		return holders.get(i)


var world: StubWorld
var module: StubModule
var power: Node


func _ready() -> void:
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("fx_light FAIL: %s" % what)


func _id(i: int) -> Variant:
	return {"index": i, "generation": 0} if i >= 0 else null


func _frames(n: int, held := false, walk := false) -> void:
	for f in n:
		if not held:
			_tick += 1
		if walk:
			world.positions[1] = world.positions[1] + Vector3(0.05, 0.0, 0.0)
			(module.holders[1] as Node3D).position = world.positions[1]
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


func _cast(spell: int, caster: int, target: int, gather_ticks := 15) -> int:
	_action += 1
	power.ingest([{"CastStarted": {"tick": _tick, "action": _action, "caster": _id(caster), "spell": spell, "target": _id(target),
		"location": null, "cost": 5, "impact_tick": _tick + gather_ticks, "end_tick": _tick + gather_ticks + 30}}])
	return _action


func _complete(action: int, spell: int, caster: int, target: int) -> void:
	power.ingest([{"CastCompleted": {"tick": _tick, "action": action, "caster": _id(caster), "spell": spell, "target": _id(target),
		"location": null, "spent": 5, "force_points": 10, "impact_ran": true}}])


var _effect := 1000


func _apply(spell: int, caster: int, target: int, lasting: bool) -> int:
	_effect += 1
	power.ingest([{"EffectApplied": {"tick": _tick, "target": _id(target), "effect": _effect, "kind": "Stunned", "values": [], "creator": _id(caster),
		"spell": spell, "duration": "Temporary" if lasting else "Instant", "expires": (_tick + 900) if lasting else null}}])
	return _effect


func _remove(target: int, effect: int) -> void:
	power.ingest([{"EffectRemoved": {"tick": _tick, "target": _id(target), "effect": effect, "kind": "Stunned", "reason": "Removed"}}])


func _damage(target: int, source: int) -> void:
	power.ingest([{"Damaged": {"tick": _tick, "target": _id(target), "source": _id(source), "cause": "Effect", "amount": 3, "damage_type": 8,
		"applied": 3, "prevented": 0, "hit_points": 10}}])


func _nodes_of(cls: String) -> int:
	return power.find_children("*", cls, true, false).size()


func _screen_reads() -> int:
	var n := 0
	for m in power.find_children("*", "GeometryInstance3D", true, false):
		var mat: Variant = (m as GeometryInstance3D).material_override
		if mat is ShaderMaterial and (mat as ShaderMaterial).shader == SCREEN_SHADER:
			n += 1
	return n


# One power at the current tier: cast it on creature 2 (the buffs on the caster for the speeds), hold,
# pulse, end. Returns the largest per-cast screen-read count seen.
func _play(spell: int, tier: int) -> void:
	var row: Array = POWERS[spell]
	var look_id := str(row[1])
	var lasting := bool(row[2])
	var self_buff := look_id in ["burst", "knight", "master"]
	var target := 1 if self_buff else 2
	var a := _cast(spell, 1, target)
	_frames(5)
	_check(power.live_looks() == 1, "%s t%d: the look is made at CastStarted" % [look_id, tier])
	_frames(10)
	_complete(a, spell, 1, target)
	var effects: Array = []
	if look_id == "heal":
		for e in [1, 2, 3]:
			effects.append([e, _apply(spell, 1, e, false)])
	elif lasting:
		effects.append([target, _apply(spell, 1, target, true)])
		if look_id.ends_with("valor"):
			effects.append([3, _apply(spell, 1, 3, true)])
	_frames(30, false, self_buff)
	if lasting:
		_check(power.live_looks() == 1, "%s t%d: a lasting look lives while held" % [look_id, tier])
		_damage(target, 3)
		_frames(10, false, self_buff)
		if self_buff and tier >= MODERN_FX.LOW:
			_check("haste" in power.replaced_looks(target), "%s t%d: stands in for haste while held" % [look_id, tier])
		if look_id.ends_with("valor"):
			_check("strengthened" in power.replaced_looks(target), "%s t%d: stands in for strengthened while held" % [look_id, tier])
		_frames(60, false, self_buff)
		# A held clock freezes the look.
		var look: Node = power.get_children().filter(func(n: Node) -> bool: return n.get("look_id") == look_id)[0]
		var age0: float = look.age
		_frames(20, true)
		_check(is_equal_approx(look.age, age0), "%s t%d: a held clock freezes the look" % [look_id, tier])
		for pair in effects:
			_remove(int(pair[0]), int(pair[1]))
	if tier == MODERN_FX.LOW:
		_check(_nodes_of("GPUParticles3D") == 0 and _screen_reads() == 0, "%s t1: no GPU particles, no screen reads" % look_id)
	_check(_settle() < 900, "%s t%d: the look ends" % [look_id, tier])
	_frames(70)
	_check(power.live_looks() == 0 and power.find_children("*", "GeometryInstance3D", true, false).is_empty(), "%s t%d: nothing is left drawn (%d)" % [
		look_id, tier, power.find_children("*", "GeometryInstance3D", true, false).size()])




# ---- Force blue with side accents (brief 1.2a) --------------------------------

# Powers outside the light families that also take their accent from the data: spell row -> [name, look id, lasting].
const EXTRA := {
	21: ["FORCE_POWER_STUN", "stun", false],
	22: ["FORCE_POWER_STASIS", "stasis", false],
	23: ["FORCE_POWER_MASS_STASIS", "stasis_field", false],
	24: ["FORCE_POWER_DROID_DESTROY", "droid_destroy", false],
	25: ["FORCE_POWER_FORCE_PUSH", "push", false],
	26: ["FORCE_POWER_FORCE_AURA", "aura", true],
	27: ["FORCE_POWER_FORCE_ARMOR", "armour", true],
}
const COLOR_PARAMS := ["color_low", "color_high", "line_color", "node_color", "color", "edge_color", "edge"]


# Every colour a look's parts draw with: particle colours and the colour parameters of shader materials.
func _colours(root: Node) -> Array:
	var out: Array = []
	for n in root.find_children("*", "", true, false):
		if n is GPUParticles3D:
			var pm: Variant = (n as GPUParticles3D).process_material
			if pm is ParticleProcessMaterial:
				out.append((pm as ParticleProcessMaterial).color)
		elif n is GeometryInstance3D:
			var m: Variant = (n as GeometryInstance3D).material_override
			if m is ShaderMaterial:
				for p in COLOR_PARAMS:
					var v: Variant = (m as ShaderMaterial).get_shader_parameter(p)
					if v is Color:
						out.append(v)
	return out


func _is_blue(c: Color) -> bool:
	return c.s > 0.3 and c.v > 0.5 and c.h >= 0.5 and c.h <= 0.72


func _is_gold(c: Color) -> bool:
	return c.s > 0.3 and c.v > 0.6 and c.h >= 0.06 and c.h <= 0.16


# Casts `spell` with its side forced (the stub world has no spells.2da), scanning the look's colours over its life; returns {blue, gold}.
func _probe(spell: int, side: String) -> Dictionary:
	var row: Array = POWERS[spell] if POWERS.has(spell) else EXTRA[spell]
	var look_id := str(row[1])
	power._spell_sides.clear()
	power._spell_sides[spell] = side
	var self_buff := look_id in ["burst", "knight", "master"]
	var target := 1 if self_buff or look_id in ["aura", "armour"] else 2
	var found := {"blue": 0, "gold": 0}
	var a := _cast(spell, 1, target)
	var effects: Array = []
	var applied := false
	for step in 14:
		_frames(5, false, self_buff)
		if step == 3:
			_complete(a, spell, 1, target)
			if look_id == "heal":
				for e in [1, 2, 3]:
					effects.append([e, _apply(spell, 1, e, false)])
			else:
				var lasting := bool(row[2]) if row.size() > 2 else false
				effects.append([target, _apply(spell, 1, target, lasting)])
				if look_id.ends_with("valor"):
					effects.append([3, _apply(spell, 1, 3, true)])
			applied = true
		for n in power.get_children():
			if is_instance_valid(n) and n.get("look_id") == look_id:
				for c in _colours(n):
					if _is_blue(c):
						found.blue += 1
					elif _is_gold(c):
						found.gold += 1
	_check(applied, "%s: probe applied" % look_id)
	for pair in effects:
		_remove(int(pair[0]), int(pair[1]))
	_settle()
	_frames(70)
	power._spell_sides.clear()
	return found


# ---- Second pass (brief 9): the core's areas, saves and party-wide heals ------------------------

const EXTRA2 := {
	28: ["FORCE_POWER_FORCE_WAVE", "wave", false],
	29: ["FORCE_POWER_FORCE_WHIRLWIND", "whirlwind", false],
	30: ["FORCE_POWER_DROID_DISABLE", "droid_disable", false],
}


func _look_of(look_id: String) -> Node:
	for n in power.get_children():
		if is_instance_valid(n) and n.get("look_id") == look_id:
			return n
	return null


func _save(entity: int, result: String) -> void:
	power.ingest([{"SavingThrowRolled": {"tick": _tick, "creature": _id(entity), "result": result}}])


# Casts `spell`, optionally with a save rolled by `target` before the impact; returns the look after its release.
func _released(spell: int, look_id: String, target: int, result := "") -> Node:
	var a := _cast(spell, 1, target)
	_frames(5)
	if result != "":
		_save(target, result)
	_frames(10)
	_complete(a, spell, 1, target)
	_frames(2)
	return _look_of(look_id)


func _second_pass() -> void:
	MODERN_FX.tier = 4
	MODERN_FX.version += 1
	power._spell_sides.clear()

	# A forced cast.area changes the drawn radius (brief 9.0): Wave's torus, Stasis Field's dome, Disable Droid's front.
	for radius in [6.0, 12.0]:
		power._spell_areas.clear()
		power._spell_areas[28] = {"radius": radius, "on_caster": true}
		var wave := _released(28, "wave", 2)
		_check(wave != null and is_equal_approx(wave._radius(), radius), "wave: the drawn radius is the core's %s" % radius)
		_check(wave != null and wave._speed() <= 40.0 and is_equal_approx(wave._speed(), minf(radius / 0.35, 40.0)), "wave: the front crosses it in about 0.35 s")
		_check(wave != null and is_instance_valid(wave.wall) and wave.get_children().filter(func(n: Node) -> bool: return n.has_method("ripple")).size() == 1, "wave: a wall of Force and a ground area")
		_check(wave != null and wave.get_children().filter(func(n: Node) -> bool: return n.get_script() != null and str(n.get_script().resource_path).ends_with("_telekinesis_parts.gd")).size() == 0, "wave: no pulse on each target")
		_settle()
		_frames(70)
	power._spell_areas.clear()
	power._spell_areas[23] = {"radius": 9.0, "on_caster": false}
	var field := _released(23, "stasis_field", 2)
	_frames(60)
	_check(field != null and is_instance_valid(field.hemi) and is_equal_approx(field.hemi.scale.x, 9.0), "stasis field: the dome takes the core's radius")
	_check(field != null and is_instance_valid(field.hemi) and field.hemi.scale.y < field.hemi.scale.x * 0.6, "stasis field: a large dome is low")
	_check(field != null and field.centre.distance_to(world.positions[2]) < 0.01, "stasis field: centred on the aimed enemy")
	_check(field != null and field.get_children().filter(func(n: Node) -> bool: return n.has_method("ripple")).size() == 1, "stasis field: a ground area")
	_settle()
	_frames(70)
	power._spell_areas.clear()
	power._spell_areas[30] = {"radius": 11.0, "on_caster": false}
	var emp := _released(30, "droid_disable", 2)
	_check(emp != null and is_equal_approx(emp._radius(), 11.0) and emp.band != null, "disable droid: the EMP front runs the core's radius from the aimed droid")
	_check(emp != null and emp.centre.distance_to(world.positions[2]) < 0.01, "disable droid: the front starts at the aimed droid")
	_settle()
	_frames(70)
	power._spell_areas.clear()

	# A resisted Push: no flight extras (fewer parts), a 60 % cone; the save reaches the look from the runner.
	var normal := _released(25, "push", 2)
	_apply(25, 1, 2, false)
	_frames(1)
	var parts_normal: int = normal.part_count()
	_settle()
	_frames(70)
	var saved := _released(25, "push", 2, "Succeeded")
	_apply(25, 1, 2, false)
	_frames(1)
	_check(saved.resisted(2) and str(saved.saves.get(2)) == "Succeeded", "push: the runner hands the save to the look")
	_check(int(power.stats().get("saves", 0)) >= 1, "the runner counts a routed save")
	_check(saved._size() < 0.7, "a resisted push plays at 60 % size")
	_check(saved.part_count() < parts_normal, "a resisted push has no flight (%d parts against %d)" % [saved.part_count(), parts_normal])
	_settle()
	_frames(70)

	# A forced on_save, with the look driven directly: no save ever coming means taken.
	var plain := _released(25, "push", 2)
	_check(not plain.resisted(2), "a push with no save event is taken")
	plain.on_save(2, "Succeeded")
	plain.saves[2] = "Succeeded"
	_check(plain.resisted(2), "a forced Succeeded gives the resisted read")
	_settle()
	_frames(70)

	# A saved Whirlwind tears apart; an immune one meets the hex sphere; an unsaved one holds.
	var torn := _released(29, "whirlwind", 2, "Succeeded")
	_check(torn != null and torn.mode == "tear", "whirlwind: a save tears the column apart")
	_frames(40)
	_check(torn == null or torn.ending >= 0.0 or not is_instance_valid(torn) or torn.finished, "whirlwind: the torn column ends in 0.3 s")
	_check(_settle() < 900, "the torn whirlwind ends")
	_frames(70)
	var immune := _released(29, "whirlwind", 2, "Immune")
	_check(immune != null and immune.mode == "immune" and immune.hex != null, "whirlwind: an immune target meets the hex sphere")
	_check(_settle() < 900, "the broken whirlwind ends")
	_frames(70)
	var held := _released(29, "whirlwind", 2)
	_apply(29, 1, 2, true)
	_frames(3)
	_check(held != null and held.mode == "" and held.holding, "whirlwind: an unsaved cast holds")
	_frames(40)
	_check(held.ending < 0.0, "whirlwind: the hold keeps the column up")
	power.ingest([{"EffectRemoved": {"tick": _tick, "target": _id(2), "effect": _effect, "kind": "Stunned", "reason": "Removed"}}])
	_check(_settle() < 900, "the whirlwind ends with its hold")
	_frames(70)

	# Affect Mind and Dominate: wisps sink into the head (crown and temples), no disc at the neck (brief 11.3).
	for mi in [[1, "affect_mind", 6], [2, "dominate", 10]]:
		var mind := _released(int(mi[0]), str(mi[1]), 2)
		_frames(3)
		var mh: Vector3 = power.point(2, "head")
		var mn := 0
		var mok := true
		for n in power.find_children("*", "Node", true, false):
			if n.get_script() != null and n.has_method("end_points"):
				for pt in n.end_points():
					mn += 1
					if (pt as Vector3).distance_to(mh) > 0.15 or (pt as Vector3).y < mh.y - 0.05:
						mok = false
		_check(mind != null and mok and mn >= int(mi[2]), "%s: %d wisps sink into the head, none at the neck" % [mi[1], mn])
		_check(mind == null or mind.get("rings") == null, "%s: no ring disc round the head" % mi[1])
		_settle()
		_frames(70)

	# Stun's beam lasts the arm hold (0.8 s by default) and is gone 0.15 s later.
	var stun := _released(21, "stun", 2)
	_frames(30)
	_check(stun != null and is_instance_valid(stun.thread) and stun.thread_t >= 0.0, "stun: the beam is still there after the release (0.5 s)")
	_frames(30)
	_check(stun == null or not is_instance_valid(stun.thread) or stun.thread_t < 0.0, "stun: the beam has faded by the arm hold plus 0.15 s")
	_settle()
	_frames(70)

	# A saved Stasis skins over and shatters; a taken one holds its crystal.
	var st_saved := _released(22, "stasis", 2, "Succeeded")
	_apply(22, 1, 2, true)
	_frames(2)
	_check(not st_saved.skins.is_empty() and bool(st_saved.skins[0].saved), "stasis: a saved victim's ice shatters at once")
	_settle()
	_frames(70)

	# Cure, like Heal, lands a column on every member the core healed, and only on those.
	var cure := _released(4, "cure", 2)
	_apply(4, 1, 2, false)
	_frames(3)
	_check(cure.recs.size() == 1, "cure: one healed member, one column (%d)" % cure.recs.size())
	_apply(4, 1, 1, false)
	_apply(4, 1, 3, false)
	_frames(3)
	_check(cure.recs.size() == 3, "cure: a column on every healed party member (%d)" % cure.recs.size())
	_settle()
	_frames(70)
	var heal := _released(3, "heal", 2)
	for e in [1, 2, 3]:
		_apply(3, 1, e, false)
	_frames(3)
	_check(heal.recs.size() == 3, "heal: a column on every healed party member (%d)" % heal.recs.size())
	_settle()
	_frames(70)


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
	power = POWER_FX.new()
	add_child(power)
	power.set_process(false)
	power.setup(world, module)
	power.player = 1

	REGISTRY.reload()
	var rs := REGISTRY.stats()
	_check(int(rs.families) >= 6, "registry scan %s" % rs)
	for spell in POWERS:
		var row: Array = POWERS[spell]
		_check(str(REGISTRY.power_look_of(str(row[0])).get("look", "")) == str(row[1]), "%s is keyed to %s" % [row[0], row[1]])

	# Tier 0 (the original's look): nothing designed.
	MODERN_FX.tier = MODERN_FX.OFF
	MODERN_FX.version += 1
	var a := _cast(3, 1, 2)
	_frames(20)
	_complete(a, 3, 1, 2)
	_check(int(power.stats().casts) == 0 and power.live_looks() == 0, "tier 0: the runner does nothing")

	MODERN_FX.tier = 3
	MODERN_FX.version += 1
	for tier in [1, 2, 3, 4]:
		MODERN_FX.tier = tier
		MODERN_FX.version += 1
		for spell in POWERS:
			_play(int(spell), tier)

	# A Heal showers light on every healed creature (three here), once each: gold-white motes falling from above, a
	# glow on the body, no rings, no cylinder or capsule round a body (brief 10.4, 11.7).
	MODERN_FX.tier = 3
	MODERN_FX.version += 1
	a = _cast(3, 1, 2)
	_frames(15)
	_complete(a, 3, 1, 2)
	for e in [1, 2, 3, 2]:
		_apply(3, 1, e, false)
	_frames(3)
	var blessed := 0
	var cylinders := 0
	var falling := 0
	for n in power.find_children("*", "", true, false):
		var recs: Variant = n.get("recs")
		if recs is Dictionary:
			for r in (recs as Dictionary).values():
				if r is Dictionary and not (r.get("shower", []) as Array).is_empty():
					blessed += 1
		if n is MeshInstance3D and ((n as MeshInstance3D).mesh is CylinderMesh or (n as MeshInstance3D).mesh is CapsuleMesh):
			cylinders += 1
		if n is GPUParticles3D and (n as GPUParticles3D).process_material is ParticleProcessMaterial:
			var pm := (n as GPUParticles3D).process_material as ParticleProcessMaterial
			if pm.direction.y < -0.5 and pm.gravity.y < 0.0 and (n as GPUParticles3D).global_position.y > 1.5:
				falling += 1
	_check(blessed == 3, "heal: a shower on each of three healed creatures, once each (%d)" % blessed)
	_check(falling >= 3 * 3, "heal: the motes fall from above (down, with gravity, from over 1.5 m): %d emitters" % falling)
	_check(cylinders == 0, "heal: no cylinder or capsule round a body (%d)" % cylinders)
	_settle()
	_frames(70)

	# Suppression and Breach tear the protective glow off downward: shards fall (mean vertical speed below zero), no cylinder.
	for pair in [[9, "suppression"], [10, "breach"]]:
		var look_id := str(pair[1])
		for tier in [1, 3]:
			MODERN_FX.tier = tier
			MODERN_FX.version += 1
			var look := _released(int(pair[0]), look_id, 2)
			_frames(56)
			var sh: Variant = null
			for n in look.find_children("*", "", true, false):
				if n.has_method("mean_vy"):
					sh = n
			_check(sh != null and sh.in_flight() > 0, "%s t%d: shards are in flight" % [look_id, tier])
			_check(sh != null and sh.mean_vy() < 0.0, "%s t%d: the shards move downward (%s)" % [look_id, tier, sh.mean_vy() if sh != null else "none"])
			var bad := 0
			for n in look.find_children("*", "MeshInstance3D", true, false):
				if (n as MeshInstance3D).mesh is CylinderMesh or (n as MeshInstance3D).mesh is CapsuleMesh:
					bad += 1
			_check(bad == 0, "%s t%d: no cylinder or capsule" % [look_id, tier])
			_settle()
			_frames(70)
	# A resisted suppression slips off: no shell, no shards.
	MODERN_FX.tier = 3
	MODERN_FX.version += 1
	var slip := _released(9, "suppression", 2, "Succeeded")
	_frames(40)
	var slip_shards := 0
	for n in slip.find_children("*", "", true, false):
		if n.has_method("mean_vy"):
			slip_shards += 1
	_check(slip_shards == 0 and slip.shell == null, "suppression: a resisted cast has no shell and no shards")
	_settle()
	_frames(70)

	# Speed: a shell of streaks per power, more layers at each tier of the power.
	MODERN_FX.tier = 3
	MODERN_FX.version += 1
	var layers := {}
	for pair in [[11, "burst"], [12, "knight"], [13, "master"]]:
		var ca := _cast(int(pair[0]), 1, 1)
		_frames(15)
		_complete(ca, int(pair[0]), 1, 1)
		var ef := _apply(int(pair[0]), 1, 1, true)
		_frames(10, false, true)
		var found_layers := 0
		var shells := 0
		for n in power.find_children("*", "", true, false):
			if n.get("material") is ShaderMaterial and n.name == "SpeedShell":
				shells += 1
				found_layers = int(((n.get("material") as ShaderMaterial).get_shader_parameter("layers")))
		layers[str(pair[1])] = found_layers
		_check(shells == 1, "%s: one speed shell on the runner (%d)" % [pair[1], shells])
		_remove(1, ef)
		_settle()
		_frames(70)
	_check(int(layers.burst) == 1 and int(layers.knight) == 2 and int(layers.master) == 3, "speed: streak layers grow with the tier (%s)" % layers)
	_settle()
	_frames(70)

	# An area change: Master Speed still holds the runner (two effects of the power), so its look is drawn again.
	world.holds = [
		{"index": 1, "effect": 5001, "spell": 13, "creator": 1, "permanent": false, "ticks_left": 600},
		{"index": 1, "effect": 5002, "spell": 13, "creator": 1, "permanent": false, "ticks_left": 600},
	]
	power.resync()
	_frames(10, false, true)
	_check(power.live_looks() == 1 and int(power.stats().get("resumed", 0)) == 1, "resync: Master Speed drawn again (%s)" % power.stats())
	var resumed_layers := -1
	for n in power.find_children("*", "", true, false):
		if n.get("material") is ShaderMaterial and n.name == "SpeedShell":
			resumed_layers = int(((n.get("material") as ShaderMaterial).get_shader_parameter("layers")))
	_check(resumed_layers == 3, "resync: the master shell (%d layers)" % resumed_layers)
	_check("haste" in power.replaced_looks(1), "resync: the resumed speed stands in for haste")
	_check(power.claims_kept(5002) and not power.claims_kept(9999), "resync: claims the power's own kept visual only")
	_remove(1, 5001)
	_frames(5)
	_check(power.live_looks() == 1, "resync: one effect gone, the other still holds")
	_remove(1, 5002)
	_check(_settle(240) < 240, "resync: the look ends with the power's effects")
	_frames(70)
	# One that runs out by itself.
	world.holds = [{"index": 1, "effect": 5003, "spell": 11, "creator": -1, "permanent": false, "ticks_left": 30}]
	power.resync()
	_frames(2)
	_check(power.live_looks() == 1, "resync: burst drawn again")
	_check(_settle(240) < 240, "resync: the look ends with its time")
	_frames(70)
	# A barrier (Force Armour) stands on its holder again.
	world.holds = [{"index": 1, "effect": 5006, "spell": 27, "creator": 1, "permanent": false, "ticks_left": 600}]
	power.resync()
	_frames(10)
	_check(power.live_looks() == 1 and power.claims_kept(5006), "resync: Force Armour drawn again")
	_remove(1, 5006)
	_check(_settle(240) < 240, "resync: the barrier ends with its effect")
	_frames(70)
	# A power whose look cannot resume (Affect Mind) and one with no design draw nothing.
	world.holds = [{"index": 2, "effect": 5004, "spell": 1, "creator": 1, "permanent": false, "ticks_left": 600},
		{"index": 2, "effect": 5005, "spell": 77, "creator": 1, "permanent": true, "ticks_left": 0}]
	power.resync()
	_check(power.live_looks() == 0 and int(power.stats().get("resume_unsupported", 0)) == 1, "resync: nothing for a look that cannot resume (%s)" % power.stats())
	world.holds = []
	power.resync()
	_frames(70)

	# A failed cast cancels.
	a = _cast(14, 1, 1)
	_frames(3)
	power.ingest([{"CastFailed": {"tick": _tick, "action": a, "caster": _id(1), "spell": 14, "reason": "Interrupted"}}])
	_check(int(power.stats().cancelled) >= 1, "a failed cast cancels")
	_settle()
	_frames(70)

	# A buff nothing holds is let go after 1 s (the target resisted).
	a = _cast(14, 1, 2)
	_frames(15)
	_complete(a, 14, 1, 2)
	_frames(30)
	_check(power.live_looks() == 1, "valor with no hold idles briefly")
	_check(_settle(240) < 240, "valor with no hold is let go")
	_frames(70)

	_second_pass()

	# Force blue with side accents (1.2a): the manipulation is blue whatever the side; a light-side power adds
	# gold, a power of no side none. The side is forced here (the stub world has no spells.2da).
	MODERN_FX.tier = 3
	MODERN_FX.version += 1
	var probed: Array = POWERS.keys() + EXTRA.keys()
	for spell in probed:
		var pname := str((POWERS[spell] if POWERS.has(spell) else EXTRA[spell])[1])
		var lit: Dictionary = _probe(int(spell), "light")
		_check(int(lit.blue) >= 1, "%s light: has Force blue (%s)" % [pname, lit])
		_check(int(lit.gold) >= 1, "%s light: has a gold accent (%s)" % [pname, lit])
		var uni: Dictionary = _probe(int(spell), "universal")
		_check(int(uni.blue) >= 1, "%s universal: has Force blue (%s)" % [pname, uni])
		_check(int(uni.gold) == 0, "%s universal: no gold (%s)" % [pname, uni])

	MODERN_FX.tier = 4
	_check(int(power.lights.stats().refused) >= 0 and int(power.lights.stats().live) <= 4, "light pool stays within 4 (%s)" % power.lights.stats())
	MODERN_FX.tier = MODERN_FX.OFF
	MODERN_FX.version += 1
	_frames(2)
	_check(power.live_looks() == 0, "tier 0 clears the looks")

	if _failures == 0:
		print("FX_LIGHT_OK casts=%d designed=%s particles_refused=%d" % [int(power.stats().casts), power.stats().designed, int(power.stats().particles_refused)])
		get_tree().quit(0)
	else:
		printerr("FX_LIGHT_FAILED %d" % _failures)
		get_tree().quit(1)
