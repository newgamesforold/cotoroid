# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the dark families' and the droid family's visual rows (ADR-0062 V4/V5): a script
# visual or beam with no cast behind it (VFX_IMP_CHOKE, VFX_PRO_DRAIN and its beam, VFX_PRO_DEATH_FIELD
# and its tentacle, Fear, Horror, Insanity, VFX_PRO_AFFLICT, VFX_IMP_DROID_DISABLE, VFX_IMP_DROID_KILL
# for the Droid Destroy power only) is drawn with the family's power look, target only, and the content
# visual is replaced. Stub world and module with synthetic rows: each row makes its look, builds nothing
# at a caster's hand and ends; each beam row draws from its source and ends after its ticks; a scripted
# droid death with no cause keeps its content explosion; a kept row holds until its effect is removed; a
# row whose live cast exists makes no extra look; tier 0 does nothing. Prints FX_ROWS_DARK_OK.
extends Node

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const REGISTRY := preload("res://scripts/fx_redesign/fx_registry.gd")
const POWER_FX := preload("res://scripts/fx_redesign/power_fx.gd")
const VISUAL_FX := preload("res://scripts/visual_fx.gd")

const DT := 1.0 / 60.0
# VFX row number -> [VFX_* name, look id, FORCE_POWER_* name, lasting]
const ROWS := {
	201: ["VFX_IMP_CHOKE", "choke", "FORCE_POWER_CHOKE", true],
	202: ["VFX_PRO_DRAIN", "drain_life", "FORCE_POWER_DRAIN_LIFE", true],
	203: ["VFX_PRO_DEATH_FIELD", "death_field", "FORCE_POWER_DEATH_FIELD", true],
	204: ["VFX_IMP_FEAR", "fear", "FORCE_POWER_FEAR", false],
	205: ["VFX_IMP_HORROR", "horror", "FORCE_POWER_HORROR", false],
	206: ["VFX_IMP_INSANITY", "insanity", "FORCE_POWER_INSANITY", false],
	207: ["VFX_PRO_AFFLICT", "affliction", "FORCE_POWER_AFFLICTION", true],
	208: ["VFX_IMP_DROID_DISABLE", "droid_disable", "FORCE_POWER_DROID_DISABLE", false],
}
const KILL := 209   # VFX_IMP_DROID_KILL: only Droid Destroy's own cause draws it
# Beam rows: effect -> [VFX_* name, look id, power]
const BEAMS := {
	211: ["VFX_BEAM_DRAIN_LIFE", "drain_life", "FORCE_POWER_DRAIN_LIFE"],
	212: ["VFX_BEAM_DEATH_FIELD_TENTACLE", "death_field", "FORCE_POWER_DEATH_FIELD"],
}
const OTHER_NAMES := {209: "VFX_IMP_DROID_KILL", 220: "VFX_PRO_DROID_DISABLE"}
# A row whose nwscript.nss constant differs from its visualeffects.2da label (K1CP's droid rows): the label matches.
const LABELS := {220: "VFX_IMP_DROID_DISABLE"}
# Spell rows (synthetic).
const SPELLS := {
	1: "FORCE_POWER_CHOKE", 2: "FORCE_POWER_DRAIN_LIFE", 3: "FORCE_POWER_DEATH_FIELD", 4: "FORCE_POWER_FEAR", 5: "FORCE_POWER_HORROR",
	6: "FORCE_POWER_INSANITY", 7: "FORCE_POWER_AFFLICTION", 8: "FORCE_POWER_DROID_DISABLE", 9: "FORCE_POWER_DROID_DESTROY",
}
const DROID_DESTROY_ROW := 9
const CHOKE_ROW := 1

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
		return "dark"

	func visual_effect_name(effect: int) -> String:
		if ROWS.has(effect):
			return str(ROWS[effect][0])
		if BEAMS.has(effect):
			return str(BEAMS[effect][0])
		return str(OTHER_NAMES.get(effect, ""))

	func visual_effect_label(effect: int) -> String:
		return str(LABELS.get(effect, ""))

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
		printerr("fx_rows_dark FAIL: %s" % what)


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


func _stat(key: String) -> int:
	return int(power.stats().get(key, 0))


func _replaced() -> int:
	return int(vfx.stats().get("designed_replaced", 0))


func _present(change: Dictionary) -> void:
	vfx.ingest([{"Presentation": {"tick": _tick, "change": change}}])


func _visual(effect: int, e: int, extra := {}) -> void:
	var p := {"effect": effect, "entity": _id(e), "kept": null, "permanent": false, "ticks": 0, "spell": -1, "creator": null}
	p.merge(extra, true)
	_present({"VisualEffectOnObject": p})


func _beam(effect: int, src: int, dst: int, ticks: int, extra := {}) -> void:
	var p := {"effect": effect, "source": _id(src), "target": _id(dst), "ticks": ticks, "spell": -1, "creator": null}
	p.merge(extra, true)
	_present({"Beam": p})


func _remove(target: int, effect: int) -> void:
	var ev := {"EffectRemoved": {"tick": _tick, "target": _id(target), "effect": effect, "kind": "Stunned", "reason": "Removed"}}
	power.ingest([ev])
	vfx.ingest([ev])


# Nothing built at a caster's hand: no gather, curl, pinch, thread or beam bolt.
func _no_caster_parts(look: Node, label: String) -> void:
	for key in ["gather", "curl", "curls", "pinch", "thread", "glow", "bolt"]:
		var v: Variant = look.get(key)
		var empty: bool = v == null or (v is Array and (v as Array).is_empty())
		_check(empty, "%s: no %s at a caster" % [label, key])
	var pulls: Variant = look.get("pulls")
	if pulls is Dictionary:
		for p in (pulls as Dictionary).values():
			_check(p.bolt == null, "%s: no bolt from a hand" % label)


func _row_test(effect: int) -> void:
	var row: Array = ROWS[effect]
	var look_id := str(row[1])
	var lasting := bool(row[3])
	var n0 := _designed(look_id)
	var r0 := _replaced()
	var rl0 := _stat("row_looks")
	_visual(effect, 2)
	_check(_designed(look_id) == n0 + 1 and _stat("row_looks") == rl0 + 1, "%s makes the %s look" % [row[0], look_id])
	_check(_replaced() == r0 + 1, "%s: the content visual is replaced" % row[0])
	var look := _look(look_id)
	_check(look != null and look.target_only() and not look.from_beam(), "%s: the look is target only" % row[0])
	if look != null:
		_check(int(look.cast.caster) == 2 and int(look.cast.target) == 2, "%s: caster and target are the creature" % row[0])
		_frames(6)
		_no_caster_parts(look, str(row[0]))
	_frames(30)
	_check(_settle() < 900, "%s: the look ends (no hold)" % row[0])
	_frames(70)
	_check(power.live_looks() == 0, "%s: nothing live afterwards" % row[0])
	# A kept row holds until its effect is removed.
	if lasting:
		_kept += 1
		_visual(effect, 2, {"kept": _kept, "permanent": true})
		_frames(300)
		_check(power.live_looks() == 1, "%s: a kept row holds past the first seconds" % row[0])
		_remove(2, _kept)
		_check(_settle() < 900, "%s: the kept row ends with its effect" % row[0])
		_frames(70)
		_check(power.live_looks() == 0, "%s: nothing live after the hold" % row[0])


func _beam_test(effect: int) -> void:
	var row: Array = BEAMS[effect]
	var look_id := str(row[1])
	var n0 := _designed(look_id)
	var rb := _stat("row_beams")
	var rep := _replaced()
	_beam(effect, 1, 2, 90)
	_frames(6)
	_check(_stat("row_beams") == rb + 1 and _designed(look_id) == n0 + 1, "%s makes the %s look" % [row[0], look_id])
	_check(_replaced() == rep + 1, "%s beam is claimed" % row[0])
	var look := _look(look_id)
	_check(look != null and look.from_beam() and not look.target_only(), "%s: the look is from the beam" % row[0])
	if look != null:
		_check(int(look.cast.caster) == 1 and int(look.cast.target) == 2, "%s: from the source to the target" % row[0])
		var pulls: Variant = look.get("pulls")
		_check(pulls is Dictionary and (pulls as Dictionary).has(2) and (pulls as Dictionary)[2].bolt != null, "%s: the bolt runs from the source" % row[0])
	_frames(60)
	_check(power.live_looks() == 1, "%s still on at 1 s of 1.5 s" % row[0])
	_check(_settle() < 900, "%s: the look ends after its ticks" % row[0])
	_frames(70)
	_check(power.live_looks() == 0, "%s: nothing live afterwards" % row[0])
	# A kept beam holds until its effect goes.
	_kept += 1
	_beam(effect, 1, 2, 0, {"kept": _kept, "permanent": true})
	_frames(300)
	_check(power.live_looks() == 1, "%s: a kept beam holds" % row[0])
	_remove(2, _kept)
	_check(_settle() < 900, "%s: the kept beam ends with its effect" % row[0])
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
	vfx = VISUAL_FX.new()
	add_child(vfx)
	vfx.setup(world, module)
	vfx.designed = power

	REGISTRY.reload()
	for effect in ROWS:
		var row: Array = ROWS[effect]
		var info := REGISTRY.row_look_of(str(row[0]))
		_check(str(info.get("look", "")) == str(row[1]) and str(info.get("power", "")) == str(row[2]), "%s is a row of %s" % [row[0], row[1]])
	for effect in BEAMS:
		var row: Array = BEAMS[effect]
		var info := REGISTRY.row_look_of(str(row[0]))
		_check(str(info.get("look", "")) == str(row[1]) and str(info.get("power", "")) == str(row[2]), "%s is a row of %s" % [row[0], row[1]])
	var kill_info := REGISTRY.row_look_of("VFX_IMP_DROID_KILL")
	_check(str(kill_info.get("look", "")) == "droid_destroy" and (kill_info.get("causes", []) as Array).has("FORCE_POWER_DROID_DESTROY"),
		"VFX_IMP_DROID_KILL is a row of droid_destroy, for Droid Destroy's own cause only")

	# Tier 0: nothing happens.
	MODERN_FX.tier = MODERN_FX.OFF
	MODERN_FX.version += 1
	_visual(201, 2)
	_beam(211, 1, 2, 60)
	_frames(10)
	_check(power.live_looks() == 0 and _replaced() == 0 and _stat("row_looks") == 0 and _stat("row_beams") == 0, "tier 0: no row look, nothing replaced")

	MODERN_FX.tier = 3
	MODERN_FX.version += 1
	for effect in ROWS:
		_row_test(int(effect))
	for effect in BEAMS:
		_beam_test(int(effect))

	# A scripted droid death (no cause) keeps its content explosion; Droid Destroy's own cause draws the look.
	var n0 := _designed("droid_destroy")
	var r0 := _replaced()
	var oc0 := _stat("row_other_cause")
	_visual(KILL, 2)
	_check(_designed("droid_destroy") == n0 and _replaced() == r0, "a scripted droid death is not replaced")
	_check(_stat("row_other_cause") == oc0 + 1, "a scripted droid death counts row_other_cause")
	_visual(KILL, 2, {"spell": DROID_DESTROY_ROW, "creator": _id(1)})
	_check(_designed("droid_destroy") == n0 + 1 and _replaced() == r0 + 1, "Droid Destroy as the cause (no live cast) makes the droid_destroy look")
	var dl := _look("droid_destroy")
	_check(dl != null and dl.target_only() and dl.get("thread") == null and dl.get("gather") == null, "that look is target only, nothing at a hand")
	_check(_settle() < 900, "that look ends")
	_frames(70)

	# A row known by a constant other than its label is found by the label.
	var dd0 := _designed("droid_disable")
	var rr0 := _replaced()
	_visual(220, 2)
	_check(_designed("droid_disable") == dd0 + 1 and _replaced() == rr0 + 1, "a row whose constant differs from its label is matched by the label")
	_settle()
	_frames(70)

	# A row whose live cast exists makes no extra look.
	var rl0 := _stat("row_looks")
	var rb0 := _stat("row_beams")
	_action += 1
	vfx.ingest([{"CastStarted": {"tick": _tick, "action": _action, "caster": _id(1), "spell": CHOKE_ROW, "target": _id(2),
		"location": null, "cost": 5, "impact_tick": _tick + 15, "end_tick": _tick + 45}}])
	_frames(3)
	var casts_live: int = power.live_looks()
	_visual(201, 2, {"spell": CHOKE_ROW, "creator": _id(1)})
	_check(_stat("row_looks") == rl0 and _stat("row_beams") == rb0 and power.live_looks() == casts_live, "a row with a live cast of its cause makes no extra look")
	_check(casts_live == 1, "the cast itself made one look")
	power.ingest([{"CastCancelled": {"tick": _tick, "action": _action, "caster": _id(1), "spell": CHOKE_ROW}}])
	_settle()

	if _failures == 0:
		print("FX_ROWS_DARK_OK")
		get_tree().quit(0)
	else:
		print("FX_ROWS_DARK_FAILED %d" % _failures)
		get_tree().quit(1)
