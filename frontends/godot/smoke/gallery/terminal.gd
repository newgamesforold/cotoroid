# SPDX-License-Identifier: GPL-3.0-or-later
#
# The computer terminal in the interface gallery (smoke/ui_gallery.gd), with invented text.
extends RefCounted

const PANEL := preload("res://scripts/terminal_panel.gd")


## Calls the panel's `refresh` every frame, as the module does, and shows the whole text.
class Ticker:
	extends Node
	var panel

	func _process(_delta: float) -> void:
		panel.refresh()
		panel.complete_reveal()


class FakeWorld:
	extends Node
	var replies: Array = []

	func dialogue_active() -> bool:
		return true

	func dialogue_kind() -> String:
		return "computer"

	func dialogue_panel_wanted() -> bool:
		return true

	func dialogue_reply_count() -> int:
		return replies.size()

	func content_shot_kind() -> String:
		return ""

	func dialogue_node() -> int:
		return 1

	func dialogue_entry_text() -> String:
		return "Maintenance console. Door controls for the lower deck are locked. Enter an access code, or choose an action from the list below."

	func dialogue_awaiting_reply() -> bool:
		return not replies.is_empty()

	func dialogue_speaker_name() -> String:
		return "Deck console"

	func dialogue_terminal_skill() -> String:
		return "computeruse"

	func dialogue_reply_text(i: int) -> String:
		return replies[i]

	func dialogue_reply_exhausted(i: int) -> bool:
		return i == 2

	func dialogue_can_skip() -> bool:
		return false

	func party_pack() -> Array:
		return [{"base_item": 60, "tag": "K_COMPUTER_SPIKE", "stack": 3}]

	func item_serial() -> int:
		return 1

	func select_reply(_i: int) -> int:
		return -1


static func views() -> Array:
	return ["menu", "text_only"]


static func open(view: String, host: Node) -> Node:
	var world := FakeWorld.new()
	if view == "menu":
		world.replies = ["Open the lower deck doors.", "Read the day's log.", "Log out.", "Disable the alarm, if one is set and the console allows it."]
	var ticker := Ticker.new()
	host.add_child(ticker)
	ticker.add_child(world)
	var panel := PANEL.new()
	ticker.add_child(panel)
	panel.setup(world)
	ticker.panel = panel
	return ticker
