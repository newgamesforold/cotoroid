# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the gamepad's world and combat layer (scripts/gamepad.gd, combat_hud.gd chords and
# aim stepping; controller interface piece 2). The HUD smoke's stand-in world supplies synthetic data and
# records the commands; synthetic joypad events and `_process` drive the pad, and `key_sink` takes the
# keys the pad would press (forwarded to the HUD like module.gd does). Checks: trigger chords reach the
# right bar slot as queued orders, the chord overlay, bare triggers do nothing, D-pad down tap and hold,
# L3 click and hold, View, Start, R3, quick items, a screen or minigame context makes the pad inert,
# LB/RB step the party during a friendly-item aim and snap a throw, A confirms an aim. Prints GAMEPAD_OK.
extends Node

const HUD_SMOKE := preload("res://smoke/combat_hud.gd")
const HUD := preload("res://scripts/combat_hud.gd")
const GAMEPAD := preload("res://scripts/gamepad.gd")
const ACTIONS_PANEL := preload("res://scripts/actions_panel.gd")
const KEYMAP := preload("res://scripts/keymap.gd")
const SETTINGS := preload("res://scripts/settings.gd")

const TEMP_BARS := "user://gamepad_smoke_bars.cfg"

var _failures := 0
var _keys: Array = []
var _hud: CanvasLayer


class PadWorld extends HUD_SMOKE.StubWorld:
	var inputs: Array = []
	var forms := {}

	func leader_forms() -> Dictionary:
		return forms

	func forms_serial() -> int:
		return forms.size()

	func input_action(action: StringName, down: bool) -> bool:
		inputs.append([action, down])
		return true

	func set_tactical_pause(on: bool) -> void:
		paused = on


class CtlStub extends RefCounted:
	func look(v: Vector2, _flag: bool) -> Vector2:
		return v


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("gamepad FAIL: %s" % what)


func _member(entity: int, leader: bool, tag: String, hp: int) -> Dictionary:
	return {"entity": entity, "leader": leader, "player": entity == 0, "alive": hp > 0, "tag": tag, "hp": hp,
		"max_hp": 40, "fp": 12, "max_fp": 20, "in_combat": true, "current": {}, "has_round": false,
		"round_start": 0, "round_hit": 0, "round_visual_end": -1, "round_end": 0,
		"orders": [{"action": 8, "kind": "attack", "target": 3, "power": -1, "mode": "", "item": -1}, {"action": 9, "kind": "attack", "target": 3, "power": -1, "mode": "", "item": -1}],
		"next_free_item": -1, "tick": 100}


func _btn(pad: Node, button: int, pressed := true) -> void:
	var ev := InputEventJoypadButton.new()
	ev.button_index = button as JoyButton
	ev.pressed = pressed
	pad._unhandled_input(ev)


func _axis(pad: Node, axis: int, value: float) -> void:
	var ev := InputEventJoypadMotion.new()
	ev.axis = axis as JoyAxis
	ev.axis_value = value
	pad._unhandled_input(ev)


func _ready() -> void:
	KEYMAP.install()
	DirAccess.remove_absolute(ProjectSettings.globalize_path(TEMP_BARS))
	var world := PadWorld.new()
	add_child(world)
	world.rows = [_member(0, true, "", 30), _member(1, false, "ally_a", 25), _member(2, false, "ally_b", 40)]
	world.modes = [
		{"mode": "flurry", "rank": 1, "fits": true, "ranged": false, "feat": 11},
		{"mode": "rapid-shot", "rank": 1, "fits": false, "ranged": true, "feat": 30},
	]
	world.powers = [
		{"spell": 20, "label": "Stun", "cost": 5, "range_mm": 10000, "hostile": true, "affordable": true},
		{"spell": 11, "label": "Heal", "cost": 4, "range_mm": -1, "hostile": false, "affordable": true},
	]
	world.quick = [
		{"base_item": 3, "power": 5, "count": 3, "item": 143, "hostile": true, "thrown": true, "group": "grenades", "name": "Bang", "icon": ""},
	]
	var camera := Camera3D.new()
	add_child(camera)
	camera.position = Vector3(0, 2, 5)
	camera.current = true
	var holders := {}
	for pair in [[3, Vector3(0, 0, 0)], [4, Vector3(0, 0, -3)], [5, Vector3(0, 0, 40)]]:
		var node := Node3D.new()
		add_child(node)
		node.position = pair[1]
		holders[pair[0]] = node
	var actions: Node = ACTIONS_PANEL.new()
	add_child(actions)
	actions.setup(world)
	var hud: CanvasLayer = HUD.new()
	_hud = hud
	add_child(hud)
	hud.setup(world)
	hud.bar.path = TEMP_BARS
	hud.camera = camera
	hud.actions = actions
	hud.node_of = func(i: int) -> Node3D: return holders.get(i)
	hud.hovered_of = func() -> int: return -1
	hud.blocked_of = func() -> bool: return false
	actions.commands.notice = Callable(hud, "show_notice")
	hud.update(0.1)
	hud.selected = 3

	# The pad, with every hook the module gives, recorded.
	var seen := {"act": 0, "hub": 0, "recentre": 0, "turned": [], "talking": false, "cancel": false}
	var axes := {JOY_AXIS_LEFT_X: 0.0, JOY_AXIS_LEFT_Y: 0.0, JOY_AXIS_RIGHT_X: 0.0, JOY_AXIS_RIGHT_Y: 0.0}
	var pad: Node = GAMEPAD.new()
	pad.world = world
	pad.control = CtlStub.new()
	pad.hud = hud
	pad.actions = actions
	pad.act = func() -> void: seen["act"] += 1
	pad.turn = func(v: Vector2) -> void: seen["turned"].append(v)
	pad.may_move = func() -> bool: return true
	pad.in_dialogue = func() -> bool: return bool(seen["talking"])
	pad.cancel_wanted = func() -> bool: return bool(seen["cancel"])
	pad.open_hub = func() -> void: seen["hub"] += 1
	pad.recentre = func() -> void: seen["recentre"] += 1
	pad.axis_source = func(a: int) -> float: return float(axes.get(a, 0.0))
	pad.pad_connected = func() -> bool: return true
	# Keys the pad would press: recorded, and handed to the HUD as module.gd does.
	pad.key_sink = func(action: StringName) -> void:
		_keys.append(action)
		var ev := KEYMAP.key_event(action, true)
		if ev != null:
			hud.handle_key(ev)
	add_child(pad)
	pad._process(0.016)

	# ---- badges: keys for the keyboard, buttons for the pad ----
	var badge := func(b: Control) -> Variant:
		var cap := b.get_node_or_null("Key")
		if cap == null:
			return ""
		var chips: Array = [cap] + cap.get_children()
		return "+".join(chips.filter(func(c: Node) -> bool: return c.has_meta("pad_glyph")).map(func(c: Node) -> String: return c.get_meta("pad_glyph")))
	var device := get_node("/root/PadInput")
	device.force_pad(false)
	hud.update(0.1)
	_check(hud._slot_buttons.all(func(b: Control) -> bool: return b.has_node("Key") and badge.call(b) == ""), "with the keyboard each slot shows a key")
	_check(hud._bar_box.get_node("slot_edit").has_node("Key"), "and so does Edit")
	device.force_pad(true)
	hud.update(0.1)
	for kind in [&"weapon", &"force"]:
		var own: Array = hud.chord_slots(kind)
		for n in own.size():
			var want: String = ("RT+" if kind == &"weapon" else "LT+") + ["A", "B", "X", "Y"][n]
			var got: Variant = badge.call(hud._slot_buttons[int(own[n]["bar_index"])])
			_check(got == want, "%s slot %d shows %s: %s" % [kind, n, want, got])
	_check(not hud._bar_box.get_node("slot_edit").has_node("Key"), "no button opens the picker")
	var many := [{"kind": "attack"}, {"kind": "power"}, {"kind": "mode"}, {"kind": "mode"}, {"kind": "empty"}, {"kind": "mode"}, {"kind": "mode"}]
	_check(hud.chord_texts(many) == ["RT+A", "LT+A", "RT+B", "RT+X", "", "RT+Y", ""], "the first four of each sort: %s" % [hud.chord_texts(many)])
	var quick: Array = hud.bar.quick_items(world)
	for i in quick.size():
		var index := int(quick[i]["key_index"])
		if index < 4:
			var got: Variant = badge.call(hud._quick_buttons[i])
			_check(got == KEYMAP.PAD_GLYPHS.input_label(KEYMAP.pad_input({1: KEYMAP.QUICK_ITEM_1, 2: KEYMAP.QUICK_ITEM_2, 3: KEYMAP.QUICK_THROW}.get(index, &""))), "quick item %d: %s" % [i, got])
	device.force_pad(false)
	hud.update(0.1)

	# ---- chords ----
	var weapon: Array = hud.chord_slots(&"weapon")
	var force: Array = hud.chord_slots(&"force")
	_check(weapon.size() == 3 and weapon[0]["kind"] == "attack" and weapon[1]["mode"] == "flurry", "weapon chord slots: attack and the modes in bar order (%d)" % weapon.size())
	_check(force.size() == 2 and int(force[0]["spell"]) == 20, "force chord slots: the power slots in bar order (%d)" % force.size())
	_axis(pad, JOY_AXIS_TRIGGER_RIGHT, 0.9)
	hud.update(0.1)
	_check(hud.chord() == &"weapon", "RT held shows the weapon chord")
	var b0: Control = hud._slot_buttons[int(weapon[0]["bar_index"])]
	_check(b0.get_node_or_null("ChordCap") != null and not b0.get_node("Key").visible, "a chord slot wears its face-button glyph over its key cap")
	var other: Control = hud._slot_buttons[int(force[0]["bar_index"])]
	_check(other.modulate.a < 0.5 and other.get_node_or_null("ChordCap") == null, "the other slots dim")
	world.calls.clear()
	_btn(pad, JOY_BUTTON_A)
	_check(world.calls.back() == ["attack_queued", 3, "order"], "RT + A: weapon slot 1, queued: %s" % [world.calls.back() if not world.calls.is_empty() else null])
	_btn(pad, JOY_BUTTON_A, false)
	_btn(pad, JOY_BUTTON_B)
	_check(world.calls.back() == ["mode_attack_queued", "flurry", 3, "order"], "RT + B: weapon slot 2 (the feat): %s" % [world.calls.back()])
	var before := world.calls.size()
	_btn(pad, JOY_BUTTON_Y)
	_check(world.calls.size() == before, "RT + Y: no fourth weapon slot, nothing sent")
	_check(seen["act"] == 0 and not _keys.has(KEYMAP.NEXT_PARTY_MEMBER) and not _keys.has(KEYMAP.CLOSE_PANEL), "chord buttons do not act or pass as keys")
	_btn(pad, JOY_BUTTON_DPAD_RIGHT)
	_check(_keys.back() == KEYMAP.QUICK_SHIELD, "RT + D-pad right: quick shield")
	_axis(pad, JOY_AXIS_TRIGGER_RIGHT, 0.4)
	_check(pad._rt, "a trigger stays held above the release level (hysteresis)")
	_axis(pad, JOY_AXIS_TRIGGER_RIGHT, 0.1)
	hud.update(0.1)
	_check(hud.chord() == &"" and b0.get_node_or_null("ChordCap") == null and b0.get_node("Key").visible, "RT let go clears the overlay")
	_check(other.modulate.a > 0.9, "and undims the bar")

	_axis(pad, JOY_AXIS_TRIGGER_LEFT, 1.0)
	_check(hud.chord() == &"force", "LT held shows the Force chord")
	world.calls.clear()
	_btn(pad, JOY_BUTTON_A)
	_check(world.calls.back() == ["cast_power_queued", 20, 3, "order"], "LT + A: Force slot 1, queued: %s" % [world.calls.back() if not world.calls.is_empty() else null])
	_btn(pad, JOY_BUTTON_B)
	_check(world.calls.back() == ["cast_power_queued", 11, -1, "order"], "LT + B: Force slot 2, a help power on the leader")
	# LT + D-pad up: quick item 1 for a leader with no forms, the form picker for one who has some.
	var picked := [0]
	hud.open_form_picker = func() -> void: picked[0] += 1
	var chip: Button = hud.find_child("FormChip", true, false)
	_check(chip != null and not chip.visible, "no forms: the chip is hidden")
	_btn(pad, JOY_BUTTON_DPAD_UP)
	_check(_keys.back() == KEYMAP.QUICK_ITEM_1 and picked[0] == 0, "no forms: LT + D-pad up stays quick item 1")
	actions.disarm()
	hud.handle_key(KEYMAP.key_event(KEYMAP.OPEN_FORMS, true))
	_check(picked[0] == 0 and hud._notice_label.text.contains("no Force forms"), "no forms: the key says so")
	world.forms = {"actor": 0, "current": 258, "active": true, "known": [{"id": 258, "name": "Made-up form", "icon": "", "lightsaber": true, "usable": true}]}
	hud.update(0.1)
	_check(chip.visible and chip.text == "MF" and chip.tooltip_text.contains("Made-up form"), "the chip shows the current form: %s" % chip.text)
	_btn(pad, JOY_BUTTON_DPAD_UP)
	_check(_keys.back() == KEYMAP.OPEN_FORMS and picked[0] == 1, "LT + D-pad up opens the form picker")
	chip.pressed.emit()
	_check(picked[0] == 2, "and so does a click on the chip")
	world.forms = {}
	_axis(pad, JOY_AXIS_TRIGGER_LEFT, 0.0)

	# A bare trigger tap does nothing.
	_keys.clear()
	world.calls.clear()
	for axis in [JOY_AXIS_TRIGGER_LEFT, JOY_AXIS_TRIGGER_RIGHT]:
		_axis(pad, axis, 1.0)
		_axis(pad, axis, 0.0)
	_check(_keys.is_empty() and world.calls.is_empty(), "a bare trigger tap opens and presses nothing")

	# ---- the face buttons and the rest of the world layout ----
	_btn(pad, JOY_BUTTON_A)
	_check(seen["act"] == 1, "A acts on the soft target")
	_btn(pad, JOY_BUTTON_X)
	_check(_keys.back() == KEYMAP.ATTACK_TARGET, "X attacks the target")
	_btn(pad, JOY_BUTTON_Y)
	_check(_keys.back() == KEYMAP.NEXT_PARTY_MEMBER, "Y: next party member")
	_btn(pad, JOY_BUTTON_B)
	_check(_keys.back() == KEYMAP.CLEAR_LAST_ORDER, "B with nothing to close removes the last order")
	seen["cancel"] = true
	_btn(pad, JOY_BUTTON_B)
	_check(_keys.back() == KEYMAP.CLOSE_PANEL, "B with a panel or aim open closes it")
	seen["cancel"] = false
	_btn(pad, JOY_BUTTON_BACK)
	_check(_keys.back() == KEYMAP.TACTICAL_PAUSE, "View: tactical pause")
	_btn(pad, JOY_BUTTON_START)
	_check(seen["hub"] == 1, "Start opens the hub")
	_btn(pad, JOY_BUTTON_RIGHT_STICK)
	_check(seen["recentre"] == 1, "R3 recentres the camera")
	for pair in [[JOY_BUTTON_DPAD_UP, KEYMAP.QUICK_ITEM_1], [JOY_BUTTON_DPAD_RIGHT, KEYMAP.QUICK_ITEM_2], [JOY_BUTTON_DPAD_LEFT, KEYMAP.QUICK_THROW],
			[JOY_BUTTON_LEFT_SHOULDER, KEYMAP.PREV_TARGET], [JOY_BUTTON_RIGHT_SHOULDER, KEYMAP.NEXT_TARGET]]:
		_btn(pad, pair[0])
		_check(_keys.back() == pair[1], "button %d presses %s" % [pair[0], pair[1]])
		actions.disarm()

	# ---- D-pad down: tap removes the last order, hold clears them all ----
	world.calls.clear()
	_btn(pad, JOY_BUTTON_DPAD_DOWN)
	pad._process(0.1)
	_btn(pad, JOY_BUTTON_DPAD_DOWN, false)
	_check(_keys.back() == KEYMAP.CLEAR_LAST_ORDER and world.calls.back() == ["clear_orders", -1, 9], "D-pad down tap removes the last order: %s" % [world.calls.back() if not world.calls.is_empty() else null])
	_keys.clear()
	_btn(pad, JOY_BUTTON_DPAD_DOWN)
	pad._process(0.3)
	_check(_keys.is_empty(), "held under 0.4 s sends nothing yet")
	pad._process(0.15)
	_check(_keys.back() == KEYMAP.CLEAR_ALL_ORDERS and world.calls.back() == ["clear_orders", -1, -1], "D-pad down held 0.4 s clears every order: %s" % [world.calls.back()])
	_btn(pad, JOY_BUTTON_DPAD_DOWN, false)
	_check(_keys.size() == 1, "and the release after a hold removes nothing more")

	# ---- L3: click toggles walking, hold shows the reasons ----
	_btn(pad, JOY_BUTTON_LEFT_STICK)
	pad._process(0.1)
	_check(not Input.is_action_pressed(KEYMAP.SHOW_HIT_TERMS), "L3 under 0.25 s is not a hold yet")
	_btn(pad, JOY_BUTTON_LEFT_STICK, false)
	_check(pad._walk_latched, "an L3 click latches walking")
	_btn(pad, JOY_BUTTON_LEFT_STICK)
	pad._process(0.3)
	_check(Input.is_action_pressed(KEYMAP.SHOW_HIT_TERMS), "L3 held shows the hit-chance reasons")
	_btn(pad, JOY_BUTTON_LEFT_STICK, false)
	_check(not Input.is_action_pressed(KEYMAP.SHOW_HIT_TERMS) and pad._walk_latched, "letting go ends it and leaves the walk latch alone")
	_btn(pad, JOY_BUTTON_LEFT_STICK)
	_btn(pad, JOY_BUTTON_LEFT_STICK, false)
	_check(not pad._walk_latched, "a second click unlatches")

	# ---- sticks ----
	axes[JOY_AXIS_LEFT_Y] = -1.0
	pad._process(0.016)
	_check(world.inputs.has([KEYMAP.MOVE_FORWARD, true]), "the left stick holds forward")
	axes[JOY_AXIS_RIGHT_X] = 1.0
	pad._process(0.016)
	_check(not seen["turned"].is_empty(), "the right stick turns the camera")
	axes[JOY_AXIS_RIGHT_X] = 0.0

	# ---- other contexts: the pad is inert and the sticks do not move the leader ----
	var pad_input := get_node("/root/PadInput")
	pad_input.push_context(pad_input.SCREEN, self)
	pad._process(0.016)
	_check(world.inputs.back() == [KEYMAP.WALK, false] or world.inputs.has([KEYMAP.MOVE_FORWARD, false]), "a screen lets go of the held movement")
	_keys.clear()
	var acts: int = seen["acted"] if seen.has("acted") else seen["act"]
	world.calls.clear()
	for button in [JOY_BUTTON_A, JOY_BUTTON_B, JOY_BUTTON_X, JOY_BUTTON_Y, JOY_BUTTON_START, JOY_BUTTON_BACK, JOY_BUTTON_DPAD_UP, JOY_BUTTON_LEFT_SHOULDER, JOY_BUTTON_RIGHT_STICK]:
		_btn(pad, button)
	_check(_keys.is_empty() and seen["act"] == acts and seen["hub"] == 1 and seen["recentre"] == 1 and world.calls.is_empty(), "in a screen the pad presses nothing")
	pad._process(0.016)
	_check(world.inputs.back()[1] == false, "and the stick moves no one")
	pad_input.pop_context(self)
	pad_input.push_context(pad_input.MINIGAME, self)
	_btn(pad, JOY_BUTTON_A)
	_btn(pad, JOY_BUTTON_X)
	_btn(pad, JOY_BUTTON_B)
	_check(_keys.is_empty() and seen["act"] == acts, "in a minigame the pad presses no attack, and B does not pause")
	_btn(pad, JOY_BUTTON_START)
	_check(_keys == [KEYMAP.CLOSE_PANEL] and seen["hub"] == 1, "in a minigame Start pauses: %s" % [_keys])
	_keys.clear()
	pad_input.pop_context(self)
	axes[JOY_AXIS_LEFT_Y] = 0.0
	pad._process(0.016)

	# ---- a conversation ----
	seen["talking"] = true
	_btn(pad, JOY_BUTTON_A)
	_check(_keys.back() == KEYMAP.DIALOGUE_CONTINUE, "in a conversation A continues")
	_btn(pad, JOY_BUTTON_B)
	_check(_keys.back() == KEYMAP.SKIP_CUTSCENE, "B skips")
	_btn(pad, JOY_BUTTON_START)
	_check(_keys.back() == KEYMAP.SKIP_CUTSCENE and seen["hub"] == 1, "Start skips, and opens no hub")
	seen["talking"] = false

	# ---- aims ----
	world.calls.clear()
	actions.arm("power", 20, "Stun", "", "order")
	_btn(pad, JOY_BUTTON_A)
	_check(world.calls.back() == ["cast_power_queued", 20, 3, "order"] and not actions.armed(), "A confirms an aimed power: %s" % [world.calls.back() if not world.calls.is_empty() else null])
	var acted: int = seen["act"]
	actions.arm_friend_item(41, "Pack A")
	_check(actions.armed_use()["kind"] == "friend_item", "a friendly item is armed")
	_btn(pad, JOY_BUTTON_RIGHT_SHOULDER)
	_check(world.calls.back()[0] == "use_item_queued" or world.calls.back()[0] == "use_item", "RB during a friendly-item aim gives the item to a member: %s" % [world.calls.back()])
	_check(int(world.calls.back()[2]) == 1 and not actions.armed(), "the next member, ally_a: %s" % [world.calls.back()])
	actions.arm_friend_item(41, "Pack A")
	_btn(pad, JOY_BUTTON_LEFT_SHOULDER)
	_check(int(world.calls.back()[2]) == 2, "LB gives it to the previous one, wrapping to ally_b: %s" % [world.calls.back()])
	_check(not _keys.has(KEYMAP.PREV_TARGET) or _keys.back() != KEYMAP.PREV_TARGET, "and presses no target key")
	_check(seen["act"] == acted, "A did not act")
	# A thrown item: a bumper snaps the throw to an enemy, A throws it there.
	hud.selected = -1
	actions.arm("item", 143, "Bang", "", "order")
	_btn(pad, JOY_BUTTON_RIGHT_SHOULDER)
	_check(hud.selected >= 0 and hud._snap_point != null, "RB during a thrown-item aim snaps to an enemy in view (%d)" % hud.selected)
	var place: Vector3 = holders[hud.selected].global_position
	_btn(pad, JOY_BUTTON_A)
	var last: Array = world.calls.back()
	_check(last[0] == "use_item_at_queued" and last[2] == place, "A throws it at the enemy's feet: %s" % [last])

	pad.queue_free()
	hud.queue_free()
	DirAccess.remove_absolute(ProjectSettings.globalize_path(TEMP_BARS))
	if _failures == 0:
		print("GAMEPAD_OK")
	get_tree().quit(0 if _failures == 0 else 1)
