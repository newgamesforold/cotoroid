# SPDX-License-Identifier: GPL-3.0-or-later
#
# Auto-pause (ADR-0047 decision 4). The
# core only reports; pausing is the frontend's choice (ADR-0013 decision 6, ADR-0017), and it
# is the existing tactical pause (`set_tactical_pause`), so the inventory opens and equipment
# changes while it holds, which is the point: shields, stims and weapons are set before the
# first blow.
#
#   * An enemy sighted at the start of an encounter (`EnemySighted` with `encounter_start`)
#     pauses once. In a conversation or a cutscene it is held until control returns, and
#     dropped if a party member is already in combat by then.
#   * Five more triggers, default off: an order that failed, a member low on health, the
#     target killed, the queue run dry, every round.
#   * It fires only where the existing pause can hold the clock: a windowed scene
#     (`hold_clock_for_screens`). A headless bot or smoke run never pauses.
#
# `update(delta, notices, rows)` is called once a frame with the adapter's drained notices
# (`take_combat_notices`) and `combat_status()` rows. `note` is the words for the paused
# label ("Enemy sighted") while it is fresh.
extends RefCounted

const SETTINGS := preload("res://scripts/settings.gd")

const NOTE_SECONDS := 3.0
const LOW_BELOW := 0.25
const LOW_RESET := 0.4

var world: Object
var note := ""
var fired := 0

var _note_left := 0.0
var _held_sighting := false
var _low := {}
var _last_target := -1
var _had_queue := false
var _last_round := -1
var _holding := false


func _init(w: Object = null) -> void:
	world = w


func reset() -> void:
	note = ""
	_note_left = 0.0
	_held_sighting = false
	_low = {}
	_last_target = -1
	_had_queue = false
	_last_round = -1
	_holding = false


## Whether a pause this set is still on: the combat bar stays up for it, even before a blow.
func holding() -> bool:
	return _holding


## Whether the pause can hold the clock here (a windowed scene); never in a headless run.
func windowed() -> bool:
	return world.has_method("hold_clock_for_screens") and bool(world.hold_clock_for_screens())


## A conversation or a cutscene has the player's control.
func busy() -> bool:
	return bool(world.dialogue_active()) or bool(world.input_suspended()) or bool(world.camera_is_content())


func update(delta: float, notices: Array, rows: Array) -> void:
	if _holding and not world.tactical_pause():
		_holding = false
	if _note_left > 0.0:
		_note_left -= delta
		if _note_left <= 0.0:
			note = ""
	var in_combat := false
	for row in rows:
		in_combat = in_combat or bool(row.get("in_combat", false))
	for n in notices:
		var kind: String = n.get("kind", "")
		if kind == "enemy_sighted" and bool(n.get("encounter_start", false)) and _on("combat/pause_sighted"):
			_held_sighting = true
		elif kind == "order_failed" and _on("combat/pause_order_failed") and not busy():
			_trigger("Order failed")
	if _held_sighting and not busy():
		_held_sighting = false
		if not in_combat:
			_trigger("Enemy sighted")
	if busy():
		return
	_edges(rows)


# The optional triggers, each an edge so it fires once.
func _edges(rows: Array) -> void:
	var leader: Dictionary = {}
	for row in rows:
		if bool(row.get("leader", false)):
			leader = row
		var key := int(row.get("entity", -1))
		var max_hp := maxi(1, int(row.get("max_hp", 1)))
		var ratio := float(row.get("hp", 0)) / float(max_hp)
		if bool(row.get("alive", true)) and ratio < LOW_BELOW:
			if not _low.get(key, false):
				_low[key] = true
				if _on("combat/pause_member_low"):
					_trigger("%s is low" % str(row.get("tag", "A party member")))
		elif ratio >= LOW_RESET:
			_low[key] = false
	if leader.is_empty():
		return
	var current: Dictionary = leader.get("current", {})
	var orders: Array = leader.get("orders", [])
	if current.get("kind", "") == "attack" and int(current.get("target", -1)) >= 0:
		_last_target = int(current["target"])
	elif _last_target >= 0 and world.entity_dead(_last_target):
		_last_target = -1
		if _on("combat/pause_target_dead"):
			_trigger("Target down")
	if not current.is_empty() or not orders.is_empty():
		_had_queue = true
	elif _had_queue and bool(leader.get("in_combat", false)):
		_had_queue = false
		if _on("combat/pause_queue_empty"):
			_trigger("Nothing queued")
	if bool(leader.get("has_round", false)):
		var start := int(leader.get("round_start", -1))
		if start != _last_round:
			_last_round = start
			if _on("combat/pause_every_round"):
				_trigger("New round")
	else:
		_last_round = -1


func _on(key: String) -> bool:
	return bool(SETTINGS.get_value(key))


# Pauses (once; a pause already on is left alone) and keeps the words for the label.
func _trigger(text: String) -> void:
	if not windowed() or world.tactical_pause():
		return
	world.set_tactical_pause(true)
	_holding = true
	note = text
	_note_left = NOTE_SECONDS
	fired += 1
