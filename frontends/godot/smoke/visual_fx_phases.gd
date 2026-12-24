# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of effect phases (C1, C2, C4, C5, C6 of the effects-gaps audit; scripts/visual_fx.gd):
# a stub world and module stand in for the core. Checks that
#   - a row's impact, root and head models are all drawn (the old code drew one), each at its
#     node: an `impact` model on the target's impact hook, a root model at the feet;
#   - an effect follows its hook node;
#   - the target's size category reaches the world's phase lookup;
#   - an instant effect lives as long as its model's clip (plus the tail), a model with no clip
#     keeps the default, a duration model plays `impact` then loops `duration`;
#   - a lasting effect's cessation models appear when it ends, a `cessation` clip plays first;
#   - a kept beam lives until its effect's removal, and a restored one comes back;
#   - the caps turn away what is over them and count it.
# Prints VISUAL_FX_PHASES_OK.
extends Node

const VISUAL_FX := preload("res://scripts/visual_fx.gd")

var _failures := 0
var _creature: Node3D
var _hook_impact: Node3D
var _hook_head: Node3D


class StubWorld extends Node:
	var positions := {1: Vector3(0.0, 0.0, 0.0), 2: Vector3(4.0, 0.0, 0.0)}
	var sizes := {1: 3, 2: 5}
	var asked: Array = []     # the (effect, size) pairs the lookup was asked for
	var table := {}           # effect -> phases dictionary
	var kept: Array = []

	func entity_index_for_id(index: int, generation: int) -> int:
		return index if generation == 0 and positions.has(index) else -1

	func entity_alive(i: int) -> bool:
		return positions.has(i)

	func interpolated_position(i: int) -> Vector3:
		return positions[i]

	func audio_clock_held() -> bool:
		return false

	func core_point_m(x: int, y: int, z: int) -> Vector3:
		return Vector3(x, z, -y) / 1000.0

	func entity_size_category(i: int) -> int:
		return int(sizes.get(i, 0))

	func visual_effect_phases(effect: int, size: int) -> Dictionary:
		asked.append([effect, size])
		return table.get(effect, {"impact": [], "duration": [], "cessation": [], "lasting": false, "size_fallback": false})

	func visual_effect_beam_model(_effect: int) -> String:
		return ""

	func kept_visuals() -> Array:
		return kept

	# (ADR-0062 V6) The models the game data names but no install ships.
	var unshipped := {}

	func visual_model_unshipped(resref: String) -> bool:
		return unshipped.has(resref)


class StubModule extends Node:
	var nodes := {}
	var clips := {}     # model name -> {clip name: length}

	func get_entity_node(i: int) -> Node3D:
		return nodes.get(i)

	# A model with a mesh takes the content path (no explosion or class rebuild); one with clips
	# carries an AnimationPlayer holding them.
	var absent := {}   # models that will not load (ADR-0062 V6)

	func instance_model(resref: String) -> Node3D:
		if absent.has(resref):
			return null
		var root := Node3D.new()
		var mesh := MeshInstance3D.new()
		mesh.mesh = BoxMesh.new()
		root.add_child(mesh)
		if clips.has(resref):
			var player := AnimationPlayer.new()
			root.add_child(player)
			var lib := AnimationLibrary.new()
			for clip in clips[resref]:
				var anim := Animation.new()
				anim.length = float(clips[resref][clip])
				lib.add_animation(clip, anim)
			player.add_animation_library("", lib)
		return root


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("visual_fx_phases FAIL: %s" % what)


func _phases(impact: Array, duration: Array, cessation: Array) -> Dictionary:
	return {"impact": impact, "duration": duration, "cessation": cessation, "lasting": not duration.is_empty(), "size_fallback": false}


func _ref(model: String, at: String) -> Dictionary:
	return {"model": model, "at": at}


func _look(effect: int, entity: int, permanent: bool, ticks: int, kept: Variant) -> Dictionary:
	var p := {"effect": effect, "entity": {"index": entity, "generation": 0}, "permanent": permanent, "ticks": ticks}
	if kept != null:
		p["kept"] = kept
	return {"Presentation": {"tick": 1, "change": {"VisualEffectOnObject": p}}}


func _beam_event(effect: int, src: int, dst: int, permanent: bool, kept: Variant) -> Dictionary:
	var p := {"effect": effect, "source": {"index": src, "generation": 0}, "target": {"index": dst, "generation": 0}, "body_part": 1, "miss": false, "permanent": permanent, "ticks": 0}
	if kept != null:
		p["kept"] = kept
	return {"Presentation": {"tick": 1, "change": {"Beam": p}}}


func _removed(entity: int, effect: int) -> Dictionary:
	return {"EffectRemoved": {"tick": 2, "target": {"index": entity, "generation": 0}, "effect": effect, "kind": "Visual", "reason": "Removed"}}


func _node_of(fx: Node, model_prefix: int) -> Node3D:
	return fx._live[model_prefix].node


func _ready() -> void:
	var world := StubWorld.new()
	add_child(world)
	var module := StubModule.new()
	add_child(module)
	# A creature with an impact hook at 1.4 m and a head hook at 1.8 m.
	_creature = Node3D.new()
	add_child(_creature)
	_hook_impact = Node3D.new()
	_hook_impact.name = "impact"
	_hook_impact.position = Vector3(0.0, 1.4, 0.0)
	_creature.add_child(_hook_impact)
	_hook_head = Node3D.new()
	_hook_head.name = "headhook"
	_hook_head.position = Vector3(0.0, 1.8, 0.0)
	_creature.add_child(_hook_head)
	module.nodes[1] = _creature
	var fx: Node = VISUAL_FX.new()
	add_child(fx)
	fx.world = world
	fx.module = module

	# ---- C1 + C2: every column of a row is a model, each at its node ----
	world.table[10] = _phases([_ref("a_hit", "impact"), _ref("a_root", "root"), _ref("a_head", "head")], [], [])
	fx.ingest([_look(10, 1, false, 0, null)])
	_check(fx.stats().live == 3, "an impact, a root and a head model are all drawn (%d live)" % fx.stats().live)
	var at_impact: Node3D = fx._live[0].node
	var at_root: Node3D = fx._live[1].node
	var at_head: Node3D = fx._live[2].node
	_check(is_equal_approx(at_impact.global_position.y, 1.4), "the impact model sits on the impact hook, not 1 m up (%f)" % at_impact.global_position.y)
	_check(is_equal_approx(at_root.global_position.y, 0.0), "the root model sits at the feet (%f)" % at_root.global_position.y)
	_check(is_equal_approx(at_head.global_position.y, 1.8), "the head model sits on the head hook (%f)" % at_head.global_position.y)
	# It follows the hook while it lives.
	_hook_impact.position = Vector3(0.0, 1.6, 0.0)
	fx.step(0.1)
	_check(is_equal_approx(at_impact.global_position.y, 1.6), "the effect follows its hook node")
	fx.step(2.5)
	_check(fx.stats().live == 0, "an instant effect with no clip ends at the default length")

	# ---- C2: the size reaches the lookup; a target with no hook gets the old 1 m placement ----
	world.asked.clear()
	fx.ingest([_look(10, 2, false, 0, null)])
	_check(world.asked.size() == 1 and int(world.asked[0][1]) == 5, "the target's size category is asked for with the effect (%s)" % str(world.asked))
	_check(fx.counts.hook_missing == 2, "a target with no hook nodes is counted (%d)" % fx.counts.hook_missing)
	_check(is_equal_approx((fx._live[0].node as Node3D).global_position.y, 1.0), "no hook: the old body-middle placement")
	fx.reset()
	fx.ingest([{"Presentation": {"tick": 1, "change": {"VisualEffectAtLocation": {"effect": 10, "position": {"x_mm": 0, "y_mm": 0, "z_mm": 0}, "permanent": false, "ticks": 0}}}}])
	_check(int(world.asked[-1][1]) == -1, "a place has no size: a standalone ground effect")
	fx.reset()

	# ---- C5: an instant effect lives as long as the model's clip ----
	module.clips["c_short"] = {"impact": 0.5}
	world.table[11] = _phases([_ref("c_short", "impact")], [], [])
	world.table[12] = _phases([_ref("c_none", "impact")], [], [])
	fx.ingest([_look(11, 1, false, 0, null), _look(12, 1, false, 0, null)])
	_check(fx.stats().live == 2 and fx.counts.clips == 1, "one clip started, one model has none")
	fx.step(1.6)
	_check(fx.stats().live == 1, "the clip-length effect (0.5 s + tail) ended before the default 2 s one")
	fx.step(0.5)
	_check(fx.stats().live == 0, "the model with no clip ends at the default length")

	# ---- C1 + C5: a duration model plays impact then loops duration; cessation models appear ----
	module.clips["d_long"] = {"impact": 0.4, "duration": 0.6, "cessation": 0.3}
	world.table[13] = _phases([], [_ref("d_long", "impact")], [_ref("e_fade", "root")])
	fx.ingest([_look(13, 1, true, 0, 31)])
	_check(fx.stats().live == 1, "a kept duration effect is one live model")
	var rec: Dictionary = fx._live[0]
	var player: AnimationPlayer = rec.player
	_check(player.current_animation == "impact", "a duration model starts with its impact clip (%s)" % player.current_animation)
	player.advance(0.5)
	fx.step(0.0)
	_check(player.current_animation == "duration", "then its duration clip (%s)" % player.current_animation)
	player.advance(0.7)
	fx.step(0.0)
	_check(player.is_playing() and player.current_animation == "duration", "and the duration clip loops")
	fx.step(100.0)
	_check(fx.stats().live == 1, "a kept effect lives on")
	fx.ingest([_removed(1, 31)])
	fx.step(0.016)
	_check(fx.stats().live == 2, "at its removal the cessation model is drawn and the cessation clip keeps the first (%d live)" % fx.stats().live)
	_check(fx.counts.cessations == 1 and fx.counts.cessation_clips == 1, "one cessation, one cessation clip (counted)")
	_check(player.current_animation == "cessation", "the cessation clip plays (%s)" % player.current_animation)
	fx.step(2.5)
	_check(fx.stats().live == 0, "both are gone after their time")

	# ---- C4: a kept beam lives until its effect is removed ----
	fx.ingest([_beam_event(609, 1, 2, true, 77)])
	_check(fx.counts.beams == 1 and fx.stats().live == 1, "a beam is drawn")
	fx.step(5.0)
	_check(fx.stats().live == 1, "a kept beam outlives an instant one")
	fx.ingest([_removed(2, 78)])
	fx.step(0.016)
	_check(fx.stats().live == 1, "the removal of another effect leaves it")
	fx.ingest([_removed(2, 77)])
	fx.step(0.016)
	_check(fx.stats().live == 0, "its effect's removal ends it")
	# An unkept instant beam keeps its own second.
	fx.ingest([_beam_event(609, 1, 2, false, null)])
	fx.step(0.5)
	_check(fx.stats().live == 1, "an unkept beam lives on for its own length")
	fx.step(0.6)
	_check(fx.stats().live == 0, "and ends at it")
	# A restore brings a kept beam back and it still ends at its removal.
	world.kept = [{"index": 2, "effect": 609, "kept": 90, "permanent": true, "ticks_left": 0, "source": 1, "body_part": 2, "miss": false}]
	fx.resync()
	_check(fx.counts.beams == 3 and fx.stats().live == 1, "a restored kept beam is drawn again")
	fx.ingest([_removed(2, 90)])
	fx.step(0.016)
	_check(fx.stats().live == 0, "and ends at its removal")
	world.kept = []

	# ---- C6: the caps turn away and count ----
	for k in fx.MAX_LIVE + 5:
		fx.ingest([_look(12, 1, true, 0, 1000 + k)])
	_check(fx.stats().live == fx.MAX_LIVE, "no more effects than the cap (%d)" % fx.stats().live)
	_check(fx.counts.dropped_live == 5, "what it turned away is counted (%d)" % fx.counts.dropped_live)
	fx.reset()
	var beams_before: int = fx.counts.beams
	for k in fx.MAX_BEAMS + 3:
		fx.ingest([_beam_event(609, 1, 2, true, 2000 + k)])
	_check(fx.counts.beams - beams_before == fx.MAX_BEAMS and fx.counts.dropped_beams == 3, "the beam cap counts too (%d dropped)" % fx.counts.dropped_beams)
	_check(fx.MAX_LIVE >= 48 and fx.MAX_BEAMS >= 16 and fx.MAX_CLASS_LIVE >= 16, "the caps were raised")

	# ---- ADR-0062 V6: a model the game does not ship is told apart from a cache fault ----
	fx.reset()
	world.table[90] = _phases([_ref("v6_unshipped", "impact")], [], [])
	world.table[91] = _phases([_ref("v6_cache_gap", "impact")], [], [])
	module.absent = {"v6_unshipped": true, "v6_cache_gap": true}
	world.unshipped = {"v6_unshipped": true}
	var unshipped0 := int(fx.counts.get("unshipped", 0))
	var unusable0: int = fx.counts.unusable
	fx.ingest([_look(90, 1, false, 0, null)])
	fx.ingest([_look(91, 1, false, 0, null)])
	_check(int(fx.counts.get("unshipped", 0)) == unshipped0 + 1 and fx.counts.unusable == unusable0 + 1,
		"an unshipped model counts as unshipped, a cache gap as unusable (%s)" % fx.counts)
	_check(fx.stats().live == 0, "neither draws anything")

	if _failures == 0:
		print("VISUAL_FX_PHASES_OK: every phase model is drawn at its node, clips set the lengths, cessation and kept beams end with their effects, caps count")
		get_tree().quit(0)
	else:
		get_tree().quit(1)
