# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the KotOR II screens of protocol v46 (ADR-0066): the swoop upgrade screen
# (scripts/swoop_upgrade_panel.gd) and the Force form picker (scripts/form_picker.gd, with the
# words of scripts/form_text.gd) against stand-in worlds with invented data: no module, no
# content, no game files. Each takes any object with the calls of CotoroidWorld it uses, so this
# checks their own logic (when they show, the rows and what is marked, the commands their buttons
# and Esc send, the core's message) without a core. The commands' real effect is the core's own
# (crates/cotoroid-core/tests) and the adapter's (crates/cotoroid-frontend/src/stepper/swoop_upgrade.rs,
# forms.rs).
# One `swoop_forms_smoke: name=value` line per observation; the test reads them.
#   godot --headless --path frontends/godot res://smoke/swoop_forms_smoke.tscn
extends Node

const SWOOP_PANEL := preload("res://scripts/swoop_upgrade_panel.gd")
const FORM_PICKER := preload("res://scripts/form_picker.gd")
const FORM_TEXT := preload("res://scripts/form_text.gd")
const UI := preload("res://scripts/ui_kit.gd")


# The calls the swoop panel makes of CotoroidWorld, recorded.
class SwoopWorld:
	extends RefCounted
	var open := false
	var talking := false
	var opening := 1
	var changes := 1
	var message := ""
	var slots: Array = []
	var parts: Array = []
	var calls: Array = []
	var next_id := 10

	func has_module() -> bool:
		return true

	func dialogue_active() -> bool:
		return talking

	func swoop_screen_open() -> bool:
		return open

	func swoop_screen_serial() -> int:
		return opening

	func swoop_change_serial() -> int:
		return changes

	func swoop_message() -> String:
		return message

	func swoop_screen_view() -> Dictionary:
		return {"slots": slots, "parts": parts} if open else {}

	func equip_swoop_part(slot: int, row: int) -> int:
		next_id += 1
		calls.append(["equip", slot, row])
		return next_id

	func close_swoop_upgrade_screen() -> int:
		next_id += 1
		calls.append(["close"])
		return next_id


# The calls the form picker makes of CotoroidWorld, recorded.
class FormWorld:
	extends RefCounted
	var forms: Dictionary = {}
	var talking := false
	var held := false
	var calls: Array = []

	func has_module() -> bool:
		return true

	func dialogue_active() -> bool:
		return talking

	func leader_forms() -> Dictionary:
		return forms

	func set_form(actor: int, form: int) -> int:
		calls.append(["set_form", actor, form])
		return 1

	func input_release_all() -> void:
		pass

	func set_inventory_open(on: bool) -> void:
		held = on
		calls.append(["hold", on])


func _say(name: String, value: Variant) -> void:
	print("swoop_forms_smoke: %s=%s" % [name, value])


func _key(code: Key) -> InputEventKey:
	var ev := InputEventKey.new()
	ev.keycode = code
	ev.pressed = true
	return ev


func _frames(n: int) -> void:
	for i in n:
		await get_tree().process_frame


func _part(row: int, group: int, level: int, name: String, desc: String, equipped_in: int, held := true) -> Dictionary:
	return {"row": row, "group": group, "level": level, "name": name, "description": desc, "equipped_in": equipped_in, "held": held}


func _rows(list: Node) -> Array:
	var out := []
	for c in list.find_children("*", "Button", true, false):
		if c.has_meta("key"):
			out.append(c)
	return out


func _names(list: Node) -> String:
	var out := PackedStringArray()
	for b in _rows(list):
		out.append("%s:%s" % [b.text, b.sub])
	return ",".join(out)


func _ready() -> void:
	_run.call_deferred()


func _run() -> void:
	await _swoop()
	await _forms()
	get_tree().quit(0)


func _swoop() -> void:
	var fake := SwoopWorld.new()
	fake.slots = [{"slot": 0, "equipped": 1, "level": 1}, {"slot": 1, "equipped": 0, "level": 0}, {"slot": 2, "equipped": 0, "level": 0}]
	fake.parts = [
		_part(0, 0, 0, "Stock part", "", -1),
		_part(1, 0, 1, "Test engine", "A made-up engine.", 0),
		_part(2, 1, 2, "Test accelerator", "", -1),
		_part(3, 2, 1, "Test frame", "", -1),
		_part(4, 0, 3, "Big engine", "A bigger made-up engine.", -1),
		_part(5, 2, 2, "Better frame", "", -1, false),
	]
	var panel := SWOOP_PANEL.new()
	panel.setup(fake)
	add_child(panel)
	await _frames(2)
	_say("hidden_while_closed", "%s calls=%d" % [not panel.panel_visible(), fake.calls.size()])

	fake.open = true
	await _frames(3)
	_say("shown_when_open", "%s" % panel.panel_visible())
	# Each slot lists the stock part and the parts of its own group, the held one marked.
	_say("engine_rows", _names(panel._panes[0]["list"]))
	_say("accelerator_rows", _names(panel._panes[1]["list"]))
	_say("frame_rows", _names(panel._panes[2]["list"]))
	# A part the party lacks is listed, greyed, and cannot be chosen.
	_say("frame_greyed", "%s" % [_rows(panel._panes[2]["list"]).map(func(b): return b.disabled)])
	_say("equipped_head", (panel._panes[0]["equipped"] as Label).text)
	_say("stock_head", (panel._panes[1]["equipped"] as Label).text)
	_say("description_shown", "%s" % (panel._panes[0]["list"].find_children("*", "Label", true, false).filter(func(l): return l.text.contains("made-up")).size() == 2))

	# A click on a part sends EquipSwoopPart for its slot and row; the core decides.
	_rows(panel._panes[0]["list"])[2].emit_signal("pressed")
	_rows(panel._panes[1]["list"])[1].emit_signal("pressed")
	_say("commands", "%s" % [fake.calls])

	# After the core moved the part, the panel reads again when the change serial moves.
	fake.slots[0]["equipped"] = 4
	fake.slots[0]["level"] = 3
	fake.parts[4]["equipped_in"] = 0
	fake.parts[1]["equipped_in"] = -1
	fake.changes += 1
	await _frames(2)
	_say("after_equip", "%s | %s" % [(panel._panes[0]["equipped"] as Label).text, _names(panel._panes[0]["list"])])

	# A refusal is said in player words; no message after it is gone.
	fake.message = "equip refused: cannot_equip_swoop_part:wrong_slot"
	fake.changes += 1
	await _frames(2)
	_say("refusal", panel._message.text)
	fake.message = ""
	fake.changes += 1
	await _frames(2)
	_say("refusal_cleared", "empty=%s" % (panel._message.text == ""))

	# Close, Esc and the pad's back button send CloseSwoopUpgradeScreen; the core hides it.
	fake.calls.clear()
	panel._close_button.emit_signal("pressed")
	panel._unhandled_key_input(_key(KEY_ESCAPE))
	var back := InputEventJoypadButton.new()
	back.button_index = JOY_BUTTON_B
	back.pressed = true
	panel._unhandled_input(back)
	_say("close_commands", "%d first=%s" % [fake.calls.size(), fake.calls[0]])
	fake.open = false
	await _frames(2)
	_say("hidden_after_close", "%s" % (not panel.panel_visible()))

	# A new opening during a conversation stays hidden.
	fake.open = true
	fake.talking = true
	fake.opening += 1
	await _frames(2)
	_say("hidden_in_conversation", "%s" % (not panel.panel_visible()))
	panel.queue_free()


func _forms() -> void:
	_say("form_name", "%s|%s" % [FORM_TEXT.short("Soresu Mastery"), FORM_TEXT.short("")])
	var fake := FormWorld.new()
	var picker := FORM_PICKER.new()
	picker.setup(fake)
	add_child(picker)
	await _frames(2)
	# KotOR I (or a leader with no forms): nothing opens, nothing is held.
	_say("no_forms", "opened=%s calls=%d" % [picker.open(), fake.calls.size()])

	fake.forms = {
		"actor": 77, "current": 258, "active": false,
		"known": [
			{"id": 258, "name": "Test saber form", "icon": "", "lightsaber": true, "usable": false},
			{"id": 259, "name": "Other saber form", "icon": "", "lightsaber": true, "usable": true},
			{"id": 265, "name": "Test Force form", "icon": "", "lightsaber": false, "usable": true},
			{"id": 260, "name": "Third saber form", "icon": "", "lightsaber": true, "usable": false},
		],
	}
	_say("sheet_line", FORM_TEXT.sheet_line(fake.forms))
	fake.forms["active"] = true
	_say("sheet_line_active", FORM_TEXT.sheet_line(fake.forms))
	fake.forms["active"] = false
	_say("chip_tip", FORM_TEXT.chip_tip(fake.forms))
	_say("chip_tip_key", FORM_TEXT.chip_tip(fake.forms, "U"))
	_say("opened", "%s open=%s held=%s" % [picker.open(), picker.is_open(), fake.held])
	await _frames(3)
	_say("rows", _names(picker._list))
	# A lightsaber form that is not usable is still choosable (not disabled): the core accepts it.
	var rows := _rows(picker._list)
	# Room for a long name beside its note.
	_say("rows_wide", "%s" % (rows.all(func(b): return b.size.x >= 30.0 * UI.u)))
	_say("none_disabled", "%s" % (rows.all(func(b): return not b.disabled)))
	# Choosing sends SetForm for the leader, closes the picker and gives the clock back.
	rows[0].emit_signal("pressed")
	_say("chosen", "%s open=%s held=%s" % [fake.calls.back() if fake.calls.size() > 0 else [], picker.is_open(), fake.held])
	_say("set_form_call", "%s" % [fake.calls.filter(func(c): return c[0] == "set_form")])
	# Esc closes without sending anything.
	fake.calls.clear()
	picker.open()
	picker._unhandled_key_input(_key(KEY_ESCAPE))
	_say("esc", "open=%s sent=%d" % [picker.is_open(), fake.calls.filter(func(c): return c[0] == "set_form").size()])
	# The key that opens the list closes it too.
	picker.open()
	picker._unhandled_key_input(_key(KEY_U))
	_say("same_key", "open=%s" % picker.is_open())
	# Not while a conversation is going.
	fake.talking = true
	_say("not_in_conversation", "%s" % (not picker.open()))
	picker.queue_free()
