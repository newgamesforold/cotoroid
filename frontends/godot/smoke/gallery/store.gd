# SPDX-License-Identifier: GPL-3.0-or-later
#
# The store in the interface gallery (smoke/ui_gallery.gd), with invented stock and an invented pack.
extends RefCounted

const PANEL := preload("res://scripts/store_panel.gd")


class FakeWorld:
	extends RefCounted
	var stock: Array = []
	var pack: Array = []
	var credits := 0
	var message := ""
	var sells := true
	var buys := true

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

	func store_open() -> bool:
		return true

	func store_serial() -> int:
		return 1

	func item_serial() -> int:
		return 1

	func store_message_serial() -> int:
		return 1

	func store_credits() -> int:
		return credits

	func store_message() -> String:
		return message

	func store_sells() -> bool:
		return sells

	func store_buys() -> bool:
		return buys

	func store_stock() -> Array:
		return stock

	func store_pack() -> Array:
		return pack

	func close_store() -> int:
		return 1

	func buy_item(_item: int, _count: int) -> int:
		return 1

	func sell_item(_item: int, _count: int) -> int:
		return 1


static func views() -> Array:
	return ["busy", "refused", "empty"]


static func _entry(item: int, name: String, price: int, equip := 0, stack := 1, desc := "", infinite := false, refusal := "") -> Dictionary:
	return {
		"item": item, "base_item": 1, "tag": "", "name": name, "description": desc, "stack": stack, "equip_slots": equip,
		"usable": equip == 0, "infinite": infinite, "price": price, "refusal": refusal, "identified": true,
	}


static func open(view: String, host: Node) -> Node:
	var world := FakeWorld.new()
	if view != "empty":
		world.credits = 1240
		world.stock = [
			_entry(1, "Vibro blade", 320, 2, 1, "A short blade with a humming edge. It cuts deep, and it is loud about it."),
			_entry(2, "Medical kit", 40, 0, 1, "Closes small wounds in the field.", true),
			_entry(3, "Light armour with a very long name that has to shorten with an ellipsis", 410, 4, 1, "Padded plates over a flexible weave."),
			_entry(4, "Frag grenade", 55, 0, 6, "Thrown, then loud."),
			_entry(5, "Energy cell", 15, 0, 1, "", true),
		]
		world.pack = [
			_entry(11, "Blaster pistol", 90, 2, 1, "Standard sidearm."),
			_entry(12, "Stim pack", 12, 0, 8, "A quick dose."),
			_entry(13, "Courier's seal", 0, 0, 1, "Proof of delivery.", false, "plot_item"),
		]
	if view == "refused":
		world.message = "buy refused: cannot_trade:not_enough_credits"
		world.credits = 20
	elif view == "busy":
		world.message = "bought Medical kit"
	var panel := PANEL.new()
	panel.setup(world)
	host.add_child(panel)
	if view == "refused":
		panel.select("buy", 3)
	return panel
