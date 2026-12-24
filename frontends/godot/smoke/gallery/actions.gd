# SPDX-License-Identifier: GPL-3.0-or-later
#
# The player actions in the interface gallery (smoke/ui_gallery.gd): the power list, the choices of
# a locked object, the menu over a hostile target and the armed-target line, with invented data.
extends RefCounted

const PANEL := preload("res://scripts/actions_panel.gd")


class FakeWorld:
	extends RefCounted
	var powers: Array = []
	var modes: Array = []

	func has_module() -> bool:
		return true

	func dialogue_active() -> bool:
		return false

	func tick() -> int:
		return 1

	func clock_held() -> bool:
		return false

	func command_outcome(_id: int) -> String:
		return "pending"

	func leader_force_points() -> Array:
		return [14, 20]

	func leader_powers() -> Array:
		return powers

	func attack_modes() -> Array:
		return modes

	func object_actions(_index: int) -> Array:
		return [{"action": "security", "available": true}, {"action": "bash", "available": false}, {"action": "mine", "available": true, "item": 4, "name": "Average Fragmentation Mine", "opens": false}]

	func is_attackable(_index: int) -> bool:
		return true

	func entity_name(_index: int) -> String:
		return "Hired thug"

	func entity_kind(_index: int) -> String:
		return "door"

	func placeable_display_name(_index: int) -> String:
		return "Footlocker"


static func views() -> Array:
	return ["powers", "powers_empty", "lock", "attack_menu", "armed"]


# A flat square picture on disk, so the lists show icons as they do with the game's.
static func _icon_path() -> String:
	var path := OS.get_user_data_dir().path_join("gallery_icon.png")
	var img := Image.create(32, 32, false, Image.FORMAT_RGBA8)
	img.fill(Color(0.3, 0.6, 0.9))
	img.save_png(path)
	return path


static func open(view: String, host: Node) -> Node:
	var world := FakeWorld.new()
	var icon := _icon_path()
	if view != "powers_empty":
		world.powers = [
			{"spell": 1, "label": "Heal", "cost": 3, "affordable": true, "hostile": false, "icon": icon},
			{"spell": 2, "label": "Force Push", "cost": 5, "affordable": true, "hostile": true, "icon": icon},
			{"spell": 3, "label": "Stun", "cost": 18, "affordable": false, "hostile": true, "icon": icon},
		]
		world.modes = [
			{"mode": "flurry", "rank": 2, "fits": true, "icon": icon},
			{"mode": "power-attack", "rank": 1, "fits": true, "icon": icon},
		]
	var panel := PANEL.new()
	host.add_child(panel)
	panel.setup(world)
	match view:
		"lock":
			panel.offer(4)
		"attack_menu":
			panel.offer_attack(4)
		"armed":
			panel.arm("power", 2, "Force Push")
			panel._show_toast()
		_:
			panel.toggle_powers()
	return panel
