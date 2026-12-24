# SPDX-License-Identifier: GPL-3.0-or-later
#
# The character sheet and its level-up mark in the interface gallery (smoke/ui_gallery.gd), with
# an invented party.
extends RefCounted

const PANEL := preload("res://scripts/character_sheet.gd")

const PLAYER := 11
const MEMBER := 22


class FakeWorld:
	extends RefCounted
	var members: Array = []
	var sheets := {}

	func skill_icon(row: int) -> String:
		return _icon("skill", row)

	func feat_icon(row: int) -> String:
		return _icon("feat", row)

	func power_icon(row: int) -> String:
		return _icon("power", row)

	func class_icon(row: int) -> String:
		return _icon("class", row)

	# A generated square of a colour per row; every fourth row has no icon.
	func _icon(kind: String, row: int) -> String:
		if row % 4 == 3:
			return ""
		var img := Image.create(48, 48, false, Image.FORMAT_RGBA8)
		img.fill(Color.from_hsv(fposmod(row * 0.137 + kind.length() * 0.2, 1.0), 0.55, 0.8))
		img.fill_rect(Rect2i(12, 12, 24, 24), Color(1, 1, 1, 0.35))
		var path := ProjectSettings.globalize_path("user://gallery_icon_%s_%d.png" % [kind, row])
		img.save_png(path)
		return path

	func has_module() -> bool:
		return true

	func dialogue_active() -> bool:
		return false

	func input_release_all() -> void:
		pass

	func set_inventory_open(_on: bool) -> void:
		pass

	func message_log_serial() -> int:
		return 1

	func party_members() -> Array:
		return members

	func member_portrait(_entity: int) -> Variant:
		var face := Image.create(8, 8, false, Image.FORMAT_RGBA8)
		face.fill(Color(0.6, 0.5, 0.4))
		return ImageTexture.create_from_image(face)

	func character_sheet(actor: int) -> Dictionary:
		return sheets.get(actor, {})


static func views() -> Array:
	return ["party", "no_level", "no_sheet", "mark"]


static func _row(row: int, text: String) -> Dictionary:
	return {"row": row, "label": text.to_lower(), "name_ref": -1, "name": text, "text": text}


static func _sheet(actor: int, who: String, level: int, pending: int) -> Dictionary:
	var abilities: Array = []
	var base := [14, 12, 13, 10, 11, 9]
	for i in 6:
		var now: int = base[i] + (2 if i == 0 and actor == PLAYER else (-1 if i == 5 else 0))
		abilities.append({"base": base[i], "effective": now, "modifier": (now - 10) / 2})
	var skills: Array = []
	var names := ["Computer use", "Demolitions", "Stealth", "Awareness", "Persuade", "Repair", "Security", "Treat injury"]
	for i in names.size():
		skills.append({"skill": _row(i, names[i]), "ranks": level + i % 3, "value": level + i % 3 + 1})
	return {
		"ok": true, "actor": actor, "name": who,
		"classes": [{"class": _row(1, "Soldier"), "level": level - 1}, {"class": _row(2, "Scout"), "level": 1}],
		"level": level, "experience": 3600, "next_level_experience": 6000, "pending_level": pending,
		"abilities": abilities, "hit_points": 38, "max_hit_points": 52, "force_points": 6, "max_force_points": 14,
		"defence": 15, "base_attack_bonus": 4, "melee_attack_bonus": 6, "ranged_attack_bonus": 5,
		"saves": PackedInt32Array([5, 3, 2]),
		"skills": skills,
		"feats": [_row(1, "Weapon proficiency: blasters"), _row(2, "Power attack"), _row(3, "A feat with a very long name that has to shorten with an ellipsis"), _row(4, "Toughness")],
		"powers": [{"spell": _row(5, "Heal"), "cost": 5}, {"spell": _row(6, "Force push"), "cost": 8}],
		"alignment": 64,
	}


static func open(view: String, host: Node) -> Node:
	var world := FakeWorld.new()
	world.members = [
		{"actor": PLAYER, "entity": 0, "tag": "", "leader": true, "player": true, "alive": true, "pending_level": 0 if view == "no_level" else 4},
		{"actor": MEMBER, "entity": 1, "tag": "companion", "leader": false, "player": false, "alive": true, "pending_level": 0},
	]
	world.sheets[PLAYER] = _sheet(PLAYER, "", 4, 0 if view == "no_level" else 5)
	world.sheets[MEMBER] = _sheet(MEMBER, "Wren Vash", 3, 0)
	if view == "no_sheet":
		world.sheets.erase(PLAYER)
	var panel := PANEL.new()
	panel.setup(world, func() -> bool: return true)
	host.add_child(panel)
	if view != "mark":
		panel.open()
	return panel
