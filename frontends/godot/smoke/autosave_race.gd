# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the autosave policy (scripts/autosave.gd, ADR-0057 amendment 1) on a stand-in
# world: an area entry asks for a save, going into a race track (an area that declares a minigame)
# or coming back from one does not and drops a request still waiting, and a load inside a race
# counts as being in it. No game content. Prints `autosave_race: name=value` lines and
# AUTOSAVE_RACE_OK, or `autosave_race FAIL ...` lines.
#   godot --headless --path frontends/godot res://smoke/autosave_race.tscn -- --autosave=1
extends Node

const AUTOSAVE := preload("res://scripts/autosave.gd")


class FakeWorld:
	extends RefCounted
	var module := "street"
	var race := false
	var now := 100

	func tick() -> int:
		return now

	func area_is_minigame() -> bool:
		return race

	func module_name() -> String:
		return module


var _failed := false


func _check(name: String, got: Variant, want: Variant) -> void:
	print("autosave_race: %s=%s" % [name, got])
	if got != want:
		_failed = true
		print("autosave_race FAIL %s: got %s, want %s" % [name, got, want])


func _enter(world: FakeWorld, policy: Node, module: String, race: bool) -> void:
	world.module = module
	world.race = race
	world.now += 10
	policy._on_step_events(JSON.stringify([{"ModuleChanged": {"source": "Script", "module": module}}]))


func _ready() -> void:
	var world := FakeWorld.new()
	var policy: Node = AUTOSAVE.new()
	# No scene: _process waits, so the pending request stays visible.
	policy.setup(world, null)
	add_child(policy)

	_enter(world, policy, "registration", false)
	_check("area_entry", policy.pending(), "area")
	_enter(world, policy, "track", true)
	_check("going_to_race", policy.pending(), "")
	_enter(world, policy, "registration", false)
	_check("back_from_race", policy.pending(), "")
	_check("skipped", policy.skipped, 2)
	_enter(world, policy, "street", false)
	_check("next_area_entry", policy.pending(), "area")
	# The content's own autosave still counts in a race area (the minigame gate holds it).
	_enter(world, policy, "track", true)
	policy._on_step_events(JSON.stringify([{"AutoSaveRequested": {}}]))
	_check("script_request_in_race", policy.pending(), "script")
	# A save loaded inside the race: coming back from it is still no save.
	policy.reset()
	_check("reset_drops", policy.pending(), "")
	_enter(world, policy, "registration", false)
	_check("back_after_load", policy.pending(), "")

	if _failed:
		get_tree().quit(1)
		return
	print("AUTOSAVE_RACE_OK")
	get_tree().quit(0)
