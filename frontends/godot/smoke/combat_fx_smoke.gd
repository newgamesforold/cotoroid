# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke test of the combat feedback node (scripts/combat_fx.gd, session
# 40b): synthetic step-event JSON, a stub world and a stub module, no game
# content. The presentation clock is driven by hand through tick_frame().
# Checks: effects appear only when the clock reaches hit_tick; a ranged bolt
# exists before hit_tick and is gone after it; a held clock defers spawning and
# freezes live effects; damage numbers obey the setting; the resolver
# (combat_fx) is used when the world has it and the wield/clip fallback when it
# has not; cue signals fire at the right moments; everything is freed after its
# lifetime and by reset. adds: combat_fx_ex (a creature weapon
# resolves with its attacker), a bolt and a muzzle flash from content models (a
# stub module hands out synthetic boxes), their orientation along the flight, the
# procedural fallback and the once-only failure count when a model is missing or
# too big, hook-node preference (bullethook, impact_bolt, impact, deflecthook,
# lightsaberhook, weapon node; synthetic Node3D names), and the cue to sound
# mapping of scripts/combat_sound.gd: shot at the launch, swing 12 ticks before
# hit_tick (clamped to the round start), hit/impact at hit_tick, the parry
# choice, deterministic variants, the held clock and mute. adds:
# bolts and flashes drawn from a model's own `single` and `explosion` emitters
# (scripts/emitters.gd `fx_attach`; a synthetic emitter scene and texture written
# to user://), the quads lying along the flight, motion-blur length, colour,
# the cached material, the tip at the head, the procedural fallback for a model
# that draws nothing, the size and length clamps and their counter. With
# COTOROID_FX_REAL_MODELS (resrefs, at run time) it also loads those models from
# the configured asset cache and prints how many draw (counts only). Prints
# COMBAT_FX_SMOKE_OK.
extends Node

const COMBAT_FX := preload("res://scripts/combat_fx.gd")
const COMBAT_SOUND := preload("res://scripts/combat_sound.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")

var _failures := 0
var _cues: Array = []


class StubWorld extends Node:
	signal step_events(events_json: String)
	var alive := {0: true, 1: true}

	func audio_tick() -> int:
		return 0

	func audio_clock_held() -> bool:
		return false

	func audio_install_serial() -> int:
		return 0

	func entity_index_for_id(index: int, _generation: int) -> int:
		return index if alive.has(index) else -1

	func entity_alive(index: int) -> bool:
		return alive.get(index, false)

	func interpolated_position(index: int) -> Vector3:
		return Vector3(10.0 * index, 0.0, 0.0)


class StubWorldFx extends StubWorld:
	func combat_fx(base_item: int, _target_id: int) -> Dictionary:
		return {"ranged": base_item == 77, "projectile_color": Color(0.2, 0.6, 1.0)}


class StubWorldEx extends StubWorld:
	var calls: Array = []
	var table := {}

	func _init() -> void:
		alive[2] = true

	func combat_fx_ex(base_item: int, attacker_id: int, target_id: int) -> Dictionary:
		calls.append([base_item, attacker_id, target_id])
		return table.get(base_item, {}).duplicate(true)


class StubSink extends Node:
	var plays: Array = []
	var fx: Node
	var mute := false

	func play_combat_cue(resref: String, position: Vector3) -> bool:
		if mute:
			return false
		plays.append({"resref": resref, "pos": position, "now": fx.stats().now})
		return true


class StubModule extends Node3D:
	var nodes := {}
	var weapons := {}

	func add_entity(index: int) -> void:
		var holder := Node3D.new()
		var mesh := MeshInstance3D.new()
		var box := BoxMesh.new()
		box.size = Vector3(0.5, 1.8, 0.5)
		mesh.mesh = box
		mesh.position = Vector3(0.0, 0.9, 0.0)
		holder.add_child(mesh)
		add_child(holder)
		holder.global_position = Vector3(10.0 * index, 0.0, 0.0)
		nodes[index] = holder

	func get_entity_node(i: int) -> Node3D:
		return nodes.get(i)

	func get_entity_weapon_node(i: int, left: bool) -> Node3D:
		return null if left else weapons.get(i)

	# A named Node3D under the entity's node (a hook), at a local offset.
	func add_hook(index: int, hook_name: String, local: Vector3) -> void:
		var hook := Node3D.new()
		hook.name = hook_name
		nodes[index].add_child(hook)
		hook.position = local

	# A weapon node at a global position, with an optional hook child.
	func add_weapon(index: int, at: Vector3, hook_name: String, hook_local: Vector3) -> void:
		var weapon := Node3D.new()
		add_child(weapon)
		weapon.global_position = at
		if hook_name != "":
			var hook := Node3D.new()
			hook.name = hook_name
			weapon.add_child(hook)
			hook.position = hook_local
		weapons[index] = weapon


# A module with the asset-cache loader of module.gd: a box of a given size, or null.
class StubModuleLoader extends StubModule:
	var models := {}

	func instance_model(resref: String) -> Node3D:
		if not models.has(resref):
			return null
		if models[resref] is Callable:
			return models[resref].call()
		var root := Node3D.new()
		if models[resref] is String:
			# "particles": a drawn emitter only (like the game's flash and bolt models);
			# anything else: an empty tree.
			if models[resref] == "particles":
				root.add_child(CPUParticles3D.new())
			return root
		var mesh := MeshInstance3D.new()
		var box := BoxMesh.new()
		box.size = models[resref]
		mesh.mesh = box
		mesh.position = Vector3(0.0, 0.0, 0.1)  # off-centre: the pivot must centre it
		root.add_child(mesh)
		return root


func _ready() -> void:
	# This smoke checks the original drawing and the scheduling (tier 0 of modern_fx.gd); the modern
	# tiers are checked by smoke/fx_combat_smoke.gd.
	MODERN_FX.tier = MODERN_FX.OFF
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("combat_fx_smoke FAIL: %s" % what)


func _make(world: StubWorld) -> Node:
	add_child(world)
	var module := StubModule.new()
	add_child(module)
	module.add_entity(0)
	module.add_entity(1)
	var fx: Node = COMBAT_FX.new()
	add_child(fx)
	fx.set_process(false)
	fx.setup(world, module)
	fx.cue.connect(func(kind: String, _p: Vector3, info: Dictionary) -> void:
		_cues.append([kind, info]))
	return fx


func _attack(start: int, hit_tick: int, hit: bool, critical: bool, weapon: Variant, extra: Dictionary = {}) -> Array:
	var attacker := {"index": 0, "generation": 0}
	var target := {"index": 1, "generation": 0}
	var events: Array = [{"AttackResolved": {
		"tick": start, "action": start, "attacker": attacker, "target": target, "round": 1,
		"hit": hit, "threat": critical, "critical": critical, "weapon": weapon,
		"hit_tick": hit_tick, "round_end": start + 180,
	}}]
	var visual := {
		"tick": start, "action": start, "attacker": attacker, "target": target, "round": 1,
		"attacker_wield": 2, "defender_wield": 2, "attack_clip": "m2a1", "attack_ticks": 40,
		"hit_tick": hit_tick, "reaction": null, "paired": false,
	}
	visual.merge(extra, true)
	events.append({"CombatRoundVisual": visual})
	return events


func _ended(action: int, tick: int, reason: Variant) -> Dictionary:
	return {"AttackEnded": {
		"tick": tick, "action": action, "actor": {"index": 0, "generation": 0},
		"target": {"index": 1, "generation": 0}, "rounds": 1, "reason": reason,
	}}


# Presentation time `t` (ticks) as a tick_frame call.
func _at(fx: Node, t: float, held: bool = false) -> void:
	var tick := int(floor(t)) + 1
	fx.tick_frame(tick, t - floor(t), held)


func _kinds() -> Array:
	return _cues.map(func(c: Array) -> String: return c[0])


func _run() -> void:
	var world := StubWorld.new()
	var fx := _make(world)

	# ---- ranged hit through the wield fallback (no combat_fx on the world) ----
	_check(not world.has_method("combat_fx"), "stub has no combat_fx")
	_at(fx, 10.0)
	fx.ingest(_attack(10, 40, true, false, "Unarmed", {"attacker_wield": 5, "attack_clip": "b5a1"}))
	_at(fx, 10.0)
	_check(fx.stats().bolt_nodes == 0 and fx.stats().live == 0, "nothing before the bolt launches")
	_at(fx, 30.0)
	_check(fx.stats().bolt_nodes == 1, "bolt exists before hit_tick (t=30)")
	_check(fx.stats().live == 1, "only the muzzle flash is live before hit_tick")
	_at(fx, 39.5)
	_check(fx.stats().bolt_nodes == 2, "two bolts still flying at t=39.5")
	_check(_kinds().has("shot") and not _kinds().has("hit"), "shot cue fired, hit cue not yet")
	_at(fx, 40.0)
	_check(fx.stats().bolt_nodes == 1, "the first bolt is gone at hit_tick, the second is still in flight")
	_check(fx.stats().live >= 1 and _kinds().has("hit"), "hit effect and cue at hit_tick")
	_at(fx, 40.0 + fx.SECOND_BOLT_TICKS)
	_check(fx.stats().bolt_nodes == 0, "the second bolt arrives SECOND_BOLT_TICKS after the first")
	_check(_kinds().count("hit") == 1 and _kinds().count("shot") == 1, "one impact and one shot cue for the exchange (the second bolt adds none)")
	_at(fx, 40.0 + 40.0)
	_check(fx.stats().live == 0 and fx.stats().nodes == 0, "everything freed after the lifetime (ranged hit)")

	# ---- melee hit: no bolt, swing cue at the start, hit at hit_tick ----
	_cues.clear()
	_at(fx, 100.0)
	fx.ingest(_attack(100, 130, true, false, {"Item": {"base_item": 3}}))
	_at(fx, 100.0)
	_check(_kinds() == [] and fx.stats().bolts == 0, "melee: no bolt, swing not yet at the round start")
	_at(fx, 117.9)
	_check(_kinds() == [], "melee: no swing cue before the lead window")
	_at(fx, 118.0)
	_check(_kinds() == ["swing"], "melee: swing cue 12 ticks before hit_tick")
	_at(fx, 129.5)
	_check(fx.stats().live == 0, "melee: no effect before hit_tick")
	_at(fx, 130.0)
	_check(fx.stats().live >= 1 and _kinds().has("hit"), "melee: hit effect at hit_tick")
	_at(fx, 200.0)
	_check(fx.stats().nodes == 0, "melee effects freed")

	# ---- held clock: nothing spawns while held, live effects freeze ----
	_cues.clear()
	_at(fx, 299.0)
	fx.ingest(_attack(299, 300, true, false, {"Item": {"base_item": 3}}))
	fx.tick_frame(301, 0.5, true)  # held: the clock does not move
	fx.tick_frame(301, 0.9, true)
	_check(fx.stats().live == 0 and fx.stats().pending >= 1, "held clock defers spawning")
	_at(fx, 300.0)
	_check(fx.stats().live >= 1, "released: spawns at hit_tick")
	var age_now: float = fx.stats().now
	fx.tick_frame(301, 0.99, true)
	_check(fx.stats().live >= 1 and is_equal_approx(fx.stats().now, age_now), "held clock freezes live effects")
	_at(fx, 400.0)
	_check(fx.stats().nodes == 0, "freed after release and time passing")

	# ---- damage numbers ----
	var number_event := {"Damaged": {
		"tick": 500, "target": {"index": 1, "generation": 0}, "source": {"index": 0, "generation": 0},
		"cause": {"Attack": 1}, "amount": 12, "damage_type": 1, "applied": 12, "prevented": null, "hit_points": 3,
	}}
	_at(fx, 490.0)
	fx.ingest([number_event])
	_at(fx, 499.0)
	_check(fx.stats().numbers == 0, "number waits for its tick")
	_at(fx, 500.0)
	_check(fx.stats().numbers == 1, "number appears at its tick")
	var plain_size := _label_size(fx)
	_at(fx, 500.0 + 40.0)
	_check(fx.stats().numbers == 1, "number still up before its lifetime ends")
	_at(fx, 500.0 + 61.0)
	_check(fx.stats().numbers == 0 and fx.stats().nodes == 0, "number freed after about a second")
	fx.set_damage_numbers(false)
	_at(fx, 600.0)
	fx.ingest([number_event.duplicate(true)])
	_at(fx, 700.0)
	_check(fx.stats().numbers == 0 and fx.stats().pending == 0, "no number when the setting is off")
	fx.set_damage_numbers(true)

	# A critical hit: bigger accent and a bigger, different number.
	_cues.clear()
	var crit := _attack(800, 810, true, true, {"Item": {"base_item": 3}})
	var crit_damage: Dictionary = number_event.duplicate(true)
	crit_damage.Damaged.tick = 810
	crit.append(crit_damage)
	_at(fx, 800.0)
	fx.ingest(crit)
	_at(fx, 810.0)
	_check(_kinds().has("critical"), "critical cue at hit_tick")
	_check(fx.stats().numbers == 1 and _label_size(fx) > plain_size, "critical number is bigger")
	_at(fx, 900.0)
	_check(fx.stats().nodes == 0, "critical effects freed")

	# ---- ranged miss: bolt flies past (still there just after hit_tick) ----
	_cues.clear()
	_at(fx, 1000.0)
	fx.ingest(_attack(1000, 1040, false, false, "Unarmed", {"attacker_wield": 7}))
	_at(fx, 1039.0)
	_check(fx.stats().bolt_nodes == 2, "miss: both bolts in flight")
	_at(fx, 1041.0)
	_check(fx.stats().bolt_nodes == 2 and _kinds().has("miss"), "miss: both bolts fly on past the target")
	_at(fx, 1200.0)
	_check(fx.stats().nodes == 0, "miss: everything freed")

	# ---- ranged parry: spark and a glancing bolt ----
	_cues.clear()
	var parry_reaction := {"clip": "x", "start_tick": 1200, "ticks": 20, "kind": "Parry"}
	_at(fx, 1200.0)
	var scheduled_before: int = fx.stats().bolt_counts.scheduled
	fx.ingest(_attack(1200, 1240, false, false, "Unarmed", {"attacker_wield": 5, "reaction": parry_reaction}))
	_at(fx, 1240.0)
	_check(_kinds().has("parry"), "parry cue at hit_tick")
	_at(fx, 1244.0)
	_check(fx.stats().bolt_nodes == 1, "parry: a deflected bolt glances off")
	_check(fx.stats().bolt_counts.scheduled == scheduled_before + 1, "parry: one bolt, not two")
	_at(fx, 1400.0)
	_check(fx.stats().nodes == 0, "parry: everything freed")

	# ---- the attack ends before the shot: nothing leaves the barrel and nothing lands ----
	_cues.clear()
	_at(fx, 1410.0)
	fx.ingest(_attack(1410, 1450, false, false, "Unarmed", {"attacker_wield": 5}))
	_at(fx, 1411.0)
	fx.ingest([_ended(1410, 1412, "ActorDead")])
	_at(fx, 1460.0)
	_check(_cues.is_empty() and fx.stats().nodes == 0 and fx.stats().bolts == 0, "the dead do not shoot")
	fx.ingest(_attack(1460, 1490, true, false, {"Item": {"base_item": 3}}))
	fx.ingest([_ended(1460, 1462, {"Cancelled": "ClearAllActions"})])
	_at(fx, 1500.0)
	_check(_cues.is_empty() and fx.stats().nodes == 0, "a blow that is cut short does not land")

	# ---- a bolt in the air flies on, and so does a burst that has killed its target ----
	fx.ingest(_attack(1500, 1540, true, false, "Unarmed", {"attacker_wield": 5}))
	_at(fx, 1535.0)
	_check(fx.stats().bolt_nodes >= 1, "the bolt is in the air")
	fx.ingest([_ended(1500, 1535, "ActorDead")])
	_at(fx, 1540.0)
	_check(_kinds().has("hit"), "a bolt in the air still lands after its shooter died")
	_at(fx, 1600.0)
	_cues.clear()
	fx.ingest(_attack(1600, 1640, true, false, "Unarmed", {"attacker_wield": 5}))
	fx.ingest([_ended(1600, 1602, "TargetDead")])
	_at(fx, 1635.0)
	_check(_kinds().has("shot"), "a burst goes on after it has killed")
	_at(fx, 1700.0)
	_check(fx.stats().nodes == 0, "attacks that ended: everything freed")

	# ---- a returned bolt: one bolt back to the shooter, then gone ----
	_cues.clear()
	_at(fx, 1500.0)
	var deflected_before: int = fx.stats().bolt_counts.deflected
	var returned := _attack(1500, 1540, false, false, "Unarmed", {"attacker_wield": 5, "reaction": parry_reaction})
	returned[0].AttackResolved["bolt_returns"] = true
	fx.ingest(returned)
	_at(fx, 1540.0)
	_at(fx, 1541.0)
	_check(fx.stats().bolt_nodes == 1, "returned: the bolt flies back")
	_check(fx.stats().bolt_counts.deflected == deflected_before + 1, "returned: counted as a deflection")
	_check(_kinds().count("shot") == 1, "returned: no second shot cue")
	_at(fx, 1700.0)
	_check(fx.stats().nodes == 0, "returned: everything freed")

	# ---- stale target: no effect, no error ----
	_at(fx, 1500.0)
	var stale := _attack(1500, 1510, true, false, "Unarmed")
	stale[0].AttackResolved.target = {"index": 9, "generation": 0}
	fx.ingest(stale)
	_at(fx, 1520.0)
	_check(fx.stats().nodes == 0 and fx.stats().live == 0, "entity without a node: nothing spawned")

	# ---- cutscene attack ----
	_cues.clear()
	_at(fx, 1600.0)
	fx.ingest([{"CutsceneAttack": {
		"tick": 1600, "attacker": {"index": 0, "generation": 0}, "target": {"index": 1, "generation": 0},
		"animation": 1, "result": 2, "damage": 5, "hit_tick": 1610,
	}}])
	_at(fx, 1610.0)
	_check(_kinds() == ["critical"] and fx.stats().live >= 1, "cutscene attack shows its (critical) hit")
	_at(fx, 1700.0)
	_check(fx.stats().nodes == 0, "cutscene effects freed")

	# ---- reset frees what is scheduled and live ----
	_at(fx, 1800.0)
	fx.ingest(_attack(1800, 1830, true, false, "Unarmed", {"attacker_wield": 5}))
	_at(fx, 1820.0)
	_check(fx.stats().bolt_nodes == 1, "bolt before reset")
	fx.reset()
	_check(fx.stats().nodes == 0 and fx.stats().pending == 0 and fx.stats().bolts == 0, "reset frees everything")
	# A module change event also clears.
	fx.ingest(_attack(1900, 1930, true, false, "Unarmed"))
	fx.ingest([{"ModuleChanged": {"module": "x"}}])
	_check(fx.stats().pending == 0, "ModuleChanged clears the schedule")

	# ---- the resolver, when the world has it ----
	var world2 := StubWorldFx.new()
	var fx2 := _make(world2)
	_cues.clear()
	_check(world2.has_method("combat_fx"), "stub with combat_fx")
	_at(fx2, 10.0)
	fx2.ingest(_attack(10, 40, true, false, {"Item": {"base_item": 77}}))
	_at(fx2, 30.0)
	_check(fx2.stats().bolt_nodes == 1, "resolver says ranged: bolt without a wield hint")
	_check(_cues.size() > 0 and _cues[0][1].fx.has("projectile_color"), "cue carries the resolver's dictionary")
	_at(fx2, 100.0)
	fx2.ingest(_attack(100, 130, true, false, {"Item": {"base_item": 3}}))
	_at(fx2, 120.0)
	_check(fx2.stats().bolt_nodes == 0, "resolver says melee: no bolt")
	_at(fx2, 300.0)
	_check(fx2.stats().nodes == 0, "resolver run: everything freed")

	_run_content()
	_run_fx_models()
	_run_fight_counts()
	_run_discharge()
	_run_droid_emitters()
	_run_freed_hook()

	if _failures == 0:
		print("COMBAT_FX_SMOKE_OK")
	get_tree().quit(0 if _failures == 0 else 1)


func _label_size(fx: Node) -> int:
	for child in fx.get_child(0).get_children():
		if child is Label3D:
			return (child as Label3D).font_size
	return -1


# ---- content models, hooks and sounds ----

const KEYS_LISTS := [
	"shot_sounds", "impact_sounds", "swing_sounds", "swing_short_sounds", "swing_long_sounds",
	"swing_twirl_sounds", "hit_sounds", "miss_sounds", "parry_sounds", "clash_sounds",
	"critical_sounds", "defender_parry_sounds", "defender_clash_sounds",
]


func _fx(over: Dictionary) -> Dictionary:
	var d := {
		"ranged": false, "projectile_model": "", "projectile_model_alt": "", "muzzle_flash_model": "",
		"shield_hit": false, "target_material": "", "material_guessed": false,
	}
	for k in KEYS_LISTS:
		d[k] = PackedStringArray()
	for k in over:
		d[k] = PackedStringArray(over[k]) if over[k] is Array else over[k]
	return d


func _near(a: Vector3, b: Vector3) -> bool:
	return a.distance_to(b) < 0.01


# The synthetic world: entity 0 has a weapon with a BulletHook and a
# lightsaberhook only; entity 1 has every hook; entity 2 has a weapon node and no
# hooks. Node names are mixed case on purpose.
func _content_env(with_models: bool) -> Dictionary:
	var world := StubWorldEx.new()
	world.table = {
		3: _fx({"swing_sounds": ["sw_a", "sw_b", "sw_c"], "hit_sounds": ["hit_a", "hit_b"],
			"parry_sounds": ["parry_a"], "clash_sounds": ["clash_a"]}),
		4: _fx({"swing_short_sounds": ["short_a"], "swing_long_sounds": ["long_a"],
			"hit_sounds": ["hit_c"], "critical_sounds": ["crit_a"]}),
		5: _fx({"swing_sounds": ["sw_a"], "clash_sounds": ["clash_b"]}),
		77: _fx({"ranged": true, "projectile_model": "bolt_z", "muzzle_flash_model": "flash_a",
			"shot_sounds": ["shot_a", "shot_b"], "impact_sounds": ["imp_a"],
			"defender_parry_sounds": ["dparry_a"], "defender_clash_sounds": ["dclash_a"]}),
		78: _fx({"ranged": true, "projectile_model": "bolt_x", "shot_sounds": ["shot_c"],
			"impact_sounds": ["imp_b"], "defender_clash_sounds": ["dclash_b"]}),
		79: _fx({"ranged": true, "projectile_model": "gone", "muzzle_flash_model": "gone_flash",
			"shot_sounds": ["shot_d"], "impact_sounds": ["imp_c"]}),
		80: _fx({"ranged": true, "projectile_model": "bolt_huge", "shot_sounds": ["shot_e"]}),
		81: _fx({"ranged": true, "projectile_model": "spark_p", "muzzle_flash_model": "empty_m", "shot_sounds": ["shot_f"]}),
		-1: _fx({"hit_sounds": ["natural_hit"], "swing_sounds": ["natural_swing"]}),
	}
	add_child(world)
	var module: StubModule = StubModuleLoader.new() if with_models else StubModule.new()
	add_child(module)
	for i in 3:
		module.add_entity(i)
	module.add_weapon(0, Vector3(0.3, 1.0, 0.2), "BulletHook", Vector3(0.0, 0.0, 0.5))
	module.add_hook(0, "Impact", Vector3(0.0, 1.1, 0.0))
	module.add_hook(0, "LightsaberHook", Vector3(0.1, 1.2, 0.1))
	module.add_hook(1, "Impact", Vector3(0.0, 1.0, 0.0))
	module.add_hook(1, "IMPACT_BOLT", Vector3(0.0, 1.3, 0.0))
	module.add_hook(1, "LightsaberHook", Vector3(0.4, 1.1, 0.0))
	module.add_hook(1, "DeflectHook", Vector3(0.2, 1.1, 0.0))
	module.add_weapon(2, Vector3(20.5, 1.0, 0.0), "", Vector3.ZERO)
	if with_models:
		(module as StubModuleLoader).models = {
			"bolt_z": Vector3(0.05, 0.05, 0.8), "bolt_x": Vector3(0.8, 0.05, 0.05),
			"flash_a": Vector3(0.3, 0.3, 0.3), "bolt_huge": Vector3(10.0, 0.1, 0.1),
			"spark_p": "particles", "empty_m": "empty",
		}
	var fx: Node = COMBAT_FX.new()
	add_child(fx)
	fx.set_process(false)
	fx.setup(world, module)
	var sink := StubSink.new()
	sink.fx = fx
	add_child(sink)
	var sound: Node = COMBAT_SOUND.new()
	add_child(sound)
	sound.setup(fx, sink)
	return {"world": world, "module": module, "fx": fx, "sink": sink, "sound": sound}


# An attack between two entities with an action id and round 1.
func _duel(att: int, tgt: int, action: int, start: int, hit_tick: int, hit: bool, critical: bool, base_item: int, extra: Dictionary = {}) -> Array:
	var weapon: Variant = {"Item": {"base_item": base_item}} if base_item >= 0 else "Unarmed"
	var events := _attack(start, hit_tick, hit, critical, weapon, extra)
	for e in events:
		var p: Dictionary = e.values()[0]
		p["attacker"] = {"index": att, "generation": 0}
		p["target"] = {"index": tgt, "generation": 0}
		p["action"] = action
		p["round"] = 1
	return events


func _live_models(fx: Node) -> int:
	return fx._live.filter(func(e: Dictionary) -> bool: return e.kind == "model").size()


func _run_content() -> void:
	var env := _content_env(true)
	var world: StubWorldEx = env.world
	var fx: Node = env.fx
	var sink: StubSink = env.sink
	var sound: Node = env.sound
	var plays: Array = sink.plays
	var cues: Array = []
	fx.cue.connect(func(kind: String, _p: Vector3, info: Dictionary) -> void: cues.append([kind, info]))
	var parry := {"clip": "x", "start_tick": 0, "ticks": 20, "kind": "Parry"}

	# ---- combat_fx_ex is used, with the attacker (creature weapon: base_item -1) ----
	_at(fx, 50.0)
	fx.ingest(_duel(0, 1, 5, 50, 80, true, false, -1))
	_check(world.calls == [[-1, 0, 1]], "combat_fx_ex called with (-1, attacker, target) for a creature weapon")
	_at(fx, 80.0)
	_check(plays.size() == 2 and plays[0].resref == "natural_swing" and plays[1].resref == "natural_hit", "creature weapon: swing and hit sounds resolve")
	_check(_near(plays[1].pos, Vector3(10.0, 1.0, 0.0)), "melee hit lands on the impact hook, not impact_bolt")
	_check(cues[0][1].has("action") and cues[0][1].has("round") and cues[0][1].has("hit_tick"), "cue info carries action, round and hit_tick")
	_at(fx, 200.0)
	plays.clear()

	# ---- melee: swing 12 ticks before hit_tick, hit at hit_tick, deterministic variant ----
	_at(fx, 300.0)
	fx.ingest(_duel(0, 1, 7, 300, 330, true, false, 3))
	_at(fx, 317.9)
	_check(plays.is_empty(), "no swing sound before hit_tick - 12")
	_at(fx, 318.0)
	_check(plays.size() == 1 and ["sw_a", "sw_b", "sw_c"].has(plays[0].resref) and absf(plays[0].now - 318.0) < 0.01, "swing sound at hit_tick - 12")
	_at(fx, 329.9)
	_check(plays.size() == 1, "no hit sound before hit_tick")
	_at(fx, 330.0)
	var expect_hit: String = COMBAT_SOUND.resref_for("hit", {"fx": world.table[3], "ranged": false, "action": 7, "round": 1, "hit_tick": 330})
	_check(plays.size() == 2 and plays[1].resref == expect_hit and ["hit_a", "hit_b"].has(expect_hit), "hit sound at hit_tick, chosen by the presentation hash")
	var seen := {}
	for action in 16:
		var info := {"fx": world.table[3], "ranged": false, "action": action, "round": 1, "hit_tick": 100}
		var first: String = COMBAT_SOUND.resref_for("swing", info)
		_check(first == COMBAT_SOUND.resref_for("swing", info) and first != "", "variant choice is a pure function (action %d)" % action)
		seen[first] = true
	_check(seen.size() >= 2, "variants differ across actions (%d seen)" % seen.size())
	_at(fx, 400.0)
	plays.clear()

	# ---- swing clamped to the round start ----
	_at(fx, 500.0)
	fx.ingest(_duel(0, 1, 8, 500, 505, true, false, 3))
	_at(fx, 500.0)
	_check(plays.size() == 1 and absf(plays[0].now - 500.0) < 0.01, "short round: swing not before the round start")
	_at(fx, 600.0)
	plays.clear()

	# ---- critical: critical_sounds when the table has them, else the hit sounds; swing fallbacks ----
	_at(fx, 700.0)
	fx.ingest(_duel(0, 1, 9, 700, 730, true, true, 3))
	_at(fx, 730.0)
	_check(plays.size() == 2 and ["hit_a", "hit_b"].has(plays[1].resref), "critical without critical_sounds plays a hit sound")
	_at(fx, 800.0)
	plays.clear()
	_at(fx, 900.0)
	fx.ingest(_duel(0, 1, 10, 900, 930, true, true, 4))
	_at(fx, 930.0)
	_check(plays.size() == 2 and plays[0].resref == "short_a" and plays[1].resref == "crit_a", "swing falls back to swing_short; critical plays critical_sounds")
	_at(fx, 1000.0)
	plays.clear()

	# ---- melee parry (parry_sounds, then clash_sounds) and plain miss (silent) ----
	_at(fx, 1100.0)
	fx.ingest(_duel(0, 1, 11, 1100, 1130, false, false, 3, {"reaction": parry}))
	_at(fx, 1130.0)
	_check(plays.size() == 2 and plays[1].resref == "parry_a", "melee parry plays parry_sounds")
	_check(_near(plays[1].pos, Vector3(10.2, 1.1, 0.0)), "melee parry sparks at deflecthook (preferred over lightsaberhook)")
	_at(fx, 1200.0)
	plays.clear()
	fx.ingest(_duel(0, 1, 12, 1200, 1230, false, false, 5, {"reaction": parry}))
	_at(fx, 1230.0)
	_check(plays.size() == 2 and plays[1].resref == "clash_b", "melee parry without parry_sounds plays clash_sounds")
	_at(fx, 1300.0)
	plays.clear()
	var silent_before: int = sound.silent
	fx.ingest(_duel(0, 1, 13, 1300, 1330, false, false, 3))
	_at(fx, 1330.0)
	_check(plays.size() == 1 and sound.silent == silent_before + 1, "melee miss: the swing only, no miss sound in the tables")
	_at(fx, 1400.0)
	plays.clear()

	# ---- ranged hit: model bolt and flash, shot at the launch, impact at hit_tick ----
	_at(fx, 2000.0)
	fx.ingest(_duel(0, 1, 20, 2000, 2040, true, false, 77))
	_at(fx, 2025.0)
	_check(plays.is_empty() and fx.stats().bolt_nodes == 0, "ranged: nothing before the launch (10 m at 42 m/s)")
	_at(fx, 2026.0)
	_check(plays.size() == 1 and ["shot_a", "shot_b"].has(plays[0].resref) and absf(plays[0].now - 2026.0) < 0.01, "shot sound at the launch")
	_check(_near(plays[0].pos, Vector3(0.3, 1.0, 0.7)), "launch point is the weapon's bullethook (any case)")
	_check(fx.stats().bolt_nodes == 1 and fx._bolts[0].has("model_length"), "bolt is the content model")
	_check(_live_models(fx) == 1, "muzzle flash model live after the launch")
	_at(fx, 2031.5)
	_check(fx.stats().bolt_nodes == 2 and _live_models(fx) == 2, "the second bolt is up SECOND_BOLT_TICKS behind, with its own muzzle flash")
	_check(absf(float(fx._bolts[1].launch) - float(fx._bolts[0].launch) - fx.SECOND_BOLT_TICKS) < 0.001 and absf(float(fx._bolts[1].arrive) - float(fx._bolts[0].arrive) - fx.SECOND_BOLT_TICKS) < 0.001, "the second bolt runs the first's path, SECOND_BOLT_TICKS later")
	_check(fx._bolts[1].result == fx._bolts[0].result and plays.size() == 1, "same result, and only the first bolt plays the shot")
	_at(fx, 2038.0)
	_check(_live_models(fx) == 0, "muzzle flash models gone after about 0.1 s")
	var bolt_node: Node3D = fx._bolts[0].node
	var flight: Vector3 = -bolt_node.global_transform.basis.z
	_check(flight.dot(Vector3.RIGHT) > 0.95, "bolt flies along +X toward the target (-Z of the node)")
	var mesh_z: MeshInstance3D = bolt_node.find_children("*", "MeshInstance3D", true, false)[0]
	_check(absf(mesh_z.global_transform.basis.z.dot(flight)) > 0.99, "a model with its long side along Z needs no turn")
	_check(bolt_node.global_position.x > 0.5 and bolt_node.global_position.x < 10.0, "bolt is between the muzzle and the target")
	_at(fx, 2039.9)
	_check(plays.size() == 1, "no impact sound before hit_tick")
	_at(fx, 2040.0)
	_check(plays.size() == 2 and plays[1].resref == "imp_a" and fx.stats().bolt_nodes == 1, "impact sound at hit_tick; the second bolt is still up")
	_at(fx, 2040.0 + fx.SECOND_BOLT_TICKS)
	_check(fx.stats().bolt_nodes == 0 and plays.size() == 2, "both bolts gone; the second adds no sound")
	_check(_near(plays[1].pos, Vector3(10.0, 1.3, 0.0)), "ranged hit lands on impact_bolt (preferred over impact)")
	_at(fx, 2200.0)
	_check(fx.stats().nodes == 0 and fx.stats().model_failures == 0, "model effects freed; no model failures")
	plays.clear()

	# ranged hit on a body with only `impact`, and on one with no hook at all
	_at(fx, 2300.0)
	fx.ingest(_duel(1, 0, 21, 2300, 2340, true, false, 77))
	_at(fx, 2328.0)  # step through the launch so the bolt is drawn
	_at(fx, 2340.0)
	_check(plays.size() == 2 and _near(plays[1].pos, Vector3(0.0, 1.1, 0.0)), "ranged hit without impact_bolt uses impact")
	_at(fx, 2400.0)
	plays.clear()
	_at(fx, 2500.0)
	fx.ingest(_duel(0, 2, 22, 2500, 2540, true, false, 77))
	_at(fx, 2528.0)  # step through the launch so the bolt is drawn
	_at(fx, 2540.0)
	_check(plays.size() == 2, "ranged hit on the hookless body plays")
	if plays.size() == 2:
		var chest: Vector3 = plays[1].pos
		_check(absf(chest.x - 20.0) < 0.01 and chest.y > 0.5 and chest.y < 1.9, "no hook: the chest height fallback")
	_at(fx, 2600.0)
	plays.clear()

	# a frame that jumps past the whole flight draws no bolt but still plays the shot
	_at(fx, 2700.0)
	fx.ingest(_duel(1, 0, 28, 2700, 2740, true, false, 77))
	_at(fx, 2760.0)
	var shots := 0
	for p in plays:
		if str(p.resref).begins_with("shot"):
			shots += 1
	_check(shots == 1 and plays.size() == 2 and fx.stats().bolt_nodes == 0, "skipped flight: the shot is heard, no bolt drawn")
	_at(fx, 2900.0)
	plays.clear()

	# ---- a model whose long side is along X is turned onto the flight ----
	_at(fx, 3000.0)
	fx.ingest(_duel(0, 1, 23, 3000, 3040, true, false, 78))
	_at(fx, 3030.0)
	_check(fx.stats().bolt_nodes == 1 and fx._bolts[0].has("model_length"), "second bolt model in flight")
	var bolt_x: Node3D = fx._bolts[0].node
	var flight_x: Vector3 = -bolt_x.global_transform.basis.z
	var mesh_x: MeshInstance3D = bolt_x.find_children("*", "MeshInstance3D", true, false)[0]
	_check(absf(mesh_x.global_transform.basis.x.dot(flight_x)) > 0.99 and flight_x.dot(Vector3.RIGHT) > 0.95, "long side along X is turned onto the flight direction")
	_check(absf(float(fx._bolts[0].model_length) - 0.8 * fx.BOLT_SIZE_SCALE) < 0.01, "model length is the long side, drawn at BOLT_SIZE_SCALE")
	_check(absf(mesh_x.global_transform.basis.x.length() - fx.BOLT_SIZE_SCALE) < 0.01, "a mesh bolt is scaled by BOLT_SIZE_SCALE")
	_at(fx, 3100.0)
	plays.clear()

	# ---- deflection: deflecthook, then lightsaberhook, then the weapon node ----
	_at(fx, 3200.0)
	fx.ingest(_duel(0, 1, 24, 3200, 3240, false, false, 77, {"reaction": parry}))
	_at(fx, 3228.0)  # step through the launch so the bolt is drawn
	_at(fx, 3240.0)
	_check(plays.size() == 2 and plays[1].resref == "dparry_a", "ranged parry plays defender_parry_sounds")
	_check(plays.size() == 2 and _near(plays[1].pos, Vector3(10.2, 1.1, 0.0)), "deflection at deflecthook")
	_at(fx, 3244.0)
	_check(fx.stats().bolts == 1, "deflected bolt glances off (model)")
	_at(fx, 3400.0)
	plays.clear()
	_at(fx, 3500.0)
	fx.ingest(_duel(1, 0, 25, 3500, 3540, false, false, 78, {"reaction": parry}))
	_at(fx, 3528.0)  # step through the launch so the bolt is drawn
	_at(fx, 3540.0)
	_check(plays.size() == 2 and plays[1].resref == "dclash_b", "ranged parry without defender_parry_sounds plays defender_clash_sounds")
	_check(plays.size() == 2 and _near(plays[1].pos, Vector3(0.1, 1.2, 0.1)), "deflection falls back to lightsaberhook")
	_at(fx, 3700.0)
	plays.clear()
	_at(fx, 3800.0)
	fx.ingest(_duel(0, 2, 26, 3800, 3840, false, false, 77, {"reaction": parry}))
	_at(fx, 3828.0)  # step through the launch so the bolt is drawn
	_at(fx, 3840.0)
	_check(plays.size() == 2 and _near(plays[1].pos, Vector3(20.5, 1.0, 0.0)), "deflection falls back to the weapon node")
	_at(fx, 4000.0)
	plays.clear()

	# ---- ranged miss: shot only (no miss sound in the tables) ----
	_at(fx, 4100.0)
	fx.ingest(_duel(0, 1, 27, 4100, 4140, false, false, 78))
	_at(fx, 4140.0)
	_check(plays.size() == 1 and plays[0].resref == "shot_c", "ranged miss: the shot only")
	_at(fx, 4300.0)
	plays.clear()

	# ---- missing and oversized models: procedural bolt, failure counted once per model ----
	_at(fx, 5000.0)
	fx.ingest(_duel(0, 1, 30, 5000, 5040, true, false, 79))
	_at(fx, 5030.0)
	_check(fx.stats().bolt_nodes == 1 and _is_default_streak(fx._bolts[0]), "missing model: the default streak bolt")
	var streak_mesh := (fx._bolts[0].node.get_child(0) as MeshInstance3D).mesh as QuadMesh
	_check(absf(streak_mesh.size.x - fx.DEFAULT_BOLT_WIDTH * fx.BOLT_SIZE_SCALE) < 0.0001 and absf(streak_mesh.size.y - fx.DEFAULT_BOLT_LENGTH * fx.BOLT_SIZE_SCALE) < 0.0001 and absf(float(fx._bolts[0].model_length) - fx.DEFAULT_BOLT_LENGTH * fx.BOLT_SIZE_SCALE) < 0.0001, "the default streak is drawn at BOLT_SIZE_SCALE (width and length)")
	_check(fx.stats().model_failures == 2, "missing bolt and flash models counted (2)")
	_check(plays.size() == 1 and plays[0].resref == "shot_d", "sounds still play when the model is missing")
	_at(fx, 5200.0)
	plays.clear()
	_at(fx, 5300.0)
	fx.ingest(_duel(0, 1, 31, 5300, 5340, true, false, 79))
	_at(fx, 5330.0)
	_check(fx.stats().bolt_nodes == 1 and fx.stats().model_failures == 2, "a known-bad model is not counted again")
	_at(fx, 5500.0)
	plays.clear()
	_at(fx, 5600.0)
	fx.ingest(_duel(0, 1, 32, 5600, 5640, true, false, 80))
	_at(fx, 5630.0)
	_check(fx.stats().bolt_nodes == 1 and _is_default_streak(fx._bolts[0]) and fx.stats().model_failures == 3, "oversized model: default streak bolt, counted")
	_at(fx, 5800.0)
	_check(fx.stats().nodes == 0, "fallback effects freed")
	plays.clear()
	# An emitter-only model (particles, no mesh) is used as is; an empty model is not.
	_at(fx, 5900.0)
	fx.ingest(_duel(0, 1, 33, 5900, 5940, true, false, 81))
	_at(fx, 5930.0)
	_check(fx.stats().bolt_nodes == 1 and fx._bolts[0].has("model_length") and fx.stats().model_failures == 4, "particle-only bolt model rides on the default streak; empty flash model counted (4 failures)")
	_check(fx._bolts[0].node.get_child_count() == 2 and fx._bolts[0].node.get_child(0).has_meta("keep_scale") and fx._bolts[0].node.get_child(1).name == "ProjectileFx0", "the default streak (one quad) plus the unscaled particle model")
	_at(fx, 6000.0)
	plays.clear()

	# ---- the held clock freezes sound with the effects ----
	_at(fx, 6000.0)
	fx.ingest(_duel(0, 1, 40, 6000, 6030, true, false, 3))
	fx.tick_frame(6001, 0.5, true)
	fx.tick_frame(6002, 0.9, true)
	_check(plays.is_empty(), "held clock: no sound is scheduled to start")
	_at(fx, 6018.0)
	_check(plays.size() == 1, "released: the swing sound starts")
	fx.tick_frame(6020, 0.5, true)
	_check(plays.size() == 1, "held again: the hit sound waits")
	_at(fx, 6030.0)
	_check(plays.size() == 2, "released: the hit sound starts at hit_tick")
	_at(fx, 6200.0)
	plays.clear()

	# ---- mute: nothing plays, nothing breaks ----
	sink.mute = true
	var silent_muted: int = sound.silent
	_at(fx, 6300.0)
	fx.ingest(_duel(0, 1, 41, 6300, 6330, true, false, 3))
	_at(fx, 6330.0)
	_check(plays.is_empty() and sound.silent == silent_muted + 2, "muted sink: cues are silent")
	sink.mute = false

	# ---- no instance_model on the module: procedural bolt, no failure ----
	var env2 := _content_env(false)
	var fx2: Node = env2.fx
	_at(fx2, 10.0)
	fx2.ingest(_duel(0, 1, 50, 10, 50, true, false, 77))
	_at(fx2, 40.0)
	_check(fx2.stats().bolt_nodes == 1 and _is_default_streak(fx2._bolts[0]) and fx2.stats().model_failures == 0, "module without a model loader: default streak bolt, no failure")


# ---- bolts and flashes from a model's own emitters ----

const FX_DIR := "user://combat_fx_smoke"
const FX_BOLT_SPEED := 42.0     # combat_fx.gd BOLT_SPEED
const EMITTERS := preload("res://scripts/emitters.gd")


# A converted-model look-alike: a root with the glb path meta and emitter
# nodes whose parameters sit in `extras.kotor` like the converter writes them.
# The emitter nodes are turned -90 degrees about X, like the game's bolts (the
# emitter's local Y, the game's local Z, is the flight axis -Z).
func _fx_model(emitters: Array) -> Node3D:
	var root := Node3D.new()
	root.set_meta(EMITTERS.FX_META, FX_DIR + "/model.glb")
	root.add_child(Node3D.new())
	for spec in emitters:
		var n := Node3D.new()
		n.name = spec.name
		n.rotation.x = -PI * 0.5
		n.set_meta("extras", {"kotor": {"type": "emitter", "emitter": spec.e, "static_controllers": spec.c}})
		root.add_child(n)
	return root


func _emitter(name: String, update: String, render: String, blend: String, c: Dictionary, uri: String = "fx.png") -> Dictionary:
	return {"name": name, "e": {"update": update, "render": render, "blend": blend, "chunk": "",
		"texture_uri": uri, "x_grid": 1, "y_grid": 1}, "c": c}


# The default bolt: a single streak quad, a blended pass under an additive one, no model under it.
func _is_default_streak(b: Dictionary) -> bool:
	var node: Node = b.get("node")
	if node == null or node.get_child_count() != 1 or not b.has("model_length"):
		return false
	var quad := node.get_child(0) as MeshInstance3D
	return quad != null and quad.name == "ProjectileFx0" and quad.material_override != null and quad.material_overlay != null


func _quads(node: Node) -> Array:
	return node.find_children("ProjectileFx*", "MeshInstance3D", true, false)


func _run_fx_models() -> void:
	# A tiny texture next to the "glb".
	DirAccess.make_dir_recursive_absolute(ProjectSettings.globalize_path(FX_DIR))
	var image := Image.create(8, 8, false, Image.FORMAT_RGBA8)
	image.fill(Color(1.0, 1.0, 1.0, 1.0))
	_check(image.save_png(FX_DIR + "/fx.png") == OK, "wrote the synthetic particle texture")

	var env := _content_env(true)
	var world: StubWorldEx = env.world
	var module: StubModuleLoader = env.module
	var fx: Node = env.fx
	world.table[90] = _fx({"ranged": true, "projectile_model": "fx_bolt", "muzzle_flash_model": "fx_flash"})
	world.table[91] = _fx({"ranged": true, "projectile_model": "fx_none", "muzzle_flash_model": "fx_none"})
	world.table[92] = _fx({"ranged": true, "projectile_model": "fx_big", "muzzle_flash_model": ""})
	world.table[93] = _fx({"ranged": true, "projectile_model": "fx_trail", "muzzle_flash_model": ""})
	module.models["fx_bolt"] = func() -> Node3D:
		return _fx_model([
			# One particle held for the effect, turning about the flight axis.
			_emitter("held", "single", "billboard_to_local_z", "lighten",
				{"colorstart": [0.2, 0.4, 1.0], "alphastart": [1.0], "sizestart": [0.3], "lifeexp": [0.5]}),
			# A burst of two, stretched along the flight by blurlength x speed.
			_emitter("burst", "explosion", "motion_blur", "lighten",
				{"colorstart": [1.0, 0.5, 0.1], "colormid": [1.0, 0.5, 0.1], "colorend": [1.0, 1.0, 1.0],
				"alphastart": [1.0], "sizestart": [0.07], "sizemid": [0.07], "sizeend": [0.07],
				"birthrate": [2.0], "blurlength": [0.01], "lifeexp": [2.0], "xsize": [10.0], "ysize": [10.0]}),
		])
	module.models["fx_flash"] = func() -> Node3D:
		return _fx_model([
			_emitter("flash", "explosion", "normal", "lighten",
				{"colorstart": [1.0, 0.3, 0.3], "alphastart": [1.0], "sizestart": [0.4], "birthrate": [1.0], "lifeexp": [0.02]}),
		])
	module.models["fx_none"] = func() -> Node3D:
		return _fx_model([
			_emitter("zap", "lightning", "normal", "lighten", {"sizestart": [0.3]}),
			_emitter("nomap", "single", "normal", "lighten", {"sizestart": [0.3]}, "missing.png"),
			_emitter("nosize", "single", "normal", "lighten", {"sizestart": [0.0]}),
			_emitter("faint", "single", "normal", "lighten", {"sizestart": [0.3], "alphastart": [0.0]}),
		])
	module.models["fx_big"] = func() -> Node3D:
		return _fx_model([
			_emitter("huge", "single", "normal", "normal", {"sizestart": [5.0], "alphastart": [1.0]}),
			_emitter("long", "explosion", "motion_blur", "lighten", {"sizestart": [0.1], "blurlength": [9.0]}),
		])
	# A fountain trail with an explosion: the explosion is drawn, the fountain is not ours.
	module.models["fx_trail"] = func() -> Node3D:
		return _fx_model([
			_emitter("trail", "fountain", "normal", "lighten", {"sizestart": [0.3], "birthrate": [10.0], "lifeexp": [1.0]}),
			_emitter("core", "explosion", "motion_blur", "lighten", {"sizestart": [0.1], "birthrate": [0.0]}),
		])

	# ---- a bolt drawn from its own emitters ----
	_at(fx, 100.0)
	fx.ingest(_duel(0, 1, 60, 100, 140, true, false, 90))
	# The flash: a model effect with a quad, no procedural muzzle; it lasts as
	# long as its particle (0.02 s) but at least 3 ticks.
	_at(fx, 126.0)
	var flash_quads := 0
	var flash_life := 0.0
	for e in fx._live:
		if e.kind == "model":
			flash_quads += _quads(e.node).size()
			for q in _quads(e.node):
				_check((q as MeshInstance3D).material_overlay == null, "the flash stays a single additive pass")
				_check(absf(((q as MeshInstance3D).mesh as QuadMesh).size.x - 0.4) < 0.001, "the muzzle flash keeps its own size (not scaled)")
			flash_life = float(e.life)
		_check(e.kind != "muzzle", "no procedural muzzle flash when the model draws")
	_check(flash_quads == 1, "the muzzle flash model draws its explosion (%d)" % flash_quads)
	_check(absf(flash_life - 3.0) < 0.001, "flash shows for its particle's life, at least 3 ticks (%.2f)" % flash_life)
	_at(fx, 128.0)
	_check(_live_models(fx) == 1, "flash still up after 2 ticks")
	_at(fx, 129.0)
	_check(_live_models(fx) == 0, "flash gone after 3 ticks")
	_at(fx, 130.0)
	_check(fx.stats().bolt_nodes == 1 and fx.stats().model_failures == 0, "emitter bolt in flight, no model failure")
	_check(fx.stats().fx_models == 2, "the bolt and the flash were drawn from their own emitters (%d)" % fx.stats().fx_models)
	var b: Dictionary = fx._bolts[0]
	var bolt: Node3D = b.node
	_check(bolt.get_child_count() == 1 and b.has("model_length"), "no procedural streak under an emitter bolt")
	var quads := _quads(bolt)
	_check(quads.size() == 3, "one held particle and a burst of two (%d quads)" % quads.size())
	var flight: Vector3 = -bolt.global_transform.basis.z
	_check(flight.dot(Vector3.RIGHT) > 0.95, "bolt flies along +X")
	var longest := 0.0
	var tints: Array[Color] = []
	for q in quads:
		var m: MeshInstance3D = q
		var axis := m.global_transform.basis.y.normalized()
		_check(absf(axis.dot(flight)) > 0.99, "a quad's long axis lies along the flight")
		longest = maxf(longest, (m.mesh as QuadMesh).size.y)
		var mat := m.material_override as ShaderMaterial
		tints.append(mat.get_shader_parameter("tint"))
		_check(mat.get_shader_parameter("axis_aligned") == true, "turns about its axis")
	_check(absf(longest - (0.07 + 0.01 * FX_BOLT_SPEED) * fx.BOLT_SIZE_SCALE) < 0.001, "motion blur length is (size + blurlength x speed) x BOLT_SIZE_SCALE (%.3f)" % longest)
	var widths: Array[float] = []
	for q in quads:
		widths.append(((q as MeshInstance3D).mesh as QuadMesh).size.x)
	widths.sort()
	_check(absf(widths[0] - 0.07 * fx.BOLT_SIZE_SCALE) < 0.001 and absf(widths[2] - 0.3 * fx.BOLT_SIZE_SCALE) < 0.001, "the bolt's quads are as wide as their size x BOLT_SIZE_SCALE (%s)" % [widths])
	_check(absf(float(b.model_length) - longest) < 0.001, "the bolt is as long as its longest quad")
	var blue := false
	var orange := false
	for t in tints:
		blue = blue or (absf(t.b - 1.0) < 0.01 and absf(t.r - 0.2) < 0.01)
		orange = orange or (absf(t.r - 1.0) < 0.01 and absf(t.g - 0.5) < 0.01)
	_check(blue and orange, "each emitter's own colour reaches the quad")
	var layered := true
	for q in quads:
		layered = layered and (q as MeshInstance3D).material_overlay != null and (q as MeshInstance3D).material_override != (q as MeshInstance3D).material_overlay
	_check(layered, "each bolt quad is a blended pass under an additive glow (it reads on a bright wall)")
	var first_material: Material = (quads[0] as MeshInstance3D).material_override
	# The tip is at the head: the model centre sits half a length behind it.
	var span: float = float(b.arrive) - float(b.launch)
	var from_x: float = (b.from as Vector3).x
	var head_x := from_x + (10.0 - from_x) * (130.0 - float(b.launch)) / span
	_check(absf(bolt.global_position.x - (head_x - 0.5 * longest)) < 0.05, "tip at the head: centre half a length behind it")
	_at(fx, 300.0)
	_check(fx.stats().nodes == 0, "emitter bolt and flash freed")

	# The second shot reuses the cached mesh and material.
	_at(fx, 400.0)
	fx.ingest(_duel(0, 1, 61, 400, 440, true, false, 90))
	_at(fx, 430.0)
	var same := false
	for q in _quads(fx._bolts[0].node):
		same = same or (q as MeshInstance3D).material_override == first_material
	_check(same, "a second bolt reuses the cached material")
	_at(fx, 600.0)

	# ---- a model that draws nothing keeps the default bolt and the procedural flash ----
	var failures_before: int = fx.stats().model_failures
	_at(fx, 700.0)
	fx.ingest(_duel(0, 1, 62, 700, 740, true, false, 91))
	_at(fx, 730.0)
	_check(fx.stats().model_failures == failures_before + 2, "bolt and flash model counted as unusable (no emitter draws)")
	_check(_is_default_streak(fx._bolts[0]), "default streak (one quad, two passes) for a model that draws nothing")
	_check(fx.stats().live >= 1, "procedural muzzle flash live")
	_at(fx, 900.0)

	# ---- absurd sizes are clamped and counted ----
	var clamped_before: int = fx.stats().fx_clamped
	_at(fx, 1000.0)
	fx.ingest(_duel(0, 1, 63, 1000, 1040, true, false, 92))
	_at(fx, 1030.0)
	var big := _quads(fx._bolts[0].node)
	var widest := 0.0
	var tallest := 0.0
	for q in big:
		var s: Vector2 = ((q as MeshInstance3D).mesh as QuadMesh).size
		widest = maxf(widest, s.x)
		tallest = maxf(tallest, s.y)
	_check(big.size() == 2 and absf(widest - EMITTERS.MAX_FX_SIZE * fx.BOLT_SIZE_SCALE) < 0.0001 and absf(tallest - EMITTERS.MAX_FX_LENGTH * fx.BOLT_SIZE_SCALE) < 0.0001, "oversized particle and streak clamped to the limits grown by BOLT_SIZE_SCALE (%.2f x %.2f)" % [widest, tallest])
	_check(fx.stats().fx_clamped == clamped_before + 2, "both clamps counted (%d)" % (fx.stats().fx_clamped - clamped_before))
	_at(fx, 1200.0)

	# ---- a fountain stays `apply`'s: only the explosion is ours ----
	_at(fx, 1300.0)
	fx.ingest(_duel(0, 1, 64, 1300, 1340, true, false, 93))
	_at(fx, 1330.0)
	_check(_quads(fx._bolts[0].node).size() == 1 and fx._bolts[0].has("model_length"), "an explosion draws beside a fountain; the fountain is not drawn here")
	_at(fx, 1500.0)
	_check(fx.stats().nodes == 0, "everything freed")

	_run_real_models()


# Optional: the real projectile and flash models of the local install, named by
# COTOROID_FX_REAL_MODELS (comma-separated resrefs, supplied at run time, never
# committed). Prints counts only. Without the variable, or without the cache,
# nothing runs.
func _run_real_models() -> void:
	var wanted := OS.get_environment("COTOROID_FX_REAL_MODELS")
	if wanted == "":
		print("combat_fx_smoke: real models SKIPPED (COTOROID_FX_REAL_MODELS unset)")
		return
	var assets := _cache_root().path_join("k1-patched/assets")
	var latest := FileAccess.get_file_as_string(assets.path_join("LATEST")).strip_edges()
	if latest == "":
		print("combat_fx_smoke: real models SKIPPED (no k1-patched asset cache)")
		return
	var loaded := 0
	var drawable := 0
	var quads := 0
	var clamped := 0
	var total := 0
	for resref in wanted.split(",", false):
		total += 1
		var path := assets.path_join(latest).path_join("models").path_join(resref.strip_edges() + ".glb")
		if not FileAccess.file_exists(path):
			continue
		var doc := GLTFDocument.new()
		var state := GLTFState.new()
		if doc.append_from_file(path, state) != OK:
			continue
		var node: Node3D = doc.generate_scene(state)
		if node == null:
			continue
		loaded += 1
		node.set_meta(EMITTERS.FX_META, path)
		var stats: Dictionary = EMITTERS.fx_attach(node, 0.3, FX_BOLT_SPEED)
		if int(stats.drawn) > 0:
			drawable += 1
		quads += int(stats.quads)
		clamped += int(stats.clamped)
		node.free()
	print("combat_fx_smoke: real models: %d named, %d loaded, %d draw from their own emitters, %d quads, %d clamped" % [total, loaded, drawable, quads, clamped])


# ---- every ranged attack of a fight draws a bolt ----
#
# The bolts of a fight were reported as "mostly missing" without anything in the
# code dropping them: nothing counted the ranged attacks against the bolts. A
# scripted fight of ordinary and scripted (CutsceneAttack) shots, hits, misses,
# criticals and a parry, run frame by frame, must draw exactly one bolt per
# ranged attack; run in coarse frames, each bolt is either drawn or counted as a
# skipped flight (and still heard), never lost.
func _run_fight_counts() -> void:
	var env := _content_env(true)
	var world: StubWorldEx = env.world
	var fx: Node = env.fx
	var plays: Array = env.sink.plays
	# A scripted attack carries no weapon: the resolver answers for the attacker's own.
	world.table[-1] = _fx({"ranged": true, "projectile_model": "bolt_z", "muzzle_flash_model": "flash_a",
		"shot_sounds": ["shot_a"], "impact_sounds": ["imp_a"]})
	var parry := {"clip": "x", "start_tick": 0, "ticks": 20, "kind": "Parry"}
	var shots := 0
	var t := 100
	for n in 12:
		var att := n % 2
		var tgt := 1 - att
		var results: Array = [[true, false], [false, false], [true, true], [false, false]][n % 4]
		var extra := {"attacker_wield": 7, "attack_clip": "b7a1", "reaction": parry} if n == 7 else {"attacker_wield": 7, "attack_clip": "b7a1"}
		fx.ingest(_duel(att, tgt, 200 + n, t, t + 40, results[0], results[1], 77, extra))
		shots += 1
		if n % 3 == 0:
			fx.ingest([{"CutsceneAttack": {
				"tick": t + 5, "attacker": {"index": att, "generation": 0}, "target": {"index": tgt, "generation": 0},
				"animation": 239, "result": 1 if n % 2 == 0 else 4, "damage": 0, "hit_tick": t + 55,
			}}])
			shots += 1
		t += 20
	# Frame by frame: the clock moves a tick a frame.
	for step in range(0, 500):
		_at(fx, 90.0 + float(step))
	var c: Dictionary = fx.stats().bolt_counts
	# Two bolts per exchange, one for the deflection: one parry in this fight.
	var bolts := 2 * shots - 1
	_check(c.ranged == shots and c.scheduled == bolts, "every ranged attack is scheduled its bolts (%d of %d)" % [c.scheduled, bolts])
	_check(c.spawned == bolts and c.skipped_flight == 0, "every scheduled bolt is drawn, frame by frame (%d of %d)" % [c.spawned, bolts])
	_check(c.no_entity == 0 and c.too_short == 0 and c.no_gap == 0 and c.unresolved == 0 and c.spawn_refused == 0, "nothing is dropped silently")
	_check(c.scripted == 4, "the scripted attacks are counted (%d)" % c.scripted)
	_check(fx.stats().nodes == 0 and fx.stats().bolts == 0, "the fight leaves nothing behind")
	var shot_sounds := plays.filter(func(p: Dictionary) -> bool: return p.resref.begins_with("shot_")).size()
	_check(shot_sounds >= shots, "every shot is heard (%d sounds for %d shots)" % [shot_sounds, shots])

	# Coarse frames (a slow machine): a bolt is drawn or counted, and heard either way.
	var before: Dictionary = c.duplicate()
	plays.clear()
	t = 1000
	for n in 6:
		fx.ingest(_duel(n % 2, 1 - n % 2, 300 + n, t, t + 40, true, false, 77))
		t += 10
	for step in range(0, 20):
		_at(fx, 990.0 + 30.0 * float(step))
	var d: Dictionary = fx.stats().bolt_counts
	_check(d.ranged - before.ranged == 6 and d.spawned + d.skipped_flight - before.spawned - before.skipped_flight == 12, "slow frames: each bolt (two per attack) drawn or counted as skipped (%d drawn, %d skipped)" % [d.spawned - before.spawned, d.skipped_flight - before.skipped_flight])
	_check(plays.filter(func(p: Dictionary) -> bool: return p.resref.begins_with("shot_")).size() >= 6, "slow frames: the shots are still heard")

	# A shooter or target that is gone when the bolt is due is counted, not lost.
	var gone: Dictionary = fx.stats().bolt_counts.duplicate()
	_at(fx, 2000.0)
	fx.ingest(_duel(0, 1, 400, 2000, 2040, true, false, 77))
	world.alive[1] = false
	_at(fx, 2030.0)
	_check(fx.stats().bolt_counts.unresolved - int(gone.unresolved) == 1, "a bolt whose target is gone is counted as unresolved")
	world.alive[1] = true
	_at(fx, 2200.0)


# ---- Discharge profile (protocol v26): one bolt per shot ----
#
# `shots` (absolute ticks) and `roll_shot` ride on AttackResolved / CutsceneAttack. Every
# shot draws its own bolt at its own tick with its own flash and shot cue; the roll's shot
# takes the result path and arrives at hit_tick; the others are decorative misses with no
# impact. Entities 0 and 1 stand 10 m apart: a decorative flight is 10 / 42 s (14.29 ticks).
func _with_shots(events: Array, shots: Array, roll_shot: int) -> Array:
	events[0].AttackResolved["shots"] = shots
	if roll_shot >= 0:
		events[0].AttackResolved["roll_shot"] = roll_shot
	return events


func _cue_kinds(cues: Array) -> Array:
	return cues.map(func(c: Array) -> String: return c[0])


func _run_discharge() -> void:
	var env := _content_env(true)
	var world: StubWorldEx = env.world
	var fx: Node = env.fx
	var plays: Array = env.sink.plays
	var cues: Array = []
	fx.cue.connect(func(kind: String, _p: Vector3, info: Dictionary) -> void: cues.append([kind, info]))
	var flight_ticks: float = 10.0 / fx.BOLT_SPEED * fx.TICK_HZ
	var extra_ticks: float = fx.MISS_EXTRA_M / fx.BOLT_SPEED * fx.TICK_HZ
	var parry := {"clip": "x", "start_tick": 0, "ticks": 20, "kind": "Parry"}

	# ---- a hit with two shots, the roll on the second: two bolts, two shot cues, one impact ----
	_at(fx, 3000.0)
	fx.ingest(_with_shots(_duel(0, 1, 70, 3000, 3055, true, false, 77), [3012, 3040], 1))
	var c0: Dictionary = fx.stats().bolt_counts
	_check(c0.scheduled == 2 and c0.decorative == 1 and c0.ranged == 1, "discharge: two bolts scheduled, one of them decorative")
	_at(fx, 3011.9)
	_check(fx.stats().bolt_nodes == 0 and plays.is_empty(), "discharge: nothing before the first shot tick")
	_at(fx, 3012.0)
	_check(fx.stats().bolt_nodes == 1 and plays.size() == 1 and absf(plays[0].now - 3012.0) < 0.01, "discharge: the first shot's bolt and cue at its own tick")
	_check(_live_models(fx) == 1, "discharge: the first shot has its own muzzle flash")
	var dec: Dictionary = fx._bolts[0]
	_check(bool(dec.get("decorative", false)) and dec.result == "miss" and not bool(dec.hand), "discharge: the shot without the roll is a decorative miss")
	_check(int(dec.get("off_hand", -2)) == -1, "discharge: an event without shot_hands leaves the hand unknown (the alternating guess)")
	_check(absf(float(dec.launch) - 3012.0) < 0.001 and absf(float(dec.arrive) - 3012.0 - flight_ticks) < 0.001 and absf(float(dec.end) - float(dec.arrive) - extra_ticks) < 0.001, "discharge: the decorative bolt flies at BOLT_SPEED and on MISS_EXTRA_M past the aim point")
	_check((dec.offset as Vector3).length() > 0.3, "discharge: the decorative bolt's aim point is displaced from the target")
	_at(fx, 3030.0)
	_check(fx.stats().bolt_nodes == 1 and _cue_kinds(cues).count("shot") == cues.size(), "discharge: the decorative bolt flies on past the target, with no impact cue")
	_check(fx.stats().live == 0, "discharge: the decorative bolt spawns no impact effect")
	_at(fx, 3037.0)
	_check(fx.stats().bolt_nodes == 0, "discharge: the decorative bolt is gone after its flight plus the extra")
	_at(fx, 3040.0)
	_check(fx.stats().bolt_nodes == 1 and plays.size() == 2 and ["shot_a", "shot_b"].has(plays[1].resref) and absf(plays[1].now - 3040.0) < 0.01, "discharge: the roll's shot launches at its own tick with its own shot cue")
	_check(_live_models(fx) == 1, "discharge: the roll's shot has its own muzzle flash")
	var rolled: Dictionary = fx._bolts[0]
	_check(not bool(rolled.get("decorative", false)) and rolled.result == "hit" and absf(float(rolled.arrive) - 3055.0) < 0.001 and absf(float(rolled.end) - 3055.0) < 0.001, "discharge: the roll's bolt follows the hit path and arrives at hit_tick")
	_at(fx, 3054.9)
	_check(plays.size() == 2 and not _cue_kinds(cues).has("hit"), "discharge: no impact before hit_tick")
	_at(fx, 3055.0)
	_check(plays.size() == 3 and plays[2].resref == "imp_a" and fx.stats().bolt_nodes == 0, "discharge: the impact sound at hit_tick, the bolt gone")
	var kinds := _cue_kinds(cues)
	_check(kinds.count("shot") == 2 and kinds.count("hit") == 1 and kinds.count("miss") == 0, "discharge: two shot cues, one hit cue, no miss cue (%s)" % [kinds])
	_at(fx, 3200.0)
	_check(fx.stats().nodes == 0 and fx.stats().bolts == 0, "discharge: everything freed")
	cues.clear()
	plays.clear()
	# ---- shot_hands rides on the event and each bolt keeps its shot's hand ----
	var hands_ev := _with_shots(_duel(0, 1, 70, 3200, 3255, true, false, 78), [3212, 3240], 1)
	hands_ev[0].AttackResolved["shot_hands"] = [true, false]
	fx.ingest(hands_ev)
	var hand_bolts: Array = fx._bolts.filter(func(b: Dictionary) -> bool: return int(b.get("shot", -1)) >= 0 and float(b.launch) >= 3212.0)
	var hands_seen: Array = hand_bolts.map(func(b: Dictionary) -> int: return int(b.get("off_hand", -2)))
	_check(hands_seen == [1, 0], "discharge: each bolt keeps its shot's hand from shot_hands (%s)" % [hands_seen])
	fx.reset()
	cues.clear()
	plays.clear()

	# ---- a shot before the round start launches at the start; a decorative shot after the impact ----
	_at(fx, 3300.0)
	fx.ingest(_with_shots(_duel(0, 1, 71, 3300, 3315, false, false, 77), [3295, 3330], 0))
	_at(fx, 3300.0)
	_check(fx.stats().bolt_nodes == 1 and plays.size() == 1 and absf(plays[0].now - 3300.0) < 0.01, "discharge: a shot tick before the round start launches at the round start")
	_check(fx._bolts[0].result == "miss" and not bool(fx._bolts[0].get("decorative", false)), "discharge: the roll's miss follows the miss path")
	_at(fx, 3315.0)
	_check(_cue_kinds(cues).has("miss") and fx.stats().bolt_nodes == 1, "discharge: the roll's miss flies on past hit_tick")
	_at(fx, 3330.0)
	_check(fx.stats().bolt_nodes >= 1 and plays.filter(func(p: Dictionary) -> bool: return str(p.resref).begins_with("shot")).size() == 2, "discharge: a decorative shot after the impact still launches with its cue")
	_at(fx, 3500.0)
	_check(fx.stats().nodes == 0, "discharge: freed (shot before the round start)")
	cues.clear()
	plays.clear()

	# ---- a parry deflects only the roll's shot ----
	_at(fx, 3600.0)
	var deflected_before: int = fx.stats().bolt_counts.deflected
	fx.ingest(_with_shots(_duel(0, 1, 72, 3600, 3655, false, false, 77, {"reaction": parry}), [3610, 3640], 1))
	_check(fx._bolts.size() == 2 and not bool(fx._bolts[1].get("decorative", false)) and bool(fx._bolts[1].hand) and fx._bolts[1].result == "parry", "discharge parry: the roll's shot is the one aimed at the hand")
	_check(bool(fx._bolts[0].get("decorative", false)) and not bool(fx._bolts[0].hand) and fx._bolts[0].result == "miss", "discharge parry: the other shot is a decorative miss, not deflected")
	_at(fx, 3640.0)
	_at(fx, 3655.0)
	var pk := _cue_kinds(cues)
	_check(pk.count("parry") == 1 and pk.count("shot") == 2 and plays.filter(func(p: Dictionary) -> bool: return p.resref == "dparry_a").size() == 1, "discharge parry: one parry cue at hit_tick, two shot cues")
	_at(fx, 3659.0)
	_check(fx.stats().bolts == 1 and fx._bolts[0].mode == "free" and fx.stats().bolt_counts.deflected == deflected_before + 1, "discharge parry: exactly one deflected bolt")
	_at(fx, 3800.0)
	_check(fx.stats().nodes == 0 and fx.stats().bolts == 0, "discharge parry: everything freed")
	cues.clear()
	plays.clear()

	# ---- a rifle burst: three shots, the roll on the first ----
	_at(fx, 3900.0)
	var spawned_before: int = fx.stats().bolt_counts.spawned
	var decorative_before: int = fx.stats().bolt_counts.decorative
	fx.ingest(_with_shots(_duel(0, 1, 73, 3900, 3925, true, true, 77), [3910, 3936, 3970], 0))
	for step in range(0, 120):
		_at(fx, 3900.0 + float(step))
	var burst: Dictionary = fx.stats().bolt_counts
	_check(burst.spawned - spawned_before == 3 and burst.decorative - decorative_before == 2 and fx.stats().nodes == 0, "discharge: three shots draw three bolts, two of them decorative")
	var bk := _cue_kinds(cues)
	_check(bk.count("shot") == 3 and bk.count("critical") == 1, "discharge: three shot cues and one critical cue")
	cues.clear()
	plays.clear()

	# ---- a scripted attack with shots ----
	world.table[-1] = _fx({"ranged": true, "projectile_model": "bolt_z", "muzzle_flash_model": "flash_a",
		"shot_sounds": ["shot_a"], "impact_sounds": ["imp_a"]})
	_at(fx, 4100.0)
	fx.ingest([{"CutsceneAttack": {
		"tick": 4100, "attacker": {"index": 0, "generation": 0}, "target": {"index": 1, "generation": 0},
		"animation": 239, "result": 1, "damage": 0, "hit_tick": 4125, "shots": [4110, 4140], "roll_shot": 0,
	}}])
	_at(fx, 4110.0)
	_check(fx.stats().bolt_nodes == 1 and fx._bolts[0].result == "hit", "discharge: a scripted attack's first shot launches at its tick")
	_at(fx, 4125.0)
	_check(_cue_kinds(cues).has("hit"), "discharge: a scripted attack's hit cue at hit_tick")
	_at(fx, 4140.0)
	_check(fx.stats().bolt_nodes == 1 and bool(fx._bolts[0].get("decorative", false)), "discharge: a scripted attack's second shot is decorative")
	_at(fx, 4300.0)
	_check(fx.stats().nodes == 0 and _cue_kinds(cues).count("shot") == 2, "discharge: scripted attack freed, two shot cues")

	# ---- the fallback is unchanged with an empty `shots` ----
	cues.clear()
	_at(fx, 4400.0)
	var ev := _duel(0, 1, 74, 4400, 4440, true, false, 77)
	ev[0].AttackResolved["shots"] = []
	var scheduled_before: int = fx.stats().bolt_counts.scheduled
	fx.ingest(ev)
	_check(fx.stats().bolt_counts.scheduled == scheduled_before + 2, "discharge: an empty `shots` takes the two-bolt fallback")
	_at(fx, 4600.0)
	_check(fx.stats().nodes == 0, "discharge: fallback freed")


# A droid or turret has no weapon node and no `rhand`; its guns are the model's `lbullet` and
# `rbullet` (checked in the converted models). The shot's hand picks one, and an
# off-hand shot on a one-gun model uses `rbullet`.
func _run_droid_emitters() -> void:
	var env := _content_env(false)
	var fx: Node = env.fx
	var module: StubModule = env.module
	module.add_hook(2, "LBullet", Vector3(-0.3, 1.2, 0.4))
	module.add_hook(2, "rbullet", Vector3(0.3, 1.2, 0.4))
	module.add_hook(1, "RBullet", Vector3(0.2, 1.0, 0.3))
	var toward := Vector3(0.0, 1.0, 0.0)
	var left: Vector3 = fx._muzzle_point(2, 0, toward, 1)
	var right: Vector3 = fx._muzzle_point(2, 0, toward, 0)
	var unknown: Vector3 = fx._muzzle_point(2, 0, toward, -1)
	var one_gun: Vector3 = fx._muzzle_point(1, 0, toward, 1)
	var at := func(i: int, local: Vector3) -> Vector3: return (module.nodes[i] as Node3D).global_position + local
	_check(left.is_equal_approx(at.call(2, Vector3(-0.3, 1.2, 0.4))), "droid: an off-hand shot leaves `lbullet` (%s)" % [left])
	_check(right.is_equal_approx(at.call(2, Vector3(0.3, 1.2, 0.4))), "droid: a main-hand shot leaves `rbullet` (%s)" % [right])
	_check(unknown.is_equal_approx(right), "droid: a shot with no hand leaves `rbullet`")
	_check(one_gun.is_equal_approx(at.call(1, Vector3(0.2, 1.0, 0.3))), "droid: an off-hand shot on a one-gun model leaves `rbullet` (%s)" % [one_gun])
	fx.reset()


# A cached hook whose node was freed (the body's model swapped under it) is looked up again,
# never tested with `is` while freed (that raised a script error every frame).
func _run_freed_hook() -> void:
	var body := Node3D.new()
	add_child(body)
	var first := Node3D.new()
	first.name = "Impact"
	body.add_child(first)
	var fx := _make(StubWorld.new())
	_check(fx._hook_in(body, "impact") == first, "freed hook: first lookup finds the hook")
	_check(fx._hook_in(body, "impact_bolt") == null, "freed hook: a miss is null")
	first.free()
	var second := Node3D.new()
	second.name = "Impact"
	body.add_child(second)
	_check(fx._hook_in(body, "impact") == second, "freed hook: the freed cached hook is dropped and its replacement found")
	body.free()


## The configured asset cache root (`cache_root` of the lab configuration); empty when it cannot be read.
func _cache_root() -> String:
	if ClassDB.class_exists("CotoroidMods"):
		var mods: Object = ClassDB.instantiate("CotoroidMods")
		if mods != null:
			return str(mods.call("cache_root")).replace("\\", "/")
	return ""
