# SPDX-License-Identifier: GPL-3.0-or-later
#
# The level-up wizard in the interface gallery (smoke/ui_gallery.gd), one view per step, with an
# invented character and class.
extends RefCounted

const SCREEN := preload("res://scripts/level_up_screen.gd")

const ACTOR := 11


class FakeWorld:
	extends RefCounted
	var options := {}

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

	# Help for choosing: invented words, no game text.
	func feat_description(row: int) -> String:
		return "An invented feat that does something interesting. Feat %d is only here to show how a longer description wraps and scrolls inside the fixed pane under the list.\n\nA second paragraph of invented text." % row

	func skill_description(row: int) -> String:
		return "An invented skill. Skill %d is used for invented tasks." % row

	func power_description(row: int) -> String:
		return "An invented power. Power %d does an invented thing to an invented target." % row

	func class_description(row: int) -> String:
		return "An invented class. Class %d fights and learns in invented ways." % row

	func power_cost(row: int) -> int:
		return 1 + row % 5

	func skill_key_ability(row: int) -> int:
		return row % 6

	func feat_requires(row: int) -> PackedStringArray:
		return PackedStringArray(["Toughness"]) if row == 12 else PackedStringArray()

	func feat_successor(row: int) -> String:
		return "Improved feat" if row == 10 else ""

	func character_sheet(_actor: int) -> Dictionary:
		return {"ok": true, "feats": [{"row": 30, "text": "Weapon proficiency: blasters"}, {"row": 31, "text": "Armor proficiency: light"}]}

	func has_module() -> bool:
		return true

	func party_members() -> Array:
		return [{"actor": 11, "entity": 0, "tag": "", "leader": true, "player": true, "alive": true, "pending_level": 1}]

	func dialogue_active() -> bool:
		return false

	func input_release_all() -> void:
		pass

	func set_inventory_open(_on: bool) -> void:
		pass

	func level_up_options(_actor: int) -> Dictionary:
		return options

	func level_up(_a, _k, _s, _f, _p, _ab, _fill) -> int:
		return 1

	func level_up_result(_id: int) -> Dictionary:
		return {"state": "refused", "reason": "bad_skill", "text": "A skill pick is not allowed at this level."}


static func views() -> Array:
	return ["class", "ability", "skills", "feats", "powers", "summary", "refused", "nothing"]


static func _row(row: int, text: String) -> Dictionary:
	return {"row": row, "label": text.to_lower(), "name_ref": -1, "name": text, "text": text}


static func _skill(row: int, text: String, class_skill: bool, ranks: int) -> Dictionary:
	return {"skill": _row(row, text), "class_skill": class_skill, "ranks": ranks, "cost": 1 if class_skill else 2, "max_rank": 8 if class_skill else 4}


static func _options(lone: bool) -> Dictionary:
	var skills: Array = []
	var names := ["Computer use", "Demolitions", "Stealth", "Awareness", "Persuade", "Repair", "Security", "Treat injury"]
	for i in names.size():
		skills.append(_skill(i, names[i], i % 2 == 0, i % 4))
	var feats: Array = []
	var feat_names := ["Power attack", "Weapon focus: blasters", "Toughness", "Flurry", "Sniper shot", "A feat with a very long name that has to shorten with an ellipsis"]
	for i in feat_names.size():
		feats.append({"feat": _row(10 + i, feat_names[i]), "regular": i != 4, "bonus": i >= 3})
	var main := {
		"class": _row(1, "Soldier"), "held_levels": 3, "class_level": 4,
		"hit_points": 9, "force_points": 0, "attack_bonus": 1, "saves": PackedInt32Array([1, 0, 0]),
		"skill_points": 0 if lone else 11, "skills": [] if lone else skills, "granted_feats": [_row(9, "Weapon proficiency: heavy")],
		"feat_picks": PackedInt32Array([0, 0] if lone else [1, 1]), "feats": [] if lone else feats,
		"power_picks": 0 if lone else 2,
		"powers": [] if lone else [_row(20, "Heal"), _row(21, "Force push"), _row(22, "Stun"), _row(23, "Speed")],
	}
	var other := {
		"class": _row(2, "Scout"), "held_levels": 1, "class_level": 2,
		"hit_points": 7, "force_points": 1, "attack_bonus": 0, "saves": PackedInt32Array([0, 1, 0]),
		"skill_points": 8, "skills": skills, "granted_feats": [],
		"feat_picks": PackedInt32Array([0, 0]), "feats": [], "power_picks": 0, "powers": [],
	}
	return {
		"ok": true, "refusal": "", "text": "", "actor": ACTOR, "level": 4, "new_level": 5,
		"ability_points": 0 if lone else 1, "abilities": PackedInt32Array([14, 12, 13, 10, 11, 9]),
		"classes": [main] if lone else [main, other],
	}


static func open(view: String, host: Node) -> Node:
	var world := FakeWorld.new()
	world.options = _options(view == "nothing")
	var screen := SCREEN.new()
	screen.setup(world)
	host.add_child(screen)
	screen.open(ACTOR)
	var d = screen.draft()
	# Some picks made, so the lists show their chosen state.
	if view in ["ability", "skills", "feats", "powers", "summary", "refused"]:
		d.add_ability(2)
		d.add_rank(0)
		d.add_rank(0)
		d.add_rank(1)
		d.toggle_feat(10)
		d.toggle_power(20)
	if view == "class":
		screen._show("class")
	elif view != "nothing":
		screen._show("summary" if view == "refused" else view)
	if view == "refused":
		screen._send(false)
		screen._process(0.0)
	return screen
