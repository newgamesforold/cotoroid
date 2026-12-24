# SPDX-License-Identifier: GPL-3.0-or-later
#
# Windowed check of the inventory screen's 3D model on REAL content (needs the cache and a save:
# `--profile=k1-patched --load=inv-shot`; nothing is committed). Prints one `inventory_preview: k=v` line per
# observation and quits 0 when every check holds, 1 otherwise. Steps: the preview of body armour
# equals the body the core gives after equipping it (dict and the model's meshes and textures),
# it reverts on a non-armour selection, a head item is previewed on the head (when the pack has
# one), the equipment page shows worn gear with icons and names, the card shows the core's figures,
# a Quick Access tile uses the item with one click (no card), drag turns the model and the wheel zooms it, and unequip restores the model.
#   --shots=<prefix> saves <prefix>-<step>.png of each step.
extends Node

const LOGIC := preload("res://scripts/inventory_logic.gd")

var _main: Node3D
var _inv: CanvasLayer
var _world: CotoroidWorld
var _shots := ""
var _failed := 0


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--shots="):
			_shots = arg.substr(8)
	_main = load("res://scenes/module.tscn").instantiate()
	add_child(_main)
	_run.call_deferred()


func _say(k: String, v: Variant) -> void:
	print("inventory_preview: %s=%s" % [k, v])


func _check(check_name: String, ok: bool) -> void:
	_say(check_name, "pass" if ok else "FAIL")
	if not ok:
		_failed += 1


func _settle(frames := 8) -> void:
	for _i in frames:
		await get_tree().physics_frame
	await RenderingServer.frame_post_draw


func _shoot(step: String) -> void:
	await _settle(4)
	if _shots != "":
		get_viewport().get_texture().get_image().save_png("%s-%s.png" % [_shots, step])


# The shown model's identity: every mesh with the hash of its diffuse texture.
func _signature() -> String:
	var mv = _inv._model
	var root: Node3D = mv._model
	if root == null:
		return "none"
	var parts: Array[String] = []
	for found in root.find_children("*", "MeshInstance3D", true, false):
		var mi := found as MeshInstance3D
		if mi.mesh == null:
			continue
		for s in mi.mesh.get_surface_count():
			var mat := mi.get_active_material(s)
			var tex: Texture2D = null
			if mat is StandardMaterial3D:
				tex = (mat as StandardMaterial3D).albedo_texture
			elif mat is ShaderMaterial:
				tex = (mat as ShaderMaterial).get_shader_parameter("albedo_tex")
			var h := 0
			if tex != null and tex.get_image() != null:
				h = hash(tex.get_image().get_data())
			parts.append("%s/%d:%d:%d" % [String(mi.mesh.resource_name), s, mi.mesh.surface_get_array_len(s), h])
	parts.sort()
	return str(parts.hash())


func _meshes() -> int:
	var root: Node3D = _inv._model._model
	return 0 if root == null else root.find_children("*", "MeshInstance3D", true, false).size()


func _first(mask_bit: int) -> int:
	for it in _world.party_pack():
		if (int(it.get("equip_slots", 0)) & (1 << mask_bit)) != 0:
			return int(it["item"])
	return -1


func _run() -> void:
	await _settle(30)
	if not _main.get("loaded"):
		printerr("module did not load")
		get_tree().quit(3)
		return
	_world = _main.get_node("World")
	_inv = _main.get("_inventory")
	# A load (F9, the pause menu) rebuilds the panels: the new screen must still get its model
	# (the model was missing after a load into a module).
	await _main._after_restore()
	await _settle(4)
	_inv = _main.get("_inventory")
	_inv.open_inventory()
	await _settle()
	var member: int = _inv._member
	var entity := int(_inv._member_row().get("entity", -1))
	_say("member_entity", entity)
	await _shoot("1-equipment")

	# --- body armour preview ---
	_inv.show_pack()
	await _settle()
	var armour := _first(1)
	var weapon := _first(4)
	var head_item := _first(0)
	var neutral := -1
	for it in _world.party_pack():
		if (int(it.get("equip_slots", 0)) & ((1 << 0) | (1 << 1) | (1 << 4) | (1 << 5))) == 0:
			neutral = int(it["item"])
			break
	_say("neutral_item", neutral)
	_say("pack_armour_item", armour)
	_say("pack_head_item", head_item)
	_inv.select_item(neutral)
	await _settle()
	var bare := _signature()
	_check("model_shown", _meshes() > 0)
	_check("model_host_set", _inv.model_host != null)
	var bare_model := String(_world.entity_body_model(entity))
	var bare_tex := String(_world.entity_body_texture(entity))
	_say("worn_body_before", "%s / %s" % [bare_model, bare_tex])
	_check("armour_in_pack", armour >= 0)
	var preview: Dictionary = _world.member_body_preview(member, armour)
	_say("preview_dict", "ok=%s model=%s texture=%s" % [preview["ok"], preview["model"], preview["texture"]])
	_inv.select_item(armour)
	await _settle()
	var shown := _signature()
	_say("state_preview", _inv.state()["preview"])
	_check("preview_requested", int(_inv.state()["preview"]["item"]) == armour)
	_check("preview_changes_model", shown != bare and _meshes() > 0)
	await _shoot("2-armour-preview")
	# A weapon is previewed in the hand, the member keeps everything else.
	_inv.select_item(weapon)
	await _settle()
	_say("weapon_preview_state", _inv.state()["preview"])
	_check("weapon_preview_changes_model", _signature() != bare)
	await _shoot("2b-weapon-preview")
	_inv.select_item(neutral)
	await _settle()
	# Revert on a non-armour selection.
	_inv.select_item(neutral)
	await _settle()
	_check("reverts_on_weapon", _signature() == bare)
	await _shoot("3-weapon-selected")
	# Member switching keeps the preview alive.
	_inv.select_item(armour)
	await _settle()
	_inv.cycle_member(1)
	await _settle()
	_inv.cycle_member(-1)
	await _settle()
	_inv.select_item(armour)
	await _settle()
	_check("preview_survives_member_switch", _signature() == shown)

	# --- equip it: the world's body equals the preview ---
	_check("equip_sent", _inv.equip_selected())
	await _settle(20)
	var after_model := String(_world.entity_body_model(entity))
	var after_tex := String(_world.entity_body_texture(entity))
	_say("worn_body_after", "%s / %s" % [after_model, after_tex])
	_check("dict_equals_equipped", after_model == String(preview["model"]) and after_tex == String(preview["texture"]))
	_check("armour_worn", not _inv._find_worn(armour).is_empty())
	_inv.select_item(neutral)
	await _settle()
	_check("model_equals_preview", _signature() == shown)
	await _shoot("4-armour-equipped")
	# Equipment page with the armour worn.
	_inv.show_equipment()
	await _settle()
	_check("equipped_model_on_equipment_page", _signature() == shown)
	await _shoot("5-equipment-page")
	# Unequip from the card: the item returns, the model returns.
	_inv.show_pack()
	await _settle()
	_inv.select_item(armour)
	await _settle()
	_check("unequip_sent", _inv.unequip_selected())
	await _settle(20)
	_check("armour_back_in_pack", not _inv._find_pack_item(armour).is_empty() and _inv._find_worn(armour).is_empty())
	_inv.select_item(neutral)
	await _settle()
	_check("unequip_restores_model", _signature() == bare)
	await _shoot("6-unequipped")

	# --- head gear ---
	if head_item >= 0:
		var hp := String(_world.member_head_gear_preview(member, head_item))
		_say("head_preview_model", hp)
		_inv.select_item(head_item)
		await _settle()
		_check("head_preview_changes_model", _signature() != bare)
		await _shoot("7-helmet-preview")
		_inv.select_item(neutral)
		await _settle()
		_check("head_preview_reverts", _signature() == bare)
		_inv.select_item(head_item)
		await _settle()
		var head_shown := _signature()
		_check("head_equip_sent", _inv.equip_selected())
		await _settle(20)
		_say("worn_head_gear", _world.entity_head_gear_model(entity))
		_check("head_model_equals_preview", _signature() == head_shown and _world.entity_head_gear_model(entity) == hp)
		await _shoot("8-helmet-equipped")
		_inv.unequip_selected()
		await _settle(20)
		_check("head_unequip_restores_model", _signature() == bare)
	else:
		_say("head_item", "none in the pack: head preview not exercised on real content")
		# The item to model answer is the core's (tested synthetically); here the real attach path:
		# the same builder call the panel makes for a previewed head item, with a mask of the cache.
		var host: Node = _main
		var mask_model := "i_mask_001"
		_inv._model.set_subject("probe-mask", func() -> Node3D: return host.build_preview_body(entity, "", "", mask_model, {}))
		await _settle()
		_check("probe_mask_changes_model", _signature() != bare)
		await _shoot("7-helmet-probe")
		_inv.select_item(neutral)
		await _settle()
		_inv._update_model()
		_check("probe_mask_reverts", _signature() == bare)

	# --- weapon tiles on the equipment page ---
	_inv.select_item(weapon)
	await _settle()
	_check("weapon_equip_sent", _inv.equip_selected())
	await _settle(20)
	var held_sig := _signature()
	_inv.show_equipment()
	await _settle()
	var tile = _inv._slot_buttons[4]
	_say("right_weapon_tile", "filled=%s main=%s sub=%s icon=%s" % [tile.filled, tile.main, tile.sub, tile.icon_tex != null])
	_check("weapon_tile_filled_with_icon", tile.filled and tile.main != "" and tile.icon_tex != null)
	await _shoot("9-weapon-worn")
	for slot in LOGIC.WORN_SLOTS:
		var t = _inv._slot_buttons[slot]
		if t.filled:
			_say("tile_%d" % slot, "main=%s icon=%s" % [t.main, t.icon_tex != null])
			_check("tile_%d_icon" % slot, t.icon_tex != null)

	# The other weapon of the pack (the blaster pistol): swap, and the model holds it.
	var other := -1
	for it in _world.party_pack():
		if (int(it.get("equip_slots", 0)) & (1 << 4)) != 0 and int(it["item"]) != weapon:
			other = int(it["item"])
	_say("second_weapon", other)
	if other >= 0:
		_inv.show_pack()
		await _settle()
		_inv.select_item(weapon)
		_inv.unequip_selected()
		await _settle(20)
		_inv.select_item(other)
		_check("second_weapon_equip_sent", _inv.equip_selected())
		await _settle(20)
		_inv.show_equipment()
		await _settle()
		var t2 = _inv._slot_buttons[4]
		_say("right_weapon_tile_2", "main=%s icon=%s" % [t2.main, t2.icon_tex != null])
		_check("second_weapon_tile", t2.filled and t2.icon_tex != null)
		_check("second_weapon_in_hand", _signature() != held_sig)
		await _shoot("9b-blaster-worn")
	# --- item figures and the comparison with the worn item ---
	_inv.show_pack()
	await _settle()
	if weapon >= 0:
		_inv.select_item(weapon)
		await _settle()
		var text: String = _inv._card_stats.text
		_say("weapon_figures", text.replace("\n", " | "))
		_check("figures_shown", _inv._card_stats.visible and text.contains("Damage"))
		await _shoot("9c-figures")
	# --- quick access: a click uses the item ---
	var used: Array = []
	_inv.use_item.connect(func(i): used.append(i))
	var quick: Array = _inv._quick_tiles
	_say("quick_tiles", quick.size())
	if not quick.is_empty():
		quick[0].pressed.emit()
		await _settle()
		_say("quick_used", used)
		_check("quick_uses_item", used.size() == 1 and not _inv._inventory_open)
		_inv.open_inventory()
		await _settle()
		_inv.show_equipment()
		await _settle()
		await _shoot("10-quick-access")

	# --- drag to turn, wheel to zoom ---
	var mv = _inv._model
	var yaw0: float = mv._yaw
	var zoom0: float = mv._zoom
	var motion := InputEventMouseMotion.new()
	motion.relative = Vector2(60, 0)
	motion.button_mask = MOUSE_BUTTON_MASK_LEFT
	mv.gui_input.emit(motion)
	_check("drag_turns_model", not is_equal_approx(mv._yaw, yaw0))
	var wheel := InputEventMouseButton.new()
	wheel.button_index = MOUSE_BUTTON_WHEEL_UP
	wheel.pressed = true
	mv.gui_input.emit(wheel)
	_check("wheel_zooms_model", mv._zoom > zoom0)
	_say("yaw_zoom", "%.3f -> %.3f, %.3f -> %.3f" % [yaw0, mv._yaw, zoom0, mv._zoom])
	await _shoot("11-turned-zoomed")
	_say("failed", _failed)
	get_tree().quit(1 if _failed > 0 else 0)
