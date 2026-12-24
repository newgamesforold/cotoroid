# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the crafting tabs of the upgrade screen (KotOR II item creation and breakdown,
# ADR-0065, scripts/upgrade_panel.gd) against a stand-in world: no module, no content, no game
# files. It checks the panel's own logic: which tabs the core's station and flags leave, the recipe
# list (order, cost and skill on each row, greyed rows with their reasons), Create and the
# breakdown with its confirm step, the commands they send, the footer's lines for a made item and
# for a refusal, a lab station's title and tab. The rules and numbers are the core's own
# (crates/cotoroid-core/tests/k2_craft.rs).
# One `craft_smoke: name=value` line per observation; the test reads them.
#   godot --headless --path frontends/godot res://smoke/craft_smoke.tscn
extends Node

const UPGRADE_PANEL := preload("res://scripts/upgrade_panel.gd")


# The calls the panel makes of CotoroidWorld, recorded.
class FakeWorld:
	extends RefCounted
	var open := true
	var opening := 1
	var changes := 1
	var message := ""
	var view := {"selected": -1, "hosts": []}
	var craft := {}
	var calls: Array = []
	var next_id := 100

	func has_module() -> bool:
		return true

	func dialogue_active() -> bool:
		return false

	func upgrade_screen_open() -> bool:
		return open

	func upgrade_screen_serial() -> int:
		return opening

	func upgrade_change_serial() -> int:
		return changes

	func upgrade_message() -> String:
		return message

	func upgrade_screen_view() -> Dictionary:
		return view

	func upgrade_item_view(_item: int) -> Dictionary:
		return {}

	func craft_screen_view() -> Dictionary:
		return craft

	func close_upgrade_screen() -> int:
		next_id += 1
		calls.append(["close"])
		return next_id

	func template_icon(template: String) -> Variant:
		return PlaceholderTexture2D.new() if template == "t3" else ""

	func craft_item(recipe: int) -> int:
		next_id += 1
		calls.append(["craft", recipe])
		return next_id

	func break_down_item(item: int) -> int:
		next_id += 1
		calls.append(["break", item])
		return next_id


func _say(name: String, value: Variant) -> void:
	print("craft_smoke: %s=%s" % [name, value])


func _frames(n: int) -> void:
	for i in n:
		await get_tree().process_frame


func _recipe(row: int, name: String, group: int, cost: int, rank: int, ok := true, pieces_ok := true) -> Dictionary:
	return {
		"recipe": row, "template": "t%d" % row, "base_item": 5, "name": name, "description": "About %s." % name,
		"group": group, "skill": 6, "skill_name": "Repair", "rank": rank, "cost": cost,
		"skill_met": ok, "affordable": pieces_ok, "template_known": true,
	}


func _craft(station := "workbench") -> Dictionary:
	var piece := "chemicals" if station == "lab" else "components"
	return {
		"station": station, "piece": piece, "pieces": 20, "confirm_cost_above": 50, "confirm_yield_above": 5, "creation_disabled": false,
		"recipes": [
			_recipe(3, "Zeta kit", 1, 5, 4),
			_recipe(1, "Beta kit", 0, 4, 2),
			_recipe(2, "Alpha kit", 1, 30, 9, false, false),
			_recipe(4, "Gamma kit", 0, 40, 2, true, false),
		],
		"breakdown": [
			{"item": 50, "base_item": 5, "stack": 1, "tag": "", "name": "Old blaster", "description": "", "gives": 3, "needs_confirm": true},
			{"item": 51, "base_item": 5, "stack": 2, "tag": "", "name": "Spare plate", "description": "", "gives": 7, "needs_confirm": true},
		],
	}


func _world(station := "workbench", upgrade_off := false, creation_off := false, with_craft := true) -> FakeWorld:
	var w := FakeWorld.new()
	w.view = {"selected": -1, "hosts": [], "station": station, "upgrade_disabled": upgrade_off or station == "lab", "creation_disabled": creation_off}
	if with_craft:
		w.craft = _craft(station)
	return w


func _panel(w: FakeWorld) -> Node:
	var panel := UPGRADE_PANEL.new()
	panel.setup(w)
	add_child(panel)
	await _frames(3)
	return panel


func _buttons_with(node: Node, text_start: String) -> Array:
	var out := []
	for b in node.find_children("*", "Button", true, false):
		if b.text.strip_edges().begins_with(text_start):
			out.append(b)
	return out


func _rows(node: Node) -> Array:
	var out := []
	for b in node.find_children("*", "Button", true, false):
		if b.has_meta("key"):
			out.append(b)
	return out


func _tab_names(panel: Node) -> String:
	var names := []
	for b in panel._tabs_box.get_children():
		names.append(b.text)
	return ",".join(names)


func _texts(node: Node) -> String:
	var parts := PackedStringArray()
	for l in node.find_children("*", "Label", true, false):
		parts.append(l.text)
	return "\n".join(parts)


func _ready() -> void:
	_run.call_deferred()


func _run() -> void:
	# The workbench with everything on: opens on Upgrade with the three tabs.
	var w := _world()
	var panel: Node = await _panel(w)
	_say("workbench_tabs", "%s shown=%s tab=%s title=%s" % [
		_tab_names(panel), panel._tabs_box.visible, panel.current_tab(), panel._title.text])

	# Create: recipes by group then name; each row has its cost and skill; the greyed ones say why.
	panel.select_tab("create")
	await _frames(2)
	var rows := _rows(panel._list_box)
	var order := []
	for r in rows:
		order.append(r.text)
	_say("create_order", ",".join(order))
	_say("create_row_sub", "%s" % rows[0].get_meta("sub"))
	_say("create_icons", ",".join(rows.map(func(r: Button) -> String: return str(r.icon_tex != null))))
	_say("create_header", panel._craft_head.text)
	var blocked := []
	for r in rows:
		blocked.append("%s=%s" % [r.text.split(" ")[0], r.has_meta("blocked")])
	_say("create_blocked", ",".join(blocked))
	# The first row (Beta kit) is makeable: Create is on and sends its recipe.
	var create := panel._craft_detail.find_child("Create", true, false) as Button
	_say("create_enabled_first", "%s cost=%s" % [not create.disabled, panel._craft_detail.find_child("Cost", true, false).text])
	create.emit_signal("pressed")
	_say("create_command", "%s" % [w.calls])
	# A greyed recipe: Create is off and its reasons show.
	w.calls.clear()
	rows[2].emit_signal("pressed")
	await _frames(2)
	create = panel._craft_detail.find_child("Create", true, false) as Button
	var reasons := _texts(panel._craft_detail)
	_say("create_blocked_detail", "disabled=%s skill=%s pieces=%s" % [
		create.disabled, reasons.contains("Needs Repair 2") or reasons.contains("Needs Repair 9"), reasons.contains("Needs 5 components") or reasons.contains("Needs 30 components")])
	# A recipe short of pieces only.
	for r in _rows(panel._list_box):
		if r.text.begins_with("Gamma"):
			r.emit_signal("pressed")
	await _frames(2)
	_say("short_of_pieces", "%s" % (_texts(panel._craft_detail).contains("Needs 40 components") and not _texts(panel._craft_detail).contains("Needs Repair")))
	# The footer: a made item in the good colour, a refusal in words.
	w.message = "crafted recipe 1 for 4 pieces"
	w.changes += 1
	await _frames(2)
	_say("made_message", "%s ok=%s" % [panel._message.text, panel._message.get_theme_color("font_color").g > 0.9])
	w.message = "craft refused: cannot_craft:skill_too_low"
	w.changes += 1
	await _frames(2)
	_say("craft_refusal", "%s red=%s" % [panel._message.text, panel._message.get_theme_color("font_color").r > 0.9])
	w.message = ""
	w.changes += 1

	# Break down: the list with what each gives; Break down only asks; Cancel drops it; Confirm sends.
	panel.select_tab("break")
	await _frames(2)
	rows = _rows(panel._list_box)
	_say("break_list", "%d first=%s/%s" % [rows.size(), rows[0].text, rows[0].get_meta("sub")])
	_say("break_gives", "%s" % _texts(panel._craft_detail).contains("Gives 3 components"))
	w.calls.clear()
	(panel._craft_detail.find_child("BreakDown", true, false) as Button).emit_signal("pressed")
	await _frames(2)
	_say("break_asks", "confirm=%s warning=%s calls=%d" % [
		panel._craft_detail.find_child("Confirm", true, false) != null, panel._craft_detail.find_child("Warning", true, false) != null, w.calls.size()])
	(panel._craft_detail.find_child("Cancel", true, false) as Button).emit_signal("pressed")
	await _frames(2)
	_say("break_cancel", "back=%s calls=%d" % [panel._craft_detail.find_child("BreakDown", true, false) != null, w.calls.size()])
	rows = _rows(panel._list_box)
	rows[1].emit_signal("pressed")
	await _frames(2)
	(panel._craft_detail.find_child("BreakDown", true, false) as Button).emit_signal("pressed")
	await _frames(2)
	(panel._craft_detail.find_child("Confirm", true, false) as Button).emit_signal("pressed")
	_say("break_command", "%s" % [w.calls])
	w.message = "broke down item 51 into 7 components"
	w.changes += 1
	await _frames(2)
	_say("broke_message", panel._message.text)
	# A refusal of the breakdown.
	w.message = "break down refused: cannot_craft:has_upgrades"
	w.changes += 1
	await _frames(2)
	_say("break_refusal", panel._message.text)
	# The item left the pack: the list follows the core.
	w.craft["breakdown"] = [w.craft["breakdown"][0]]
	w.changes += 1
	await _frames(2)
	_say("break_rebuilds", "%d chosen=%s" % [_rows(panel._list_box).size(), panel._craft_detail.find_child("Gives", true, false).text])
	w.craft["breakdown"] = []
	w.changes += 1
	await _frames(2)
	_say("break_empty", "%s" % _texts(panel._list_box).contains("Nothing in the packs can be broken down"))
	# Esc and Close still send CloseUpgradeScreen.
	w.calls.clear()
	(_buttons_with(panel, "Close")[0] as Button).emit_signal("pressed")
	_say("close", "%s" % [w.calls])
	panel.queue_free()

	# Upgrading off: opens straight on Create, no Upgrade tab.
	w = _world("workbench", true)
	panel = await _panel(w)
	_say("upgrade_off", "%s tab=%s" % [_tab_names(panel), panel.current_tab()])
	panel.select_tab("upgrade")
	_say("upgrade_off_refuses_tab", panel.current_tab())
	panel.queue_free()

	# Creation off: only Upgrade, and no tab strip.
	w = _world("workbench", false, true)
	panel = await _panel(w)
	_say("creation_off", "tabs=%s shown=%s tab=%s" % [panel.available_tabs(), panel._tabs_box.visible, panel.current_tab()])
	panel.queue_free()

	# The lab station: its own title, Create and Break down, chemicals.
	w = _world("lab")
	panel = await _panel(w)
	_say("lab", "%s tab=%s title=%s head=%s" % [_tab_names(panel), panel.current_tab(), panel._title.text, panel._craft_head.text])
	_say("lab_cost", "%s" % _texts(panel._craft_detail).contains("chemicals"))
	panel.queue_free()

	# KotOR I: the core has no crafting view; nothing about the screen changes.
	w = _world("workbench", false, false, false)
	panel = await _panel(w)
	_say("no_crafting", "tabs=%s shown=%s title=%s" % [panel.available_tabs(), panel._tabs_box.visible, panel._title.text])
	panel.queue_free()
	await _frames(1)
	get_tree().quit(0)
