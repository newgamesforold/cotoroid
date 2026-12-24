# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the store card's figures and hover tooltip (scripts/store_panel.gd,
# scripts/item_tooltip.gd) against a stand-in world: the stat rows and property lines of the
# chosen item, the "Effects when used" lines, the comparison with what the leader wears in the
# slot the item would go to, and the styled tooltip of a row. No module, no content.
# One `store_tips: name=value` line per observation; the Rust test reads them.
#   godot --headless --path frontends/godot res://smoke/store_tips.tscn
extends Node

const STORE := preload("res://smoke/gallery/store.gd")
const TIP := preload("res://scripts/item_tooltip.gd")


class Fake:
	extends STORE.FakeWorld
	var with_effects := true

	func item_stats(item: int) -> Dictionary:
		if item == 1:
			return {"ok": true, "kind": "weapon", "dice_count": 1, "dice_sides": 8, "damage_bonus": 1, "damage_avg": 5.5,
					"damage_type": "Slashing", "ranged": false, "attack_bonus": 0, "crit_from": 19, "crit_multiplier": 2,
					"properties": ["Damage Bonus: Slashing, 1"]}
		if item == 99:
			return {"ok": true, "kind": "weapon", "dice_count": 1, "dice_sides": 6, "damage_bonus": 0, "damage_avg": 3.5,
					"damage_type": "Slashing", "ranged": false, "attack_bonus": 1, "crit_from": 20, "crit_multiplier": 2, "properties": []}
		return {"ok": true, "kind": "item", "properties": ["Dexterity: +4"]}

	func item_effects(item: int) -> Dictionary:
		if item == 2:
			return {"ok": true, "lines": ["Dexterity +4", "Movement +20% for 120 s"]}
		return {"ok": false, "lines": []}

	func party_members() -> Array:
		return [{"actor": 5, "leader": false}, {"actor": 6, "leader": true}]

	func item_options(actor: int, _item: int) -> Dictionary:
		return {"ok": actor == 6, "slots": [{"slot": 4, "slot_name": "rightweapon", "legal": true}]}

	func member_equipment(actor: int) -> Array:
		return [{"slot": 4, "item": 99, "name": "Old sword", "stack": 1}] if actor == 6 else []


func _say(name_: String, value: Variant) -> void:
	print("store_tips: %s=%s" % [name_, value])


func _frames(n: int) -> void:
	for i in n:
		await get_tree().process_frame


func _ready() -> void:
	var world := Fake.new()
	world.credits = 500
	world.stock = [
		STORE._entry(1, "Vibro blade", 320, 1 << 4, 1, "A short blade with a humming edge. It cuts deep. It is loud about it. It never rests."),
		STORE._entry(2, "Adrenal Strength", 40, 0, 1, "Closes small wounds."),
	]
	var panel = STORE.PANEL.new()
	panel.setup(world)
	add_child(panel)
	await _frames(3)
	panel.select("buy", 1)
	var card: String = panel._card_stats.text
	_say("card_rows", "%s %s %s" % [card.contains("Damage"), card.contains("+2"), card.contains("Damage Bonus: Slashing, 1")])
	_say("card_compare", card.contains("compared with Old sword"))
	_say("card_no_effects_for_weapon", not card.contains("EFFECTS WHEN USED"))
	panel.select("buy", 2)
	card = panel._card_stats.text
	_say("card_no_use_effects", not card.contains("EFFECTS WHEN USED") and not card.contains("Movement +20% for 120 s"))
	_say("card_visible", panel._card_stats.visible)
	var tip: String = panel._item_tip(world.stock[0])
	_say("row_tip", "%s %s %s %s" % [tip.contains("Vibro blade"), tip.contains("compared with Old sword"), tip.contains("It cuts deep."), tip.contains("It never rests.")])
	var row = panel._buttons["buy/1"]
	var shown = row._make_custom_tooltip(row.tooltip_text)
	_say("row_tooltip_panel", shown is PanelContainer)
	if shown != null:
		shown.free()
	# Without the effects call the block is skipped and the card still shows the figures.
	var old := STORE.FakeWorld.new()
	_say("tip_without_calls", TIP.tooltip_for(old, world.stock[0]).contains("Vibro blade"))
	get_tree().quit(0)
