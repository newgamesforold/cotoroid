# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the Controls page and the key presets. Three modes
# (--mode=...), one `controls_smoke: name=value` line per observation:
#
#   logic     no module, no content: the rules of keymap.gd (clashes, swap, clear, reserved
#             keys, modifiers, the Classic and Modern tables), the settings file round
#             trip (only the changes and the preset name are written) and what a broken
#             file does (entries dropped, preset keys kept).
#   play      scenes/module.tscn on the synthetic module, user args as the other module
#             smokes (--content=<dir> --cache=<dir> --module=<m> --hold-clock=1) plus
#             --settings=<file>: the pause menu, Settings, Controls; rebinds an action by
#             clicking it and pressing a key, meets a clash, swaps, clears the other,
#             cancels with Esc, and then plays with the new keys (a rebound movement key
#             moves, the old one does not; a rebound screen key opens its screen). The
#             file is left for the next mode.
#   restart   the same module started again on the file `play` wrote: the bindings are
#             in force before anything is pressed; then Classic, Reset to defaults, and
#             the file is deleted.
extends Node

const KEYMAP := preload("res://scripts/keymap.gd")
const SETTINGS := preload("res://scripts/settings.gd")
const CONTROLS_PAGE := preload("res://scripts/controls_page.gd")

var _main: Node3D
var _world: CotoroidWorld
var _mode := "logic"


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--mode="):
			_mode = arg.get_slice("=", 1)
	if _mode == "logic":
		SETTINGS.parse_args(OS.get_cmdline_user_args())
		_logic.call_deferred()
		return
	_main = load("res://scenes/module.tscn").instantiate()
	add_child(_main)
	_play.call_deferred()


func _say(name: String, value: Variant) -> void:
	print("controls_smoke: %s=%s" % [name, value])


func _frames(n: int) -> void:
	for i in n:
		await get_tree().physics_frame


func _ev(code: Key, pressed := true, ctrl := false, shift := false) -> InputEventKey:
	var ev := InputEventKey.new()
	ev.keycode = code
	ev.pressed = pressed
	ev.ctrl_pressed = ctrl
	ev.shift_pressed = shift
	return ev


# A key tap through the real input path (the pause menu's capture and Esc handling).
func _tap(code: Key, ctrl := false) -> void:
	Input.parse_input_event(_ev(code, true, ctrl))
	await _frames(2)
	Input.parse_input_event(_ev(code, false, ctrl))
	await _frames(2)


# A key straight into the module's input handler (the path module_input.gd uses).
func _send(code: Key, pressed: bool) -> void:
	_main._unhandled_input(_ev(code, pressed))


func _find(root: Node, node_name: String) -> Button:
	return root.find_child(node_name, true, false) as Button


func _find_text(root: Node, text: String) -> Button:
	for child in root.find_children("*", "Button", true, false):
		if child is Button and (child as Button).text.begins_with(text):
			return child
	return null


func _click(root: Node, node_name: String) -> bool:
	var b := _find(root, node_name)
	if b == null or b.disabled:
		return false
	b.pressed.emit()
	await _frames(2)
	return true


func _labels(actions: Array) -> String:
	var out := []
	for a in actions:
		out.append("%s=%s" % [a, KEYMAP.label(a)])
	return " ".join(out)


const SCREEN_KEYS := [
	&"move_forward", &"strafe_left", &"strafe_right", &"camera_rotate_left", &"camera_rotate_right", &"walk",
	&"open_character", &"open_journal", &"open_log", &"open_inventory", &"quick_save", &"quick_load", &"open_party",
]


func _conflict_names(result: Dictionary) -> String:
	var names := []
	for c in result["conflicts"]:
		names.append("%s:%d" % [c["action"], c["slot"]])
	return ",".join(names)


# ---------------------------------------------------------------- logic

func _logic() -> void:
	# Both presets are free of clashes, every binding names a key that reads back, and
	# the Classic table is the one the README documents.
	var round_trip_bad := 0
	for preset_name in KEYMAP.PRESETS:
		KEYMAP.use_preset(preset_name)
		_say("clashes_" + preset_name, KEYMAP.all_conflicts())
		for row in KEYMAP.table():
			for b in row[3]:
				if KEYMAP.parse_binding(KEYMAP.binding_text(b)) != b:
					round_trip_bad += 1
	_say("round_trip_bad", round_trip_bad)
	KEYMAP.use_preset("classic")
	_say("classic", _labels(SCREEN_KEYS))
	_say("classic_changes", KEYMAP.changes())
	KEYMAP.use_preset("modern")
	_say("modern", _labels(SCREEN_KEYS))
	_say("modern_changes", KEYMAP.changes())
	_say("preset_name", KEYMAP.current_preset())

	# A clash is reported, nothing changes until the player chooses.
	var r := KEYMAP.assign(&"open_journal", 0, {"key": KEY_L})
	_say("clash", "ok=%s error='%s' with=%s journal=%s" % [r["ok"], r["error"], _conflict_names(r), KEYMAP.label(&"open_journal")])
	r = KEYMAP.resolve(&"open_journal", 0, {"key": KEY_L}, "swap")
	_say("swap", "ok=%s journal=%s log=%s clashes=%s" % [r["ok"], KEYMAP.label(&"open_journal"), KEYMAP.label(&"open_log"), KEYMAP.all_conflicts()])
	r = KEYMAP.assign(&"open_inventory", 0, {"key": KEY_C})
	_say("clash_character", "ok=%s with=%s" % [r["ok"], _conflict_names(r)])
	r = KEYMAP.resolve(&"open_inventory", 0, {"key": KEY_C}, "clear")
	_say("clear_other", "ok=%s inventory=%s character=%s clashes=%s" % [r["ok"], KEYMAP.label(&"open_inventory"), KEYMAP.label(&"open_character"), KEYMAP.all_conflicts()])
	# A second slot, the same key twice, clearing a slot.
	r = KEYMAP.assign(&"open_journal", 1, {"key": KEY_O})
	_say("second_slot", "ok=%s slots=%s|%s" % [r["ok"], KEYMAP.binding_text(KEYMAP.slot_binding(&"open_journal", 0)), KEYMAP.binding_text(KEYMAP.slot_binding(&"open_journal", 1))])
	r = KEYMAP.assign(&"open_journal", 1, {"key": KEY_L})
	_say("same_key_twice", "ok=%s with=%s" % [r["ok"], _conflict_names(r)])
	_say("clear_slot_zero", "%s -> journal text '%s' log... j2=%s" % [KEYMAP.clear_slot(&"open_journal", 0), KEYMAP.label(&"open_journal"), KEYMAP.binding_text(KEYMAP.slot_binding(&"open_journal", 1))])
	_say("changes", KEYMAP.changes())

	# What cannot be taken or bound.
	_say("reserved", KEYMAP.assign(&"open_inventory", 1, {"key": KEY_ESCAPE})["error"])
	_say("locked", KEYMAP.assign(&"close_panel", 0, {"key": KEY_X})["error"])
	_say("locked_skip", "%s %s" % [KEYMAP.is_locked(&"skip_cutscene"), KEYMAP.is_locked(&"open_map")])
	_say("modifier_on_movement", KEYMAP.assign(&"strafe_left", 0, {"key": KEY_Z, "ctrl": true})["error"])
	_say("modifier_on_screen", KEYMAP.assign(&"open_party", 0, {"key": KEY_Y, "ctrl": true})["ok"])
	_say("modifier_key_alone", "walk=%s screen='%s'" % [
		KEYMAP.assign(&"walk", 0, {"key": KEY_CTRL})["ok"], KEYMAP.assign(&"open_map", 0, {"key": KEY_SHIFT})["error"],
	])
	# Shift+W or Ctrl+W would also steer: a movement key clashes whatever is held with it.
	r = KEYMAP.assign(&"open_map", 1, {"key": KEY_W, "ctrl": true})
	_say("loose_movement", "ok=%s with=%s" % [r["ok"], _conflict_names(r)])
	# Ctrl+digit is a different key from the digit; the digit is the action bar's.
	r = KEYMAP.assign(&"open_map", 1, {"key": KEY_1})
	_say("digit_vs_bar", "ok=%s with=%s" % [r["ok"], _conflict_names(r)])
	# The conversation's keys are their own context: Space is both the pause and "continue".
	r = KEYMAP.assign(&"dialogue_reply_1", 1, {"key": KEY_SPACE})
	_say("conversation_context", "ok=%s with=%s" % [r["ok"], _conflict_names(r)])
	r = KEYMAP.assign(&"dialogue_reply_1", 1, {"key": KEY_KP_2})
	_say("keypad_twin", "ok=%s with=%s" % [r["ok"], _conflict_names(r)])
	# A swap whose old key the other action cannot take clears it instead.
	KEYMAP.use_preset("modern")
	r = KEYMAP.assign(&"open_inventory", 0, {"key": KEY_1, "ctrl": true})
	_say("swap_unfit_clash", _conflict_names(r))
	r = KEYMAP.resolve(&"debug_walkmesh", 0, {"key": KEY_W}, "swap")
	_say("swap_unfit", "ok=%s walkmesh=%s forward=%s clashes=%s" % [r["ok"], KEYMAP.label(&"debug_walkmesh"), KEYMAP.label(&"move_forward"), KEYMAP.all_conflicts()])

	# A rebound key reaches the matching code the screens use.
	KEYMAP.use_preset("modern")
	KEYMAP.assign(&"move_forward", 0, {"key": KEY_UP})
	_say("matching", "up=%s w=%s" % [KEYMAP.movement_action(_ev(KEY_UP)), KEYMAP.movement_action(_ev(KEY_W)) == &""])
	KEYMAP.assign(&"dialogue_reply_1", 0, {"key": KEY_F})
	_say("reply_rebound", "f=%d one=%d kp1=%d" % [KEYMAP.reply_number(_ev(KEY_F)), KEYMAP.reply_number(_ev(KEY_1)), KEYMAP.reply_number(_ev(KEY_KP_1))])

	# The file: only the preset and the changes are written, and they read back.
	var file: String = SETTINGS.path
	KEYMAP.use_preset("classic")
	KEYMAP.assign(&"open_map", 0, {"key": KEY_O})
	KEYMAP.assign(&"open_log", 1, {"key": KEY_O, "ctrl": true})
	_say("save_keys", "problem='%s' exists=%s" % [SETTINGS.save_keys(), FileAccess.file_exists(file)])
	_say("file_text", FileAccess.get_file_as_string(file).replace("\n", "|"))
	KEYMAP.use_preset("modern")
	_say("loaded", "%s problems=%s" % [SETTINGS.load_file(), SETTINGS.key_problems])
	SETTINGS.apply_keys()
	_say("applied", "preset=%s map=%s log2=%s strafe=%s changes=%s problems=%s" % [
		KEYMAP.current_preset(), KEYMAP.label(&"open_map"), KEYMAP.binding_text(KEYMAP.slot_binding(&"open_log", 1)),
		KEYMAP.label(&"strafe_left"), KEYMAP.changes(), SETTINGS.key_problems,
	])
	# Back to the Modern defaults: the key section leaves the file (the skip setting stays).
	KEYMAP.use_preset("modern")
	SETTINGS.save_keys()
	_say("file_modern", FileAccess.get_file_as_string(file).replace("\n", "|"))

	# A broken file: each bad entry is dropped and the action keeps the preset's key.
	_write(file, "[keys]\npreset=\"classic\"\nopen_journal=\"not a list\"\nopen_log=[\"Ctrl+Nonsense\"]\n"
		+ "open_inventory=[\"Escape\"]\nstrafe_left=[\"W\"]\nclose_panel=[\"X\"]\nno_such_action=[\"X\"]\n"
		+ "quick_save=[\"F6\"]\nopen_map=[\"O\"]\nopen_abilities=[\"T\", \"U\", \"V\"]\nwalk=[5]\n")
	SETTINGS.load_file()
	SETTINGS.apply_keys()
	_say("broken", "preset=%s problems=%d journal=%s log=%s inventory=%s strafe=%s save=%s close=%s map=%s abilities=%s walk=%s clashes=%s" % [
		KEYMAP.current_preset(), SETTINGS.key_problems.size(), KEYMAP.label(&"open_journal"), KEYMAP.label(&"open_log"),
		KEYMAP.label(&"open_inventory"), KEYMAP.label(&"strafe_left"), KEYMAP.label(&"quick_save"), KEYMAP.label(&"close_panel"),
		KEYMAP.label(&"open_map"), KEYMAP.label(&"open_abilities"), KEYMAP.label(&"walk"), KEYMAP.all_conflicts(),
	])
	_write(file, "[keys]\npreset=\"dvorak\"\nopen_journal=[\"O\"]\n")
	SETTINGS.load_file()
	SETTINGS.apply_keys()
	_say("unknown_preset", "preset=%s problems=%d journal=%s" % [KEYMAP.current_preset(), SETTINGS.key_problems.size(), KEYMAP.label(&"open_journal")])
	_write(file, "[keys]\npreset=5\n")
	SETTINGS.load_file()
	SETTINGS.apply_keys()
	_say("wrong_type_preset", "preset=%s problems=%d" % [KEYMAP.current_preset(), SETTINGS.key_problems.size()])
	_write(file, "[[[ not a config file\n")
	var read: bool = SETTINGS.load_file()
	SETTINGS.apply_keys()
	_say("corrupt", "read=%s preset=%s journal=%s" % [read, KEYMAP.current_preset(), KEYMAP.label(&"open_journal")])
	DirAccess.remove_absolute(file)
	_say("missing", "read=%s preset=%s" % [SETTINGS.load_file(), SETTINGS.key_preset])
	await _pad_logic()
	get_tree().quit(1 if _pad_failures > 0 else 0)


var _pad_failures := 0


func _pad_check(ok: bool, what: String) -> void:
	_say("pad_" + what.replace(" ", "_"), ok)
	if not ok:
		_pad_failures += 1
		push_error("controls_smoke pad: " + what)


func _pad_event(button: int, pressed := true) -> InputEventJoypadButton:
	var ev := InputEventJoypadButton.new()
	ev.button_index = button
	ev.pressed = pressed
	return ev


# The gamepad section: rebinding a world action to a pad button (keymap.gd pad_*), clashes, the file,
# and the page (controls_page.gd) capturing a joypad button.
func _pad_logic() -> void:
	var pad_file := "user://controls_smoke_pad.cfg"
	KEYMAP.pad_path = pad_file
	KEYMAP.pad_load()
	KEYMAP.pad_reset_all()
	_pad_check(KEYMAP.pad_button(KEYMAP.ATTACK_TARGET) == JOY_BUTTON_X, "attack default is X")
	_pad_check(KEYMAP.pad_changes().is_empty(), "no changes at first")
	var r := KEYMAP.pad_assign(KEYMAP.ATTACK_TARGET, JOY_BUTTON_A)
	_pad_check(bool(r["ok"]) and KEYMAP.pad_input(KEYMAP.ATTACK_TARGET) == {"button": JOY_BUTTON_A}, "rebind attack to A")
	PadInput.force_pad(true)
	_pad_check(KEYMAP.hint(KEYMAP.ATTACK_TARGET) == "A", "the hint follows the rebinding")
	PadInput.force_pad(false)
	r = KEYMAP.pad_assign(KEYMAP.NEXT_PARTY_MEMBER, JOY_BUTTON_A)
	_pad_check(not bool(r["ok"]) and r["conflicts"].size() == 1 and r["conflicts"][0]["action"] == KEYMAP.ATTACK_TARGET, "a clash is reported")
	KEYMAP.pad_resolve(KEYMAP.NEXT_PARTY_MEMBER, JOY_BUTTON_A, "swap")
	_pad_check(KEYMAP.pad_button(KEYMAP.NEXT_PARTY_MEMBER) == JOY_BUTTON_A and KEYMAP.pad_button(KEYMAP.ATTACK_TARGET) == JOY_BUTTON_Y, "swap trades the buttons")
	_pad_check(not bool(KEYMAP.pad_assign(KEYMAP.ATTACK_TARGET, JOY_BUTTON_START)["ok"]), "Start cannot be assigned")
	_pad_check(not bool(KEYMAP.pad_assign(&"action_bar_1", JOY_BUTTON_X)["ok"]), "a chord is fixed")
	_pad_check(KEYMAP.pad_input(&"action_bar_1") == KEYMAP.pad_default(&"action_bar_1"), "the chord keeps its default")
	_pad_check(KEYMAP.pad_save() == "" and FileAccess.file_exists(pad_file), "the changes are written")
	KEYMAP.pad_load()
	_pad_check(KEYMAP.pad_button(KEYMAP.NEXT_PARTY_MEMBER) == JOY_BUTTON_A and KEYMAP.pad_button(KEYMAP.ATTACK_TARGET) == JOY_BUTTON_Y, "the changes are read back")
	KEYMAP.pad_reset_all()
	_pad_check(KEYMAP.pad_button(KEYMAP.NEXT_PARTY_MEMBER) == JOY_BUTTON_Y and KEYMAP.pad_changes().is_empty(), "reset puts the defaults back")
	KEYMAP.pad_resolve(KEYMAP.ATTACK_TARGET, JOY_BUTTON_Y, "swap")
	KEYMAP.pad_reset(KEYMAP.ATTACK_TARGET)
	_pad_check(KEYMAP.pad_button(KEYMAP.ATTACK_TARGET) == JOY_BUTTON_X and KEYMAP.pad_button(KEYMAP.NEXT_PARTY_MEMBER) == JOY_BUTTON_Y, "a reset gives no button to two actions")
	_write(pad_file, "[pad]
attack_target=2
quick_throw=2
bogus=1
")
	var problems := KEYMAP.pad_load()
	_pad_check(problems.size() >= 1 and KEYMAP.pad_changes().is_empty(), "a broken file drops its entries and clashes")
	# The page.
	var page = CONTROLS_PAGE.new()
	var body := VBoxContainer.new()
	add_child(body)
	page.build(body, func() -> void: pass, {})
	await _frames(3)
	_pad_check(body.find_child("pad_attack_target", true, false) != null, "the page lists the pad rows")
	page.choose_pad_slot(KEYMAP.QUICK_THROW)
	_pad_check(page.is_capturing(), "a pad slot captures")
	_pad_check(page.handle_input(_pad_event(JOY_BUTTON_START)) and not page.is_capturing(), "Start cancels the capture")
	page.choose_pad_slot(KEYMAP.QUICK_THROW)
	_pad_check(page.handle_input(_pad_event(JOY_BUTTON_RIGHT_STICK)) and KEYMAP.pad_button(KEYMAP.QUICK_THROW) == JOY_BUTTON_RIGHT_STICK, "a joypad button is the new binding")
	page.choose_pad_slot(KEYMAP.QUICK_ITEM_1)
	page.handle_input(_pad_event(JOY_BUTTON_RIGHT_STICK))
	_pad_check(page.has_pending(), "a clash waits for the player")
	await _frames(2)
	_pad_check(body.find_child("pad_swap", true, false) != null, "the page offers Swap")
	page.pad_swap()
	_pad_check(KEYMAP.pad_button(KEYMAP.QUICK_ITEM_1) == JOY_BUTTON_RIGHT_STICK and KEYMAP.pad_button(KEYMAP.QUICK_THROW) == JOY_BUTTON_DPAD_UP, "Swap trades them")
	page.reset_pad_slot(KEYMAP.QUICK_ITEM_1)
	_pad_check(KEYMAP.pad_button(KEYMAP.QUICK_ITEM_1) == JOY_BUTTON_DPAD_UP, "reset puts one action back")
	page.reset_pad()
	_pad_check(KEYMAP.pad_changes().is_empty() and not FileAccess.file_exists(pad_file), "reset to defaults clears the changes and the file")
	body.queue_free()
	KEYMAP.pad_path = KEYMAP.PAD_DEFAULT_PATH
	KEYMAP.pad_load()


func _write(path: String, text: String) -> void:
	var f := FileAccess.open(path, FileAccess.WRITE)
	if f != null:
		f.store_string(text)
		f.close()


# ---------------------------------------------------------------- the module

func _play() -> void:
	await _frames(3)
	if not _main.get("loaded"):
		printerr("controls_smoke: module did not load")
		get_tree().quit(3)
		return
	_world = _main.get_node("World")
	var pause = _main._pause
	var player := _world.player_index()
	_say("mode", _mode)
	# Start-up: whatever the file said is in force before anything was pressed.
	_say("startup", "preset=%s problems=%s %s" % [KEYMAP.current_preset(), SETTINGS.key_problems,
		_labels([&"move_forward", &"open_journal", &"open_log", &"open_inventory", &"open_character", &"strafe_left"])])
	if _mode == "restart":
		await _restart(pause, player)
		return

	# Pause menu -> Settings -> Controls.
	pause.open()
	await _frames(2)
	var settings := _find_text(pause, "Settings")
	settings.pressed.emit()
	await _frames(2)
	_say("controls_button", _find(pause, "controls_button") != null)
	await _click(pause, "controls_button")
	_say("page", pause.page())
	var controls = pause._controls
	var first_slots := 0
	var disabled := []
	for child in pause.find_children("*_0", "Button", true, false):
		first_slots += 1
		if (child as Button).disabled:
			disabled.append(child.name)
	_say("rows", "slot0_buttons=%d table=%d fixed=%s" % [first_slots, KEYMAP.table().size(), disabled])
	_say("two_slots", "%s %s" % [_find(pause, "open_journal_0") != null, _find(pause, "open_journal_1") != null])
	_say("preset_buttons", "%s %s %s" % [_find_text(pause, "Modern") != null, _find_text(pause, "Classic") != null, _find_text(pause, "Reset to defaults") != null])
	_say("file_before", FileAccess.file_exists(SETTINGS.path))
	# The Control system section (branch action-camera): above the key presets, its own choice.
	var mouse_slider := pause.find_child("controls_mouse_sensitivity", true, false) as HSlider
	_say("control_system", "section=%s mouse_look=%s cursor=%s mouse=%s stick=%s invert=%s blurb=%s" % [
		pause.find_child("control_system", true, false) != null, _find(pause, "control_system_mouse_look") != null,
		_find(pause, "control_system_cursor") != null, mouse_slider != null,
		pause.find_child("controls_stick_sensitivity", true, false) is HSlider,
		pause.find_child("controls_invert_look", true, false) is CheckBox,
		String((pause.find_child("control_system_blurb", true, false) as Label).text).begins_with("The mouse turns the camera"),
	])
	_find(pause, "control_system_cursor").pressed.emit()
	await _frames(1)
	var after_cursor: Variant = SETTINGS.get_value(SETTINGS.CONTROL_STYLE)
	mouse_slider.value = 70
	var mouse_after: Variant = SETTINGS.get_value(SETTINGS.MOUSE_SENSITIVITY)
	mouse_slider.value = 50
	_find(pause, "control_system_mouse_look").pressed.emit()
	await _frames(1)
	_say("control_system_set", "style=%s back=%s mouse=%s keys=%s" % [after_cursor, SETTINGS.get_value(SETTINGS.CONTROL_STYLE), mouse_after, KEYMAP.current_preset()])

	# Rebind the forward key: click, press, bound at once and written.
	await _click(pause, "move_forward_0")
	_say("capturing", "%s text='%s'" % [controls.is_capturing(), _find(pause, "move_forward_0").text])
	await _tap(KEY_UP)
	_say("forward_up", "capturing=%s forward=%s file=%s" % [controls.is_capturing(), KEYMAP.label(&"move_forward"), FileAccess.file_exists(SETTINGS.path)])
	# Esc cancels a capture and leaves the menu open on the same page.
	await _click(pause, "open_map_0")
	await _tap(KEY_ESCAPE)
	_say("esc_cancels", "capturing=%s map=%s page=%s open=%s" % [controls.is_capturing(), KEYMAP.label(&"open_map"), pause.page(), pause.is_open()])
	# A clash: the journal asks for the log's key. The row says so; Swap settles it.
	await _click(pause, "open_journal_0")
	await _tap(KEY_L)
	_say("clash", "pending=%s journal=%s swap_button=%s clear_button=%s" % [
		controls.has_pending(), KEYMAP.label(&"open_journal"), _find(pause, "swap") != null, _find(pause, "clear_other") != null,
	])
	var label_texts := []
	for l in pause.find_children("*", "Label", true, false):
		if (l as Label).text.contains("is also bound to"):
			label_texts.append((l as Label).text)
	_say("clash_note", label_texts)
	await _click(pause, "swap")
	_say("swapped", "pending=%s journal=%s log=%s" % [controls.has_pending(), KEYMAP.label(&"open_journal"), KEYMAP.label(&"open_log")])
	# A clash settled by clearing the other binding.
	await _click(pause, "open_inventory_0")
	await _tap(KEY_C)
	_say("clash2", "pending=%s" % controls.has_pending())
	await _click(pause, "clear_other")
	_say("cleared", "inventory=%s character=%s" % [KEYMAP.label(&"open_inventory"), KEYMAP.label(&"open_character")])
	# A clash cancelled with Esc: nothing changes, the page stays.
	await _click(pause, "open_log_1")
	await _tap(KEY_C)
	_say("clash3", "pending=%s" % controls.has_pending())
	await _tap(KEY_ESCAPE)
	_say("clash_esc", "pending=%s page=%s inventory=%s log_slot2='%s'" % [controls.has_pending(), pause.page(), KEYMAP.label(&"open_inventory"), KEYMAP.binding_text(KEYMAP.slot_binding(&"open_log", 1))])
	# A reserved key is refused; Esc cannot be bound (it cancels), the locked rows are fixed.
	_say("locked_buttons", "%s %s" % [_find(pause, "close_panel_0").disabled, _find(pause, "skip_cutscene_0").disabled])
	# What was written: the preset and only the changes, read back by a fresh load.
	var file_text := FileAccess.get_file_as_string(SETTINGS.path)
	_say("file_text", file_text.replace("\n", "|"))
	var wanted := KEYMAP.changes()
	KEYMAP.use_preset("modern")
	SETTINGS.load_file()
	SETTINGS.apply_keys()
	_say("file_reads_back", "%s problems=%s" % [KEYMAP.changes() == wanted, SETTINGS.key_problems])

	# Back out of the menu with Esc, step by step (Controls -> Settings -> main -> closed).
	await _tap(KEY_ESCAPE)
	var step1: String = pause.page()
	await _tap(KEY_ESCAPE)
	var step2: String = pause.page()
	await _tap(KEY_ESCAPE)
	_say("esc_back", "%s,%s,open=%s" % [step1, step2, pause.is_open()])

	# In play: the rebound movement key moves, the old one does not.
	await _play_with_new_keys(player)
	if _mode == "play":
		get_tree().quit(0)


func _play_with_new_keys(player: int) -> void:
	var start := str(_world.position_mm(player))
	_send(KEY_W, true)
	await _frames(8)
	var w_gait := _world.entity_gait(player)
	_send(KEY_W, false)
	await _frames(4)
	_say("old_forward", "gait='%s' moved=%s" % [w_gait, str(_world.position_mm(player)) != start])
	_send(KEY_UP, true)
	await _frames(8)
	var up_gait := _world.entity_gait(player)
	_send(KEY_UP, false)
	await _frames(4)
	_say("new_forward", "gait='%s' moved=%s" % [up_gait, str(_world.position_mm(player)) != start])
	# The screen keys: the journal opens on L (it was J), the log on J (it was L).
	var journal = _main._journal
	var message_log = _main._log
	_send(KEY_J, true)
	_send(KEY_J, false)
	_say("j_opens", "log=%s journal=%s" % [message_log.is_open(), journal.is_open()])
	await _tap(KEY_ESCAPE)
	_send(KEY_L, true)
	_send(KEY_L, false)
	_say("l_opens", "journal=%s log=%s" % [journal.is_open(), message_log.is_open()])
	await _tap(KEY_ESCAPE)
	_say("closed", "journal=%s log=%s" % [journal.is_open(), message_log.is_open()])
	# The old key of a cleared action does nothing, and a rebound key shows in the titles.
	_send(KEY_C, true)
	_send(KEY_C, false)
	_say("c_opens_sheet", _main._sheet.is_open())


# ---------------------------------------------------------------- the second start

func _restart(pause, player: int) -> void:
	await _play_with_new_keys(player)
	# Classic from the page: the original's keys at once; Reset to defaults: Modern.
	pause.open()
	await _frames(2)
	_find_text(pause, "Settings").pressed.emit()
	await _frames(2)
	await _click(pause, "controls_button")
	_find_text(pause, "Classic").pressed.emit()
	await _frames(2)
	_say("classic", "preset=%s %s" % [KEYMAP.current_preset(), _labels([&"move_forward", &"strafe_left", &"strafe_right", &"camera_rotate_left", &"walk", &"open_character", &"open_journal", &"open_log", &"quick_save", &"quick_load"])])
	_say("classic_marked", _find_text(pause, "Classic").text)
	_say("classic_file", FileAccess.get_file_as_string(SETTINGS.path).replace("\n", "|"))
	_find_text(pause, "Reset to defaults").pressed.emit()
	await _frames(2)
	_say("reset", "preset=%s %s changes=%s" % [KEYMAP.current_preset(), _labels([&"move_forward", &"strafe_left", &"open_character", &"open_journal", &"open_log", &"quick_save"]), KEYMAP.changes()])
	_say("reset_file", FileAccess.get_file_as_string(SETTINGS.path).replace("\n", "|"))
	DirAccess.remove_absolute(SETTINGS.path)
	get_tree().quit(0)
