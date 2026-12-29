# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the Modern inventory screen (slice of
# screen-design.md) against a stand-in world: no module, no content, no game files.
# First the pure logic of scripts/inventory_logic.gd (tabs from the slot mask and the
# usable flag, sort, search, slot-first filtering, the equip destination, what an equip
# displaces, selection keeping, cycling, the layout rule); then the panel itself built
# on a stand-in world that applies equip and unequip like the core would: member
# switching keeps the selected item, a slot chosen first wins, the destination is shown
# before the press, the toast names what returned to the pack, hover does not select,
# focus does, Tab / shoulder buttons / triggers cycle, and the panel sends only the
# commands `equip_for` and `unequip_for` (it moves nothing itself).
# One `inventory_smoke: name=value` line per observation; the Rust test reads them.
#   godot --headless --path frontends/godot res://smoke/inventory_smoke.tscn
extends Node

const PANEL := preload("res://scripts/inventory_panel.gd")
const LOGIC := preload("res://scripts/inventory_logic.gd")
const KEYMAP := preload("res://scripts/keymap.gd")
const TIP := preload("res://scripts/item_tooltip.gd")
const TILE := preload("res://scripts/ui_tile.gd")

const PLAYER := 11
const MEMBER := 22
const SWORD := 101
const BLADE := 102
const ROBE := 103
const MASK := 104
const MEDPAC := 105
const JUNK := 106

var _used: Array = []


# The calls the panel makes of CotoroidWorld, with the core's equip rules in miniature:
# an equip moves the item from the pack to the slot and the occupant back to the pack; a
# robe is refused for the second member; the party shares one pack.
class FakeWorld:
	extends RefCounted
	var pack: Array = []
	var worn := {}
	var serial := 1
	var calls: Array = []
	var holds: Array = []
	var next_id := 50
	var options_asked := 0

	func has_module() -> bool:
		return true

	func dialogue_active() -> bool:
		return false

	func set_inventory_open(on: bool) -> void:
		holds.append(on)

	var container_on := false
	var container_rows: Array = []
	var container_calls: Array = []

	func container_serial() -> int:
		return 7 if container_on else 0

	func container_open() -> bool:
		return container_on

	func container_name() -> String:
		return "Footlocker"

	func container_items() -> Array:
		return container_rows.duplicate(true)

	func take_item(item: int) -> int:
		container_calls.append(["take", item])
		return 1

	func put_item(item: int) -> int:
		container_calls.append(["put", item])
		return 1

	func take_all() -> int:
		container_calls.append(["take_all"])
		return 1

	func close_container() -> void:
		container_on = false

	func item_serial() -> int:
		return serial

	func party_members() -> Array:
		return [
			{"actor": 11, "entity": 0, "tag": "", "leader": true, "player": true, "alive": true, "pending_level": 0},
			{"actor": 22, "entity": 1, "tag": "companion", "leader": false, "player": false, "alive": true, "pending_level": 0},
		]

	func character_sheet(actor: int) -> Dictionary:
		return {"ok": true, "actor": actor, "name": "Hero" if actor == 11 else "", "defence": 10 + actor,
				"melee_attack_bonus": 3, "ranged_attack_bonus": 2, "hit_points": 20, "max_hit_points": 30,
				"force_points": 5, "max_force_points": 8}

	func party_pack() -> Array:
		return pack.duplicate(true)

	func member_equipment(actor: int) -> Array:
		var out := []
		var slots: Array = worn.get(actor, {}).keys()
		slots.sort()
		for s in slots:
			var row: Dictionary = worn[actor][s].duplicate()
			row["slot"] = s
			row["slot_name"] = slot_name(s)
			out.append(row)
		return out

	func member_off_hand(actor: int) -> String:
		return "item" if worn.get(actor, {}).has(5) else "empty"

	func slot_name(slot: int) -> String:
		return {0: "head", 1: "body", 3: "hands", 4: "rightweapon", 5: "leftweapon", 7: "leftarm",
				8: "rightarm", 9: "implant", 10: "belt"}.get(slot, "slot%d" % slot)

	func item_options(actor: int, item: int) -> Dictionary:
		options_asked += 1
		for row in pack:
			if row["item"] == item:
				var slots: Array = []
				for s in 32:
					if int(row["equip_slots"]) & (1 << s):
						# The second member cannot wear body armour (a restriction the core owns).
						slots.append({"slot": s, "slot_name": slot_name(s), "legal": not (actor == 22 and s == 1)})
				return {"ok": true, "slots": slots, "usable": row["usable"], "stack": row["stack"]}
		return {"ok": false}

	func equip_for(actor: int, item: int, slot: int) -> int:
		calls.append(["equip", actor, item, slot])
		next_id += 1
		for i in pack.size():
			if pack[i]["item"] == item:
				var row: Dictionary = pack[i]
				pack.remove_at(i)
				if not worn.has(actor):
					worn[actor] = {}
				if worn[actor].has(slot):
					pack.append(worn[actor][slot])
				worn[actor][slot] = row
				serial += 1
				break
		return next_id

	func unequip_for(actor: int, item: int) -> int:
		calls.append(["unequip", actor, item])
		next_id += 1
		for s in worn.get(actor, {}).keys():
			if worn[actor][s]["item"] == item:
				pack.append(worn[actor][s])
				worn[actor].erase(s)
				serial += 1
				break
		return next_id


func _say(name: String, value: Variant) -> void:
	print("inventory_smoke: %s=%s" % [name, value])


func _frames(n: int) -> void:
	for i in n:
		await get_tree().process_frame


func _item(h: int, name_: String, base: int, mask: int, usable := false, stack := 1) -> Dictionary:
	return {"item": h, "base_item": base, "stack": stack, "tag": "", "equip_slots": mask, "usable": usable,
			"identified": true, "name": name_, "description": "About " + name_, "name_ref": -1,
			"description_ref": -1, "holder": PLAYER}


func _sample() -> Array:
	var weapon := (1 << 4) | (1 << 5)
	return [
		_item(MEDPAC, "Medpac", 5, 0, true, 7),
		_item(SWORD, "Sword", 1, weapon),
		_item(ROBE, "Robe", 2, 1 << 1),
		_item(BLADE, "blade", 3, weapon),
		_item(MASK, "Mask", 4, 1 << 0),
		_item(JUNK, "Scrap", 6, 0),
	]


func _names(items: Array) -> String:
	return ",".join(items.map(func(i): return LOGIC.item_name(i)))


func _ready() -> void:
	_logic_checks()
	await _panel_checks()
	get_tree().quit(0)


# ---------------------------------------------------------------------- logic ----

func _logic_checks() -> void:
	var items := LOGIC.with_arrival(_sample())
	var counts := LOGIC.tab_counts(items)
	_say("tab_counts", "all=%d weapons=%d armour=%d gear=%d usable=%d other=%d" % [
		counts["all"], counts["weapons"], counts["armour"], counts["gear"], counts["usable"], counts["other"]])
	# A usable item that is also equipable is in both Usable and its slot tab.
	var both := _item(9, "Both", 7, 1 << 8, true)
	_say("usable_and_gear", "%s %s %s" % [LOGIC.in_tab(both, "usable"), LOGIC.in_tab(both, "gear"), LOGIC.category(both)])
	# A wearable plot item stays in its slot tab and is in Plot too; a loose plot item and an
	# upgrade part get their own tabs, never Other.
	var disguise := _item(10, "Disguise", 7, 1 << 1, false)
	disguise["plot"] = true
	var datapad := _item(11, "Datapad", 7, 0, false)
	datapad["plot"] = true
	var part := _item(12, "Part", 7, 0, false)
	part["upgrade"] = true
	_say("plot_wearable", "%s %s %s" % [LOGIC.in_tab(disguise, "armour"), LOGIC.in_tab(disguise, "plot"), LOGIC.type_line(disguise)])
	_say("plot_loose", "%s %s %s" % [LOGIC.category(datapad), LOGIC.in_tab(datapad, "other"), LOGIC.type_line(datapad)])
	_say("upgrade_part", "%s %s %s" % [LOGIC.category(part), LOGIC.in_tab(part, "other"), LOGIC.type_line(part)])
	_say("sort_type", _names(LOGIC.sorted(items, "type", false)))
	_say("sort_type_reversed", _names(LOGIC.sorted(items, "type", true)))
	_say("sort_name", _names(LOGIC.sorted(items, "name", false)))
	_say("sort_recent", _names(LOGIC.sorted(items, "recent", false)))
	_say("sort_recent_reversed", _names(LOGIC.sorted(items, "recent", true)))
	# The pack is not in the order things came: the core's count says what is recent.
	var counted := _sample()
	for i in counted.size():
		counted[i]["arrived"] = counted.size() - i
	_say("sort_recent_arrived", _names(LOGIC.sorted(LOGIC.with_arrival(counted), "recent", false)))
	_say("search_case", _names(LOGIC.visible_items(items, "all", "  BLA ", -1, "name", false)))
	_say("tab_and_search", _names(LOGIC.visible_items(items, "weapons", "s", -1, "name", false)))
	_say("slot_filter", _names(LOGIC.visible_items(items, "all", "", 5, "name", false)))
	_say("slot_filter_gear", _names(LOGIC.visible_items(items, "all", "", 0, "name", false)))
	_say("slot_tab", ",".join([LOGIC.slot_tab(5), LOGIC.slot_tab(19), LOGIC.slot_tab(1), LOGIC.slot_tab(0), LOGIC.slot_tab(10), LOGIC.slot_tab(-1), LOGIC.slot_tab(2)]))
	var with_rifle := items.duplicate()
	with_rifle.append(_item(108, "Rifle", 9, 1 << 4))
	_say("slot_filter_two_handed", _names(LOGIC.visible_items(with_rifle, "all", "", 5, "name", false)))
	_say("slot_filter_body_no_rifle", _names(LOGIC.visible_items(with_rifle, "all", "", 1, "name", false)))
	_say("wearable_for_slot", "%s %s %s %s" % [LOGIC.wearable_for_slot([4], 5), LOGIC.wearable_for_slot([], 5), LOGIC.wearable_for_slot([4], 1), LOGIC.wearable_for_slot([1], 1)])
	var legal := {ROBE: false}
	_say("legal_first", _names(LOGIC.legal_first(LOGIC.visible_items(items, "all", "", -1, "name", false), legal)))
	_say("row_text", "%s | %s" % [LOGIC.row_text(items[0]), LOGIC.row_text(items[1])])
	_say("row_text_charges", "%s | %s | %s" % [LOGIC.row_text({"name": "Shield", "charges": 3}), LOGIC.row_text({"name": "Shield", "charges": 1}), LOGIC.row_text({"name": "Shield", "stack": 2, "charges": 0})])
	_say("tile_badge", "%s|%s|%s|%s" % [TILE.badge_text(1, 0), TILE.badge_text(4, 0), TILE.badge_text(1, 3), TILE.badge_text(2, 5)])
	_say("row_text_fallback", "%s | %s" % [LOGIC.item_name({"tag": "T1", "base_item": 4}), LOGIC.item_name({"tag": "", "base_item": 4})])
	# Selection keeping.
	_say("keep_selection", "%d %d" % [LOGIC.keep_selection(items, SWORD), LOGIC.keep_selection(items, 999)])
	_say("first_selection", "%d %d" % [LOGIC.first_selection(items), LOGIC.first_selection([])])
	_say("cycle", "%d %d %d" % [LOGIC.cycle(3, 2, 1), LOGIC.cycle(3, 0, -1), LOGIC.cycle(0, 0, 1)])
	# Destination.
	_say("dest_single", LOGIC.choose_destination([1], -1, -1))
	_say("dest_weapon_default", LOGIC.choose_destination([4, 5], -1, -1))
	_say("dest_explicit", LOGIC.choose_destination([4, 5], -1, 5))
	_say("dest_slot_first_wins", LOGIC.choose_destination([4, 5], 5, 4))
	_say("dest_slot_first_illegal", LOGIC.choose_destination([4, 5], 1, -1))
	_say("dest_no_main_hand", LOGIC.choose_destination([7, 8], -1, -1))
	_say("dest_none", LOGIC.choose_destination([], 4, 4))
	var options := {"ok": true, "slots": [{"slot": 4, "legal": true}, {"slot": 5, "legal": false}, {"slot": 1, "legal": true}]}
	_say("legal_slots", LOGIC.legal_slots(options))
	_say("legal_slots_unknown", LOGIC.legal_slots({"ok": false}))
	# Displaced.
	var worn := [
		{"slot": 4, "item": 1, "name": "Old sword", "tag": "", "base_item": 1},
		{"slot": 5, "item": 2, "name": "Old dagger", "tag": "", "base_item": 1},
	]
	_say("displaced_hand", LOGIC.displaced_text(LOGIC.displaced(worn, 4, "item")).replace("\n", " / "))
	_say("displaced_two_handed", LOGIC.displaced_text(LOGIC.displaced(worn, 4, "item", true)).replace("\n", " / "))
	_say("off_hand_weight", "%s | %s | '%s'" % [LOGIC.off_hand_weight_text("light"), LOGIC.off_hand_weight_text("normal"), LOGIC.off_hand_weight_text("none")])
	_say("displaced_off_hand", LOGIC.displaced_text(LOGIC.displaced(worn, 5, "item")))
	_say("displaced_none", "'%s'" % LOGIC.displaced_text(LOGIC.displaced([], 4, "empty")))
	_say("toast", "%s | %s" % [LOGIC.equipped_toast("Sword", ["Old sword"]), LOGIC.equipped_toast("Robe", [])])
	_say("equip_refused", "%s | %s" % [LOGIC.equip_refusal_toast("Rejected(CannotEquip(InCombat))"),
			LOGIC.equip_refusal_toast("Rejected(CannotEquip(Unknown))")])
	_say("summary", LOGIC.summary_text({"ok": true, "defence": 12, "melee_attack_bonus": 4, "ranged_attack_bonus": 3,
			"hit_points": 9, "max_hit_points": 10, "force_points": 1, "max_force_points": 2}).replace("\n", " / "))
	# Layout.
	var wide := LOGIC.layout(Vector2(5120, 1440))
	var hd := LOGIC.layout(Vector2(1920, 1080))
	var small := LOGIC.layout(Vector2(1280, 720))
	_say("layout_wide", "w=%d centred=%s overlay=%s" % [wide["rect"].size.x, absf(wide["rect"].get_center().x - 2560.0) < 1.0, wide["overlay"]])
	_say("layout_hd", "w=%d overlay=%s" % [hd["rect"].size.x, hd["overlay"]])
	_say("layout_small", "w=%d overlay=%s" % [small["rect"].size.x, small["overlay"]])
	_say("layout_narrow", LOGIC.layout(Vector2(1000, 1000))["overlay"])
	_say("slot_label", "%s %s" % [LOGIC.slot_label("rightweapon"), LOGIC.slot_label("belt")])


# ---------------------------------------------------------------------- panel ----

func _row_button(panel, item: int) -> Button:
	return panel._rows.get(item)


func _joy(button: JoyButton) -> InputEventJoypadButton:
	var e := InputEventJoypadButton.new()
	e.button_index = button
	e.pressed = true
	return e


func _panel_checks() -> void:
	KEYMAP.ensure()
	var fake := FakeWorld.new()
	fake.pack = _sample()
	var panel = PANEL.new()
	panel.setup(fake)
	panel.use_item.connect(func(i): _used.append(i))
	add_child(panel)
	_say("closed_at_start", "%s holds=%s" % [panel.inventory_visible(), fake.holds])
	panel.open_inventory()
	await _frames(3)
	panel.show_pack()
	await _frames(3)
	var st: Dictionary = panel.state()
	_say("opens", "visible=%s holds=%s member=%d rows=%d" % [panel.inventory_visible(), fake.holds, st["member"], st["rows"].size()])
	_say("viewport", get_viewport().get_visible_rect().size)
	_say("overlay_at_default_window", st["overlay"])
	# Hover never selects.
	var before: int = panel.state()["selected"]
	_row_button(panel, SWORD).emit_signal("mouse_entered")
	_say("hover_selects", panel.state()["selected"] != before)
	_say("focus_on_open_selects_first_row", before != -1)
	# A click selects (mouse path: the gui_input flag, then pressed) and opens the card in the overlay.
	var click := InputEventMouseButton.new()
	click.button_index = MOUSE_BUTTON_LEFT
	click.pressed = true
	_row_button(panel, SWORD).emit_signal("gui_input", click)
	_row_button(panel, SWORD).emit_signal("pressed")
	st = panel.state()
	_say("click_selects", "selected=%s card=%s calls=%d" % [st["selected"] == SWORD, st["card_visible"], fake.calls.size()])
	_say("destination_shown_before", "%s | dest=%d" % [st["equip_text"], st["destination"]])
	# Focus is the selection.
	_row_button(panel, ROBE).grab_focus()
	await _frames(2)
	_say("focus_selects", "selected=%s focus_owner_is_row=%s" % [panel.state()["selected"] == ROBE, get_viewport().gui_get_focus_owner() == _row_button(panel, ROBE)])
	# Back closes the card, not the screen.
	panel._back()
	_say("back_closes_card", "card=%s visible=%s" % [panel.state()["card_visible"], panel.inventory_visible()])
	# Selection survives member switches (Tab through the real key path).
	panel.select_item(SWORD)
	var tab := InputEventKey.new()
	tab.keycode = KEY_TAB
	tab.pressed = true
	panel._input(tab)
	st = panel.state()
	_say("tab_switches_member", "member=%d selected_kept=%s" % [st["member"], st["selected"] == SWORD])
	var shift_tab := InputEventKey.new()
	shift_tab.keycode = KEY_TAB
	shift_tab.shift_pressed = true
	shift_tab.pressed = true
	panel._input(shift_tab)
	_say("shift_tab_back", panel.state()["member"] == PLAYER)
	var page_up := InputEventKey.new()
	page_up.keycode = KEY_PAGEUP
	page_up.pressed = true
	panel._input(page_up)
	_say("page_up_back", panel.state()["member"] == MEMBER)
	panel._input(tab)
	# Y is the next member now; LB / RB belong to the hub and change nothing here.
	panel._input(_joy(JOY_BUTTON_RIGHT_SHOULDER))
	_say("shoulder_right_ignored", panel.state()["member"] == PLAYER)
	panel._input(_joy(JOY_BUTTON_LEFT_SHOULDER))
	_say("shoulder_left_ignored", panel.state()["member"] == PLAYER)
	panel._input(_joy(JOY_BUTTON_Y))
	_say("pad_y_next_member", panel.state()["member"] == MEMBER)
	panel._input(_joy(JOY_BUTTON_Y))
	_say("pad_y_wraps", panel.state()["member"] == PLAYER)
	# Tabs: bracket keys and triggers.
	var next_tab := InputEventKey.new()
	next_tab.keycode = KEY_BRACKETRIGHT
	next_tab.pressed = true
	panel._input(next_tab)
	_say("bracket_tab", "%s rows=%d" % [panel.state()["tab"], panel.state()["rows"].size()])
	var trigger := InputEventJoypadMotion.new()
	trigger.axis = JOY_AXIS_TRIGGER_RIGHT
	trigger.axis_value = 1.0
	panel._input(trigger)
	_say("trigger_tab", panel.state()["tab"])
	trigger.axis_value = 0.0
	panel._input(trigger)
	panel._set_tab("all")
	# Search keeps the selection while the item is still in the pack and lists only matches.
	panel._search.text = "rob"
	panel._search.emit_signal("text_changed", "rob")
	st = panel.state()
	_say("search", "rows=%d selected_kept=%s" % [st["rows"].size(), st["selected"] == SWORD])
	panel._search.text = ""
	panel._search.emit_signal("text_changed", "")
	# Sort.
	panel._sort_option.select(1)
	panel._sort_option.emit_signal("item_selected", 1)
	panel._reverse_button.button_pressed = true
	var order := []
	for c in panel._list.get_children():
		order.append(c.text)
	_say("list_name_reversed", ",".join(order))
	panel._reverse_button.button_pressed = false
	panel._sort_option.select(0)
	panel._sort_option.emit_signal("item_selected", 0)
	# Density.
	panel._toggle_density()
	_say("density", "compact=%s row_height=%d" % [panel.state()["compact"], int(_row_button(panel, SWORD).custom_minimum_size.y)])
	panel._toggle_density()
	# Equip with the default destination: a weapon goes to the main hand; the panel sends one command.
	panel.select_item(SWORD)
	st = panel.state()
	_say("weapon_default_dest", "%d %s" % [st["destination"], st["equip_text"]])
	_say("equip_sent", panel.equip_selected())
	await _frames(3)
	st = panel.state()
	_say("equip_command", fake.calls)
	_say("equip_toast", st["toast"])
	_say("sword_now_worn", "pack=%d card_unequip=%s" % [fake.pack.size(), panel._unequip_button.visible])
	# A click on a worn weapon on the equipment page shows that weapon's card; the focus that
	# follows the page change does not replace it with the first row of the list.
	panel.show_equipment()
	await _frames(3)
	panel._slot_buttons[LOGIC.RIGHT_WEAPON].emit_signal("pressed")
	await _frames(3)
	st = panel.state()
	_say("worn_slot_keeps_card", "page=%s selected_worn=%s title=%s" % [panel.page(), st["selected"] == SWORD, panel._card_title.text])
	# Slot first: pick the left hand on the left, then a weapon: the slot wins; the list is filtered.
	fake.calls.clear()
	panel._slot_buttons[5].emit_signal("pressed")
	st = panel.state()
	var listed := []
	for c in panel._list.get_children():
		listed.append(c.text)
	_say("slot_first_filter", "slot=%d list=%s" % [st["slot_filter"], ",".join(listed)])
	_say("slot_first_tab", "%s %s" % [st["tab"], panel._tab_buttons["weapons"].text])
	panel.select_item(BLADE)
	st = panel.state()
	_say("slot_first_wins", "%d %s dest_locked=%s" % [st["destination"], st["equip_text"], panel._dest_option.disabled])
	_say("blade_to_left", panel.equip_selected())
	await _frames(3)
	_say("slot_first_command", fake.calls)
	# Displacement: put the mask on, then another gear item over it for the leader; here the
	# main hand sword is replaced by the blade and the toast names what returned.
	panel._on_slot_pressed(5)
	panel.select_item(BLADE)
	fake.calls.clear()
	fake.pack.append(_item(107, "Spare", 8, 1 << 4))
	fake.serial += 1
	await _frames(3)
	# A right-hand-only weapon shows under the left hand, not greyed, and goes to the right hand.
	panel._on_slot_pressed(5)
	var left_rows := []
	for c in panel._list.get_children():
		left_rows.append(c.text + ("(grey)" if c.modulate.a < 1.0 else ""))
	panel.select_item(107)
	_say("left_hand_two_handed", "%s | %s" % [",".join(left_rows), panel.state()["equip_text"]])
	panel._on_slot_pressed(5)
	panel.select_item(107)
	st = panel.state()
	_say("displaced_before", st["displaced"].replace("\n", " / "))
	panel.equip_selected()
	await _frames(3)
	_say("displaced_toast", panel.state()["toast"])
	# Unequip from the card.
	panel.select_item(107)
	_say("unequip_visible", panel._unequip_button.visible)
	panel.unequip_selected()
	await _frames(3)
	_say("unequip_command", fake.calls.back())
	_say("unequip_toast", panel.state()["toast"])
	# A double click in a list reached from a slot equips and goes back to the equipment page.
	panel.show_equipment()
	await _frames(3)
	panel._on_slot_pressed(5)
	panel.select_item(107)
	var twice := InputEventMouseButton.new()
	twice.button_index = MOUSE_BUTTON_LEFT
	twice.pressed = true
	twice.double_click = true
	panel._on_row_input(twice)
	await _frames(3)
	_say("double_click_returns", "%s %s" % [panel.page(), fake.calls.back()])
	panel.select_item(107)
	panel.unequip_selected()
	await _frames(3)
	panel._on_slot_pressed(5)
	await _frames(3)
	# Member-specific legality: the second member cannot wear the robe, and the card says so.
	panel.cycle_member(1)
	panel.select_item(ROBE)
	_say("illegal_for_member", "equip_text='%s' disabled=%s dest=%d" % [panel._equip_button.text, panel._equip_button.disabled, panel.state()["destination"]])
	_say("slot_first_legal_first", "")
	panel._on_slot_pressed(1)
	var order2 := []
	for c in panel._list.get_children():
		order2.append(c.text + ("(grey)" if c.modulate.a < 1.0 else ""))
	_say("slot_first_greyed_last", ",".join(order2))
	panel._on_slot_pressed(1)
	_say("slot_off_tab", "%s %d" % [panel.state()["tab"], panel.state()["slot_filter"]])
	panel._on_slot_pressed(1)
	panel._set_tab("gear")
	_say("other_tab_clears_slot", "%s %d" % [panel.state()["tab"], panel.state()["slot_filter"]])
	panel._set_tab("all")
	# Use: only the controlled character uses items.
	panel.select_item(MEDPAC)
	_say("use_disabled_for_non_leader", panel._use_button.disabled)
	panel.cycle_member(-1)
	panel.select_item(MEDPAC)
	_say("use_enabled_for_leader", not panel._use_button.disabled)
	_say("use_button", panel._use_button.text)
	panel.use_selected()
	_say("use_emitted", _used)
	# A mine is laid: its button says so.
	panel._pack[LOGIC.index_of(panel._pack, MEDPAC)]["mine"] = true
	panel._rebuild_all()
	_say("mine_button", panel._use_button.text)
	panel._pack[LOGIC.index_of(panel._pack, MEDPAC)]["mine"] = false
	panel._rebuild_all()
	# The wide layout shows the card beside the list and selects the first row on its own.
	get_window().size = Vector2i(1920, 1080)
	await _frames(4)
	panel._selected = -1
	panel._apply_layout()
	panel._rebuild_all()
	st = panel.state()
	_say("wide_layout", "viewport=%s overlay=%s card=%s auto_selected=%s" % [get_viewport().get_visible_rect().size, st["overlay"], st["card_visible"], st["selected"] != -1])
	# Esc closes the screen and releases the hold.
	panel.show_equipment()
	var esc := InputEventKey.new()
	esc.keycode = KEY_ESCAPE
	esc.pressed = true
	panel._unhandled_key_input(esc)
	await _frames(2)
	_say("esc_closes", "visible=%s holds=%s" % [panel.inventory_visible(), fake.holds])
	_say("no_other_commands", fake.calls.all(func(c): return c[0] == "equip" or c[0] == "unequip"))
	await _quick_and_container_checks(panel, fake)


# A click on a quick-access tile uses the item and nothing else; the container panel lists what
# the container holds (a click takes), has a "Put in..." toggle that swaps the list for the pack
# (a click puts), and is titled with the container's name, never a tag.
func _quick_and_container_checks(panel, fake) -> void:
	panel.open_inventory()
	await _frames(3)
	panel.show_equipment()
	await _frames(2)
	_used.clear()
	var tiles: Array = panel._quick_tiles
	_say("quick_tiles", tiles.size())
	tiles[0].emit_signal("pressed")
	_say("quick_click_uses", "used=%s card_open=%s still_open=%s" % [_used, panel.state()["card_visible"], panel._inventory_open])
	# Figures and their comparison (the core's numbers, subtracted by the screen).
	var blade := {"ok": true, "kind": "weapon", "dice_count": 1, "dice_sides": 8, "damage_bonus": 1, "damage_avg": 5.5,
			"damage_type": "Slashing", "ranged": false, "attack_bonus": 0, "crit_from": 19, "crit_multiplier": 2,
			"properties": ["Damage Bonus: Slashing, 1"]}
	var old := {"ok": true, "kind": "weapon", "dice_count": 1, "dice_sides": 6, "damage_bonus": 0, "damage_avg": 3.5,
			"damage_type": "Slashing", "ranged": false, "attack_bonus": 1, "crit_from": 20, "crit_multiplier": 2, "properties": []}
	var rows := LOGIC.stat_rows(blade, old)
	_say("stats_damage_row", "%s | %s | %s | good=%d" % [rows[0]["label"], rows[0]["text"], rows[0]["delta"], rows[0]["good"]])
	_say("stats_attack_row", "%s | %s | good=%d" % [rows[2]["text"], rows[2]["delta"], rows[2]["good"]])
	_say("stats_no_compare", LOGIC.stat_rows(blade, {})[0]["delta"] == "")
	var whole := blade.merged({"damage_bonus_dice": "2d6", "total": {"ok": true, "min": 8, "max": 25, "avg": 16.5,
			"crit_min": 15, "crit_max": 41, "wielder": "Strength +4"}})
	var whole_old := old.merged({"total": {"ok": true, "min": 5, "max": 10, "avg": 7.5, "crit_min": 10, "crit_max": 20, "wielder": "Strength +4"}})
	var wrows := LOGIC.stat_rows(whole, whole_old)
	_say("stats_dice_text", LOGIC.dice_text(whole))
	_say("stats_total_row", "%s | %s | %s | good=%d" % [wrows[1]["label"], wrows[1]["text"], wrows[1]["delta"], wrows[1]["good"]])
	_say("stats_total_critical", wrows[4]["text"])
	var bb := LOGIC.stats_bbcode(rows, blade["properties"], "Old")
	_say("stats_colours", "%s %s" % [bb.contains(LOGIC.GOOD_HEX), bb.contains(LOGIC.BAD_HEX)])
	var suit := {"ok": true, "kind": "armour", "base_defence": 4, "dex_cap": 5, "defence_bonus": 0, "defence": 4, "properties": []}
	var robe := {"ok": true, "kind": "armour", "base_defence": 1, "dex_cap": -1, "defence_bonus": 0, "defence": 1, "properties": []}
	var arows := LOGIC.stat_rows(robe, suit)
	_say("stats_armour", "%s %s | cap %s %s" % [arows[0]["text"], arows[0]["delta"], arows[1]["text"], arows[1]["delta"]])
	_say("stats_other_kind", LOGIC.stat_rows(blade, suit)[0]["delta"] == "")
	var pd := LOGIC.property_diff(["Ability Bonus: Dexterity, 2", "Immunity: Fear", "Saving Throw Bonus: Fortitude, 1"], ["Ability Bonus: Dexterity, 1", "Damage Resistance: Fire, 5", "Saving Throw Bonus: Fortitude, 1"])
	_say("prop_diff", "%s | %s | %s | %s" % [pd[0]["text"], pd[1]["text"], pd[2]["good"], pd[3]["text"]])
	# Penalty lines (sign -1): a bigger penalty is worse, a smaller one better, a new one red, a lost one green,
	# and "-2" reads the same as "2".
	var pen := LOGIC.property_diff(
			["Attack Penalty: 3", "Decreased Ability Score: Strength, -1", "Skill Penalty: Stealth, 2", "Decreased AC: 1"],
			["Attack Penalty: 1", "Decreased Ability Score: Strength, -2", "Decreased Saving Throws: Will, 2"],
			[-1, -1, -1, -1], [-1, -1, -1])
	_say("prop_penalty", "%d %d %d %d %d" % [pen[0]["good"], pen[1]["good"], pen[2]["good"], pen[3]["good"], pen[4]["good"]])
	_say("prop_penalty_text", "%s | %s | %s" % [pen[2]["text"], pen[4]["text"], pen[1]["text"]])
	var pen_mixed := LOGIC.property_diff(["Decreased AC: 2"], ["Decreased AC: -1"], [-1], [-1])
	_say("prop_penalty_magnitude", pen_mixed[0]["good"])
	# Without signs the old reading stays.
	_say("prop_unsigned", "%d" % LOGIC.property_diff(["Attack Penalty: 3"], ["Attack Penalty: 1"])[0]["good"])
	var naked := LOGIC.stat_rows(robe, {})
	_say("stats_armour_nothing_worn", "%s %s good=%d | cap %s" % [naked[0]["text"], naked[0]["delta"], naked[0]["good"], naked[1]["delta"]])
	var crows := LOGIC.stat_rows(robe, {"ok": true, "kind": "armour", "base_defence": 3, "dex_cap": 4, "defence": 3, "properties": []})
	_say("stats_cap_none_vs_capped", "%s good=%d" % [crows[1]["delta"], crows[1]["good"]])
	_tooltip_checks(blade, old)
	panel.close_inventory()
	await _frames(2)
	# The container panel.
	fake.container_rows = [_item(201, "Credits", 9, 0, false, 40), _item(202, "Lens", 8, 0)]
	fake.pack = _sample()
	fake.pack.append(_item(203, "Datapad", 10, 0))
	fake.pack[fake.pack.size() - 1]["plot"] = true
	fake.container_on = true
	await _frames(3)
	var rows_text := func() -> String:
		var out: Array[String] = []
		for b in panel._container_rows.get_children():
			out.append(b.text)
		return ",".join(out)
	_say("container_title", panel._container_title.text)
	_say("take_all_label", panel._take_all_button.text)
	_say("container_rows", rows_text.call())
	_say("container_put_hidden", "%s toggle=%s" % [panel._put_toggle.visible, panel._put_toggle.text])
	panel._container_rows.get_child(1).emit_signal("pressed")
	_say("container_click_takes", fake.container_calls)
	panel._put_toggle.button_pressed = true
	await _frames(3)
	_say("container_put_mode", "%s | take_all_visible=%s toggle=%s" % [rows_text.call(), panel._take_all_button.visible, panel._put_toggle.text])
	panel._container_rows.get_child(0).emit_signal("pressed")
	_say("container_click_puts", fake.container_calls)
	panel._put_toggle.button_pressed = false
	await _frames(3)
	_say("container_back", "%s | put_mode=%s" % [rows_text.call(), panel.put_mode()])
	fake.container_on = false
	await _frames(2)


# ------------------------------------------------------------------ tooltips ----

# A stand-in for the adapter's item_stats / item_effects / item_options / member_equipment, the
# calls the hover tooltip and the store card make.
class TipWorld:
	extends RefCounted
	var stats := {}
	var effects := {}
	var blocked := PackedStringArray()
	var totals := {}
	var asked: Array = []

	func weapon_total(actor: int, item: int, slot: int) -> Dictionary:
		asked.append([actor, item, slot])
		return totals.get(item, {"ok": false})

	func powers_blocked_by_armour(_actor: int, _base: int) -> PackedStringArray:
		return blocked

	func item_stats(item: int) -> Dictionary:
		return stats.get(item, {"ok": false})

	func item_effects(item: int) -> Dictionary:
		return effects.get(item, {"ok": false, "lines": []})


# The adapter before `item_effects` existed.
class OldWorld:
	extends RefCounted
	var stats := {}

	func item_stats(item: int) -> Dictionary:
		return stats.get(item, {"ok": false})


# The pure tooltip text builders (item_tooltip.gd), the effect block, the comparison target and
# the shared gather used by the inventory card and the store card.
func _tooltip_checks(blade: Dictionary, old: Dictionary) -> void:
	var long_text := "First sentence here. Second sentence follows! Third one must go. Fourth."
	_say("tip_description_whole", TIP.full_description("  " + long_text + "\r\n\n\n\nMore.  ") == long_text + "\n\nMore.")
	_say("tip_use_effects_off", not TIP.SHOW_USE_EFFECTS)
	_say("tip_escape", TIP.escape("a [b] c"))
	var fx := TIP.effects_bbcode(["Dexterity +4", "Movement +20% for 120 s"])
	_say("tip_effects", "%s %s %s" % [fx.contains("EFFECTS WHEN USED"), fx.contains("Dexterity +4"), fx.contains("Movement +20% for 120 s")])
	_say("tip_effects_none", TIP.effects_bbcode([]) == "")
	var entry := {"item": 1, "name": "Vibroblade", "stack": 1, "equip_slots": 1 << 4, "usable": true,
			"description": "A sharp one. Very sharp indeed. Truly."}
	var tip := TIP.tooltip_bbcode(entry, blade, old, "Old", ["Dexterity +4"], "Click to use")
	_say("tip_full", "%s %s %s %s %s %s" % [tip.contains("Vibroblade"), tip.contains("Damage"), tip.contains("compared with Old"),
			tip.contains("Dexterity +4"), tip.contains("Very sharp indeed."), tip.contains("Click to use")])
	_say("tip_description_whole_in_tip", tip.contains("Truly"))
	var bare := TIP.tooltip_bbcode({"item": 2, "name": "Rock"}, {}, {}, "", [])
	_say("tip_bare", "%s %s" % [bare.contains("Rock"), not bare.contains("EFFECTS")])
	# The shared gather: stats, the worn item's stats, the comparison name, the effect lines.
	var w := TipWorld.new()
	w.stats = {1: blade, 2: old}
	w.effects = {1: {"ok": true, "lines": ["Dexterity +4"]}}
	var worn := {"item": 2, "name": "Old sword"}
	var g := TIP.gather(w, entry, worn)
	_say("gather_compare", "%s %s %s" % [g["other_name"], g["effects"], g["stats"]["kind"]])
	# With a member the weapon's whole damage is asked for that member, in the slot it would go to.
	w.totals = {1: {"ok": true, "avg": 9.0}, 2: {"ok": true, "avg": 6.0}}
	var gt := TIP.gather(w, entry, worn.merged({"slot": 5}), 11)
	_say("gather_total", "%s %s %s" % [gt["stats"]["total"]["avg"], gt["other"]["total"]["avg"], w.asked])
	blade.erase("total")
	old.erase("total")
	var same := TIP.gather(w, entry, {"item": 1, "name": "Itself"})
	_say("gather_same_item", same["other_name"] == "" and same["other"].is_empty())
	var old_api := OldWorld.new()
	old_api.stats = w.stats
	_say("gather_no_effects_call", TIP.gather(old_api, entry, {})["effects"].is_empty())
	w.effects = {1: {"ok": false, "lines": ["ignored"]}}
	_say("gather_effects_not_ok", TIP.gather(w, entry, {})["effects"].is_empty())
	var kind_mismatch := TIP.gather(w, {"item": 3, "name": "Robe"}, worn)
	w.stats[3] = {"ok": true, "kind": "armour", "base_defence": 1, "dex_cap": -1, "defence_bonus": 0, "defence": 1, "properties": []}
	kind_mismatch = TIP.gather(w, {"item": 3, "name": "Robe"}, worn)
	_say("gather_kind_mismatch", "name='%s'" % kind_mismatch["other_name"])
	# The armour warning line: names when short, a count when long, nothing when none.
	w.blocked = PackedStringArray(["Force Push"])
	_say("armour_blocks_names", TIP.armour_blocks_bbcode(w, 5, entry).contains("Blocks Force powers: Force Push"))
	w.blocked = PackedStringArray(["Force Push", "Force Lightning", "Force Wave", "Force Whirlwind", "Force Storm"])
	_say("armour_blocks_count", TIP.armour_blocks_bbcode(w, 5, entry).contains("Blocks 5 Force powers"))
	w.blocked = PackedStringArray()
	_say("armour_blocks_none", TIP.armour_blocks_bbcode(w, 5, entry) == "" and TIP.armour_blocks_bbcode(old_api, 5, entry) == "")
	# Which worn item an item is compared with (what the store and the hover use).
	var options := {"ok": true, "slots": [{"slot": 4, "slot_name": "rightweapon", "legal": true},
			{"slot": 5, "slot_name": "leftweapon", "legal": true}]}
	var worn_rows := [{"slot": 4, "item": 2, "name": "Old sword"}, {"slot": 5, "item": 7, "name": "Off"}]
	_say("compare_default", LOGIC.compare_target(options, worn_rows, -1).get("name", "none"))
	_say("compare_slot_first", LOGIC.compare_target(options, worn_rows, 5).get("name", "none"))
	_say("compare_empty_slot", LOGIC.compare_target(options, [], -1).is_empty())
	_say("compare_no_legal", LOGIC.compare_target({"ok": true, "slots": []}, worn_rows, -1).is_empty())
	# Armour the member cannot wear yet still compares with what they wear in its slot.
	var not_proficient := {"ok": true, "slots": [{"slot": 1, "slot_name": "body", "legal": false}]}
	var body_rows := [{"slot": 1, "item": 9, "name": "Worn armour"}]
	_say("compare_not_legal", LOGIC.compare_target(not_proficient, body_rows, -1).get("name", "none"))
	# The panel control shows a styled panel, not the default one.
	var tile = preload("res://scripts/item_tile.gd").new("row")
	tile.set_tip(func() -> String: return tip, "Vibroblade")
	var shown = tile._make_custom_tooltip("Vibroblade")
	_say("tile_custom_tooltip", "%s %s" % [shown is PanelContainer, tile.tooltip_text])
	if shown != null:
		shown.free()
	tile.free()
