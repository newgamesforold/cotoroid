# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of SetLightsaberPowered in scripts/gear.gd: a stub world and module stand in for
# the core, a weapon node carries an AnimationPlayer with the powerup/powerdown clips. The script's
# override lights a blade out of combat and darkens one in combat, no override follows combat, and
# a change without a transition (read from the Lightsaber presentation event) lands on the end
# pose without playing a clip. Prints SABER_OVERRIDE_OK.
extends Node

const GEAR := preload("res://scripts/gear.gd")

var _failures := 0


class StubWorld extends Node:
	signal step_events(events_json: String)
	var override := -1
	var combat := false

	func entity_index_for_id(index: int, generation: int) -> int:
		return index if generation == 0 and index == 0 else -1

	func entity_saber_override(_i: int) -> int:
		return override

	func entity_weapon_ready(_i: int) -> bool:
		return combat

	func entity_anim_is_held(_i: int) -> bool:
		return false


class StubModule extends Node:
	var world: Node
	var _right_weapon_node := [null]
	var _left_weapon_node := [null]


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("saber_override FAIL: %s" % what)


func _saber() -> Node3D:
	var weapon := Node3D.new()
	var player := AnimationPlayer.new()
	weapon.add_child(player)
	var lib := AnimationLibrary.new()
	for clip in [GEAR.POWER_UP, GEAR.POWER_DOWN]:
		var a := Animation.new()
		a.length = 1.0
		lib.add_animation(clip, a)
	player.add_animation_library("", lib)
	return weapon


func _event(powered: bool, transition: bool) -> String:
	return JSON.stringify([{"Presentation": {"tick": 1, "change": {"Lightsaber": {
		"entity": {"index": 0, "generation": 0}, "overridden": true, "powered": powered, "transition": transition}}}}])


func _ready() -> void:
	var world := StubWorld.new()
	add_child(world)
	var module := StubModule.new()
	module.world = world
	add_child(module)
	var weapon := _saber()
	module.add_child(weapon)
	module._right_weapon_node[0] = weapon
	var player: AnimationPlayer = weapon.get_child(0)
	var gear = GEAR.new()

	# No override, no combat: built dark at the end pose.
	gear.update(module, 0)
	_check(gear.stats["built_dark"] == 1 and not player.is_playing(), "built dark")
	# The override lights it out of combat, with the transition.
	world.override = 1
	gear.update(module, 0)
	_check(gear.stats["powerups"] == 1 and player.assigned_animation == GEAR.POWER_UP and player.is_playing(), "override lights with powerup")
	player.pause()
	# Override off (forced) darkens it although in combat.
	world.combat = true
	world.override = 0
	gear.update(module, 0)
	_check(gear.stats["powerdowns"] == 1 and player.assigned_animation == GEAR.POWER_DOWN, "override off darkens in combat")
	# No override follows combat.
	world.override = -1
	gear.update(module, 0)
	_check(gear.stats["powerups"] == 2 and player.assigned_animation == GEAR.POWER_UP, "no override follows combat")
	# An instant change: the event says no transition, the next edge snaps to the end pose.
	gear.update(module, 0)  # connects
	world.step_events.emit(_event(false, false))
	await get_tree().process_frame
	_check(gear._instant.has(0), "instant flag set by the event")
	world.combat = false
	world.override = 0
	var powerdowns: int = gear.stats["powerdowns"]
	gear.update(module, 0)
	var down_len: float = player.get_animation(GEAR.POWER_DOWN).length
	_check(gear.stats["powerdowns"] == powerdowns and gear.stats["snapped"] == 1, "instant edge not counted as a played clip")
	_check(player.assigned_animation == GEAR.POWER_DOWN and not player.is_playing() and is_equal_approx(player.current_animation_position, down_len), "instant edge lands on the end pose")
	_check(not gear._instant.has(0), "flag consumed")
	# A change with a transition clears a pending flag and plays.
	world.step_events.emit(_event(true, false))
	await get_tree().process_frame
	world.step_events.emit(_event(true, true))
	await get_tree().process_frame
	world.override = 1
	gear.update(module, 0)
	_check(gear.stats["powerups"] == 3 and player.is_playing(), "transition change plays")

	if _failures == 0:
		print("SABER_OVERRIDE_OK")
	get_tree().quit(0 if _failures == 0 else 1)
