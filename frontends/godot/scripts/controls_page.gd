# SPDX-License-Identifier: GPL-3.0-or-later
#
# The Controls page of the Settings screen: the wiring. The layout is
# controls_screen.gd; the rules (what clashes, what is reserved, which action takes a
# modifier) are keymap.gd's; the file is settings.gd's. This script holds the page's state
# and turns clicks and key presses into calls on those three.
#
# * Click a binding, press the new key: it is bound at once. Esc cancels. Ctrl, Shift and Alt
#   with the key are taken where the action allows them (screens, saves, debug), a modifier
#   key alone only for "Hold to walk".
# * A key already bound to another action in the same context (the world, or a
#   conversation) is not taken: the row says "also bound to X" and offers Swap (X takes
#   what this slot held), Clear X (its binding is removed) or Cancel. A key reserved by
#   the frontend (Esc: the menu and the cutscene skip) cannot be taken; those two actions are
#   fixed rows.
# * The preset buttons (Modern, Classic) install a preset at once and drop the changes on
#   top of the old one; "Reset to defaults" is Modern with no changes.
# * Every change writes the preset name and only the differences from it to the settings
#   file (settings.gd save_keys), and a problem writing it is shown here.
#
# The pause menu owns an instance, forwards key events to `handle_input` (the capture
# must see a key before the focused button does) and Esc to `cancel`.
extends RefCounted

const KEYMAP := preload("res://scripts/keymap.gd")
const SETTINGS := preload("res://scripts/settings.gd")
const CONTROLS_SCREEN := preload("res://scripts/controls_screen.gd")
const PAD_GLYPHS := preload("res://scripts/pad_glyphs.gd")

## One line under the control system choice, for the chosen one.
const STYLE_BLURBS := {
	"mouse_look": "The mouse turns the camera; the left button acts on what the reticle shows.",
	"cursor": "The mouse moves a pointer; click on things, hold the right button to turn the camera.",
}

const GROUP_TITLES := {
	"movement": "Movement and camera",
	"play": "Party and pause",
	"screens": "Screens",
	"saves": "Saves",
	"conversation": "Conversation",
	"action bar": "Action bar",
	"combat": "Combat",
	"minigame": "Minigames",
	"debug": "Debug",
}

# {action, slot} while a key is awaited, else {}.
var _capture := {}
# {action, slot, binding, conflicts} while a clash waits for Swap / Clear / Cancel, else {}.
var _pending := {}
# The rebindable pad action awaiting a button (&"" when none), and a pad clash waiting for Swap / Clear / Cancel.
var _pad_capture: StringName = &""
var _pad_pending := {}
var _pad_focus: StringName = &""
var _status := ""
var _status_error := false
var _focus: Array = []
var _view := {}


## Fills `body` with the page; `on_back` returns to the Settings page, `pages` is the page list's
## map of page key -> Callable (settings_screen.gd `page`). Returns the control to focus.
func build(body: VBoxContainer, on_back: Callable, pages := {}) -> Control:
	_capture = {}
	_pending = {}
	_pad_capture = &""
	_pad_pending = {}
	_pad_focus = &""
	_focus = []
	_status = ""
	_status_error = false
	if not SETTINGS.key_problems.is_empty():
		_status = "%d saved key entries could not be used and were ignored: %s" % [
			SETTINGS.key_problems.size(), "; ".join(SETTINGS.key_problems),
		]
		_status_error = true
	_view = CONTROLS_SCREEN.fill(body, on_back, pages, _system())
	refresh()
	return _view["first"]


## The Control system section (branch action-camera): the settings rows of "controls/" other than
## the style itself, which the model draws as a choice (`_model` "styles").
func _system() -> Dictionary:
	var rows := []
	for row in SETTINGS.table():
		if SETTINGS.is_controls_key(row[0]) and row[0] != SETTINGS.CONTROL_STYLE:
			rows.append(row)
	return {
		"rows": rows,
		"value_of": Callable(SETTINGS, "get_value"),
		"on_change": func(key: String, value: Variant) -> void: SETTINGS.set_value(key, value),
		"note": "In Mouse look, %s pauses and shows the cursor so you can inspect the HUD and queue attacks. %s toggles the cursor during play and %s switches control styles. A gamepad aims with the screen centre: hold RT for the weapon chords and LT for the Force chords, push the right stick while holding LT for the Force wheel. Its buttons are under Gamepad, below." % [
			KEYMAP.label(KEYMAP.TACTICAL_PAUSE), KEYMAP.label(KEYMAP.FREE_CURSOR), KEYMAP.label(KEYMAP.SWITCH_CONTROL_STYLE),
		],
	}


## A control system tab: that style, saved at once.
func choose_style(style: String) -> void:
	var problem := SETTINGS.set_value(SETTINGS.CONTROL_STYLE, style)
	var label := "Mouse look" if style == "mouse_look" else "Cursor"
	if problem != "":
		_say("%s controls (%s: for this run only)." % [label, problem], true)
	else:
		_say("%s controls." % label, false)
	refresh()


func is_capturing() -> bool:
	return not _capture.is_empty() or _pad_capture != &""


func has_pending() -> bool:
	return not _pending.is_empty() or not _pad_pending.is_empty()


## Drops a waiting key capture or a waiting clash. True when there was one.
func cancel() -> bool:
	if _capture.is_empty() and _pending.is_empty() and _pad_capture == &"" and _pad_pending.is_empty():
		return false
	_capture = {}
	_pending = {}
	_pad_capture = &""
	_pad_pending = {}
	_say("Cancelled.", false)
	refresh()
	return true


## While a key is awaited every key event is taken here (and the caller marks it handled):
## Esc cancels, a modifier key alone waits for the real key, anything else is the new
## binding. Returns whether the event was taken.
func handle_input(event: InputEvent) -> bool:
	if _pad_capture != &"":
		return _handle_pad_capture(event)
	if _capture.is_empty() or not (event is InputEventKey):
		return false
	var key := event as InputEventKey
	if not key.pressed or key.echo:
		return true
	var action: StringName = _capture["action"]
	var slot: int = _capture["slot"]
	var code := _keycode(key)
	if code == KEY_ESCAPE:
		_capture = {}
		_say("Cancelled. (Esc is reserved for the menu and cannot be assigned.)", false)
		refresh()
		return true
	if code == 0 or (KEYMAP.is_modifier_key(code) and not KEYMAP.allows_modifier_key(action)):
		return true
	var binding := {"key": code}
	if not KEYMAP.is_modifier_key(code):
		for flag in [["ctrl", key.ctrl_pressed], ["shift", key.shift_pressed], ["alt", key.alt_pressed]]:
			if flag[1]:
				binding[flag[0]] = true
	_try(action, slot, binding)
	return true


## A rebindable pad action waits for a button: Start (or Esc) cancels, any other button is the
## new binding. The sticks and triggers are taken and ignored. Returns whether the event was taken.
func _handle_pad_capture(event: InputEvent) -> bool:
	if event is InputEventJoypadMotion or (event is InputEventMouseButton and not event.pressed):
		return event is InputEventJoypadMotion
	if event is InputEventKey:
		var key := event as InputEventKey
		if key.pressed and not key.echo and _keycode(key) == KEY_ESCAPE:
			_pad_cancel_capture()
			return true
		return false
	if not (event is InputEventJoypadButton):
		return false
	var pad := event as InputEventJoypadButton
	if not pad.pressed:
		return true
	if pad.button_index == JOY_BUTTON_START:
		_pad_cancel_capture()
		return true
	pad_try(_pad_capture, pad.button_index)
	return true


func _pad_cancel_capture() -> void:
	_pad_capture = &""
	_say("Cancelled. (Start cancels a gamepad capture.)", false)
	refresh()


## The page's controls call these; the smokes call them too.
func choose_slot(action: StringName, slot: int) -> void:
	_pending = {}
	if _capture.get("action", &"") == action and _capture.get("slot", -1) == slot:
		_capture = {}
		_say("Cancelled.", false)
	else:
		_capture = {"action": action, "slot": slot}
		_say("Press the new key for \"%s\" (Esc cancels)." % KEYMAP.row_of(action)[2], false)
	_focus = [action, slot]
	refresh()


## The gamepad rows: a click on a button waits for the new one, x puts the default back.
func choose_pad_slot(action: StringName) -> void:
	_pending = {}
	_capture = {}
	_pad_pending = {}
	_pad_focus = action
	if _pad_capture == action:
		_pad_capture = &""
		_say("Cancelled.", false)
	else:
		_pad_capture = action
		_say("Press the new button on the gamepad for \"%s\" (Start cancels).", false)
		_status = _status % KEYMAP.row_of(action)[2]
	refresh()


## Gives the waiting pad action `button`, or reports why not, or leaves a clash for Swap / Clear.
func pad_try(action: StringName, button: int) -> void:
	var result := KEYMAP.pad_assign(action, button)
	_pad_capture = &""
	var label: String = KEYMAP.row_of(action)[2]
	if result["ok"]:
		_pad_saved("\"%s\" is now %s." % [label, PAD_GLYPHS.button_label(button)])
	elif result["error"] != "":
		_say(String(result["error"]), true)
	else:
		_pad_pending = {"action": action, "button": button, "conflicts": result["conflicts"]}
		var others := []
		for c in result["conflicts"]:
			others.append(c["label"])
		_say("%s is also bound to %s." % [PAD_GLYPHS.button_label(button), ", ".join(others)], true)
	_pad_focus = action
	refresh()


func reset_pad_slot(action: StringName) -> void:
	_pad_capture = &""
	_pad_pending = {}
	KEYMAP.pad_reset(action)
	_pad_saved("\"%s\": gamepad button back to the default." % KEYMAP.row_of(action)[2])
	_pad_focus = action
	refresh()


func reset_pad() -> void:
	_pad_capture = &""
	_pad_pending = {}
	KEYMAP.pad_reset_all()
	_pad_saved("Gamepad buttons back to the defaults.")
	refresh()


func pad_swap() -> void:
	_pad_settle("swap")


func pad_clear_other() -> void:
	_pad_settle("clear")


func _pad_settle(how: String) -> void:
	if _pad_pending.is_empty():
		return
	var action: StringName = _pad_pending["action"]
	var button: int = _pad_pending["button"]
	var other: String = _pad_pending["conflicts"][0]["label"]
	KEYMAP.pad_resolve(action, button, how)
	_pad_pending = {}
	_pad_focus = action
	_pad_saved("\"%s\" is now %s; \"%s\" %s." % [KEYMAP.row_of(action)[2], PAD_GLYPHS.button_label(button), other, "took its old button" if how == "swap" else "was cleared"])
	refresh()


func _pad_saved(text: String) -> void:
	var problem := KEYMAP.pad_save()
	if problem != "":
		_say("%s (%s: the change holds for this run only)" % [text, problem], true)
	else:
		_say(text, false)


func clear_slot(action: StringName, slot: int) -> void:
	_capture = {}
	_pending = {}
	if KEYMAP.clear_slot(action, slot):
		_saved("\"%s\": key cleared." % KEYMAP.row_of(action)[2])
	_focus = [action, slot]
	refresh()


func swap() -> void:
	_settle("swap")


func clear_other() -> void:
	_settle("clear")


func apply_preset(preset_name: String) -> void:
	_capture = {}
	_pending = {}
	KEYMAP.use_preset(preset_name)
	_saved("%s keys applied." % KEYMAP.PRESET_LABELS.get(preset_name, preset_name))
	refresh()


func reset_defaults() -> void:
	_capture = {}
	_pending = {}
	KEYMAP.use_preset("modern")
	_saved("Defaults restored (Modern keys).")
	refresh()


func refresh() -> void:
	if _view.is_empty():
		return
	CONTROLS_SCREEN.refresh(_view, _model(), {
		"on_style": choose_style,
		"on_preset": apply_preset,
		"on_reset": reset_defaults,
		"on_slot": choose_slot,
		"on_clear": clear_slot,
		"on_swap": swap,
		"on_clear_other": clear_other,
		"on_cancel_choice": cancel,
		"on_pad_slot": choose_pad_slot,
		"on_pad_reset": reset_pad_slot,
		"on_pad_reset_all": reset_pad,
		"on_pad_swap": pad_swap,
		"on_pad_clear_other": pad_clear_other,
		"on_pad_cancel": cancel,
	})


# ---- internals ----

# Binds `binding` to the slot, or reports why not, or leaves a clash for the player to settle.
func _try(action: StringName, slot: int, binding: Dictionary) -> void:
	var result := KEYMAP.assign(action, slot, binding)
	_capture = {}
	var label: String = KEYMAP.row_of(action)[2]
	if result["ok"]:
		_saved("\"%s\" is now %s." % [label, KEYMAP.binding_text(binding)])
	elif result["error"] != "":
		_say(String(result["error"]), true)
	else:
		_pending = {"action": action, "slot": slot, "binding": binding, "conflicts": result["conflicts"]}
		var others := []
		for c in result["conflicts"]:
			others.append("%s (%s)" % [c["label"], c["text"]])
		_say("%s is also bound to %s." % [KEYMAP.binding_text(binding), ", ".join(others)], true)
	_focus = [action, slot]
	refresh()


func _settle(how: String) -> void:
	if _pending.is_empty():
		return
	var action: StringName = _pending["action"]
	var result := KEYMAP.resolve(action, _pending["slot"], _pending["binding"], how)
	var text: String = KEYMAP.binding_text(_pending["binding"])
	var first_other: String = _pending["conflicts"][0]["label"]
	_focus = [action, _pending["slot"]]
	_pending = {}
	if result["ok"]:
		_saved("\"%s\" is now %s; %s." % [
			KEYMAP.row_of(action)[2], text, "\"%s\" took its old key" % first_other if how == "swap" else "\"%s\" was cleared" % first_other,
		])
	else:
		_say(String(result["error"]), true)
	refresh()


# Writes the preset and the changes; shows `text`, or the problem writing.
func _saved(text: String) -> void:
	var problem := SETTINGS.save_keys()
	if problem != "":
		_say("%s (%s: the change holds for this run only)" % [text, problem], true)
	else:
		_say(text, false)


func _say(text: String, is_error: bool) -> void:
	_status = text
	_status_error = is_error


# The layout's keycode of a key event (the physical key's when the layout gave none).
func _keycode(key: InputEventKey) -> int:
	var code := int(key.keycode)
	if code == 0 and key.physical_keycode != 0:
		code = int(DisplayServer.keyboard_get_keycode_from_physical(key.physical_keycode))
	return code & KEY_CODE_MASK


func _model() -> Dictionary:
	var presets := []
	for preset_name in KEYMAP.PRESETS:
		presets.append([preset_name, KEYMAP.PRESET_LABELS[preset_name], KEYMAP.current_preset() == preset_name])
	var groups := []
	var by_group := {}
	for row in KEYMAP.table():
		var group: String = row[1]
		if not by_group.has(group):
			by_group[group] = {"title": GROUP_TITLES.get(group, group), "rows": []}
			groups.append(by_group[group])
		var action: StringName = row[0]
		var slots := []
		for s in KEYMAP.SLOTS:
			var capturing: bool = _capture.get("action", &"") == action and _capture.get("slot", -1) == s
			var text := "press a key..." if capturing else KEYMAP.binding_text(KEYMAP.slot_binding(action, s))
			slots.append({"text": text, "capturing": capturing})
		var choice := {}
		if _pending.get("action", &"") == action:
			var other: String = _pending["conflicts"][0]["label"]
			choice = {
				"note": "%s is also bound to \"%s\". Swap the two, or clear \"%s\"?" % [
					KEYMAP.binding_text(_pending["binding"]), other, other,
				],
				"other": other,
			}
		by_group[group]["rows"].append({
			"action": action, "label": row[2], "locked": KEYMAP.is_locked(action), "slots": slots, "choice": choice,
		})
	var styles := []
	for row in SETTINGS.table():
		if row[0] == SETTINGS.CONTROL_STYLE:
			for option in row[5]:
				styles.append([option[0], option[1], SETTINGS.get_value(SETTINGS.CONTROL_STYLE) == option[0], STYLE_BLURBS.get(option[0], "")])
	return {"styles": styles, "presets": presets, "status": _status, "status_error": _status_error, "groups": groups, "focus": _focus, "pad": _pad_model(), "pad_focus": _pad_focus}


# The Gamepad section: the rebindable actions with their button, and the layout that stays fixed.
func _pad_model() -> Dictionary:
	var rows := []
	for action in KEYMAP.PAD_REBINDABLE:
		var capturing: bool = _pad_capture == action
		var choice := {}
		if _pad_pending.get("action", &"") == action:
			var other: String = _pad_pending["conflicts"][0]["label"]
			choice = {
				"note": "%s is also bound to \"%s\". Swap the two, or clear \"%s\"?" % [
					PAD_GLYPHS.button_label(_pad_pending["button"]), other, other,
				],
				"other": other,
			}
		var button := KEYMAP.pad_button(action)
		rows.append({
			"action": action, "label": KEYMAP.row_of(action)[2],
			"text": "press a button..." if capturing else (PAD_GLYPHS.button_label(button) if button >= 0 else ""),
			"capturing": capturing, "choice": choice,
			"is_default": not KEYMAP.pad_changes().has(String(action)),
		})
	var fixed := [
		["Move", "L Stick"], ["Look; aim a throw", "R Stick"],
		["Act on the soft target; confirm", "A"], ["Close, cancel", "B"],
		["Recentre the camera", "R3"], ["Open the hub (screens)", "Start"],
		["Switch screens, sections", "LB / RB"], ["Weapon slot 1-4 (hold RT)", "RT+A"],
		["Force slot 1-4 (hold LT)", "LT+A"], ["Force wheel (hold LT)", "LT+R Stick"],
		["Shield", PAD_GLYPHS.input_label(KEYMAP.pad_default(KEYMAP.QUICK_SHIELD))],
		["Force forms (KotOR II)", PAD_GLYPHS.input_label(KEYMAP.pad_default(KEYMAP.OPEN_FORMS))],
	]
	return {
		"note": "Click a button, then press the new one on the gamepad (Start cancels). The chords, the wheel and the screens are fixed.",
		"rows": rows, "fixed": fixed,
	}
