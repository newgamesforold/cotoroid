# SPDX-License-Identifier: GPL-3.0-or-later
#
# How far a load is, for the bar of the loading screen (start_veil.gd).
# A load is a list of stages, each with the time it usually takes and how much of it is done, told
# by what does the work: the restore on its worker (CotoroidWorld.load_saved_progress), the files
# the model workers have parsed, the rooms and entities placed. What a load has to do is known only
# in parts (which models an area needs is known once the save is restored), so `plan` may be called
# again: it shares out what is left of the bar, and the bar never goes back. The times only place
# the bar; nothing waits for them. Presentation only.
extends RefCounted

const LOAD_PROFILE := preload("res://scripts/load_profile.gd")

## Usual times in milliseconds ("The loading bar").
## What follows the restore of a save, before its area is known.
const AFTER_RESTORE_MS := 5500.0
## A restore whose size is not known yet (the save's header is not read).
const RESTORE_MS := 1500.0
## The core's work for a new game.
const NEW_GAME_MS := 400.0
## What follows a door prefetch that was still parsing when its door was taken.
const AFTER_DOOR_MS := 1500.0
## Parsing a MiB of models on the workers together, and the least it takes.
const PARSE_MS_PER_MIB := 23.0
const PARSE_MIN_MS := 50.0
## The same for a door prefetch, which has fewer workers (model_prefetch.gd BACKGROUND_THREADS).
const DOOR_PARSE_MS_PER_MIB := 46.0
const ROOM_MS := 55.0
## One unit of `entity_cost`.
const ENTITY_MS := 1.6
const PANELS_MS := 450.0
## The first frames drawn with the new scene, before the screen lifts.
const SETTLE_MS := 600.0
## The same two when only the area changes: the panels stay and their shaders are compiled.
const PANELS_CHANGE_MS := 30.0
const SETTLE_CHANGE_MS := 350.0

## Only the area changes (a door), in a scene that is built: its panels stay.
var area_only := false
# The stages not finished when `plan` was called: [name, ms], in order.
var _stages: Array = []
var _at := -1
var _part := 0.0
# Where the bar was when `plan` was called.
var _from := 0.0
var _value := 0.0
## [stage, usual ms, ms it took] of the stages gone through, while LOAD_PROFILE is on (the way the
## times above were measured: smoke/title_continue_profile.gd prints it).
var timings: Array = []
var _since := 0


## What placing an entity of `kind` costs, in units of ENTITY_MS: an actor has a body, a head and
## weapons with their own clips, a marker only a place.
static func entity_cost(kind: String) -> float:
	match kind:
		"creature", "player":
			return 8.0
		"door", "placeable":
			return 2.0
		"waypoint", "trigger", "sound", "encounter", "store", "camera":
			return 0.1
	return 1.0


## The stages of a save's load before the save is restored.
func plan_restore(restore_ms := RESTORE_MS) -> void:
	plan([["restore", restore_ms], ["build", AFTER_RESTORE_MS]])


## The stages of an area's build, once the core has the area: `entities` is the sum of their
## `entity_cost`. The first one starts.
func plan_build(parse_bytes: int, rooms: int, entities: float) -> void:
	plan([
		["parse", maxf(PARSE_MIN_MS, PARSE_MS_PER_MIB * float(parse_bytes) / 1048576.0)],
		["rooms", ROOM_MS * rooms],
		["entities", ENTITY_MS * entities],
		["panels", PANELS_CHANGE_MS if area_only else PANELS_MS],
		["settle", SETTLE_CHANGE_MS if area_only else SETTLE_MS],
	])


## The stages of a module change whose door prefetch still has `parse_bytes` to parse.
func plan_door(parse_bytes: float) -> void:
	plan([
		["door", maxf(PARSE_MIN_MS, DOOR_PARSE_MS_PER_MIB * parse_bytes / 1048576.0)],
		["build", AFTER_DOOR_MS],
	])


## Shares out what is left of the bar between `stages` ([name, milliseconds] each, in order). The
## first one starts.
func plan(stages: Array) -> void:
	_note()
	_from = _value
	_stages = stages
	_at = 0
	_part = 0.0


## The stage `name` starts: the ones before it are done. One the plan lacks changes nothing.
func enter(stage: String) -> void:
	for i in _stages.size():
		if String(_stages[i][0]) == stage:
			_note()
			_at = i
			_part = 0.0
			_update()
			return


## `done` (0 to 1) of the running stage is done.
func part(done: float) -> void:
	_part = clampf(done, 0.0, 1.0)
	_update()


## Everything is done.
func finish() -> void:
	_note()
	_value = 1.0


## How much of the load is done, 0 to 1. It never goes back.
func value() -> float:
	return _value


func _update() -> void:
	var total := 0.0
	var done := 0.0
	for i in _stages.size():
		var ms := float(_stages[i][1])
		total += ms
		if i < _at:
			done += ms
		elif i == _at:
			done += ms * _part
	if total > 0.0:
		_value = maxf(_value, _from + (1.0 - _from) * done / total)


# The running stage ends: notes how long it took, when timing is on.
func _note() -> void:
	if not LOAD_PROFILE.on:
		return
	var now := Time.get_ticks_msec()
	if _at >= 0:
		timings.append([_stages[_at][0], _stages[_at][1], now - _since])
	_since = now
