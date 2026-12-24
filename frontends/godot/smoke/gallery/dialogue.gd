# SPDX-License-Identifier: GPL-3.0-or-later
#
# The conversation panel in the interface gallery (smoke/ui_gallery.gd), with an invented exchange.
extends RefCounted

const PANEL := preload("res://scripts/dialogue_panel.gd")


## Calls the panel's `refresh` every frame, as the module does.
class Ticker:
	extends Node
	var panel

	func _process(_delta: float) -> void:
		panel.refresh()


class FakeWorld:
	extends Node
	var replies: Array = []
	var awaiting := true
	var cinematic := true

	func dialogue_active() -> bool:
		return true

	func dialogue_node() -> int:
		return 1

	func dialogue_awaiting_reply() -> bool:
		return awaiting

	func dialogue_kind() -> String:
		return "cinematic" if cinematic else "bark"

	func dialogue_panel_wanted() -> bool:
		return true

	func dialogue_can_skip() -> bool:
		return true

	func dialogue_speaker_name() -> String:
		return "Dock foreman"

	func dialogue_entry_text() -> String:
		return "[Persuade] You are late, and the freight does not load itself. Tell me why I should not dock your pay, and keep it short: the shift bell rings soon."

	func dialogue_reply_count() -> int:
		return replies.size()

	func dialogue_reply_text(i: int) -> String:
		return replies[i]

	func dialogue_reply_exhausted(i: int) -> bool:
		return i == 3

	func skip_node() -> int:
		return -1

	func select_reply(_i: int) -> int:
		return -1


static func views() -> Array:
	return ["replies", "speaking"]


static func open(view: String, host: Node) -> Node:
	var world := FakeWorld.new()
	world.awaiting = view == "replies"
	if view == "replies":
		world.replies = [
			"[Persuade] The courier was hurt; I stopped to help, and I will work the extra hours.",
			"[Lie] A gate jammed on the lower level. It was not my fault.",
			"I will take the freight now. A short word, then I am gone, and the matter can rest there without any more trouble.",
			"[Leave.]",
		]
	var ticker := Ticker.new()
	host.add_child(ticker)
	ticker.add_child(world)
	var panel := PANEL.new()
	ticker.add_child(panel)
	panel.setup(world)
	ticker.panel = panel
	return ticker
