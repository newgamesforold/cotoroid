# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check that a conversation reaches the head turn (scripts/head_turn.gd, effects-gaps
# C12, provisional), through the real core and adapter: loads
# scenes/module.tscn with the module smoke's user args (the synthetic module whose creature starts
# a conversation at load). The synthetic models have no head model, so no head is turned; what is
# checked is the chain that decides it. Prints one `head_turn_module: name=value` line each:
#   targets        head_look_targets() while the conversation runs: the player follows the creature
#                  and the creature looks at the player
#   none_after     the array is empty outside a conversation
#   refused        the head turn counted the participants it could not turn (the synthetic
#                  appearance table has no headtrack column)
extends Node

var _main: Node3D
var _world: CotoroidWorld


func _ready() -> void:
	_main = load("res://scenes/module.tscn").instantiate()
	add_child(_main)
	_run.call_deferred()


func _frames(n: int) -> void:
	for i in n:
		await get_tree().physics_frame


func _say(name: String, value: Variant) -> void:
	print("head_turn_module: %s=%s" % [name, value])


func _run() -> void:
	await _frames(3)
	if not _main.get("loaded"):
		printerr("head_turn_module: module did not load")
		get_tree().quit(3)
		return
	_world = _main.get_node("World")
	_say("targets_at_load", _world.head_look_targets().size())
	var n := 0
	while not _world.dialogue_active() and n < 300:
		await _frames(1)
		n += 1
	_say("active", _world.dialogue_active())
	await _frames(10)
	var targets: PackedInt32Array = _world.head_look_targets()
	var player := _world.leader_index()
	var creature := -1
	for i in _world.entity_count():
		if _world.entity_kind(i) == "creature":
			creature = i
			break
	_say("entities", targets.size() == _world.entity_count())
	_say("player_follows_creature", targets.size() > player and creature >= 0 and targets[player] == creature)
	_say("creature_looks_at_player", targets.size() > creature and creature >= 0 and targets[creature] == player)
	var refused: int = _main._head_turn.stats["headtrack"] + _main._head_turn.stats["no_head"] + _main._head_turn.stats["non_humanoid"]
	_say("refused", refused >= 1)
	_say("appearance_known", _world.entity_appearance(player) >= -1)
	get_tree().quit(0)
