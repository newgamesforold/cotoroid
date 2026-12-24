# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the light families' visual rows (ADR-0062 V4/V5): a script visual with no cast
# behind it (VFX_IMP_HEAL, the valors, Breach, Suppression, the resistances, the speeds) is drawn
# with the family's power look, target only, and the content visual is replaced. Checked on a stub
# world and module with synthetic rows: each row makes its look and ends; VFX_IMP_CURE keeps its
# content look for a medpac (another cause) and for no cause, and makes the Cure look when the cause
# is the Cure power; a kept row holds until its effect is removed; a row whose live cast exists makes
# no extra look; tier 0 does nothing. Prints FX_ROWS_LIGHT_OK.
extends Node

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const REGISTRY := preload("res://scripts/fx_redesign/fx_registry.gd")
const POWER_FX := preload("res://scripts/fx_redesign/power_fx.gd")
const VISUAL_FX := preload("res://scripts/visual_fx.gd")

const DT := 1.0 / 60.0
# VFX row number -> [VFX_* name, look id, FORCE_POWER_* name, lasting]
const ROWS := {
	101: ["VFX_IMP_HEAL", "heal", "FORCE_POWER_HEAL", false],
	102: ["VFX_IMP_CURE", "cure", "FORCE_POWER_CURE", false],
	103: ["VFX_IMP_MIND_FORCE", "valor", "FORCE_POWER_FORCE_MIND", true],
	104: ["VFX_IMP_MIND_KINIGHT", "knight_valor", "FORCE_POWER_KNIGHT_MIND", true],
	105: ["VFX_IMP_MIND_MASTERY", "master_valor", "FORCE_POWER_MIND_MASTERY", true],
	106: ["VFX_IMP_FORCE_BREACH", "breach", "FORCE_POWER_FORCE_BREACH", false],
	107: ["VFX_IMP_SUPPRESS_FORCE", "suppression", "FORCE_POWER_SUPRESS_FORCE", false],
	108: ["VFX_PRO_RESIST_ELEMENTS", "energy", "FORCE_POWER_RESIST_COLD_HEAT_ENERGY", true],
	109: ["VFX_PRO_RESIST_FORCE", "force", "FORCE_POWER_RESIST_FORCE", true],
	110: ["VFX_PRO_RESIST_POISON", "improved_energy", "FORCE_POWER_RESIST_POISON_DISEASE_SONIC", true],
	111: ["VFX_DUR_SPEED", "burst", "FORCE_POWER_SPEED_BURST", true],
	112: ["VFX_DUR_KNIGHTS_SPEED", "knight", "FORCE_POWER_KNIGHT_SPEED", true],
}
# Spell rows: the powers by constant name, plus a medpac-like item power.
const MEDPAC_ROW := 90
const SPELLS := {
	4: "FORCE_POWER_CURE", 90: "ITEM_ABILITY_MED_PACK",
	3: "FORCE_POWER_HEAL", 14: "FORCE_POWER_FORCE_MIND", 11: "FORCE_POWER_SPEED_BURST", 8: "FORCE_POWER_RESIST_FORCE",
	15: "FORCE_POWER_KNIGHT_MIND", 16: "FORCE_POWER_MIND_MASTERY", 9: "FORCE_POWER_SUPRESS_FORCE", 10: "FORCE_POWER_FORCE_BREACH",
	5: "FORCE_POWER_RESIST_COLD_HEAT_ENERGY", 6: "FORCE_POWER_RESIST_POISON_DISEASE_SONIC", 12: "FORCE_POWER_KNIGHT_SPEED",
}

var _failures := 0
var _tick := 100
var _action := 0
var _kept := 500


class StubWorld extends Node:
	var positions := {1: Vector3(0, 0, 0), 2: Vector3(5, 0, 0)}

	func entity_index_for_id(index: int, generation: int) -> int:
		return index if generation == 0 and positions.has(index) else -1

	func entity_alive(i: int) -> bool:
		return positions.has(i)

	func interpolated_position(i: int) -> Vector3:
		return positions.get(i, Vector3.ZERO)

	func audio_clock_held() -> bool:
		return false

	func core_point_m(x: int, y: int, z: int) -> Vector3:
		return Vector3(x, z, -y) / 1000.0

	func spell_constant_name(spell: int) -> String:
		return str(SPELLS.get(spell, ""))

	func spell_of_constant(name: String) -> int:
		for k in SPELLS:
			if SPELLS[k] == name:
				return int(k)
		return -1

	func spell_side(_spell: int) -> String:
		return "light"

	func visual_effect_name(effect: int) -> String:
		return str(ROWS[effect][0]) if ROWS.has(effect) else ""

	func visual_effect_model(_effect: int) -> String:
		return ""


class StubModule extends Node3D:
	var holders := {}

	func get_entity_node(i: int) -> Node3D:
		return holders.get(i)


var world: StubWorld
var module: StubModule
var power: Node
var vfx: Node


func _ready() -> void:
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("fx_rows_light FAIL: %s" % what)


func _id(i: int) -> Variant:
	return {"index": i, "generation": 0} if i >= 0 else null


func _frames(n: int) -> void:
	for f in n:
		_tick += 1
		power.step(DT, false)


func _settle(limit := 900) -> int:
	for f in limit:
		if power.live_looks() == 0:
			return f
		_frames(1)
	return limit


func _look(look_id: String) -> Node:
	for n in power.get_children():
		if str(n.get("look_id")) == look_id:
			return n
	return null


func _designed(look_id: String) -> int:
	return int(power.stats().designed.get(look_id, 0))


# A script visual on creature `e` through the content player (which asks the runner first).
func _visual(effect: int, e: int, extra := {}) -> void:
	var p := {"effect": effect, "entity": _id(e), "permanent": false, "ticks": 0}
	p.merge(extra, true)
	vfx.ingest([{"Presentation": {"change": {"VisualEffectOnObject": p}}}])


func _replaced() -> int:
	return int(vfx.stats().designed_replaced)


func _remove(target: int, effect: int) -> void:
	power.ingest([{"EffectRemoved": {"tick": _tick, "target": _id(target), "effect": effect, "kind": "Stunned", "reason": "Removed"}}])
	vfx.ingest([{"EffectRemoved": {"tick": _tick, "target": _id(target), "effect": effect, "kind": "Stunned", "reason": "Removed"}}])


func _row_test(effect: int) -> void:
	var row: Array = ROWS[effect]
	var look_id := str(row[1])
	var lasting := bool(row[3])
	var n0 := _designed(look_id)
	var r0 := _replaced()
	var rl0 := int(power.stats().row_looks)
	# Medpac rows and Cure carry a cause test below; here no cause at all (Cure is not drawn without its cause).
	if effect == 102:
		_visual(effect, 2)
		_check(_designed(look_id) == n0 and _replaced() == r0, "cure with no cause keeps the content visual")
		return
	_visual(effect, 2)
	_check(_designed(look_id) == n0 + 1 and int(power.stats().row_looks) == rl0 + 1, "%s makes the %s look" % [row[0], look_id])
	_check(_replaced() == r0 + 1, "%s: the content visual is replaced" % row[0])
	var look := _look(look_id)
	_check(look != null and look.target_only(), "%s: the look is target only" % row[0])
	if look != null:
		_check(look.get("gather") == null, "%s: nothing gathers at a caster's hand" % row[0])
		var t: Variant = look.get("tether")
		_check(t == null, "%s: no tether from a caster" % row[0])
	_frames(30)
	_check(_settle() < 900, "%s: the look ends (no hold)" % row[0])
	_frames(70)
	_check(power.live_looks() == 0, "%s: nothing live afterwards" % row[0])
	# A kept (lasting) row holds until its effect is removed.
	if lasting:
		_kept += 1
		_visual(effect, 2, {"kept": _kept, "permanent": true})
		_frames(180)
		_check(power.live_looks() == 1, "%s: a kept row holds past the first seconds" % row[0])
		_remove(2, _kept)
		_check(_settle() < 900, "%s: the kept row ends with its effect" % row[0])
		_frames(70)
		_check(power.live_looks() == 0, "%s: nothing live after the hold" % row[0])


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
	vfx = VISUAL_FX.new()
	add_child(vfx)
	vfx.setup(world, module)
	vfx.designed = power

	REGISTRY.reload()
	for effect in ROWS:
		var row: Array = ROWS[effect]
		var info := REGISTRY.row_look_of(str(row[0]))
		_check(str(info.get("look", "")) == str(row[1]) and str(info.get("power", "")) == str(row[2]), "%s is a row of %s" % [row[0], row[1]])

	# Tier 0: nothing happens.
	MODERN_FX.tier = MODERN_FX.OFF
	MODERN_FX.version += 1
	_visual(101, 2)
	_frames(10)
	_check(power.live_looks() == 0 and _replaced() == 0 and int(power.stats().row_looks) == 0, "tier 0: no row look, nothing replaced")

	MODERN_FX.tier = 3
	MODERN_FX.version += 1
	for effect in ROWS:
		_row_test(int(effect))

	# Cure: a medpac's cause keeps the content look; the Cure power's own cause makes the look.
	var n0 := _designed("cure")
	var r0 := _replaced()
	var oc0 := int(power.stats().row_other_cause)
	_visual(102, 2, {"spell": MEDPAC_ROW, "creator": _id(1)})
	_check(_designed("cure") == n0 and _replaced() == r0, "cure from a medpac is not replaced")
	_check(int(power.stats().row_other_cause) == oc0 + 1, "cure from a medpac counts row_other_cause")
	_visual(102, 2, {"spell": 4, "creator": _id(1)})
	_check(_designed("cure") == n0 + 1 and _replaced() == r0 + 1, "cure with the Cure power as its cause (no live cast) makes the cure look")
	_check(_settle() < 900, "that cure look ends")
	_frames(70)

	# A row whose live cast exists makes no extra row look.
	var rl0 := int(power.stats().row_looks)
	_action += 1
	power.ingest([{"CastStarted": {"tick": _tick, "action": _action, "caster": _id(1), "spell": 14, "target": _id(2),
		"location": null, "cost": 5, "impact_tick": _tick + 15, "end_tick": _tick + 45}}])
	_frames(3)
	var casts_live: int = power.live_looks()
	_visual(103, 2, {"spell": 14, "creator": _id(1)})
	_check(int(power.stats().row_looks) == rl0 and power.live_looks() == casts_live, "a row with a live cast of its cause makes no extra look")
	_check(casts_live == 1, "the cast itself made one look")
	power.ingest([{"CastCancelled": {"tick": _tick, "action": _action, "caster": _id(1), "spell": 14}}])
	_settle()

	if _failures == 0:
		print("FX_ROWS_LIGHT_OK")
		get_tree().quit(0)
	else:
		print("FX_ROWS_LIGHT_FAILED %d" % _failures)
		get_tree().quit(1)
