# SPDX-License-Identifier: GPL-3.0-or-later
#
# The upgrade bench in the interface gallery (smoke/ui_gallery.gd), with invented items and upgrades,
# and its KotOR II crafting tabs (item creation and breakdown, the lab station) with invented recipes.
extends RefCounted

const PANEL := preload("res://scripts/upgrade_panel.gd")


class FakeWorld:
	extends RefCounted
	var message := ""
	var hosts: Array = []
	var items := {}
	var station := "workbench"
	var upgrade_off := false
	var craft := {}

	# An invented icon: a tinted square with a bright core, one tint per item.
	func item_icon(item: int) -> Texture2D:
		var img := Image.create(32, 32, false, Image.FORMAT_RGBA8)
		img.fill(Color.from_hsv(fmod(item * 0.17, 1.0), 0.5, 0.45))
		img.fill_rect(Rect2i(8, 8, 16, 16), Color.from_hsv(fmod(item * 0.17, 1.0), 0.3, 0.95))
		return ImageTexture.create_from_image(img)

	func has_module() -> bool:
		return true

	func dialogue_active() -> bool:
		return false

	func upgrade_screen_open() -> bool:
		return true

	func upgrade_screen_serial() -> int:
		return 1

	func upgrade_change_serial() -> int:
		return 1

	func upgrade_message() -> String:
		return message

	func upgrade_screen_view() -> Dictionary:
		return {"selected": -1, "hosts": hosts, "station": station, "upgrade_disabled": upgrade_off or station == "lab", "creation_disabled": false}

	func upgrade_item_view(item: int) -> Dictionary:
		return items.get(item, {})

	func craft_screen_view() -> Dictionary:
		return craft

	func craft_item(_recipe: int) -> int:
		return 1

	func break_down_item(_item: int) -> int:
		return 1

	func install_upgrade(_host: int, _slot: int, _upgrade: int) -> int:
		return 1

	func remove_upgrade(_host: int, _slot: int) -> int:
		return 1

	func close_upgrade_screen() -> int:
		return 1

	# Invented figures for the blade (item 10): now (Edge sharpener in), with the focusing crystal
	# (20) or the power cell (21), and with the sharpener out.
	func _weapon(avg: float, attack: int, props: Array) -> Dictionary:
		var signs := []
		for p in props:
			signs.append(1)
		return {"ok": true, "kind": "weapon", "dice_count": 1, "dice_sides": 8, "damage_avg": avg, "damage_bonus": 0,
				"attack_bonus": attack, "crit_from": 19, "crit_multiplier": 2, "ranged": false, "damage_type": "",
				"properties": props, "property_signs": signs}

	func item_stats(item: int) -> Dictionary:
		return _weapon(4.5, 2, ["Attack bonus: +2"]) if item == 10 else {"ok": false}

	func upgrade_preview_stats(host: int, _slot: int, upgrade: int) -> Dictionary:
		if host != 10:
			return {"ok": false}
		match upgrade:
			-1:
				return _weapon(4.5, 0, [])
			20:
				return _weapon(8.0, 2, ["Attack bonus: +2", "Damage bonus: +1d6 sonic"])
		return {"ok": false}


static func views() -> Array:
	return ["busy", "refused", "empty", "create", "create_blocked", "break", "break_confirm", "lab"]


static func _item(id: int, name: String, desc := "", row := -1, activates := false) -> Dictionary:
	return {
		"item": id, "base_item": 1, "stack": 1, "tag": "", "equip_slots": 2, "usable": false, "identified": true,
		"name": name, "description": desc, "row": row, "activates": activates,
	}


static func _host(item: Dictionary, wearer: int, wearer_tag: String, filled: int, count: int) -> Dictionary:
	return item.merged({"equipped_by": wearer, "equipped_tag": wearer_tag, "slot_count": count, "filled": filled})


static func _fill_world(world: FakeWorld) -> void:
	var blade := _item(10, "Vibro blade", "A short blade with a humming edge.")
	var armour := _item(11, "Light armour", "Padded plates over a flexible weave.")
	var rifle := _item(12, "Long rifle")
	var crystal_b := _item(20, "Focusing crystal", "Tunes the edge to ring at a higher pitch.", 6, true)
	var cell := _item(21, "Power cell", "A spare cell for the grip.", 7, false)
	world.hosts = [
		_host(blade, 0, "Player", 1, 2),
		_host(armour, 0, "Player", 0, 1),
		_host(rifle, -1, "", 0, 1),
	]
	world.items = {
		10: {
			"item": blade, "equipped_by": 0, "equipped_tag": "Player",
			"slots": [
				{"slot": 0, "upgrade_type": 1, "installed": {"item": 30, "row": 5, "base_item": 3, "tag": "", "name": "Edge sharpener", "description": "A fine edge."}, "fits": []},
				{"slot": 1, "upgrade_type": 2, "installed": {}, "fits": [crystal_b, cell]},
			],
			"gates": [
				{"row": 6, "active": false, "property": 34, "subtype": -1, "cost_table": -1, "cost_value": -1, "text": "Damage bonus: +1d6 sonic"},
				{"row": 5, "active": true, "property": 9, "subtype": 2, "cost_table": 3, "cost_value": 4, "text": "Attack bonus: +2"},
				{"row": 7, "active": false, "property": 12, "subtype": 0, "cost_table": 2, "cost_value": 1, "text": "Light: bright"},
			],
		},
		11: {"item": armour, "equipped_by": 0, "equipped_tag": "Player",
			"slots": [{"slot": 0, "upgrade_type": 3, "installed": {}, "fits": []}], "gates": []},
		12: {"item": rifle, "equipped_by": -1, "equipped_tag": "",
			"slots": [{"slot": 0, "upgrade_type": 4, "installed": {}, "fits": []}], "gates": []},
	}


static func _recipe(row: int, name: String, group: int, cost: int, skill: String, rank: int, met := true, afford := true) -> Dictionary:
	return {
		"recipe": row, "template": "t%d" % row, "base_item": 5, "name": name, "description": "An invented item for the gallery.",
		"group": group, "skill": 6, "skill_name": skill, "rank": rank, "cost": cost, "skill_met": met, "affordable": afford, "template_known": true,
	}


static func _fill_craft(world: FakeWorld, station: String) -> void:
	world.station = station
	var lab := station == "lab"
	world.craft = {
		"station": station, "piece": "chemicals" if lab else "components", "pieces": 38, "confirm_cost_above": 50, "confirm_yield_above": 5, "creation_disabled": false,
		"recipes": [
			_recipe(1, "Medical kit" if lab else "Heavy blade", 0, 12, "Treat Injury" if lab else "Repair", 4),
			_recipe(2, "Stim injector" if lab else "Sonic emitter", 0, 45, "Treat Injury" if lab else "Repair", 11, false, false),
			_recipe(3, "Antidote" if lab else "Plated vest", 1, 8, "Treat Injury" if lab else "Repair", 2),
			_recipe(4, "Adrenal shot" if lab else "Targeting visor", 1, 60, "Treat Injury" if lab else "Computer Use", 3, true, false),
		],
		"breakdown": [
			_item(10, "Vibro blade", "A short blade with a humming edge.").merged({"gives": 5, "needs_confirm": false}),
			_item(11, "Light armour", "Padded plates over a flexible weave.").merged({"gives": 9, "needs_confirm": true}),
			_item(12, "Long rifle").merged({"gives": 14, "needs_confirm": true}),
		],
	}


static func open(view: String, host: Node) -> Node:
	var world := FakeWorld.new()
	if view != "empty":
		_fill_world(world)
	var start := {}
	if view in ["create", "create_blocked", "break", "break_confirm", "lab"]:
		_fill_craft(world, "lab" if view == "lab" else "workbench")
		start = {"tab": "break" if view.begins_with("break") else "create"}
		if view == "create_blocked":
			start["recipe"] = 2
		if view == "break_confirm":
			start["break"] = 11
			start["confirm"] = 11
	if view == "refused":
		world.message = "install refused: cannot_upgrade:wrong_type"
	elif view == "busy":
		world.message = "installed Edge sharpener"
	var panel := PANEL.new()
	panel.setup(world)
	panel.start_state = start
	host.add_child(panel)
	return panel
