# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the auto-pause (ADR-0047 decision 4, scripts/combat_pause.gd): a stub world
# stands in for CotoroidWorld. An enemy sighted at the start of an encounter pauses once, with a
# brief "Enemy sighted" note; a further enemy of the same encounter does not; in a conversation
# or a cutscene it waits for control to return and is dropped when a party member is already in
# combat by then; the setting turns it off; and it never fires where the pause cannot hold the
# clock (a headless run). A failed order pauses (default on); the optional triggers stay off
# until their settings are on. Prints COMBAT_PAUSE_OK.
extends Node

const PAUSE := preload("res://scripts/combat_pause.gd")
const SETTINGS := preload("res://scripts/settings.gd")

var _failures := 0


class StubWorld extends Node:
	var windowed := true
	var paused := false
	var talking := false
	var cutscene := false
	var dead := {}
	var pauses := 0

	func hold_clock_for_screens() -> bool:
		return windowed

	func tactical_pause() -> bool:
		return paused

	func set_tactical_pause(on: bool) -> void:
		paused = on
		if on:
			pauses += 1

	func dialogue_active() -> bool:
		return talking

	func input_suspended() -> bool:
		return talking

	func camera_is_content() -> bool:
		return cutscene

	func entity_dead(index: int) -> bool:
		return dead.get(index, false)


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("combat_pause FAIL: %s" % what)


func _row(in_combat := false, hp := 40) -> Dictionary:
	return {"entity": 0, "leader": true, "player": true, "alive": hp > 0, "tag": "", "hp": hp, "max_hp": 40,
		"in_combat": in_combat, "current": {}, "orders": [], "has_round": false, "round_start": 0}


func _sighted(start: bool) -> Dictionary:
	return {"kind": "enemy_sighted", "tick": 10, "hostile": 3, "observer": 0, "actor": -1, "action": -1, "reason": "", "encounter_start": start}


func _ready() -> void:
	for key in ["combat/pause_sighted", "combat/pause_order_failed", "combat/pause_member_low", "combat/pause_target_dead", "combat/pause_queue_empty", "combat/pause_every_round"]:
		SETTINGS.set_value(key, SETTINGS.defaults()[key])
	_check(SETTINGS.get_value("combat/pause_sighted") == true, "sighted defaults on")
	_check(SETTINGS.get_value("combat/pause_order_failed") == false and SETTINGS.get_value("combat/pause_member_low") == false and SETTINGS.get_value("combat/pause_every_round") == false, "the others default off")
	var world := StubWorld.new()
	add_child(world)
	var pause: RefCounted = PAUSE.new(world)
	var calm: Array = [_row()]

	# One sighting at the start of an encounter pauses once and says so.
	pause.update(0.016, [_sighted(true)], calm)
	_check(world.paused and world.pauses == 1 and pause.fired == 1, "an enemy sighted pauses once")
	_check(pause.note == "Enemy sighted", "with a brief note: '%s'" % pause.note)
	pause.update(0.016, [_sighted(true)], calm)
	_check(world.pauses == 1, "a pause already on is not set again")
	pause.update(3.5, [], calm)
	_check(pause.note == "", "the note goes after a few seconds")
	_check(pause.holding(), "the bar stays up while the pause it set holds")
	world.paused = false
	pause.update(0.016, [], calm)
	_check(not pause.holding(), "until the player resumes")
	world.paused = true

	# A further enemy of the same encounter (encounter_start false) does not pause.
	world.paused = false
	pause.update(0.016, [_sighted(false), _sighted(false)], calm)
	_check(not world.paused, "a further enemy does not pause")

	# In a conversation it waits for control to return.
	world.talking = true
	pause.update(0.016, [_sighted(true)], calm)
	pause.update(0.016, [], calm)
	_check(not world.paused, "held during a conversation")
	world.talking = false
	pause.update(0.016, [], calm)
	_check(world.paused and pause.fired == 2, "and pauses once control returns")
	world.paused = false
	pause.update(0.016, [], calm)
	_check(not world.paused, "and only once")

	# A cutscene holds it too; a fight already under way by then drops it.
	world.cutscene = true
	pause.update(0.016, [_sighted(true)], calm)
	_check(not world.paused, "held during a cutscene")
	world.cutscene = false
	pause.update(0.016, [], [_row(true)])
	_check(not world.paused, "dropped when a party member is already in combat")
	pause.update(0.016, [], calm)
	_check(not world.paused, "and not raised again")

	# The setting turns it off.
	SETTINGS.set_value("combat/pause_sighted", false)
	pause.update(0.016, [_sighted(true)], calm)
	_check(not world.paused, "the setting off: no pause")
	SETTINGS.set_value("combat/pause_sighted", true)

	# Never where the pause cannot hold the clock (a headless or smoke run).
	SETTINGS.set_value("combat/pause_order_failed", true)
	world.windowed = false
	var before := world.pauses
	pause.update(0.016, [_sighted(true)], calm)
	pause.update(0.016, [{"kind": "order_failed", "reason": "target_dead"}], calm)
	_check(world.pauses == before and not world.paused, "not in a run whose clock the pause cannot hold")
	world.windowed = true

	# A failed order pauses only once its setting is on; so does nothing else by default.
	SETTINGS.set_value("combat/pause_order_failed", false)
	pause.update(0.016, [{"kind": "order_failed", "reason": "not_enough_force_points"}], calm)
	_check(not world.paused, "a failed order does not pause by default")
	SETTINGS.set_value("combat/pause_order_failed", true)
	pause.update(0.016, [{"kind": "order_failed", "reason": "not_enough_force_points"}], calm)
	_check(world.paused and pause.note == "Order failed", "a failed order pauses once on")
	world.paused = false
	pause.update(0.016, [{"kind": "order_dropped", "reason": "clear_orders"}], calm)
	_check(not world.paused, "an order the player cleared does not")
	SETTINGS.set_value("combat/pause_order_failed", false)
	pause.update(0.016, [], [_row(true, 5)])
	pause.update(0.016, [], [_row(true, 30)])
	_check(not world.paused, "a member low, a new round and the rest stay off by default")

	# The optional triggers, once their settings are on.
	SETTINGS.set_value("combat/pause_member_low", true)
	pause.reset()
	pause.update(0.016, [], [_row(true, 30)])
	pause.update(0.016, [], [_row(true, 5)])
	_check(world.paused and pause.note.ends_with("is low"), "a member low pauses once on: '%s'" % pause.note)
	world.paused = false
	pause.update(0.016, [], [_row(true, 4)])
	_check(not world.paused, "and not again while still low")
	SETTINGS.set_value("combat/pause_member_low", false)
	SETTINGS.set_value("combat/pause_every_round", true)
	var round_row := _row(true)
	round_row["has_round"] = true
	round_row["round_start"] = 100
	pause.update(0.016, [], [round_row])
	_check(world.paused and pause.note == "New round", "every round: pauses on a new round")
	world.paused = false
	pause.update(0.016, [], [round_row])
	_check(not world.paused, "once per round")
	SETTINGS.set_value("combat/pause_every_round", false)
	SETTINGS.set_value("combat/pause_target_dead", true)
	var attacking := _row(true)
	attacking["current"] = {"kind": "attack", "target": 3, "action": 1}
	pause.update(0.016, [], [attacking])
	world.dead[3] = true
	pause.update(0.016, [], [_row(true)])
	_check(world.paused and pause.note == "Target down", "the target's death pauses on")
	world.paused = false
	SETTINGS.set_value("combat/pause_target_dead", false)
	SETTINGS.set_value("combat/pause_queue_empty", true)
	var busy_row := _row(true)
	busy_row["current"] = {"kind": "attack", "target": 4, "action": 2}
	pause.update(0.016, [], [busy_row])
	pause.update(0.016, [], [_row(true)])
	_check(world.paused and pause.note == "Nothing queued", "an empty queue pauses on")
	SETTINGS.set_value("combat/pause_queue_empty", false)

	if _failures == 0:
		print("COMBAT_PAUSE_OK")
	get_tree().quit(1 if _failures > 0 else 0)
