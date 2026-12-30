# SPDX-License-Identifier: GPL-3.0-or-later
#
# The one key map (the Controls page and presets, 58e). Every binding of the
# frontend is a named action in Godot's InputMap, installed from the table below; no
# screen names a key. A screen asks `KEYMAP.pressed(event, &"open_journal")` and shows
# `KEYMAP.label(...)`.
#
# The table is the *Modern* default (the owner's choice). The original's keys
# (58b, from keymap.2da) are the *Classic* preset (CLASSIC below, as changes over Modern).
# The Settings screen's Controls page (controls_page.gd, controls_screen.gd) edits it:
#
#   * a preset is a table of the same shape as MODERN; `use_preset(name)` /
#     `install(table, name)` replace every action's events with it;
#   * one slot is `assign(action, slot, binding)` (it reports clashes) and
#     `resolve(..., "swap" | "clear")`; `clear_slot`; `reset()` goes back to MODERN;
#   * `changes()` is what differs from the current preset and `current_preset()` its
#     name: all that settings.gd persists; `configure(preset, changes)` applies them at
#     start-up and drops anything broken;
#   * `table()` lists the live rows (action, group, label, bindings, flags).
#
# A binding is {"key": Key} plus optional "ctrl", "shift", "alt" (a modifier the key
# needs); {} is an empty slot. An action has two slots. Movement actions match with extra
# modifiers held (Shift walks while W is held); every other action matches exactly (Ctrl+1
# is not 1). Row flags: "loose" (the above), "reserved" (bound but nothing listens yet:
# map, party screen), "locked" (Esc: the menu and the cutscene skip are
# not rebindable), "modkey" (a modifier key alone may be bound: Shift for walking),
# "keypad" (Enter and the digits also answer on the keypad). Esc is a reserved key: no
# other action can take it. Bindings use the layout's keycode, so a physical-position
# (AZERTY-friendly) remap is a later step.
#
# The movement actions are also what the Rust adapter knows by name
# (`CotoroidWorld.input_action`, crates/cotoroid-frontend/src/input.rs): it holds
# which are down and turns them into a Steer; it knows no key.
extends RefCounted

const PAD_GLYPHS := preload("res://scripts/pad_glyphs.gd")

# --- action names, so a typo is a parse error rather than a silent no-op ---
const MOVE_FORWARD := &"move_forward"
const MOVE_BACK := &"move_back"
const STRAFE_LEFT := &"strafe_left"
const STRAFE_RIGHT := &"strafe_right"
const CAMERA_ROTATE_LEFT := &"camera_rotate_left"
const CAMERA_ROTATE_RIGHT := &"camera_rotate_right"
const WALK := &"walk"
const TACTICAL_PAUSE := &"tactical_pause"
const NEXT_PARTY_MEMBER := &"next_party_member"
const CLOSE_PANEL := &"close_panel"
const LOOT_TAKE_ALL := &"loot_take_all"
const OPEN_INVENTORY := &"open_inventory"
const INVENTORY_PREV_MEMBER := &"inventory_prev_member"
const INVENTORY_NEXT_TAB := &"inventory_next_tab"
const INVENTORY_PREV_TAB := &"inventory_prev_tab"
const OPEN_CHARACTER := &"open_character"
const OPEN_JOURNAL := &"open_journal"
const OPEN_ABILITIES := &"open_abilities"
const OPEN_LOG := &"open_log"
const OPEN_MAP := &"open_map"
const OPEN_PARTY := &"open_party"
## The leader's Force forms (form_picker.gd; KotOR II).
const OPEN_FORMS := &"open_forms"
const QUICK_SAVE := &"quick_save"
const MINIGAME_STEER_LEFT := &"minigame_steer_left"
const MINIGAME_STEER_RIGHT := &"minigame_steer_right"
const MINIGAME_FIRE := &"minigame_fire"
const MINIGAME_JUMP := &"minigame_jump"
const QUICK_LOAD := &"quick_load"
const DIALOGUE_CONTINUE := &"dialogue_continue"
const SKIP_CUTSCENE := &"skip_cutscene"
const DIALOGUE_HISTORY := &"dialogue_history"
const DEBUG_TEXT := &"debug_text"
const DEBUG_TRACKS := &"debug_tracks"
const DEBUG_DANGLY := &"debug_dangly"
const DEBUG_PRESENTATION := &"debug_presentation"
const DEBUG_LIGHTING_MODE := &"debug_lighting_mode"
const DEBUG_LIGHTING_FX := &"debug_lighting_fx"
const DEBUG_SURFACES := &"debug_surfaces"
const DEBUG_WALKMESH := &"debug_walkmesh"
const DEBUG_TRIGGERS := &"debug_triggers"
const DEBUG_LABELS := &"debug_labels"
const DEBUG_PATH := &"debug_path"
const DEBUG_CLICK_MOVE := &"debug_click_move"
const DEBUG_MARKERS := &"debug_markers"
const DEBUG_DAMAGE_NUMBERS := &"debug_damage_numbers"
const DEBUG_EMITTER_SPRITES := &"debug_emitter_sprites"

# The combat interface (ADR-0047): the action bar keys are action_bar_1..10 (ACTION_BAR below).
const NEXT_TARGET := &"next_target"
const PREV_TARGET := &"prev_target"
const ATTACK_TARGET := &"attack_target"
const CLEAR_LAST_ORDER := &"clear_last_order"
const CLEAR_ALL_ORDERS := &"clear_all_orders"
const QUICK_ITEM_1 := &"quick_item_1"
const QUICK_ITEM_2 := &"quick_item_2"
const QUICK_THROW := &"quick_throw"
const QUICK_SHIELD := &"quick_shield"
const SHOW_HIT_TERMS := &"show_hit_terms"
const OPEN_BAR_PICKER := &"open_bar_picker"
const PIN_ACTION_BAR := &"pin_action_bar"
## The leader's stealth mode on or off (the Stealth skill; combat_hud.gd's Stealth button).
const TOGGLE_STEALTH := &"toggle_stealth"
## Mouse look (control_style.gd): show the cursor, or hide it and look with the mouse again.
const FREE_CURSOR := &"free_cursor"
## Switch between the Action and the Classic controls (the Settings choice, saved).
const SWITCH_CONTROL_STYLE := &"switch_control_style"

## The movement actions the Rust adapter holds (CotoroidWorld.input_action).
const MOVEMENT: Array[StringName] = [
	MOVE_FORWARD, MOVE_BACK, STRAFE_LEFT, STRAFE_RIGHT,
	CAMERA_ROTATE_LEFT, CAMERA_ROTATE_RIGHT, WALK,
]

## 1 to 9 answer a conversation; in the world they are the action bar (combat_hud.gd; the context decides).
const DIALOGUE_REPLIES: Array[StringName] = [
	&"dialogue_reply_1", &"dialogue_reply_2", &"dialogue_reply_3", &"dialogue_reply_4",
	&"dialogue_reply_5", &"dialogue_reply_6", &"dialogue_reply_7", &"dialogue_reply_8",
	&"dialogue_reply_9",
]

## The action bar's ten keyed slots (1 to 9 and 0).
const ACTION_BAR: Array[StringName] = [
	&"action_bar_1", &"action_bar_2", &"action_bar_3", &"action_bar_4", &"action_bar_5",
	&"action_bar_6", &"action_bar_7", &"action_bar_8", &"action_bar_9", &"action_bar_10",
]


## The Modern defaults. Each row: action, group, label, bindings, flags ("loose" matches
## with extra modifiers held; "reserved" has no listener yet).
const MODERN := [
	[MOVE_FORWARD, "movement", "Move forward", [{"key": KEY_W}], "loose"],
	[MOVE_BACK, "movement", "Move back", [{"key": KEY_S}], "loose"],
	[STRAFE_LEFT, "movement", "Strafe left", [{"key": KEY_A}], "loose"],
	[STRAFE_RIGHT, "movement", "Strafe right", [{"key": KEY_D}], "loose"],
	[CAMERA_ROTATE_LEFT, "movement", "Rotate the camera left", [{"key": KEY_Q}], "loose"],
	[CAMERA_ROTATE_RIGHT, "movement", "Rotate the camera right", [{"key": KEY_E}], "loose"],
	[WALK, "movement", "Hold to walk", [{"key": KEY_SHIFT}], "loose modkey"],
	[TACTICAL_PAUSE, "play", "Tactical pause", [{"key": KEY_SPACE}], ""],
	[NEXT_PARTY_MEMBER, "play", "Take control of the next party member", [{"key": KEY_TAB}], ""],
	[CLOSE_PANEL, "play", "Close the open panel, else the pause menu", [{"key": KEY_ESCAPE}], "locked"],
	[LOOT_TAKE_ALL, "play", "Take everything from the open container and close it", [{"key": KEY_R}], ""],
	[FREE_CURSOR, "play", "Mouse look: show the cursor (press again to look with the mouse)", [{"key": KEY_CAPSLOCK}], ""],
	[SWITCH_CONTROL_STYLE, "play", "Switch between Mouse look and Cursor controls", [{"key": KEY_F11}], ""],
	[OPEN_INVENTORY, "screens", "Inventory", [{"key": KEY_I}], ""],
	[INVENTORY_PREV_MEMBER, "screens", "Inventory: previous member (the next-party-member key is next; with Shift it goes back)", [{"key": KEY_PAGEUP}], ""],
	[INVENTORY_NEXT_TAB, "screens", "Inventory: next tab", [{"key": KEY_BRACKETRIGHT}], ""],
	[INVENTORY_PREV_TAB, "screens", "Inventory: previous tab", [{"key": KEY_BRACKETLEFT}], ""],
	[OPEN_CHARACTER, "screens", "Character sheet", [{"key": KEY_C}], ""],
	[OPEN_JOURNAL, "screens", "Journal", [{"key": KEY_J}], ""],
	[OPEN_ABILITIES, "screens", "Abilities (the leader's powers)", [{"key": KEY_K}], ""],
	[OPEN_LOG, "screens", "Message log", [{"key": KEY_L}], ""],
	[OPEN_MAP, "screens", "Map", [{"key": KEY_M}], ""],
	[OPEN_PARTY, "screens", "Party screen (stances)", [{"key": KEY_P}], ""],
	[OPEN_FORMS, "screens", "Force forms of the leader (KotOR II)", [{"key": KEY_U}], ""],
	[QUICK_SAVE, "saves", "Quick-save", [{"key": KEY_F5}], ""],
	[QUICK_LOAD, "saves", "Quick-load", [{"key": KEY_F9}], ""],
	[DIALOGUE_CONTINUE, "conversation", "Skip the line / continue",
		[{"key": KEY_ENTER}, {"key": KEY_SPACE}], "keypad"],
	[SKIP_CUTSCENE, "conversation", "Skip the whole cutscene (press twice)", [{"key": KEY_ESCAPE}], "locked"],
	[DIALOGUE_HISTORY, "conversation", "Show or hide what was said", [{"key": KEY_H}], ""],
	[&"dialogue_reply_1", "conversation", "Reply 1", [{"key": KEY_1}], "keypad"],
	[&"dialogue_reply_2", "conversation", "Reply 2", [{"key": KEY_2}], "keypad"],
	[&"dialogue_reply_3", "conversation", "Reply 3", [{"key": KEY_3}], "keypad"],
	[&"dialogue_reply_4", "conversation", "Reply 4", [{"key": KEY_4}], "keypad"],
	[&"dialogue_reply_5", "conversation", "Reply 5", [{"key": KEY_5}], "keypad"],
	[&"dialogue_reply_6", "conversation", "Reply 6", [{"key": KEY_6}], "keypad"],
	[&"dialogue_reply_7", "conversation", "Reply 7", [{"key": KEY_7}], "keypad"],
	[&"dialogue_reply_8", "conversation", "Reply 8", [{"key": KEY_8}], "keypad"],
	[&"dialogue_reply_9", "conversation", "Reply 9", [{"key": KEY_9}], "keypad"],
	[&"action_bar_1", "action bar", "Action bar slot 1", [{"key": KEY_1}], "keypad"],
	[&"action_bar_2", "action bar", "Action bar slot 2", [{"key": KEY_2}], "keypad"],
	[&"action_bar_3", "action bar", "Action bar slot 3", [{"key": KEY_3}], "keypad"],
	[&"action_bar_4", "action bar", "Action bar slot 4", [{"key": KEY_4}], "keypad"],
	[&"action_bar_5", "action bar", "Action bar slot 5", [{"key": KEY_5}], "keypad"],
	[&"action_bar_6", "action bar", "Action bar slot 6", [{"key": KEY_6}], "keypad"],
	[&"action_bar_7", "action bar", "Action bar slot 7", [{"key": KEY_7}], "keypad"],
	[&"action_bar_8", "action bar", "Action bar slot 8", [{"key": KEY_8}], "keypad"],
	[&"action_bar_9", "action bar", "Action bar slot 9", [{"key": KEY_9}], "keypad"],
	[&"action_bar_10", "action bar", "Action bar slot 10", [{"key": KEY_0}], "keypad"],
	[NEXT_TARGET, "combat", "Next enemy target (nearest to the camera first)", [{"key": KEY_F}], ""],
	[PREV_TARGET, "combat", "Previous enemy target", [{"key": KEY_F, "shift": true}], ""],
	[ATTACK_TARGET, "combat", "Attack the selected target", [{"key": KEY_ENTER}], "keypad"],
	[CLEAR_LAST_ORDER, "combat", "Remove the last queued order", [{"key": KEY_BACKSPACE}], ""],
	[CLEAR_ALL_ORDERS, "combat", "Clear every queued order", [{"key": KEY_BACKSPACE, "shift": true}], ""],
	[QUICK_ITEM_1, "combat", "Quick healing item (the chosen one)", [{"key": KEY_V}], ""],
	[QUICK_ITEM_2, "combat", "Quick stim (the chosen one)", [{"key": KEY_B}], ""],
	[QUICK_THROW, "combat", "Quick grenade (the chosen one)", [{"key": KEY_G}], ""],
	[QUICK_SHIELD, "combat", "Quick shield (the chosen energy shield)", [{"key": KEY_H}], ""],
	[SHOW_HIT_TERMS, "combat", "Hold: show the hovered character's effects and hit-chance reasons", [{"key": KEY_ALT}], "loose modkey"],
	[OPEN_BAR_PICKER, "combat", "Edit the action bar (pick the attacks and powers on it)", [{"key": KEY_Y}], ""],
	[PIN_ACTION_BAR, "combat", "Action bar and weapons out of combat", [{"key": KEY_X}], ""],
	[TOGGLE_STEALTH, "play", "Stealth mode on or off (needs Stealth ranks and a stealth field generator)", [{"key": KEY_Z}], ""],
	# The real minigames (ADR-0049): their own context, so A, D, W and Space clash with nothing in the world.
	[MINIGAME_STEER_LEFT, "minigame", "Swoop race: steer left", [{"key": KEY_A}, {"key": KEY_LEFT}], "loose"],
	[MINIGAME_STEER_RIGHT, "minigame", "Swoop race: steer right", [{"key": KEY_D}, {"key": KEY_RIGHT}], "loose"],
	[MINIGAME_FIRE, "minigame", "Swoop race: shift gear; turret: fire (also the left mouse button)", [{"key": KEY_SPACE}], "loose"],
	[MINIGAME_JUMP, "minigame", "Swoop race: jump (KotOR II)", [{"key": KEY_W}, {"key": KEY_UP}], "loose"],
	[DEBUG_TEXT, "debug", "Debug text", [{"key": KEY_F1}], ""],
	[DEBUG_TRACKS, "debug", "Glow, fade and light tracks", [{"key": KEY_F2}], ""],
	[DEBUG_DANGLY, "debug", "Swaying danglymeshes", [{"key": KEY_F3}], ""],
	[DEBUG_PRESENTATION, "debug", "Fade drawing", [{"key": KEY_F6}], ""],
	[DEBUG_LIGHTING_MODE, "debug", "Lighting mode", [{"key": KEY_F7}], ""],
	[DEBUG_LIGHTING_FX, "debug", "Lighting effects level", [{"key": KEY_F8}], ""],
	[DEBUG_SURFACES, "debug", "Surface materials", [{"key": KEY_F10}], ""],
	[DEBUG_WALKMESH, "debug", "Walkmesh", [{"key": KEY_1, "ctrl": true}], ""],
	[DEBUG_TRIGGERS, "debug", "Trigger polygons", [{"key": KEY_2, "ctrl": true}], ""],
	[DEBUG_LABELS, "debug", "Entity labels", [{"key": KEY_3, "ctrl": true}], ""],
	[DEBUG_PATH, "debug", "Planned path", [{"key": KEY_4, "ctrl": true}], ""],
	[DEBUG_CLICK_MOVE, "debug", "Floor click-to-move", [{"key": KEY_5, "ctrl": true}], ""],
	[DEBUG_MARKERS, "debug", "Entity markers", [{"key": KEY_6, "ctrl": true}], ""],
	[DEBUG_DAMAGE_NUMBERS, "debug", "Damage numbers", [{"key": KEY_7, "ctrl": true}], ""],
	[DEBUG_EMITTER_SPRITES, "debug", "Emitter sprites", [{"key": KEY_8, "ctrl": true}], ""],
]

## The original's keys (58b, from keymap.2da) as changes over MODERN: an action listed
## here takes these bindings (an empty list leaves it unbound); every other action keeps
## its Modern keys. The table is documented in frontends/godot/README.md ("Classic preset").
## The party screen is not in the original's key map: it takes N, the one letter the original
## leaves unused that Cotoroid does not use either (H is the dialogue history and quick shield).
## Stealth takes the original's G, so the quick grenade (Modern G) moves to Q, which the Classic camera
## keys (A and D) leave free.
const CLASSIC := {
	STRAFE_LEFT: [{"key": KEY_Z}],
	STRAFE_RIGHT: [{"key": KEY_C}],
	CAMERA_ROTATE_LEFT: [{"key": KEY_A}],
	CAMERA_ROTATE_RIGHT: [{"key": KEY_D}],
	WALK: [{"key": KEY_B}],
	OPEN_CHARACTER: [{"key": KEY_P}],
	OPEN_JOURNAL: [{"key": KEY_L}],
	OPEN_LOG: [{"key": KEY_J}],
	OPEN_PARTY: [{"key": KEY_N}],
	QUICK_SAVE: [{"key": KEY_F4}],
	QUICK_LOAD: [{"key": KEY_F5}],
	QUICK_ITEM_2: [{"key": KEY_T}],
	TOGGLE_STEALTH: [{"key": KEY_G}],
	QUICK_THROW: [{"key": KEY_Q}],
}

## The presets, in the order the Controls page lists them, and their names for the player.
const PRESETS: Array[String] = ["modern", "classic"]
const PRESET_LABELS := {"modern": "Modern", "classic": "Classic"}

## Binding slots per action (the Controls page shows two).
const SLOTS := 2

## Keys the frontend keeps for itself: nothing else can take them.
const RESERVED_KEYS: Array[int] = [KEY_ESCAPE]

# The live table (what `install` last put in the InputMap), the actions that match with
# extra modifiers held and the ones that also answer on the keypad twin of their key, and
# the preset the table came from. Static state of the frontend, not of the simulation.
static var _rows: Array = []
static var _loose := {}
static var _keypad := {}
static var _preset := "modern"


## Puts a table of rows (default: MODERN) into the InputMap, replacing every action this
## map ever installed. `preset_name` says where it came from ("modern", "classic", or
## "custom" for a table that is neither).
static func install(table_rows: Array = MODERN, preset_name := "") -> void:
	for row in _rows:
		if InputMap.has_action(row[0]):
			InputMap.erase_action(row[0])
	_rows = []
	_loose = {}
	_keypad = {}
	_preset = preset_name if preset_name != "" else ("modern" if table_rows == MODERN else "custom")
	for row in table_rows:
		var action: StringName = row[0]
		if InputMap.has_action(action):
			InputMap.erase_action(action)
		InputMap.add_action(action)
		_loose[action] = _flag(row, "loose")
		_keypad[action] = _flag(row, "keypad")
		_rows.append(row)
		_sync(action, row[3])


## Back to the Modern defaults.
static func reset() -> void:
	install(MODERN, "modern")


## Installs the defaults the first time anything asks (scenes that build one screen
## alone do not run module.gd).
static func ensure() -> void:
	if _rows.is_empty():
		install(MODERN, "modern")


## The rows of a preset ("modern" or "classic"), of the same shape as MODERN.
static func preset(preset_name: String) -> Array:
	if preset_name != "classic":
		return MODERN
	var out := []
	for row in MODERN:
		var copy: Array = (row as Array).duplicate()
		if CLASSIC.has(row[0]):
			copy[3] = CLASSIC[row[0]]
		out.append(copy)
	return out


## Installs a preset by name.
static func use_preset(preset_name: String) -> void:
	install(preset(preset_name), preset_name)


## The name of the preset the table started from ("modern" until something installs another).
static func current_preset() -> String:
	ensure()
	return _preset


## One action's bindings replaced (the settings screen's rebind).
static func rebind(action: StringName, bindings: Array) -> void:
	ensure()
	var i := _index_of(action)
	if i >= 0:
		_store(i, bindings)


## The live rows: [action, group, label, bindings, flags], for a settings screen. A
## binding that was cleared is an empty Dictionary (slot 1 can be empty while slot 2 is not).
static func table() -> Array:
	ensure()
	return _rows.duplicate()


# ---- queries ----

## True for a key event (press, release or echo) of `action`.
static func matches(event: InputEvent, action: StringName) -> bool:
	if not (event is InputEventKey):
		return false
	ensure()
	return event.is_action(action, not _loose.get(action, false))


## True for the first press of `action`'s key (not a release, not a key repeat).
static func pressed(event: InputEvent, action: StringName) -> bool:
	return event is InputEventKey and event.pressed and not event.echo and matches(event, action)


## The movement action a key event (press or release) belongs to, else &"".
static func movement_action(event: InputEvent) -> StringName:
	for action in MOVEMENT:
		if matches(event, action):
			return action
	return &""


## Tells `world` (`input_action(action, pressed)`) the real state of every movement action,
## from Godot's Input singleton, which keeps tracking keys while the tree is paused. A
## paused tree delivers no events to the module, so a key let go then (an area change
## under the loading screen) would otherwise stay held in the Rust adapter.
static func resync_movement(world: Object) -> void:
	ensure()
	for action in MOVEMENT:
		world.input_action(action, Input.is_action_pressed(action))


## The 1-based answer number of a conversation reply key, else 0.
static func reply_number(event: InputEvent) -> int:
	for i in DIALOGUE_REPLIES.size():
		if matches(event, DIALOGUE_REPLIES[i]):
			return i + 1
	return 0


## The action bar slot (1 to 10) a key press belongs to, else 0. A held Shift still counts (it
## queues an attack instead of replacing), Ctrl and Alt do not (Ctrl+1 is a debug toggle).
static func bar_slot(event: InputEvent) -> int:
	if not (event is InputEventKey) or not event.pressed or event.echo:
		return 0
	if event.ctrl_pressed or event.alt_pressed or event.meta_pressed:
		return 0
	ensure()
	for i in ACTION_BAR.size():
		if event.is_action(ACTION_BAR[i], false):
			return i + 1
	return 0


## A key event for `action`'s first binding (pressed or released), or null when it is unbound:
## the gamepad (gamepad.gd) presses an action's key through the normal input path, so every
## screen and rebind sees it as the keyboard.
static func key_event(action: StringName, is_pressed: bool) -> InputEventKey:
	ensure()
	var events := InputMap.action_get_events(action)
	if events.is_empty() or not (events[0] is InputEventKey):
		return null
	var ev := (events[0] as InputEventKey).duplicate() as InputEventKey
	ev.pressed = is_pressed
	return ev


## The first binding of `action` as text ("J", "Ctrl+1", "F5"), for hints and titles.
static func label(action: StringName) -> String:
	ensure()
	var events := InputMap.action_get_events(action)
	if events.is_empty() or not (events[0] is InputEventKey):
		return "(unbound)"
	return (events[0] as InputEventKey).as_text_keycode()


# ---- the gamepad: default layout and hints (controller interface; pad_input.gd, pad_glyphs.gd) ----

## Display-only pseudo-actions for the Force chord (hold LT, then A/B/X/Y): the Nth Force slot.
## They are not in the InputMap and not on the Controls page; combat_hud.gd answers the chord.
const FORCE_SLOTS: Array[StringName] = [&"force_slot_1", &"force_slot_2", &"force_slot_3", &"force_slot_4"]

## The default pad input of each action: {"button": JOY_BUTTON_*}, {"axis": JOY_AXIS_*} (a trigger),
## {"stick": "left"|"right"} or {"chord": [trigger axis, button]}. Xbox naming; other pads are
## positional. An action absent here has no pad input (`pad_input` returns {}).
const PAD := {
	ATTACK_TARGET: {"button": JOY_BUTTON_X},
	TACTICAL_PAUSE: {"button": JOY_BUTTON_BACK},
	NEXT_TARGET: {"button": JOY_BUTTON_RIGHT_SHOULDER},
	PREV_TARGET: {"button": JOY_BUTTON_LEFT_SHOULDER},
	NEXT_PARTY_MEMBER: {"button": JOY_BUTTON_Y},
	QUICK_ITEM_1: {"button": JOY_BUTTON_DPAD_UP},
	QUICK_ITEM_2: {"button": JOY_BUTTON_DPAD_RIGHT},
	QUICK_THROW: {"button": JOY_BUTTON_DPAD_LEFT},
	QUICK_SHIELD: {"chord": [JOY_AXIS_TRIGGER_RIGHT, JOY_BUTTON_DPAD_RIGHT]},
	OPEN_FORMS: {"chord": [JOY_AXIS_TRIGGER_LEFT, JOY_BUTTON_DPAD_UP]},
	CLEAR_LAST_ORDER: {"button": JOY_BUTTON_DPAD_DOWN},
	SHOW_HIT_TERMS: {"button": JOY_BUTTON_LEFT_STICK},
	CLOSE_PANEL: {"button": JOY_BUTTON_B},
	DIALOGUE_CONTINUE: {"button": JOY_BUTTON_A},
	SKIP_CUTSCENE: {"button": JOY_BUTTON_B},
	LOOT_TAKE_ALL: {"button": JOY_BUTTON_X},
	INVENTORY_PREV_MEMBER: {"button": JOY_BUTTON_Y},
	INVENTORY_PREV_TAB: {"axis": JOY_AXIS_TRIGGER_LEFT},
	INVENTORY_NEXT_TAB: {"axis": JOY_AXIS_TRIGGER_RIGHT},
	&"action_bar_1": {"chord": [JOY_AXIS_TRIGGER_RIGHT, JOY_BUTTON_A]},
	&"action_bar_2": {"chord": [JOY_AXIS_TRIGGER_RIGHT, JOY_BUTTON_B]},
	&"action_bar_3": {"chord": [JOY_AXIS_TRIGGER_RIGHT, JOY_BUTTON_X]},
	&"action_bar_4": {"chord": [JOY_AXIS_TRIGGER_RIGHT, JOY_BUTTON_Y]},
	&"force_slot_1": {"chord": [JOY_AXIS_TRIGGER_LEFT, JOY_BUTTON_A]},
	&"force_slot_2": {"chord": [JOY_AXIS_TRIGGER_LEFT, JOY_BUTTON_B]},
	&"force_slot_3": {"chord": [JOY_AXIS_TRIGGER_LEFT, JOY_BUTTON_X]},
	&"force_slot_4": {"chord": [JOY_AXIS_TRIGGER_LEFT, JOY_BUTTON_Y]},
	OPEN_INVENTORY: {"button": JOY_BUTTON_START},
	OPEN_CHARACTER: {"button": JOY_BUTTON_START},
	OPEN_JOURNAL: {"button": JOY_BUTTON_START},
	OPEN_ABILITIES: {"button": JOY_BUTTON_START},
	OPEN_LOG: {"button": JOY_BUTTON_START},
	OPEN_MAP: {"button": JOY_BUTTON_START},
	OPEN_PARTY: {"button": JOY_BUTTON_START},
	MINIGAME_STEER_LEFT: {"stick": "left"},
	MINIGAME_STEER_RIGHT: {"stick": "left"},
	MINIGAME_FIRE: {"button": JOY_BUTTON_A},
	MINIGAME_JUMP: {"button": JOY_BUTTON_X},
}

## Generic navigation hints (no key-map action): name -> [pad text, keyboard text]. `hint` and
## `nav_hint` answer these names too, so `UI.key_hints` can take them and follow the device.
const NAV := {
	&"ui_accept": ["A", "Enter"],
	&"ui_cancel": ["B", "Esc"],
	&"ui_updown": ["D-pad", "Up / Down"],
	&"ui_leftright": ["D-pad", "Left / Right"],
	&"ui_move": ["D-pad", "Tab"],
	&"ui_tabs": ["LB / RB", "Tab"],
	&"ui_recommend": ["X", "R"],
	&"ui_page": ["LB / RB", "PgUp / PgDn"],
}


## The default pad input of `action` ({} when it has none).
static func pad_default(action: StringName) -> Dictionary:
	return (PAD[action] as Dictionary).duplicate() if PAD.has(action) else {}


## The pad input of `action` now: the player's own button for a rebindable world action (the
## Controls page's Gamepad section; {} when they left it unbound), else the default.
static func pad_input(action: StringName) -> Dictionary:
	_pad_ensure()
	if _pad_over.has(action):
		var button: int = _pad_over[action]
		return {} if button < 0 else {"button": button}
	return pad_default(action)


# ---- rebinding the pad (Controls page, Gamepad section) ----
# Only the single-button world actions of PAD_REBINDABLE change; chords, the wheel, the screens and
# Start (the hub) stay fixed. The changes are kept in their own file (pad_path), as the button's
# index (-1: unbound), beside the key bindings' settings file.

## The world actions that take another pad button.
const PAD_REBINDABLE: Array[StringName] = [
	ATTACK_TARGET, NEXT_TARGET, PREV_TARGET, NEXT_PARTY_MEMBER, TACTICAL_PAUSE,
	QUICK_ITEM_1, QUICK_ITEM_2, QUICK_THROW, CLEAR_LAST_ORDER, SHOW_HIT_TERMS,
]

## The buttons a capture may take (not Start, which opens the hub; not the triggers, which are the chords).
const PAD_CAPTURABLE := [
	JOY_BUTTON_A, JOY_BUTTON_B, JOY_BUTTON_X, JOY_BUTTON_Y, JOY_BUTTON_LEFT_SHOULDER, JOY_BUTTON_RIGHT_SHOULDER,
	JOY_BUTTON_LEFT_STICK, JOY_BUTTON_RIGHT_STICK, JOY_BUTTON_BACK,
	JOY_BUTTON_DPAD_UP, JOY_BUTTON_DPAD_DOWN, JOY_BUTTON_DPAD_LEFT, JOY_BUTTON_DPAD_RIGHT,
]

const PAD_DEFAULT_PATH := "user://pad_bindings.cfg"

## Where the pad changes are kept; a smoke points it at a file of its own.
static var pad_path := PAD_DEFAULT_PATH
static var _pad_over := {}
static var _pad_loaded := false


static func pad_rebindable(action: StringName) -> bool:
	return PAD_REBINDABLE.has(action)


## The pad button (JOY_BUTTON_*) of a rebindable action now, -1 when unbound.
static func pad_button(action: StringName) -> int:
	return int(pad_input(action).get("button", -1))


## Gives `action` the pad button `button`. {ok, error, conflicts}: a button another rebindable
## action has is not taken (ok false, `conflicts` = [{action, label}], error ""); `pad_resolve`
## settles that. A button that cannot be taken gives an error text.
static func pad_assign(action: StringName, button: int) -> Dictionary:
	if not pad_rebindable(action):
		return {"ok": false, "error": "That action's pad button is fixed.", "conflicts": []}
	if button == JOY_BUTTON_START:
		return {"ok": false, "error": "Start opens the hub and cannot be assigned.", "conflicts": []}
	if not PAD_CAPTURABLE.has(button):
		return {"ok": false, "error": "That button cannot be assigned.", "conflicts": []}
	var conflicts := []
	for other in PAD_REBINDABLE:
		if other != action and pad_button(other) == button:
			conflicts.append({"action": other, "label": String(row_of(other)[2]) if not row_of(other).is_empty() else String(other)})
	if not conflicts.is_empty():
		return {"ok": false, "error": "", "conflicts": conflicts}
	_pad_set(action, button)
	return {"ok": true, "error": "", "conflicts": []}


## Settles a clash: "swap" gives the other action this one's button, "clear" unbinds the other.
static func pad_resolve(action: StringName, button: int, how: String) -> Dictionary:
	var held := pad_button(action)
	for other in PAD_REBINDABLE:
		if other != action and pad_button(other) == button:
			_pad_set(other, held if how == "swap" else -1)
	_pad_set(action, button)
	return {"ok": true, "error": ""}


static func pad_clear(action: StringName) -> void:
	if pad_rebindable(action):
		_pad_set(action, -1)


## The default button of `action` again. An action that has it meanwhile gets this one's button, so
## that no button has two.
static func pad_reset(action: StringName) -> void:
	if pad_rebindable(action):
		pad_resolve(action, int(pad_default(action).get("button", -1)), "swap")


static func pad_reset_all() -> void:
	_pad_ensure()
	_pad_over.clear()


## What differs from the defaults: {action name: button index, -1 for unbound}.
static func pad_changes() -> Dictionary:
	_pad_ensure()
	var out := {}
	for action in PAD_REBINDABLE:
		if _pad_over.has(action):
			out[String(action)] = int(_pad_over[action])
	return out


static func _pad_set(action: StringName, button: int) -> void:
	_pad_ensure()
	var default := int(pad_default(action).get("button", -1))
	if button == default:
		_pad_over.erase(action)
	else:
		_pad_over[action] = button


static func _pad_file() -> String:
	if pad_path == PAD_DEFAULT_PATH and DisplayServer.get_name() == "headless":
		return ""
	return pad_path


static func _pad_ensure() -> void:
	if not _pad_loaded:
		pad_load()


## Reads the pad changes (anything unknown or broken is dropped). Returns what was dropped.
static func pad_load() -> Array:
	_pad_loaded = true
	_pad_over = {}
	var problems := []
	var file := _pad_file()
	if file == "" or not FileAccess.file_exists(file):
		return problems
	var cfg := ConfigFile.new()
	if cfg.load(file) != OK:
		return ["pad bindings file unreadable: defaults used"]
	for name in cfg.get_section_keys("pad"):
		var action := StringName(name)
		var value: Variant = cfg.get_value("pad", name)
		if not pad_rebindable(action) or typeof(value) != TYPE_INT or not (int(value) == -1 or PAD_CAPTURABLE.has(int(value))):
			problems.append("pad/%s: not a pad binding" % name)
			continue
		_pad_over[action] = int(value)
	# Two actions on one button: the defaults come back.
	var seen := {}
	for action in PAD_REBINDABLE:
		var button := pad_button(action)
		if button >= 0 and seen.has(button):
			problems.append("pad/%s: clashes with %s, defaults used" % [action, seen[button]])
			_pad_over.clear()
			break
		seen[button] = action
	return problems


## Writes the pad changes (the file is removed when there are none). Returns "" or the problem.
static func pad_save() -> String:
	_pad_ensure()
	var file := _pad_file()
	if file == "":
		return ""
	if _pad_over.is_empty():
		if FileAccess.file_exists(file):
			DirAccess.remove_absolute(file)
		return ""
	var cfg := ConfigFile.new()
	for name in pad_changes():
		cfg.set_value("pad", name, pad_changes()[name])
	var err := cfg.save(file)
	return "" if err == OK else "pad bindings not saved (error %d)" % err


## The text a hint shows for `action`: its pad glyph text ("X", "RT+A", "View") when the last input
## was a pad and the action has one, else the key label. Generic NAV names work too.
static func hint(action: StringName) -> String:
	var pad := _pad_now()
	if NAV.has(action):
		return String(NAV[action][0 if pad else 1])
	if pad:
		var text := PAD_GLYPHS.input_label(pad_input(action))
		if text != "":
			return text
	return label(action)


## The key placeholders the games' own texts hold ("<ActionUp>"), named after rows of the original's
## key map, in lowercase: [the action they are here, what a pad uses for it].
const TEXT_KEYS := {
	"actionup": [MOVE_FORWARD, "L Stick up"],
	"actiondown": [MOVE_BACK, "L Stick down"],
	"actionleft": [STRAFE_LEFT, "L Stick left"],
	"actionright": [STRAFE_RIGHT, "L Stick right"],
	"mgactionleft": [MINIGAME_STEER_LEFT, "L Stick left"],
	"mgactionright": [MINIGAME_STEER_RIGHT, "L Stick right"],
}

## Matches a placeholder in a text; the name is group 1.
static var _text_key: RegEx


## `text` with each key placeholder replaced by the key bound now, or by the pad's stick when the
## last input was a pad. A placeholder this map does not know stays as it is, with a warning.
static func fill_keys(text: String) -> String:
	if not text.contains("<"):
		return text
	if _text_key == null:
		_text_key = RegEx.create_from_string("<([A-Za-z]+)>")
	var out := ""
	var from := 0
	for m in _text_key.search_all(text):
		var known: Array = TEXT_KEYS.get(m.get_string(1).to_lower(), [])
		if known.is_empty():
			push_warning("keymap: no key for the placeholder %s in a text" % m.get_string())
			continue
		out += text.substr(from, m.get_start() - from)
		out += String(known[1]) if _pad_now() else label(known[0])
		from = m.get_end()
	return out + text.substr(from)


## The placeholder a conversation text may hold for the button that picks a reply (the Xbox's A).
const PICK_BUTTON := "<abutton>"


## A conversation's `text` with that placeholder replaced by what does it here: A on a pad, else the
## number key of reply `reply` (from 1), or the key that goes on for a line (0) and past the ninth.
static func fill_pick(text: String, reply := 0) -> String:
	if not text.containsn(PICK_BUTTON):
		return text
	var action := DIALOGUE_CONTINUE
	if not _pad_now() and reply >= 1 and reply <= DIALOGUE_REPLIES.size():
		action = DIALOGUE_REPLIES[reply - 1]
	return text.replacen(PICK_BUTTON, hint(action))


## Hint text for a generic navigation name (`ui_accept`, `ui_cancel`, `ui_updown`, `ui_leftright`,
## `ui_tabs`, `ui_page`): "A" / "Enter", "D-pad" / "Up / Down", "LB / RB" / "Tab".
static func nav_hint(name: StringName) -> String:
	return hint(name)


static func _pad_now() -> bool:
	var loop := Engine.get_main_loop()
	if not (loop is SceneTree):
		return false
	var node := (loop as SceneTree).root.get_node_or_null("PadInput")
	return node != null and bool(node.call("is_pad"))


# ---- the rules of the Controls page ----

## The row of `action` (an empty Array when there is none).
static func row_of(action: StringName) -> Array:
	ensure()
	var i := _index_of(action)
	return _rows[i] if i >= 0 else []


## Slot `slot` of `action` ({} when empty).
static func slot_binding(action: StringName, slot: int) -> Dictionary:
	var row := row_of(action)
	if row.is_empty() or slot < 0 or slot >= (row[3] as Array).size():
		return {}
	return row[3][slot]


## True for an action whose key is fixed (Esc: the menu and the cutscene skip).
static func is_locked(action: StringName) -> bool:
	var row := row_of(action)
	return row.is_empty() or _flag(row, "locked")


## True when the action may take Ctrl, Shift or Alt with its key (not movement, not conversation).
static func allows_modifiers(action: StringName) -> bool:
	var row := row_of(action)
	return not row.is_empty() and row[1] != "movement" and row[1] != "conversation"


## True when the action may be a modifier key on its own (Shift for "Hold to walk").
static func allows_modifier_key(action: StringName) -> bool:
	var row := row_of(action)
	return not row.is_empty() and _flag(row, "modkey")


static func is_modifier_key(code: int) -> bool:
	return code == KEY_SHIFT or code == KEY_CTRL or code == KEY_ALT or code == KEY_META


## Why `binding` cannot be given to `action` ("" when it can).
static func validate_binding(action: StringName, binding: Dictionary) -> String:
	var row := row_of(action)
	if row.is_empty():
		return "unknown action"
	if _flag(row, "locked"):
		return "%s is fixed" % row[2]
	if binding.is_empty() or int(binding.get("key", 0)) == 0:
		return "no key"
	var code := int(binding["key"])
	if RESERVED_KEYS.has(code):
		return "Esc is reserved for the menu and the cutscene skip"
	var has_mods: bool = binding.get("ctrl", false) or binding.get("shift", false) or binding.get("alt", false)
	if is_modifier_key(code):
		if not allows_modifier_key(action) or has_mods:
			return "%s alone can only be used for \"Hold to walk\"" % binding_text({"key": code})
		return ""
	if has_mods and not allows_modifiers(action):
		return "\"%s\" takes a single key, without Ctrl, Shift or Alt" % row[2]
	return ""


## A binding as text: "J", "Ctrl+1", "F5", "Shift".
static func binding_text(binding: Dictionary) -> String:
	if binding.is_empty():
		return ""
	var text := ""
	if binding.get("ctrl", false):
		text += "Ctrl+"
	if binding.get("shift", false):
		text += "Shift+"
	if binding.get("alt", false):
		text += "Alt+"
	return text + OS.get_keycode_string(int(binding["key"]) as Key)


## The binding a text names ("Ctrl+1"), or {} when it names none (a broken entry).
static func parse_binding(text: String) -> Dictionary:
	var binding := {}
	var rest := text.strip_edges()
	var again := true
	while again and rest.length() > 1:
		again = false
		for pair in [["ctrl+", "ctrl"], ["shift+", "shift"], ["alt+", "alt"]]:
			if rest.to_lower().begins_with(pair[0]) and rest.length() > String(pair[0]).length():
				binding[pair[1]] = true
				rest = rest.substr(String(pair[0]).length())
				again = true
	if rest == "":
		return {}
	var code := int(OS.find_keycode_from_string(rest)) & KEY_CODE_MASK
	if code == 0:
		return {}
	binding["key"] = code
	return binding


## The bindings of an action as texts, "" for a cleared slot, trailing empties dropped.
static func bindings_texts(bindings: Array) -> Array:
	var out := []
	for b in bindings:
		out.append(binding_text(b))
	while not out.is_empty() and out.back() == "":
		out.pop_back()
	return out


## Everything already bound that would clash with giving `binding` to slot `slot` of
## `action`, in the same context (the world, or a conversation): a list of
## {action, slot, label, text}. A key held with extra modifiers still triggers a movement
## binding of the same key (Shift+W walks forward), so that clashes; another action's
## Ctrl+W does not.
static func conflicts_for(action: StringName, slot: int, binding: Dictionary) -> Array:
	ensure()
	var out := []
	var ri := _index_of(action)
	if ri < 0 or binding.is_empty():
		return out
	for i in _rows.size():
		var row: Array = _rows[i]
		if _context(row) != _context(_rows[ri]):
			continue
		var bindings: Array = row[3]
		for s in bindings.size():
			var other: Dictionary = bindings[s]
			if other.is_empty():
				continue
			if i == ri:
				if s == slot or not _same(other, binding):
					continue
			elif not _overlap(_rows[ri], binding, row, other):
				continue
			out.append({"action": row[0], "slot": s, "label": row[2], "text": binding_text(other)})
	return out


## Every clash in the live table, as "action:slot|action:slot" (none for a valid table).
static func all_conflicts() -> Array:
	ensure()
	var seen := {}
	for row in _rows:
		var bindings: Array = row[3]
		for s in bindings.size():
			if (bindings[s] as Dictionary).is_empty():
				continue
			for c in conflicts_for(row[0], s, bindings[s]):
				var a := "%s:%d" % [row[0], s]
				var b := "%s:%d" % [c["action"], c["slot"]]
				seen["%s|%s" % [a, b] if a < b else "%s|%s" % [b, a]] = true
	return seen.keys()


## Gives `binding` to slot `slot` of `action`. {ok, error, conflicts}: nothing changes
## when it is refused (`error` says why) or when other bindings clash (`conflicts`, to be
## settled with `resolve`).
static func assign(action: StringName, slot: int, binding: Dictionary) -> Dictionary:
	var error := _slot_error(action, slot, binding)
	if error != "":
		return {"ok": false, "error": error, "conflicts": []}
	var conflicts := conflicts_for(action, slot, binding)
	if not conflicts.is_empty():
		return {"ok": false, "error": "", "conflicts": conflicts}
	_set_slot(action, slot, binding)
	return {"ok": true, "error": "", "conflicts": []}


## `assign` with the clashes settled: how = "swap" (the other action takes what this slot
## held, when that is a valid key for it; otherwise it is cleared) or "clear" (the other
## binding is cleared). Returns {ok, error, conflicts: []}.
static func resolve(action: StringName, slot: int, binding: Dictionary, how: String) -> Dictionary:
	var error := _slot_error(action, slot, binding)
	if error != "":
		return {"ok": false, "error": error, "conflicts": []}
	var old := slot_binding(action, slot)
	var conflicts := conflicts_for(action, slot, binding)
	_set_slot(action, slot, binding)
	var swapped := false
	for c in conflicts:
		if (how == "swap" and not swapped and not old.is_empty() and validate_binding(c["action"], old) == ""
				and conflicts_for(c["action"], c["slot"], old).is_empty()):
			_set_slot(c["action"], c["slot"], old)
			swapped = true
		else:
			_set_slot(c["action"], c["slot"], {})
	return {"ok": true, "error": "", "conflicts": []}


## Empties one slot. False for a fixed action.
static func clear_slot(action: StringName, slot: int) -> bool:
	if is_locked(action) or slot < 0 or slot >= SLOTS:
		return false
	_set_slot(action, slot, {})
	return true


## What differs from the current preset: {action name: [binding texts]} (an empty list is
## an action left unbound). This and the preset name are all that is persisted.
static func changes() -> Dictionary:
	ensure()
	var base := {}
	for row in preset(_preset):
		base[row[0]] = bindings_texts(row[3])
	var out := {}
	for row in _rows:
		if _flag(row, "locked"):
			continue
		var now := bindings_texts(row[3])
		if base.has(row[0]) and base[row[0]] == now:
			continue
		out[String(row[0])] = now
	return out


## Installs preset `preset_name` and applies `edits` ({action name: [binding texts]}, as
## `changes` makes them) over it, as read from the settings file. An unknown preset gives
## Modern; an entry that is broken (not a list of key names, an unknown or fixed action, a
## key the action cannot take) or that clashes with another binding is dropped and the
## action keeps the preset's keys. Returns what was dropped, one text per problem.
static func configure(preset_name: String, edits: Dictionary) -> Array:
	var problems := []
	var name := preset_name
	if not PRESETS.has(name):
		problems.append("unknown key preset '%s': Modern used" % name)
		name = "modern"
	use_preset(name)
	var base := {}
	for row in preset(name):
		base[row[0]] = row[3]
	var applied := {}
	for key in edits:
		var action := StringName(String(key))
		var i := _index_of(action)
		if i < 0 or _flag(_rows[i], "locked"):
			problems.append("keys/%s: not an action that can be changed" % key)
			continue
		var list: Variant = edits[key]
		if typeof(list) != TYPE_ARRAY or (list as Array).size() > SLOTS:
			problems.append("keys/%s: not a list of up to %d keys" % [key, SLOTS])
			continue
		var parsed := []
		var bad := ""
		for text in list:
			if typeof(text) != TYPE_STRING:
				bad = "not a key name"
				break
			if String(text) == "":
				parsed.append({})
				continue
			var binding := parse_binding(String(text))
			if binding.is_empty():
				bad = "'%s' is not a key" % text
				break
			bad = validate_binding(action, binding)
			if bad != "":
				break
			parsed.append(binding)
		if bad != "":
			problems.append("keys/%s: %s" % [key, bad])
			continue
		_store(i, parsed)
		applied[action] = true
	for _pass in applied.size() + 1:
		var involved := {}
		for pair in all_conflicts():
			for part in String(pair).split("|"):
				involved[StringName(part.get_slice(":", 0))] = true
		var reverted := false
		for action in applied.keys():
			if involved.has(action):
				_store(_index_of(action), base[action])
				applied.erase(action)
				problems.append("keys/%s: clashes with another binding, preset keys used" % action)
				reverted = true
		if not reverted:
			break
	return problems


# ---- internals ----

static func _flag(row: Array, flag: String) -> bool:
	return String(row[4]).contains(flag)


static func _index_of(action: StringName) -> int:
	for i in _rows.size():
		if _rows[i][0] == action:
			return i
	return -1


# The world's keys clash with one another; a conversation's keys with one another only
# (Space is the tactical pause outside a conversation and "continue" in one).
static func _context(row: Array) -> String:
	if row[1] == "conversation" or row[1] == "minigame":
		return row[1]
	return "world"


static func _mods(binding: Dictionary) -> int:
	return (1 if binding.get("ctrl", false) else 0) | (2 if binding.get("shift", false) else 0) | (4 if binding.get("alt", false) else 0)


static func _same(a: Dictionary, b: Dictionary) -> bool:
	return a["key"] == b["key"] and _mods(a) == _mods(b)


# The keypad twin of Enter and of the digits (the "keypad" flag of a row).
static func _twin(code: int) -> int:
	if code == KEY_ENTER:
		return KEY_KP_ENTER
	if code >= KEY_0 and code <= KEY_9:
		return KEY_KP_0 + (code - KEY_0)
	return 0


static func _forms(row: Array, binding: Dictionary) -> Array:
	var forms := [binding]
	if _flag(row, "keypad") and _twin(int(binding["key"])) != 0:
		var twin := binding.duplicate()
		twin["key"] = _twin(int(binding["key"]))
		forms.append(twin)
	return forms


# Whether one key press could trigger both bindings: the same key, and the same modifiers
# or a movement binding (it matches with extra modifiers held) whose modifiers the other has.
static func _overlap(row_a: Array, a: Dictionary, row_b: Array, b: Dictionary) -> bool:
	for fa in _forms(row_a, a):
		for fb in _forms(row_b, b):
			if fa["key"] != fb["key"]:
				continue
			var ma := _mods(fa)
			var mb := _mods(fb)
			if ma == mb:
				return true
			if _flag(row_b, "loose") and (ma & mb) == mb:
				return true
			if _flag(row_a, "loose") and (mb & ma) == ma:
				return true
	return false


static func _slot_error(action: StringName, slot: int, binding: Dictionary) -> String:
	ensure()
	if slot < 0 or slot >= SLOTS:
		return "no such slot"
	return validate_binding(action, binding)


# One slot changed in the live table and in the InputMap.
static func _set_slot(action: StringName, slot: int, binding: Dictionary) -> void:
	var i := _index_of(action)
	if i < 0:
		return
	var bindings: Array = (_rows[i][3] as Array).duplicate()
	while bindings.size() <= slot:
		bindings.append({})
	bindings[slot] = binding
	_store(i, bindings)


static func _store(i: int, bindings: Array) -> void:
	var trimmed := bindings.duplicate()
	while not trimmed.is_empty() and (trimmed.back() as Dictionary).is_empty():
		trimmed.pop_back()
	var row: Array = (_rows[i] as Array).duplicate()
	row[3] = trimmed
	_rows[i] = row
	_sync(row[0], trimmed)


static func _sync(action: StringName, bindings: Array) -> void:
	InputMap.action_erase_events(action)
	for binding in bindings:
		if (binding as Dictionary).is_empty():
			continue
		InputMap.action_add_event(action, _event(binding))
		if _keypad.get(action, false) and _twin(int(binding["key"])) != 0:
			var twin: Dictionary = (binding as Dictionary).duplicate()
			twin["key"] = _twin(int(binding["key"]))
			InputMap.action_add_event(action, _event(twin))


static func _event(binding: Dictionary) -> InputEventKey:
	var ev := InputEventKey.new()
	ev.keycode = binding["key"]
	ev.ctrl_pressed = binding.get("ctrl", false)
	ev.shift_pressed = binding.get("shift", false)
	ev.alt_pressed = binding.get("alt", false)
	return ev
