# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the friendly-item setting (combat/item_mode, ADR-0047 amendment): the row
# exists with exactly two choices and "One free per round" as its default, refuses any other
# value and survives a round trip through the settings file; the Combat page of the Settings
# screen shows it as a drop-down that writes the choice; and, against a stub world, the Use
# button sends a friendly item Free by default and as an Order with "Takes an action" in a
# fight, never out of one, and shows the "Will use when unpaused" toast for an order only.
# Prints COMBAT_ITEM_MODE_OK.
extends Node

const SETTINGS := preload("res://scripts/settings.gd")
const SCREEN := preload("res://scripts/settings_screen.gd")
const ACTIONS_PANEL := preload("res://scripts/actions_panel.gd")

const TEMP_FILE := "user://combat_item_mode_smoke.cfg"

var _failures := 0


class StubWorld extends Node:
	var held := false
	var in_combat := true
	var next_id := 1
	var outcomes := {}
	var calls: Array = []

	func has_module() -> bool:
		return true

	func dialogue_active() -> bool:
		return false

	func tick() -> int:
		return 0

	func clock_held() -> bool:
		return held

	func item_needs_target(item: int) -> bool:
		return item >= 100

	func combat_status() -> Array:
		return [{"leader": true, "in_combat": in_combat}]

	func use_item_queued(item: int, target: int, queue: String) -> int:
		calls.append([item, target, queue])
		next_id += 1
		return next_id

	func command_outcome(id: int) -> String:
		return outcomes.get(id, "pending")

	func leader_force_points() -> Array:
		return [10, 10]

	func leader_powers() -> Array:
		return []

	func object_actions(_index: int) -> Array:
		return []


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("combat_item_mode FAIL: %s" % what)


func _ready() -> void:
	SETTINGS.parse_args(PackedStringArray(["--settings=" + TEMP_FILE]))
	SETTINGS.load_file()

	# The row: exactly two choices, the free use is the default.
	var row: Array = []
	for r in SETTINGS.table():
		if r[0] == SETTINGS.COMBAT_ITEM_MODE:
			row = r
	_check(not row.is_empty() and row[0] == "combat/item_mode" and row[2] == "choice", "the row is a choice")
	_check(row[3] == "free", "the default is the free use")
	_check(row[5] == [["free", "One free per round"], ["action", "Takes an action"]], "exactly two choices: %s" % [row[5]])
	_check(SETTINGS.get_value(SETTINGS.COMBAT_ITEM_MODE) == "free", "unset: free")
	_check(SETTINGS.set_value(SETTINGS.COMBAT_ITEM_MODE, "bogus") != "", "another value is refused")
	_check(SETTINGS.set_value(SETTINGS.COMBAT_ITEM_MODE, true) != "", "a value of the wrong type is refused")
	_check(SETTINGS.get_value(SETTINGS.COMBAT_ITEM_MODE) == "free", "and nothing changed")
	_check(SETTINGS.set_value(SETTINGS.COMBAT_ITEM_MODE, "action") == "", "the other choice is accepted")
	SETTINGS.load_file()
	_check(SETTINGS.get_value(SETTINGS.COMBAT_ITEM_MODE) == "action", "and read back from the file")
	SETTINGS.set_value(SETTINGS.COMBAT_ITEM_MODE, "free")
	DirAccess.remove_absolute(ProjectSettings.globalize_path(TEMP_FILE))
	SETTINGS.load_file()

	# The Combat page draws it as a drop-down that writes the choice (and still draws the bool rows).
	var body := VBoxContainer.new()
	add_child(body)
	var changes: Array = []
	SCREEN.fill_combat(body, SETTINGS.table(), func(k: String) -> Variant: return SETTINGS.get_value(k),
		func(k: String, v: Variant) -> void: changes.append([k, v]), func() -> void: pass)
	var picker: OptionButton = body.find_child("combat_item_mode", true, false)
	_check(picker != null and picker.item_count == 2, "the Combat page has the drop-down")
	_check(picker != null and picker.selected == 0 and picker.get_item_text(0) == "One free per round", "set to the current value")
	_check(body.find_child("combat_pause_sighted", true, false) is CheckBox, "the Combat page keeps its check boxes")
	if picker != null:
		picker.item_selected.emit(1)
		_check(changes == [["combat/item_mode", "action"]], "choosing writes the value: %s" % [changes])

	# The Use button.
	var world := StubWorld.new()
	add_child(world)
	var panel: CanvasLayer = ACTIONS_PANEL.new()
	add_child(panel)
	panel.setup(world)
	panel.begin_use(5)
	_check(world.calls.back() == [5, -1, "free"], "default, in a fight: free: %s" % [world.calls.back()])
	SETTINGS.set_value(SETTINGS.COMBAT_ITEM_MODE, "action")
	panel.begin_use(5)
	_check(world.calls.back() == [5, -1, "order"], "Takes an action, in a fight: an order: %s" % [world.calls.back()])
	world.in_combat = false
	panel.begin_use(5)
	_check(world.calls.back() == [5, -1, "free"], "Takes an action, out of a fight: free")
	world.in_combat = true

	# The toast: an order sent while the clock is held says it will be used; a free use does not.
	world.held = true
	var id := world.next_id + 1
	panel.begin_use(5)
	world.outcomes[id] = "accepted"
	panel._process(0.016)
	_check(panel.toasts_shown() == 1 and panel._toast.text == "Will use when unpaused", "an order sent while paused shows the toast")
	SETTINGS.set_value(SETTINGS.COMBAT_ITEM_MODE, "free")
	id = world.next_id + 1
	panel.begin_use(5)
	world.outcomes[id] = "accepted"
	panel._process(0.016)
	_check(panel.toasts_shown() == 1, "a free use sent while paused shows none")

	if _failures == 0:
		print("COMBAT_ITEM_MODE_OK")
	get_tree().quit(1 if _failures > 0 else 0)
