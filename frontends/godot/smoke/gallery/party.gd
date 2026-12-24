# SPDX-License-Identifier: GPL-3.0-or-later
#
# The party selection screen in the interface gallery (smoke/ui_gallery.gd), with invented companions.
extends RefCounted

const PANEL := preload("res://scripts/party_panel.gd")


class FakeWorld:
	extends RefCounted
	var slots: Array = []
	var max_picks := 2

	func has_module() -> bool:
		return true

	func party_screen_open() -> bool:
		return true

	func party_screen_serial() -> int:
		return 1

	func party_screen_max_picks() -> int:
		return max_picks

	func party_screen_exit_script() -> String:
		return ""

	func party_screen_slots() -> Array:
		return slots

	func choose_party(_ids: PackedInt32Array) -> int:
		return 1

	func cancel_party_selection() -> int:
		return 2


static func views() -> Array:
	return ["choose", "forced", "empty"]


static func _slot(npc: int, shown: String, chosen: bool, forced: bool, selectable: bool) -> Dictionary:
	return {"npc": npc, "template": "", "name": shown, "portrait": "", "chosen": chosen, "forced": forced, "selectable": selectable}


static func open(view: String, host: Node) -> Node:
	var world := FakeWorld.new()
	match view:
		"choose":
			world.max_picks = 2
			world.slots = [
				_slot(0, "Wren Vance", true, false, true),
				_slot(1, "Old Marrek-Tan the Wanderer", false, false, true),
				_slot(2, "Juno", false, false, true),
				_slot(3, "Zed", false, false, false),
				_slot(4, "", false, false, true),
				_slot(5, "Corin", false, false, true),
				_slot(6, "Tess", false, false, true),
				_slot(7, "Brask", false, false, false),
			]
		"forced":
			world.max_picks = 3
			world.slots = [
				_slot(0, "Wren Vance", true, true, true),
				_slot(1, "Juno", false, false, true),
				_slot(2, "Zed", false, false, false),
			]
	var panel := PANEL.new()
	panel.setup(world)
	host.add_child(panel)
	return panel
