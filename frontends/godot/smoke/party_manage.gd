# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the party panel's manage mode (P, `open_party`) against a stand-in world: no module,
# no content, no game files. The panel takes any object with the calls of CotoroidWorld it uses, so this
# checks its own logic: it opens with no core selection, hides the cards and Confirm, holds the clock
# without touching the tactical pause, sends no ChooseParty or CancelPartySelection, hops to the
# character sheet and back, and closes on P and Esc. `module_party.tscn` runs it in the real scene.
# One `party_manage: name=value` line per observation; the test reads them.
#   godot --headless --path frontends/godot res://smoke/party_manage.tscn
extends Node

const PARTY_PANEL := preload("res://scripts/party_panel.gd")
const KEYMAP := preload("res://scripts/keymap.gd")


# The calls the panel makes of CotoroidWorld, recorded.
class FakeWorld:
	extends RefCounted
	var selection := false
	var talking := false
	var holds: Array = []
	var held := false
	var paused := false
	var chosen: Array = []
	var cancels := 0
	var stances := {5: "balanced", 7: "support"}
	var mode := "smart"
	var set_calls: Array = []
	# The story's selection: its slots, and the stance the core keeps for each slot (by NPC id).
	var slots: Array = []
	var slot_stances := {}
	var slot_calls: Array = []

	func has_module() -> bool:
		return true

	func party_screen_open() -> bool:
		return selection

	func party_screen_serial() -> int:
		return 1

	func party_screen_slots() -> Array:
		var out: Array = []
		for slot in slots:
			var row: Dictionary = slot.duplicate()
			row["stance"] = slot_stances.get(row["npc"], "balanced")
			out.append(row)
		return out

	func set_party_slot_stance(npc: int, name: String) -> int:
		slot_stances[npc] = name
		slot_calls.append("%d=%s" % [npc, name])
		return 0

	func party_screen_max_picks() -> int:
		return 2

	func dialogue_active() -> bool:
		return talking

	func input_release_all() -> void:
		pass

	func set_inventory_open(on: bool) -> void:
		holds.append(on)
		held = on

	func inventory_open() -> bool:
		return held

	func tactical_pause() -> bool:
		return paused

	func party_members() -> Array:
		return [{"actor": 1001, "entity": 5, "leader": true, "pending_level": 0}, {"actor": 1002, "entity": 7, "leader": false, "pending_level": 0}]

	func character_sheet(actor: int) -> Dictionary:
		return {"level": 6 if actor == 1001 else 3}

	func combat_status() -> Array:
		return [{"entity": 5, "name": "Player", "tag": "", "leader": true, "player": true, "alive": true, "hp": 54, "max_hp": 62, "fp": 0, "max_fp": 0},
				{"entity": 7, "name": "Mate", "tag": "mate", "leader": false, "alive": true, "hp": 20, "max_hp": 30, "fp": 8, "max_fp": 12}]

	func party_tactics() -> String:
		return mode

	func party_stance(entity: int) -> String:
		return stances[entity]

	func set_party_stance(entity: int, name: String) -> int:
		stances[entity] = name
		set_calls.append("%d=%s" % [entity, name])
		return 0

	func choose_party(members) -> int:
		chosen.append(members)
		return 0

	func cancel_party_selection() -> int:
		cancels += 1
		return 0


# A character sheet that opens and closes as the real one does with the clock hold.
class FakeSheet:
	extends RefCounted
	var world
	var opened_for: Array = []
	var shown := false

	func is_open() -> bool:
		return shown

	func open(who := -1) -> bool:
		shown = true
		opened_for.append(who)
		world.set_inventory_open(true)
		return true

	func close() -> void:
		shown = false
		world.set_inventory_open(false)


func _ready() -> void:
	_run.call_deferred()


func _say(name: String, value: Variant) -> void:
	print("party_manage: %s=%s" % [name, value])


func _key(code: Key) -> InputEventKey:
	var ev := InputEventKey.new()
	ev.keycode = code
	ev.pressed = true
	return ev


func _frames(n: int) -> void:
	for i in n:
		await get_tree().process_frame


func _slot(npc: int, shown: String, entity: int, chosen: bool) -> Dictionary:
	return {"npc": npc, "template": "", "name": shown, "portrait": "", "entity": entity, "chosen": chosen, "forced": false, "selectable": true}


# The stance whose tab is pressed in a row of the Stances list ("" for none).
func _pressed(buttons: Array) -> String:
	for i in buttons.size():
		if buttons[i].button_pressed:
			return PARTY_PANEL.STANCES[i][0]
	return ""


func _button(node: Node, text: String) -> Button:
	for b in node.find_children("*", "Button", true, false):
		if b.text == text and b.is_visible_in_tree():
			return b
	return null


func _run() -> void:
	KEYMAP.ensure()
	var fake := FakeWorld.new()
	var sheet := FakeSheet.new()
	sheet.world = fake
	var panel := PARTY_PANEL.new()
	panel.sheet = sheet
	add_child(panel)
	panel.setup(fake)
	await _frames(3)
	_say("hidden_at_start", not panel.panel_visible() and not panel.manage_open())

	# Opens with no core selection, over an unchanged tactical pause.
	fake.paused = true
	_say("opens", panel.open_manage())
	await _frames(2)
	_say("manage_visible", "visible=%s manage=%s selection=%s" % [panel.panel_visible(), panel.manage_open(), fake.selection])
	_say("holds_clock", "holds=%s paused=%s" % [fake.holds, fake.paused])
	_say("cards_hidden", "confirm=%s cancel=%s cards=%s" % [_button(panel, "Confirm") != null, _button(panel, "Cancel") != null,
			panel.find_children("*", "Button", true, false).filter(func(b): return b.get_class() == "Button" and b.toggle_mode and b.is_visible_in_tree() and b.text == "").size()])
	_say("close_button", _button(panel, "Close") != null)
	# A second open does nothing.
	_say("open_twice", panel.open_manage())

	# The stances work as in the selection.
	var aggressive := _button(panel, "Aggressive")
	_say("stances_listed", aggressive != null)
	aggressive.pressed.emit()
	_say("stance_set", fake.set_calls)

	# Character: the sheet opens for that member, over the panel, and the panel comes back.
	var cards: Array = panel.find_children("Sheet*", "Button", true, false)
	_say("member_cards", cards.size())
	_say("card_bars", "%s fp=%s" % [cards[0].hp_text(), cards[1].fp_text()])
	_say("card_tags", "%s lv=%d/%d leader=%s/%s" % [cards[0].title, cards[0].level, cards[1].level, cards[0].leader, cards[1].leader])
	_say("old_character_buttons", panel.find_children("Character*", "Button", true, false).size())
	_say("stance_tabs", "%d/%d" % [panel._stance_buttons[5].size(), panel._stance_buttons[7].size()])
	_say("stances_live", not panel._stance_buttons[5][0].disabled)
	var who: Button = cards[0]
	who.pressed.emit()
	await _frames(2)
	_say("sheet_opened", "for=%s root_hidden=%s manage=%s" % [sheet.opened_for, not panel.panel_visible(), panel.manage_open()])
	sheet.close()
	await _frames(2)
	_say("back_from_sheet", "visible=%s held=%s holds=%s" % [panel.panel_visible(), fake.held, fake.holds])

	# Classic tactics grey the stance tabs out (the hint shows over the cards).
	fake.mode = "classic"
	await _frames(40)
	_say("stances_greyed", "%s hint=%s" % [panel._stance_buttons[5][0].disabled, panel._manage_hint.visible])
	fake.mode = "smart"
	await _frames(40)

	# P closes it, and the pause the player had is still on.
	panel._unhandled_key_input(_key(KEY_P))
	_say("p_closes", "visible=%s manage=%s held=%s paused=%s" % [panel.panel_visible(), panel.manage_open(), fake.held, fake.paused])

	# Esc closes it too; no pause set before means none after.
	fake.paused = false
	panel.open_manage()
	await _frames(2)
	panel._unhandled_key_input(_key(KEY_ESCAPE))
	_say("esc_closes", "visible=%s manage=%s held=%s paused=%s" % [panel.panel_visible(), panel.manage_open(), fake.held, fake.paused])

	# A conversation ends it; the story's selection takes over the same panel.
	panel.open_manage()
	await _frames(2)
	fake.talking = true
	await _frames(2)
	_say("dialogue_ends_it", "manage=%s held=%s" % [panel.manage_open(), fake.held])
	fake.talking = false
	panel.open_manage()
	await _frames(2)
	fake.selection = true
	await _frames(3)
	_say("selection_takes_over", "manage=%s visible=%s confirm=%s" % [panel.manage_open(), panel.panel_visible(), _button(panel, "Confirm") != null])
	_say("no_open_in_selection", panel.open_manage())
	fake.selection = false
	await _frames(2)
	_say("selection_over", "visible=%s held=%s" % [panel.panel_visible(), fake.held])

	# A hold lost behind the panel (a load, a module change) ends it.
	panel.open_manage()
	await _frames(2)
	fake.held = false
	await _frames(2)
	_say("lost_hold_ends_it", panel.manage_open())

	# The selection's Stances list follows the cards (ADR-0056 decision 14): the player, then each companion chosen
	# now. One not in the party yet has its stance read and set by its slot, and no sheet to view.
	fake.slots = [_slot(0, "Mate", 7, true), _slot(1, "Newcomer", -1, false), _slot(2, "Third", -1, false)]
	fake.slot_stances = {1: "support"}
	fake.selection = true
	await _frames(3)
	_say("selection_rows", panel._stance_buttons.keys())
	panel._boxes[1].button_pressed = true
	_say("pick_adds_row", "%s stance=%s" % [panel._stance_buttons.keys(), _pressed(panel._stance_buttons.get("slot1", []))])
	_say("pick_sheet_buttons", panel.find_children("Character*", "Button", true, false).filter(func(b): return not b.is_queued_for_deletion()).map(func(b): return String(b.name)))
	panel._stance_buttons["slot1"][3].pressed.emit()
	await _frames(1)
	_say("slot_stance_set", "%s stance=%s member_calls=%d" % [fake.slot_calls, _pressed(panel._stance_buttons["slot1"]), fake.set_calls.size()])
	panel._boxes[0].button_pressed = false
	_say("unpick_drops_row", panel._stance_buttons.keys())
	fake.selection = false
	await _frames(2)

	# Through all of it the core's party commands were never sent.
	_say("no_party_commands", "choose=%d cancel=%d" % [fake.chosen.size(), fake.cancels])
	get_tree().quit(0)
