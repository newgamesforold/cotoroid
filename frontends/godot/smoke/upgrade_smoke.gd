# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the upgrade screen (scripts/upgrade_panel.gd)
# against a stand-in world: no module, no content, no game files. The panel
# takes any object with the calls of CotoroidWorld it uses, so this checks its
# own logic (when it shows, the host list and the selection, the slots, what is
# installed, the candidates and the activation mark, the gated properties, the
# commands its buttons and Esc send, the core's message, a new opening) without
# a core. The commands' real effect is the core's own (crates/cotoroid-core/
# tests/upgrades.rs) and the adapter's (crates/cotoroid-frontend/src/stepper/
# upgrades.rs).
# One `upgrade_smoke: name=value` line per observation; the test reads them.
#   godot --headless --path frontends/godot res://smoke/upgrade_smoke.tscn
extends Node

const UPGRADE_PANEL := preload("res://scripts/upgrade_panel.gd")

const BLADE := 10
const ARMOUR := 11


# The calls the panel makes of CotoroidWorld, recorded.
class FakeWorld:
	extends RefCounted
	var open := false
	var talking := false
	var opening := 1
	var changes := 1
	var message := ""
	var selected := -1
	var hosts: Array = []
	var items := {}
	var calls: Array = []
	var next_id := 100

	func has_module() -> bool:
		return true

	func dialogue_active() -> bool:
		return talking

	func upgrade_screen_open() -> bool:
		return open

	func upgrade_screen_serial() -> int:
		return opening

	func upgrade_change_serial() -> int:
		return changes

	func upgrade_message() -> String:
		return message

	func upgrade_screen_view() -> Dictionary:
		if not open:
			return {}
		return {"selected": selected, "hosts": hosts}

	func upgrade_item_view(item: int) -> Dictionary:
		return items.get(item, {})

	func install_upgrade(host: int, slot: int, upgrade: int) -> int:
		next_id += 1
		calls.append(["install", host, slot, upgrade])
		return next_id

	func remove_upgrade(host: int, slot: int) -> int:
		next_id += 1
		calls.append(["remove", host, slot])
		return next_id

	func close_upgrade_screen() -> int:
		next_id += 1
		calls.append(["close"])
		return next_id


# (ADR-0030 amendment 16) The stand-in with the figures calls: the blade now, with an upgrade, and
# with a slot emptied.
class StatsWorld:
	extends FakeWorld

	func _weapon(avg: float, attack: int, props: Array) -> Dictionary:
		var signs := []
		for p in props:
			signs.append(1)
		return {"ok": true, "kind": "weapon", "dice_count": 1, "dice_sides": 8, "damage_avg": avg, "damage_bonus": 0,
				"attack_bonus": attack, "crit_from": 19, "crit_multiplier": 2, "ranged": false, "damage_type": "",
				"properties": props, "property_signs": signs}

	func item_stats(item: int) -> Dictionary:
		return _weapon(4.5, 1, ["Attack +1"]) if item == BLADE else {"ok": false}

	func upgrade_preview_stats(host: int, slot: int, upgrade: int) -> Dictionary:
		calls.append(["preview", host, slot, upgrade])
		if host != BLADE:
			return {"ok": false}
		if upgrade < 0:
			return _weapon(4.5, 0, [])
		return _weapon(5.5, 3, ["Attack +1", "Attack +2"])


func _say(name: String, value: Variant) -> void:
	print("upgrade_smoke: %s=%s" % [name, value])


func _key(code: Key) -> InputEventKey:
	var ev := InputEventKey.new()
	ev.keycode = code
	ev.pressed = true
	return ev


func _frames(n: int) -> void:
	for i in n:
		await get_tree().process_frame


func _item(id: int, name: String, tag: String, desc: String = "") -> Dictionary:
	return {
		"item": id, "base_item": 1, "stack": 1, "tag": tag, "equip_slots": 0, "usable": false,
		"identified": true, "name": name, "description": desc, "name_ref": -1, "description_ref": -1,
	}


# A blade worn by the player with two slots (the first holds a crystal, the second is
# empty with two candidates, one of which turns on a property) and an armour in the
# pack with one empty slot nothing fits.
func _build(w: FakeWorld) -> void:
	w.hosts = [
		_item(BLADE, "Blade", "blade_tag", "A test blade.").merged({"equipped_by": 0, "equipped_tag": "player", "slot_count": 2, "filled": 1}),
		_item(ARMOUR, "", "armour_tag").merged({"equipped_by": -1, "equipped_tag": "", "slot_count": 1, "filled": 0}),
	]
	var crystal_b := _item(20, "Crystal B", "crystal_b").merged({"row": 6, "activates": true})
	var cell := _item(21, "Cell", "cell").merged({"row": 7, "activates": false})
	w.items = {
		BLADE: {
			"item": _item(BLADE, "Blade", "blade_tag", "A test blade."), "equipped_by": 0, "equipped_tag": "player",
			"slots": [
				{"slot": 0, "upgrade_type": 1, "installed": {"row": 5, "base_item": 3, "tag": "crystal_a", "name": "Crystal A", "description": ""}, "fits": []},
				{"slot": 1, "upgrade_type": 2, "installed": {}, "fits": [crystal_b, cell]},
			],
			"gates": [
				{"row": 6, "active": false, "property": 34, "subtype": -1, "cost_table": -1, "cost_value": -1},
				{"row": 5, "active": true, "property": 9, "subtype": 2, "cost_table": 3, "cost_value": 4},
				{"row": 7, "active": false, "property": 12, "subtype": 0, "cost_table": 2, "cost_value": 1, "text": "Property A: Subtype B, Value C"},
			],
		},
		ARMOUR: {
			"item": _item(ARMOUR, "", "armour_tag"), "equipped_by": -1, "equipped_tag": "",
			"slots": [{"slot": 0, "upgrade_type": 3, "installed": {}, "fits": []}],
			"gates": [],
		},
	}


func _buttons(node: Node) -> Array:
	return node.find_children("*", "Button", true, false)


func _buttons_with(node: Node, text_start: String) -> Array:
	var out := []
	for b in _buttons(node):
		if b.text.strip_edges().begins_with(text_start):
			out.append(b)
	return out


# The text a box shows: its labels, and the name and figure of each list row.
func _labels_text(node: Node) -> String:
	var parts := PackedStringArray()
	for l in node.find_children("*", "Label", true, false):
		parts.append(l.text)
	for b in node.find_children("*", "Button", true, false):
		parts.append(b.text)
		if "sub" in b:
			parts.append(b.sub)
	return "\n".join(parts)


# A host row as the earlier list showed it: "> name  [filled/slots]  where".
func _host_line(b: Button) -> String:
	var where := str(b.get_meta("where")).replace("Worn by", "worn by").replace("In the pack", "pack")
	return ("> " if b.button_pressed else "  ") + b.text + "  [" + str(b.get_meta("sub")) + "]  " + where


# The text of both panes right of the host list.
func _detail_text(panel: Node) -> String:
	return _labels_text(panel._slots_box) + "\n" + _labels_text(panel._detail_box)


func _ready() -> void:
	_run.call_deferred()


func _run() -> void:
	var fake := FakeWorld.new()
	_build(fake)
	var panel := UPGRADE_PANEL.new()
	panel.setup(fake)
	add_child(panel)
	await _frames(2)
	# Closed core: nothing shown, no command.
	_say("hidden_while_closed", "%s calls=%d" % [not panel.panel_visible(), fake.calls.size()])

	# Opened: shown, the host list in the core's order with filled/slots and where.
	fake.open = true
	await _frames(2)
	var host_buttons: Array = _buttons(panel._hosts_box)
	_say("shown_when_open", "%s selected=%d" % [panel.panel_visible(), panel.selected_host()])
	_say("hosts", "%d first=%s second=%s" % [
		host_buttons.size(), _host_line(host_buttons[0]).strip_edges(), _host_line(host_buttons[1]).strip_edges(),
	])
	_say("hosts_head", "%s" % _labels_text(panel).to_upper().contains("ITEMS WITH UPGRADE SLOTS"))

	# The first host's slots: the installed crystal, the empty slot chosen with its candidates and
	# one Install. The gated properties are not listed: neither the list of every
	# property waiting for an upgrade, which named upgrades the player may not have, nor the mark
	# on a candidate; the figures preview shows what the chosen upgrade does.
	var detail: String = _detail_text(panel)
	_say("slot_installed", "%s" % (detail.contains("Crystal A") and detail.contains("Slot 1")))
	_say("slot_empty", "%s" % (detail.contains("Empty") and detail.contains("Slot 2")))
	_say("candidates", "%s" % (detail.contains("Crystal B") and detail.contains("Cell") and _buttons_with(panel._detail_box, "Install").size() == 1))
	_say("no_gates", "%s" % (not detail.contains("Properties that wait") and not detail.contains("Turns on a property")
		and not detail.contains("Off now") and not detail.contains("property 34") and not detail.contains("Property A: Subtype B")))

	# The buttons send the 68d commands for the core to decide: Install installs the chosen
	# candidate (the first by default), a click on another candidate chooses it, Remove removes.
	(_buttons_with(panel._detail_box, "Install")[0] as Button).emit_signal("pressed")
	_buttons_with(panel._detail_box, "Cell")[0].emit_signal("pressed")
	await _frames(2)
	(_buttons_with(panel._detail_box, "Install")[0] as Button).emit_signal("pressed")
	_buttons_with(panel._slots_box, "Crystal A")[0].emit_signal("pressed")
	await _frames(2)
	(_buttons_with(panel._detail_box, "Remove")[0] as Button).emit_signal("pressed")
	_say("commands", "%s" % [fake.calls])

	# Selecting the second host shows its slot with nothing that fits.
	fake.calls.clear()
	host_buttons = _buttons(panel._hosts_box)
	host_buttons[1].emit_signal("pressed")
	await _frames(2)
	detail = _detail_text(panel)
	_say("select_second", "selected=%d empty=%s nothing_fits=%s no_install=%s no_gates=%s" % [
		panel.selected_host(), detail.contains("Empty"), detail.contains("Nothing in the packs fits"),
		_buttons_with(panel._detail_box, "Install").is_empty(), not detail.contains("Properties that wait"),
	])
	# An item with no core name is listed by its tag.
	_say("tag_when_unnamed", "%s" % _buttons(panel._hosts_box)[1].text.contains("armour_tag"))

	# A refusal shows in player words, in red, after the change counter moves; a done install shows nothing.
	fake.message = "install refused: cannot_upgrade:wrong_type"
	fake.changes += 1
	await _frames(2)
	_say("refusal_message", "%s red=%s" % [panel._message.text, panel._message.get_theme_color("font_color").r > 0.9])
	fake.message = "installed upgrade row 6 in slot 1 of item 10"
	fake.changes += 1
	await _frames(2)
	_say("done_message", "empty=%s" % panel._message.text.is_empty())

	# What is installed moves with the core's numbers: the panel rebuilds from the query.
	fake.items[ARMOUR]["slots"][0]["installed"] = {"row": 9, "base_item": 4, "tag": "", "name": "", "description": ""}
	fake.changes += 1
	await _frames(2)
	_say("rebuilds_on_change", "%s" % _detail_text(panel).contains("upgrade row 9"))

	# A new opening starts from the item the opening call named.
	fake.open = false
	await _frames(2)
	fake.open = true
	fake.opening += 1
	fake.selected = BLADE
	await _frames(2)
	_say("new_opening_selects_named", "selected=%d hidden_between=true" % panel.selected_host())

	# A selected item that left the list falls back to the first.
	fake.hosts = [fake.hosts[1]]
	fake.changes += 1
	await _frames(2)
	_say("falls_back_to_first", "selected=%d" % panel.selected_host())
	var no_hosts := fake.hosts
	fake.hosts = []
	fake.changes += 1
	await _frames(2)
	_say("empty_list", "selected=%d note=%s" % [panel.selected_host(), _labels_text(panel._hosts_box).contains("Nothing can be upgraded")])
	fake.hosts = no_hosts
	fake.changes += 1

	# A conversation hides it; Close and Esc send CloseUpgradeScreen and nothing else.
	fake.talking = true
	await _frames(2)
	_say("hidden_in_dialogue", "%s" % (not panel.panel_visible()))
	fake.talking = false
	await _frames(2)
	fake.calls.clear()
	(_buttons_with(panel, "Close")[0] as Button).emit_signal("pressed")
	panel._unhandled_key_input(_key(KEY_ESCAPE))
	_say("close_and_esc", "%s" % [fake.calls])

	# The core closed it: the panel goes.
	fake.open = false
	await _frames(2)
	_say("hidden_after_close", "%s" % (not panel.panel_visible()))
	# Esc while hidden sends nothing.
	fake.calls.clear()
	panel._unhandled_key_input(_key(KEY_ESCAPE))
	_say("esc_when_hidden", "%d" % fake.calls.size())
	await _stats_part()
	get_tree().quit(0)


# Every RichTextLabel's shown text under `node`.
func _rich_text(node: Node) -> String:
	var parts := PackedStringArray()
	for l in node.find_children("*", "RichTextLabel", true, false):
		parts.append((l as RichTextLabel).get_parsed_text())
	return "\n".join(parts)


# (ADR-0030 amendment 16) The figures of the chosen item, the preview of an install and of a
# removal, and a benched companion's item in the list under their name.
func _stats_part() -> void:
	var fake := StatsWorld.new()
	_build(fake)
	fake.hosts.append(_item(30, "Vest", "vest_tag").merged({"equipped_by": -1, "equipped_tag": "", "benched_name": "Tess Rook", "slot_count": 1, "filled": 0}))
	var panel := UPGRADE_PANEL.new()
	panel.setup(fake)
	add_child(panel)
	fake.open = true
	await _frames(3)
	fake.hosts[0]["equipped_name"] = "Coh Toroid"
	fake.changes += 1
	await _frames(2)
	var hosts: Array = _buttons(panel._hosts_box)
	_say("benched_where", _host_line(hosts[2]).strip_edges())
	_say("worn_by_name", _host_line(hosts[0]).strip_edges())
	var middle := _rich_text(panel._slots_box)
	_say("figures_now", "%s" % (middle.contains("Damage") and middle.contains("4.5") and middle.contains("Attack +1")))
	# The empty slot is chosen with its first candidate: the preview shows the gain.
	var right := _rich_text(panel._detail_box)
	_say("install_preview", "%s calls=%s" % [
		_labels_text(panel._detail_box).to_upper().contains("WITH THIS UPGRADE") and right.contains("+1") and right.contains("Attack +2"),
		fake.calls.has(["preview", BLADE, 1, 20]),
	])
	# Only what changes: the unchanged rows and the property the blade keeps are left out.
	_say("preview_changes_only", "%s" % (not right.contains("Critical") and not right.contains("Type")
		and not right.contains("Attack +1\n") and not right.ends_with("Attack +1")))
	_buttons_with(panel._slots_box, "Crystal A")[0].emit_signal("pressed")
	await _frames(2)
	right = _rich_text(panel._detail_box)
	_say("remove_preview", "%s calls=%s" % [
		_labels_text(panel._detail_box).to_upper().contains("WITHOUT IT") and right.contains("-1"),
		fake.calls.has(["preview", BLADE, 0, -1]),
	])
	panel.queue_free()
