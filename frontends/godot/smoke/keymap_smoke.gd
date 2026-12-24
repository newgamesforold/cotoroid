# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of scripts/keymap.gd, the one key map: every action is
# installed, no two non-conversation actions share a key, the Modern defaults are the
# documented ones, modifiers match as designed (Ctrl+1 is not 1; Shift+W still moves),
# a rebind and a reset work, and the labels are the ones the screens show. No module,
# no content, no game files.
# One `keymap_smoke: name=value` line per observation; the test reads them.
#   godot --headless --path frontends/godot res://smoke/keymap_smoke.tscn
extends Node

const KEYMAP := preload("res://scripts/keymap.gd")


func _say(name: String, value: Variant) -> void:
	print("keymap_smoke: %s=%s" % [name, value])


func _ev(code: Key, pressed := true, ctrl := false, shift := false, echo := false) -> InputEventKey:
	var ev := InputEventKey.new()
	ev.keycode = code
	ev.pressed = pressed
	ev.ctrl_pressed = ctrl
	ev.shift_pressed = shift
	ev.echo = echo
	return ev


func _ready() -> void:
	KEYMAP.ensure()
	var rows: Array = KEYMAP.table()
	var missing := []
	var seen := {}
	var clashes := []
	var reserved := []
	for row in rows:
		if not InputMap.has_action(row[0]):
			missing.append(row[0])
		if String(row[4]).contains("reserved"):
			reserved.append(String(row[0]))
		# Conversation and minigame keys are contexts of their own.
		if row[1] == "conversation" or row[1] == "minigame":
			continue
		for b in row[3]:
			var id := "%d:%s:%s:%s" % [b["key"], b.get("ctrl", false), b.get("shift", false), b.get("alt", false)]
			if seen.has(id):
				clashes.append("%s=%s" % [row[0], seen[id]])
			seen[id] = row[0]
	_say("actions", rows.size())
	_say("missing", missing)
	_say("clashes", clashes)
	_say("reserved", ",".join(reserved.filter(func(n): return not n.begins_with("action_bar"))))
	_say("action_bar_slots", reserved.filter(func(n): return n.begins_with("action_bar")).size())

	# The Modern defaults, as the README's table says.
	var labels := []
	for a in [KEYMAP.MOVE_FORWARD, KEYMAP.MOVE_BACK, KEYMAP.STRAFE_LEFT, KEYMAP.STRAFE_RIGHT,
			KEYMAP.CAMERA_ROTATE_LEFT, KEYMAP.CAMERA_ROTATE_RIGHT, KEYMAP.WALK, KEYMAP.TACTICAL_PAUSE,
			KEYMAP.NEXT_PARTY_MEMBER, KEYMAP.CLOSE_PANEL, KEYMAP.LOOT_TAKE_ALL, KEYMAP.OPEN_INVENTORY, KEYMAP.OPEN_CHARACTER,
			KEYMAP.OPEN_JOURNAL, KEYMAP.OPEN_ABILITIES, KEYMAP.OPEN_LOG, KEYMAP.OPEN_MAP, KEYMAP.OPEN_PARTY, KEYMAP.OPEN_FORMS,
			KEYMAP.QUICK_SAVE, KEYMAP.QUICK_LOAD, KEYMAP.DEBUG_WALKMESH, KEYMAP.DEBUG_EMITTER_SPRITES,
			KEYMAP.DEBUG_TEXT, KEYMAP.DEBUG_SURFACES]:
		labels.append("%s=%s" % [a, KEYMAP.label(a)])
	_say("labels", " ".join(labels))

	# Modifiers: the digits are reserved, Ctrl+digit is the debug toggle.
	_say("ctrl_digit", "debug=%s bar=%s" % [KEYMAP.pressed(_ev(KEY_1, true, true), KEYMAP.DEBUG_WALKMESH),
		KEYMAP.pressed(_ev(KEY_1, true, true), &"action_bar_1")])
	_say("plain_digit", "debug=%s bar=%s reply=%d" % [KEYMAP.pressed(_ev(KEY_1), KEYMAP.DEBUG_WALKMESH),
		KEYMAP.pressed(_ev(KEY_1), &"action_bar_1"), KEYMAP.reply_number(_ev(KEY_1))])
	_say("ctrl_journal", KEYMAP.pressed(_ev(KEY_J, true, true), KEYMAP.OPEN_JOURNAL))
	# Movement is loose: Shift is held while walking, W still moves.
	_say("shift_w", "%s" % [KEYMAP.movement_action(_ev(KEY_W, true, false, true))])
	_say("shift_key", "%s" % [KEYMAP.movement_action(_ev(KEY_SHIFT, true, false, true))])
	_say("movement", "q=%s e=%s a=%s d=%s s=%s b=%s" % [KEYMAP.movement_action(_ev(KEY_Q)),
		KEYMAP.movement_action(_ev(KEY_E)), KEYMAP.movement_action(_ev(KEY_A)),
		KEYMAP.movement_action(_ev(KEY_D)), KEYMAP.movement_action(_ev(KEY_S)), KEYMAP.movement_action(_ev(KEY_B))])
	# Old keys are free now: Z, C(movement), H, B and F4 do nothing as movement or toggles.
	_say("old_keys_free", "z=%s h=%s f4=%s" % [KEYMAP.movement_action(_ev(KEY_Z)) == &"",
		KEYMAP.pressed(_ev(KEY_H), KEYMAP.OPEN_ABILITIES), KEYMAP.pressed(_ev(KEY_F4), KEYMAP.QUICK_SAVE)])
	# A press only, no repeat.
	_say("echo_release", "%s %s" % [KEYMAP.pressed(_ev(KEY_J, true, false, false, true), KEYMAP.OPEN_JOURNAL),
		KEYMAP.pressed(_ev(KEY_J, false), KEYMAP.OPEN_JOURNAL)])
	_say("release_matches", KEYMAP.matches(_ev(KEY_J, false), KEYMAP.OPEN_JOURNAL))
	# Conversation keys: the keypad answers too; Enter, keypad Enter and Space continue.
	_say("replies", "kp3=%d d9=%d d0=%d" % [KEYMAP.reply_number(_ev(KEY_KP_3)), KEYMAP.reply_number(_ev(KEY_9)),
		KEYMAP.reply_number(_ev(KEY_0))])
	_say("continue", "%s %s %s" % [KEYMAP.matches(_ev(KEY_ENTER), KEYMAP.DIALOGUE_CONTINUE),
		KEYMAP.matches(_ev(KEY_KP_ENTER), KEYMAP.DIALOGUE_CONTINUE), KEYMAP.matches(_ev(KEY_SPACE), KEYMAP.DIALOGUE_CONTINUE)])

	# A rebind moves one action; a reset puts the defaults back.
	KEYMAP.rebind(KEYMAP.OPEN_JOURNAL, [{"key": KEY_O}])
	_say("rebound", "o=%s j=%s label=%s" % [KEYMAP.pressed(_ev(KEY_O), KEYMAP.OPEN_JOURNAL),
		KEYMAP.pressed(_ev(KEY_J), KEYMAP.OPEN_JOURNAL), KEYMAP.label(KEYMAP.OPEN_JOURNAL)])
	KEYMAP.reset()
	_say("reset", "j=%s label=%s" % [KEYMAP.pressed(_ev(KEY_J), KEYMAP.OPEN_JOURNAL), KEYMAP.label(KEYMAP.OPEN_JOURNAL)])
	# A preset is a table of the same shape: install it, the screens follow.
	KEYMAP.install([[KEYMAP.OPEN_JOURNAL, "screens", "Journal", [{"key": KEY_L}], ""]])
	_say("preset", "l=%s j=%s" % [KEYMAP.pressed(_ev(KEY_L), KEYMAP.OPEN_JOURNAL), KEYMAP.pressed(_ev(KEY_J), KEYMAP.OPEN_JOURNAL)])
	KEYMAP.reset()
	_say("reset_again", KEYMAP.table().size() == rows.size())
	# A key placeholder in the games' own texts shows the key bound now; an unknown one stays.
	var keyed := "(<ActionUp>, <ActionDown>, <actionleft>, <ActionRight>; <MGActionLeft>, <MGActionRight>) a < b <Other>"
	_say("text_keys", KEYMAP.fill_keys(keyed))
	# The button that picks a reply: its number key, or the key that goes on.
	_say("pick", "; ".join([KEYMAP.fill_pick("go on: <abutton>"), KEYMAP.fill_pick("pick: <abutton> <AButton>", 2),
		KEYMAP.fill_pick("past the ninth: <abutton>", 10), KEYMAP.fill_pick("none: <other>", 1)]))
	KEYMAP.use_preset("classic")
	_say("text_keys_classic", KEYMAP.fill_keys(keyed))
	KEYMAP.reset()
	KEYMAP.rebind(KEYMAP.MOVE_FORWARD, [{"key": KEY_UP}])
	_say("text_keys_rebound", KEYMAP.fill_keys("<ActionUp>"))
	KEYMAP.reset()
	# Stealth: Z in Modern; the original's G in Classic, where the quick grenade moves to Q.
	var classic: Array = KEYMAP.preset("classic")
	var classic_keys := {}
	for row in classic:
		classic_keys[row[0]] = OS.get_keycode_string(int(row[3][0]["key"])) if not (row[3] as Array).is_empty() else ""
	_say("stealth", "modern=%s classic=%s classic_throw=%s" % [KEYMAP.label(KEYMAP.TOGGLE_STEALTH), classic_keys[KEYMAP.TOGGLE_STEALTH], classic_keys[KEYMAP.QUICK_THROW]])
	var classic_seen := {}
	var classic_clashes := []
	for row in classic:
		if row[1] == "conversation" or row[1] == "minigame":
			continue
		for b in row[3]:
			var id := "%d:%s:%s:%s" % [b["key"], b.get("ctrl", false), b.get("shift", false), b.get("alt", false)]
			if classic_seen.has(id):
				classic_clashes.append("%s=%s" % [row[0], classic_seen[id]])
			classic_seen[id] = row[0]
	_say("classic_clashes", classic_clashes)

	# After a paused stretch (an area change) each movement action is reported as it really is:
	# W still down stays pressed, everything let go is released.
	var seen_actions := Recorder.new()
	Input.action_press(KEYMAP.MOVE_FORWARD)
	KEYMAP.resync_movement(seen_actions)
	Input.action_release(KEYMAP.MOVE_FORWARD)
	_say("resync_held", seen_actions.text())
	seen_actions = Recorder.new()
	KEYMAP.resync_movement(seen_actions)
	_say("resync_released", seen_actions.text())

	# The pad table: every rebindable action has a single-button default, none shares a button, and
	# every one is a world action of the key table (so it has a label).
	var pad_bad := []
	var by_button := {}
	for action in KEYMAP.PAD_REBINDABLE:
		var input: Dictionary = KEYMAP.pad_default(action)
		if not input.has("button") or not KEYMAP.PAD_CAPTURABLE.has(int(input["button"])):
			pad_bad.append("%s has no capturable default" % action)
			continue
		if by_button.has(input["button"]):
			pad_bad.append("%s shares a button with %s" % [action, by_button[input["button"]]])
		by_button[input["button"]] = action
		if KEYMAP.row_of(action).is_empty():
			pad_bad.append("%s has no key row" % action)
	_say("pad_table", pad_bad)
	PadInput.force_pad(true)
	_say("pick_pad", "; ".join([KEYMAP.fill_pick("go on: <abutton>"), KEYMAP.fill_pick("pick: <abutton>", 2)]))
	_say("text_keys_pad", KEYMAP.fill_keys("(<ActionUp>, <MGActionLeft>)"))
	_say("pad_hint", "attack=%s chord=%s nav=%s" % [KEYMAP.hint(KEYMAP.ATTACK_TARGET), KEYMAP.hint(&"action_bar_1"), KEYMAP.nav_hint(&"ui_accept")])
	var hint_ok: bool = KEYMAP.hint(KEYMAP.ATTACK_TARGET) == "X" and KEYMAP.hint(&"action_bar_1") == "RT+A"
	PadInput.force_pad(false)
	get_tree().quit(1 if not pad_bad.is_empty() or not hint_ok else 0)


# Stands in for the world: records `input_action` calls.
class Recorder:
	var calls := []

	func input_action(action: StringName, pressed: bool) -> bool:
		calls.append("%s=%s" % [action, pressed])
		return true

	func text() -> String:
		return " ".join(calls)
