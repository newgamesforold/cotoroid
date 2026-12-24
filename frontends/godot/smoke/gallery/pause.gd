# SPDX-License-Identifier: GPL-3.0-or-later
#
# The pause menu's modal pages in the interface gallery (smoke/ui_gallery.gd), with invented saves.
# `FakeWorld` is shared by the save, death and settings galleries.
extends RefCounted

const PAUSE := preload("res://scripts/pause_menu.gd")


class FakeWorld:
	extends RefCounted
	var rows: Array = []
	var dead := true
	var lines := PackedStringArray()

	func has_module() -> bool:
		return true

	func tick() -> int:
		return 1200

	func player_dead() -> bool:
		return dead

	func game_ended() -> bool:
		return false

	func message_log_serial() -> int:
		return 1

	func message_log() -> PackedStringArray:
		return lines

	func list_saves(_profile) -> Array:
		return rows

	func delete_saved(_profile, _file) -> bool:
		return true

	func rename_saved(_profile, _file, _new_name) -> bool:
		return true

	func load_saved(_profile, _file) -> bool:
		return true

	func last_error() -> String:
		return "the save is not for this build"

	func input_release_all() -> void:
		pass

	func set_inventory_open(_on: bool) -> void:
		pass

	func save_name_problem(_name: String) -> String:
		return ""

	func save_named_exists(_profile, _name: String) -> bool:
		return false

	func save_named(_name: String) -> bool:
		return true

	func set_skip_every_cutscene(_on: bool) -> void:
		pass

	func set_minigame_stand_in(_on: bool) -> void:
		pass

	func set_difficulty(_name: String) -> int:
		return 0

	func difficulty() -> String:
		return "normal"

	func set_party_tactics(_name: String) -> int:
		return 0

	func party_tactics() -> String:
		return "smart"

	func set_enemy_tactics(_name: String) -> int:
		return 0

	func enemy_tactics() -> String:
		return "classic"

	func set_companion_items(_healing: bool, _buffs: bool) -> int:
		return 0

	func companion_healing_items() -> bool:
		return true

	func companion_buff_items() -> bool:
		return true

	func report_kinds() -> PackedStringArray:
		return PackedStringArray(["Something is wrong", "Looks wrong", "Stuck in the story", "Crash or freeze", "Other"])

	func prepare_report(_profile, _words, _system, _save, _png, files: bool) -> Dictionary:
		var out := {"id": "2026-12-17_142233", "url": "", "cut": false, "body": "", "details": ""}
		if files:
			out["zip"] = "report.zip"
		return out


## Invented saves, newest first: `count` loadable ones, then a refused one and an unreadable one.
static func saves(count := 6, refused := true) -> Array:
	var names := ["Before the dock", "quicksave", "Market square", "A very long name that has to shorten with an ellipsis here", "slot one", "Night shift", "Garage"]
	var areas := ["dock_two", "market", "plaza_a", "yard_north", "lift_hall", "shaft_a", "garage_b"]
	var now := int(Time.get_unix_time_from_system())
	var rows: Array = []
	for i in count:
		rows.append(_row(names[i % names.size()], areas[i % areas.size()], now - i * 5400, true, false, ""))
	if refused:
		rows.append(_row("Old build", "dock_two", now - 40 * 86400, false, false, "made by another protocol version (this build is 34)"))
		rows.append(_row("broken", "", 0, false, true, "not a readable save (the file is cut short)"))
	return rows


## Invented saves in three runs and one loose save (Unsorted), newest first, for the run views.
static func run_saves() -> Array:
	var now := int(Time.get_unix_time_from_system())
	var rows: Array = []
	var plan := [
		["quicksave", "Hero's first run", "Soldier", 12, "Upper district", 0],
		["Before the dock", "Hero's first run", "Soldier", 11, "Dock two", 1],
		["slot one", "Light side", "Scoundrel", 7, "Market", 30],
		["start", "Light side", "Scoundrel", 1, "Garage", 80],
		["old save", "", "", 0, "Plaza", 200],
	]
	for p in plan:
		var row := _row(p[0], p[4], now - int(p[5]) * 3600, true, false, "")
		row["run"] = "" if p[1] == "" else p[1]
		row["file"] = ("%s/%s.cotsav" % [p[1], p[0]]) if p[1] != "" else p[0] + ".cotsav"
		row["character"] = "Hero" if p[1] != "" else ""
		row["class_name"] = p[2]
		row["level"] = p[3]
		rows.append(row)
	return rows


static func _row(save_name: String, area: String, modified: int, loadable: bool, unreadable: bool, reason: String) -> Dictionary:
	return {
		"name": save_name, "file": save_name + ".cotsav", "modified": modified, "size": 100, "module": "m_gallery",
		"area": "a_gallery", "area_name": area, "tick": 900, "profile": "k1-patched", "protocol": 34, "loadable": loadable,
		"unreadable": unreadable, "reason": reason,
	}


static func views() -> Array:
	return ["main", "main-saved", "quit", "overwrite", "report", "report-mark", "report-sent", "report-exported"]


static func open(view: String, host: Node) -> Node:
	var world := FakeWorld.new()
	world.rows = saves()
	var menu := PAUSE.new()
	menu.setup(world, "k1-patched")
	host.add_child(menu)
	menu.open()
	match view:
		"main-saved":
			menu.show_page("main", "Saved as 'slot one' at tick 1200.")
		"quit":
			menu.show_page("quit")
		"overwrite":
			menu._pending_name = "slot one"
			menu.show_page("overwrite")
		"report":
			menu.report.shot = _picture()
			menu.report.title = "The door to the hangar will not open"
			menu.report.what = "I used the card on the door and nothing happened. I expected it to open."
			menu.report.with_save = true
			menu.show_page("report")
		"report-mark":
			menu.report.shot = _picture()
			menu.report.marks = [{"ring": Rect2(700, 300, 400, 300)}]
			menu.show_page("report_mark")
		"report-sent", "report-exported":
			menu.report.last = {"id": "2026-12-17_142233", "url": "", "body": "", "details": "", "zip": "report.zip", "cut": view == "report-sent"}
			menu.report.sent = view == "report-sent"
			menu.show_page("report_done")
	return menu


## A stand-in frame for the report's screenshot: a dark gradient at 1920 x 1080.
static func _picture() -> Image:
	var img := Image.create(1920, 1080, false, Image.FORMAT_RGB8)
	for y in range(0, 1080, 40):
		img.fill_rect(Rect2i(0, y, 1920, 40), Color(0.05, 0.08 + y / 4000.0, 0.12 + y / 3000.0))
	return img
