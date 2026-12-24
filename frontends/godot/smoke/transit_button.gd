# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the Map screen's return button (rapid transit, v0.2.0) against a
# stand-in world: always visible, dimmed (not hidden) when inactive, named by the content, an
# inactive press opens an OK-only refusal modal with the core's text, an active press always opens
# the OK/Cancel confirmation, OK closes the map and sends the command, a refused answer is
# signalled. Prints TRANSIT_BUTTON_OK.
extends Node

const PANEL := preload("res://scripts/map_panel.gd")
const KEYMAP := preload("res://scripts/keymap.gd")


class StubWorld:
	extends RefCounted
	var map: Dictionary = {"ok": false}
	var held := false
	var sent := 0
	var answer := {"state": "accepted", "reason": "", "text": ""}
	var open_asked := 0
	var open_state := "accepted"
	var after_open: Dictionary = {}

	func has_module() -> bool:
		return true

	func dialogue_active() -> bool:
		return false

	func input_release_all() -> void:
		pass

	func set_inventory_open(on: bool) -> void:
		held = on

	func area_map() -> Dictionary:
		return map

	func map_opened() -> int:
		open_asked += 1
		return 3

	func rapid_transit() -> int:
		sent += 1
		return 7

	func rapid_transit_result(_id: int) -> Dictionary:
		if _id == 3:
			if open_state == "accepted" and not after_open.is_empty():
				map = after_open
			return {"state": open_state, "reason": "", "text": ""}
		return answer


var _failures := 0
var _refusal := ""


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("transit_button FAIL: %s" % what)


func _on_refused(text: String) -> void:
	_refusal = text


func _ready() -> void:
	KEYMAP.install()
	var world := StubWorld.new()
	var panel := PANEL.new()
	panel.setup(world)
	add_child(panel)
	panel.transit_refused.connect(_on_refused)
	var button := panel.find_child("Return", true, false) as Button
	var confirm := panel.find_child("TransitConfirm", true, false) as Control
	var refusal := panel.find_child("TransitRefusal", true, false) as Control

	_open(panel)
	_check(button.visible, "the button is always visible")
	panel.close()

	world.map = {"ok": false, "return_shown": true, "return_enabled": true, "return_label": "Return to Hideout", "return_query": ""}
	_open(panel)
	_check(button.visible and not button.disabled and button.text == "Return to Hideout", "the content names the button")
	button.pressed.emit()
	_check(confirm.visible and panel.is_open() and world.sent == 0, "no query: the confirmation still appears")
	panel._go()
	_check(not panel.is_open() and world.sent == 1, "OK closes the map and sends the command")
	panel._process(0.0)
	_check(_refusal == "", "an accepted answer is not a refusal")

	world.map["return_query"] = "Return to the hideout?"
	_open(panel)
	button.pressed.emit()
	_check(confirm.visible and panel.is_open() and world.sent == 1, "a query asks first")
	panel._hide_confirm()
	_check(not confirm.visible and world.sent == 1, "cancelling sends nothing")
	button.pressed.emit()
	panel._go()
	_check(not panel.is_open() and world.sent == 2, "confirming closes the map and sends the command")

	world.map = {"ok": false, "return_shown": true, "return_enabled": false, "return_reason": "unescapable", "return_refusal_text": "Refused for a reason", "return_label": "Transit Back"}
	_open(panel)
	_check(button.visible and button.modulate.a < 1.0, "an inactive button is dimmed, not hidden")
	button.pressed.emit()
	_check(refusal.visible and not confirm.visible and world.sent == 2, "an inactive press opens the refusal modal, nothing is sent")
	_check(panel.find_child("Ok", true, false) != null and panel.find_child("TransitRefusal", true, false).find_child("No", true, false) == null, "the refusal has OK and no Cancel")
	panel._hide_confirm()
	_check(not refusal.visible, "OK dismisses it")
	panel.close()

	world.answer = {"state": "refused", "reason": "cannot_transit:no_script", "text": "The way back is not available."}
	world.map = {"ok": false, "return_shown": true, "return_enabled": true, "return_label": "Return"}
	_open(panel)
	panel._go()
	panel._process(0.0)
	_check(_refusal == "The way back is not available.", "a refused answer is signalled")


	# The content's open script decides the button: it is asked on every opening, the button stays
	# hidden until the core has answered, then shows what the script set.
	world.map = {"ok": false, "return_shown": true, "return_enabled": true, "return_label": "Stale"}
	world.after_open = {"ok": false, "return_shown": true, "return_enabled": true, "return_label": "Transit Back"}
	world.open_state = "pending"
	var asked := world.open_asked
	panel.open()
	_check(world.open_asked == asked + 1, "opening asks the core to run the open script")
	_check(not button.visible, "no stale button before the core has answered")
	world.open_state = "accepted"
	panel._process(0.0)
	_check(button.visible and button.text == "Transit Back", "the button shows what the open script set")
	panel.close()
	if _failures == 0:
		print("TRANSIT_BUTTON_OK")
	get_tree().quit(1 if _failures > 0 else 0)


func _open(panel) -> void:
	panel.open()
	panel._process(0.0)
