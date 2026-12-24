# SPDX-License-Identifier: GPL-3.0-or-later
#
# The journal in the interface gallery (smoke/ui_gallery.gd), with invented quests.
extends RefCounted

const PANEL := preload("res://scripts/journal_panel.gd")


class FakeWorld:
	extends RefCounted
	var entries: Array = []

	func has_module() -> bool:
		return true

	func dialogue_active() -> bool:
		return false

	func input_release_all() -> void:
		pass

	func set_inventory_open(_on: bool) -> void:
		pass

	func message_log_serial() -> int:
		return 1

	func journal_text() -> Array:
		return entries


static func views() -> Array:
	return ["quests", "empty"]


static func _entry(tag: String, title: String, text: String, priority: int, ends: bool) -> Dictionary:
	return {"tag": tag, "state": 1, "priority": priority, "name_ref": -1, "name": title, "text_ref": -1, "text": text, "ends_quest": ends}


static func open(view: String, host: Node) -> Node:
	var world := FakeWorld.new()
	if view == "quests":
		world.entries = [
			_entry("a", "The missing courier", "Someone in the lower levels saw the courier last. Ask around the market and report back when you know more. This line runs on so that the text wraps across the card.", 1, false),
			_entry("b", "A very long quest name that has to shorten with an ellipsis in the list", "Short text.", 2, false),
			_entry("c", "Repairs for the droid", "The droid needs a part from the store.", 3, false),
			_entry("d", "The first errand", "Done and paid.", 1, true),
		]
	var panel := PANEL.new()
	panel.setup(world)
	host.add_child(panel)
	panel.open()
	return panel
