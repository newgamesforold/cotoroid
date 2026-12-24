# SPDX-License-Identifier: GPL-3.0-or-later
#
# The combat HUD in the interface gallery (smoke/ui_gallery.gd), on the HUD smoke's stand-in world:
# a leader mid-round with orders queued, a hostile under the pointer and a two-line quick item.
extends RefCounted

const HUD := preload("res://scripts/combat_hud.gd")
const STUB := preload("res://smoke/combat_hud.gd")
const KEYMAP := preload("res://scripts/keymap.gd")


static func views() -> Array:
	return ["queue", "idle"]


static func open(view: String, host: Node) -> Node:
	KEYMAP.install()
	var holder := Node3D.new()
	host.add_child(holder)
	var world: Node = STUB.StubWorld.new()
	holder.add_child(world)
	var leader := _member(0, true, "A very long player name", 21)
	world.rows = [leader, _member(1, false, "Second", 25), _member(2, false, "Third", 0)]
	for entity in 3:
		var face := Image.create(8, 8, false, Image.FORMAT_RGBA8)
		face.fill(Color.from_hsv(0.15 * entity, 0.5, 0.7))
		world.faces[entity] = ImageTexture.create_from_image(face)
	world.modes = [
		{"mode": "flurry", "rank": 1, "fits": true, "ranged": false},
		{"mode": "rapid-shot", "rank": 1, "fits": false, "ranged": true},
	]
	world.powers = [{"spell": 20, "label": "Stun", "cost": 5, "range_mm": 10000, "hostile": true, "affordable": true}]
	world.quick = [
		{"base_item": 1, "power": 3, "count": 4, "item": 41, "hostile": false, "thrown": false, "name": "Pack A", "icon": ""},
		{"base_item": 2, "power": 4, "count": 2, "item": 42, "hostile": false, "thrown": false, "name": "A two line name", "icon": ""},
		{"base_item": 3, "power": 5, "count": 3, "item": 143, "hostile": true, "thrown": true, "name": "Bang", "icon": ""},
	]
	world.preview = {"ok": true, "hit_percent": 78, "damage_min": 6, "damage_max": 14, "attacks": 2, "critical_percent": 5, "terms": []}
	if view == "queue":
		leader["current"] = _action(7, "attack", 3)
		leader["orders"] = [_action(8, "attack", 3, "flurry"), _action(9, "cast", 4, "", 20)]
		leader["has_round"] = true
		leader["round_start"] = 90
		leader["round_end"] = 109
	var hud: CanvasLayer = HUD.new()
	holder.add_child(hud)
	hud.setup(world)
	hud.bar.path = "user://ui_gallery_bars.cfg"
	hud.update(0.5)
	hud.update(0.5)
	return holder


static func _member(entity: int, is_leader: bool, tag: String, hp: int) -> Dictionary:
	return {"entity": entity, "leader": is_leader, "player": entity == 0, "alive": hp > 0, "tag": tag, "hp": hp,
		"max_hp": 40, "fp": 12, "max_fp": 20, "in_combat": true, "current": {}, "has_round": false,
		"round_start": 0, "round_hit": 0, "round_visual_end": -1, "round_end": 0, "orders": [], "next_free_item": -1, "tick": 100}


static func _action(id: int, kind: String, target: int, mode := "", power := -1, item := -1) -> Dictionary:
	return {"action": id, "kind": kind, "target": target, "power": power, "mode": mode, "item": item}
