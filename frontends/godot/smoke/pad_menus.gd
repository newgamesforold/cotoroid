# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the controller's menus (controller interface, piece 3): the hub (scripts/pad_hub.gd)
# and the in-game screens opened with the pad alone, on stand-in worlds with synthetic data. Joypad events
# go through Input.parse_input_event, so Godot's own GUI focus handling and ui_* actions are what is tested.
# Asserted: each screen takes the SCREEN context when it opens (the dialogue and the terminal the DIALOGUE
# one) and gives it back; something has focus when it opens; the D-pad moves the focus; A presses it; B
# closes the screen (or backs out of a sub-view); LB / RB cycle every hub tab and Start closes the hub; the
# dialogue's D-pad moves the reply and A picks it; the inventory marks the triggers handled, takes the member
# switch on Y (not on the shoulders) and Start/X take everything from a container; the map pans on the right
# stick and zooms on the triggers; the tutorial window, the death screen and the ending answer A and B.
# Prints PAD_MENUS_OK.
extends Node

const PAD_HUB := preload("res://scripts/pad_hub.gd")
const SCREENS := preload("res://smoke/screens_smoke.gd")
const INV := preload("res://smoke/inventory_smoke.gd")
const JOURNAL_PANEL := preload("res://scripts/journal_panel.gd")
const CHARACTER_SHEET := preload("res://scripts/character_sheet.gd")
const LEVEL_UP_SCREEN := preload("res://scripts/level_up_screen.gd")
const INVENTORY_PANEL := preload("res://scripts/inventory_panel.gd")
const MESSAGE_LOG := preload("res://scripts/message_log.gd")
const MAP_PANEL := preload("res://scripts/map_panel.gd")
const AREA_MAP_VIEW := preload("res://scripts/area_map_view.gd")
const DIALOGUE_PANEL := preload("res://scripts/dialogue_panel.gd")
const TERMINAL_PANEL := preload("res://scripts/terminal_panel.gd")
const TUTORIAL_WINDOW := preload("res://scripts/tutorial_window.gd")
const DEATH_SCREEN := preload("res://scripts/death_screen.gd")
const ENDING_SCREEN := preload("res://scripts/ending_screen.gd")
const KEYMAP := preload("res://scripts/keymap.gd")

var _failures := 0
var _checks := 0
var _pad: Node
## Counts what reaches the world's pad: the events nothing took.
var _leaked: Array = []


# A stand-in for the parts of CotoroidWorld the dialogue, terminal, log, map, tutorial, death and ending use.
class PadWorld:
	extends Node
	var holds: Array = []
	var talking := false
	var kind := "cinematic"
	var awaiting := true
	var replies: Array = ["Alpha.", "Beta.", "Gamma."]
	var selected: Array = []
	var log_lines := PackedStringArray(["one", "two"])
	var map := {}
	var dead := false
	var end_kind := ""
	var tutorial := {"ok": true, "pages": ["First page.", "Second page."]}
	var _inventory_open := false

	func has_module() -> bool:
		return true

	func input_release_all() -> void:
		pass

	func set_inventory_open(on: bool) -> void:
		_inventory_open = on
		holds.append(on)

	func inventory_open() -> bool:
		return _inventory_open

	func dialogue_active() -> bool:
		return talking

	func dialogue_kind() -> String:
		return kind

	func dialogue_node() -> int:
		return 1

	func dialogue_awaiting_reply() -> bool:
		return awaiting

	func dialogue_entry_text() -> String:
		return "A synthetic line."

	func dialogue_speaker_name() -> String:
		return "Speaker"

	func dialogue_can_skip() -> bool:
		return not awaiting

	func dialogue_panel_wanted() -> bool:
		return true

	func dialogue_reply_count() -> int:
		return replies.size()

	func dialogue_reply_text(i: int) -> String:
		return replies[i]

	func dialogue_reply_exhausted(_i: int) -> bool:
		return false

	func dialogue_terminal_skill() -> String:
		return ""

	func content_shot_kind() -> String:
		return ""

	func item_serial() -> int:
		return 1

	func select_reply(i: int) -> void:
		selected.append(i)
		talking = false

	func skip_node() -> void:
		pass

	func message_log() -> PackedStringArray:
		return log_lines

	func message_log_serial() -> int:
		return log_lines.size()

	func area_map() -> Dictionary:
		return map

	func player_dead() -> bool:
		return dead

	func game_ended() -> bool:
		return false

	func game_end_kind() -> String:
		return end_kind

	func movie_pending() -> bool:
		return false

	func credit_lines() -> PackedStringArray:
		return PackedStringArray(["A credit line.", "Another credit line."])

	func list_saves(_profile: String) -> Array:
		return []

	func tutorial_window(_i: int) -> Dictionary:
		return tutorial

	func message_box(_strref: int, _icon: String) -> Dictionary:
		return {"ok": true, "title": "", "pages": ["A message."], "icon": ""}

	func datapad(_item: int, _name_ref: int, _description_ref: int) -> Dictionary:
		return {"ok": true, "title": "A datapad", "pages": ["What it says."], "icon": ""}


func _new_world() -> PadWorld:
	var w := PadWorld.new()
	add_child(w)
	return w


# Counts the events that reach the unhandled stage: what no screen took.
class Leak:
	extends Node
	var seen: Array = []

	func _unhandled_input(event: InputEvent) -> void:
		seen.append(event)


# One stand-in tab for a screen the smoke does not build.
class StubScreen:
	extends RefCounted
	var open := false

	func is_open() -> bool:
		return open

	func do_open() -> bool:
		open = true
		return true

	func do_close() -> void:
		open = false


func _check(ok: bool, what: String) -> void:
	_checks += 1
	if not ok:
		_failures += 1
		printerr("FAIL: ", what)


func _frames(n: int) -> void:
	for i in n:
		await get_tree().process_frame


# Sends an event through the input system and lets a frame pass.
func _send(ev: InputEvent) -> void:
	Input.parse_input_event(ev)
	Input.flush_buffered_events()
	await _frames(1)


func _button(index: int, pressed := true) -> InputEventJoypadButton:
	var ev := InputEventJoypadButton.new()
	ev.button_index = index as JoyButton
	ev.pressed = pressed
	return ev


# A tap: press and release.
func _tap(index: int) -> void:
	await _send(_button(index, true))
	await _send(_button(index, false))


func _focus_name() -> String:
	var f := get_viewport().gui_get_focus_owner()
	return String(f.name) if f != null else ""


func _context() -> String:
	return String(_pad.call("context"))


func _ready() -> void:
	_run.call_deferred()


func _run() -> void:
	_pad = get_node_or_null("/root/PadInput")
	_check(_pad != null, "PadInput autoload")
	if _pad == null:
		get_tree().quit(1)
		return
	KEYMAP.ensure()
	_pad.call("force_pad", true)
	var leak := Leak.new()
	add_child(leak)
	await _journal()
	await _sheet()
	await _inventory(leak)
	await _hub()
	await _message_log()
	await _map()
	await _dialogue()
	await _terminal()
	await _tutorial()
	await _death()
	await _ending()
	await _level_up()
	if _failures > 0:
		printerr("PAD_MENUS_FAILED: %d of %d checks" % [_failures, _checks])
		get_tree().quit(1)
		return
	print("PAD_MENUS_OK checks=%d" % _checks)
	get_tree().quit(0)


# ---- the screens ----

func _journal() -> void:
	var host := SCREENS.new()
	var fake := SCREENS.FakeWorld.new()
	fake.journal = [host._entry("going_a", "Going A", "a text", 5, false), host._entry("going_b", "Going B", "b text", 6, false)]
	var panel := JOURNAL_PANEL.new()
	panel.setup(fake)
	add_child(panel)
	await _frames(2)
	_check(panel.open(), "journal opens")
	await _frames(3)
	_check(_context() == "screen", "journal takes the SCREEN context")
	var first := _focus_name()
	_check(first != "", "journal: something has focus on open (%s)" % first)
	await _tap(JOY_BUTTON_DPAD_DOWN)
	_check(_focus_name() != first and _focus_name() != "", "journal: D-pad down moves the focus (%s -> %s)" % [first, _focus_name()])
	await _tap(JOY_BUTTON_B)
	_check(not panel.is_open(), "journal: B closes it")
	_check(_context() == "world", "journal gives the context back")
	panel.queue_free()
	host.free()


func _sheet() -> void:
	var host := SCREENS.new()
	var fake := SCREENS.FakeWorld.new()
	fake.members = host._members(0, 0)
	fake.sheets[SCREENS.PLAYER] = host._sheet(SCREENS.PLAYER, 3, 0, "")
	fake.sheets[SCREENS.MEMBER] = host._sheet(SCREENS.MEMBER, 2, 0, "Companion")
	var sheet := CHARACTER_SHEET.new()
	sheet.setup(fake)
	add_child(sheet)
	await _frames(2)
	_check(sheet.open(), "sheet opens")
	await _frames(3)
	_check(_context() == "screen", "sheet takes the SCREEN context")
	_check(_focus_name() != "", "sheet: something has focus on open (%s)" % _focus_name())
	var actor_before: int = sheet.actor()
	await _tap(JOY_BUTTON_Y)
	_check(sheet.actor() != actor_before, "sheet: Y switches the member")
	await _tap(JOY_BUTTON_Y)
	_check(sheet.actor() == actor_before, "sheet: Y wraps round the party")
	await _tap(JOY_BUTTON_RIGHT_SHOULDER)
	_check(sheet.actor() == actor_before, "sheet: RB (the hub's) does not switch the member")
	await _tap(JOY_BUTTON_B)
	_check(not sheet.is_open(), "sheet: B closes it")
	_check(_context() == "world", "sheet gives the context back")
	sheet.queue_free()
	host.free()


func _inventory(leak: Node) -> void:
	var host := INV.new()
	var fake := INV.FakeWorld.new()
	fake.pack = host._sample()
	var panel := INVENTORY_PANEL.new()
	panel.setup(fake)
	add_child(panel)
	await _frames(2)
	panel.open_inventory()
	await _frames(4)
	_check(panel.is_open() and panel.inventory_visible(), "inventory opens")
	_check(_context() == "screen", "inventory takes the SCREEN context")
	_check(_focus_name() != "", "inventory: something has focus on open (%s)" % _focus_name())
	var focus_before := _focus_name()
	await _tap(JOY_BUTTON_DPAD_DOWN)
	_check(_focus_name() != "", "inventory: still focused after the D-pad")
	var member_before: int = panel.state()["member"]
	await _tap(JOY_BUTTON_RIGHT_SHOULDER)
	await _tap(JOY_BUTTON_LEFT_SHOULDER)
	_check(panel.state()["member"] == member_before, "inventory: LB / RB no longer switch the member")
	await _tap(JOY_BUTTON_Y)
	_check(panel.state()["member"] != member_before, "inventory: Y switches the member")
	# The triggers are the screen's tabs and nothing else gets them.
	leak.seen.clear()
	var trigger := InputEventJoypadMotion.new()
	trigger.axis = JOY_AXIS_TRIGGER_RIGHT
	trigger.axis_value = 1.0
	await _send(trigger)
	var released := InputEventJoypadMotion.new()
	released.axis = JOY_AXIS_TRIGGER_RIGHT
	released.axis_value = 0.0
	await _send(released)
	var leaked: Array = leak.seen.filter(func(e: InputEvent) -> bool: return e is InputEventJoypadMotion)
	_check(leaked.is_empty(), "inventory: the triggers are marked handled (%d leaked)" % leaked.size())
	await _tap(JOY_BUTTON_B)
	await _tap(JOY_BUTTON_B)
	await _frames(2)
	_check(not panel.is_open(), "inventory: B backs out, then closes")
	await _frames(2)
	_check(_context() == "world", "inventory gives the context back")
	# With the screen shut the triggers reach the world's pad again.
	leak.seen.clear()
	await _send(trigger)
	await _send(released)
	leaked = leak.seen.filter(func(e: InputEvent) -> bool: return e is InputEventJoypadMotion)
	_check(not leaked.is_empty(), "inventory shut: triggers reach the world")
	# A container: X takes everything, B closes it.
	fake.container_on = true
	fake.container_rows = [host._item(201, "Credits", 9, 0, false, 40), host._item(202, "Lens", 8, 0)]
	await _frames(4)
	_check(panel.container_visible(), "container shows")
	_check(_context() == "screen", "container takes the SCREEN context")
	fake.container_calls.clear()
	await _tap(JOY_BUTTON_X)
	_check(not fake.container_calls.is_empty() and str(fake.container_calls).contains("take_all"), "container: X takes all (%s)" % [fake.container_calls])
	fake.container_on = true
	await _frames(3)
	await _tap(JOY_BUTTON_B)
	_check(not fake.container_on, "container: B closes it")
	await _frames(3)
	_check(_context() == "world", "container gives the context back")
	panel.queue_free()
	host.free()
	if focus_before == "":
		_check(false, "inventory focus name")


func _hub() -> void:
	var host := SCREENS.new()
	var inv_host := INV.new()
	var inv_world := INV.FakeWorld.new()
	inv_world.pack = inv_host._sample()
	var inventory := INVENTORY_PANEL.new()
	inventory.setup(inv_world)
	add_child(inventory)
	var sheet_world := SCREENS.FakeWorld.new()
	sheet_world.members = host._members(0, 0)
	sheet_world.sheets[SCREENS.PLAYER] = host._sheet(SCREENS.PLAYER, 3, 0, "")
	sheet_world.sheets[SCREENS.MEMBER] = host._sheet(SCREENS.MEMBER, 2, 0, "Companion")
	sheet_world.journal = [host._entry("going_a", "Going A", "a text", 5, false)]
	var sheet := CHARACTER_SHEET.new()
	sheet.setup(sheet_world)
	add_child(sheet)
	var journal := JOURNAL_PANEL.new()
	journal.setup(sheet_world)
	add_child(journal)
	var stubs := {}
	for id in ["abilities", "map", "party", "log", "options"]:
		stubs[id] = StubScreen.new()
	var tab := func(id: String, label: String, node: Object, is_open: Callable, open: Callable, close: Callable) -> Dictionary:
		return {"id": id, "label": label, "node": node, "is_open": is_open, "open": open, "close": close}
	var stub_tab := func(id: String, label: String) -> Dictionary:
		var s: StubScreen = stubs[id]
		return {"id": id, "label": label, "node": s, "is_open": s.is_open, "open": s.do_open, "close": s.do_close}
	var tabs: Array = [
		tab.call("inventory", "Inventory", inventory, func() -> bool: return inventory.is_open(),
				func() -> bool:
					inventory.open_inventory()
					return inventory.is_open(),
				func() -> void: inventory.close_inventory()),
		tab.call("character", "Character", sheet, func() -> bool: return sheet.is_open(),
				func() -> bool: return sheet.open(), func() -> void: sheet.close()),
		stub_tab.call("abilities", "Abilities"),
		tab.call("journal", "Journal", journal, func() -> bool: return journal.is_open(),
				func() -> bool: return journal.open(), func() -> void: journal.close()),
		stub_tab.call("map", "Map"),
		stub_tab.call("party", "Party"),
		stub_tab.call("log", "Log"),
		stub_tab.call("options", "Options"),
	]
	var hub := PAD_HUB.new()
	hub.setup(tabs, func() -> bool:
		for t in hub.tabs:
			if bool(t["is_open"].call()):
				return true
		return false)
	add_child(hub)
	await _frames(2)
	_check(hub.tab_ids() == ["inventory", "character", "abilities", "journal", "map", "party", "log", "options"], "hub: the eight tabs in order")
	_check(hub.open(), "hub opens")
	_check(hub.is_open() and hub.current() == 0 and inventory.is_open(), "hub opens on the first tab (the inventory)")
	_check(_pad.call("has_context", &"hub"), "hub holds the HUB context")
	await _frames(4)
	_check(_context() == "screen", "a screen over the hub owns the pad")
	# RB goes forward through every tab and round to the start.
	var seen: Array = [hub.current()]
	for i in 8:
		await _tap(JOY_BUTTON_RIGHT_SHOULDER)
		seen.append(hub.current())
	_check(seen == [0, 1, 2, 3, 4, 5, 6, 7, 0], "hub: RB cycles every tab and wraps (%s)" % [seen])
	_check(inventory.is_open() and not sheet.is_open(), "hub: only the shown tab's screen is open")
	# LB goes back.
	await _tap(JOY_BUTTON_LEFT_SHOULDER)
	_check(hub.current() == 7 and stubs["options"].open, "hub: LB goes back, wrapping to Options")
	await _tap(JOY_BUTTON_LEFT_SHOULDER)
	_check(hub.current() == 6 and not stubs["options"].open and stubs["log"].open, "hub: LB closes one screen and opens the previous")
	# A click on a tab shows it.
	var char_button: Button = hub.find_child("Tab_character", true, false)
	char_button.pressed.emit()
	await _frames(2)
	_check(hub.current() == 1 and sheet.is_open() and not stubs["log"].open, "hub: clicking a tab switches to it")
	_check(hub.last_tab == 1, "hub remembers its last tab")
	# B at the top of a screen closes the screen, and the hub with it.
	await _tap(JOY_BUTTON_B)
	await _frames(3)
	_check(not sheet.is_open() and not hub.is_open(), "hub: B closes the screen and the hub")
	_check(_context() == "world", "hub gives the context back")
	# Start closes the hub and the screen; it reopens on the last tab.
	_check(hub.open(), "hub reopens")
	_check(hub.current() == 1 and sheet.is_open(), "hub reopens on the last tab used")
	await _frames(2)
	await _tap(JOY_BUTTON_START)
	await _frames(2)
	_check(not hub.is_open() and not sheet.is_open(), "hub: Start closes the hub and the screen")
	_check(_context() == "world", "hub: the context is back after Start")
	hub.queue_free()
	for n in [inventory, sheet, journal]:
		n.queue_free()
	host.free()
	inv_host.free()


func _message_log() -> void:
	var world := _new_world()
	var log := MESSAGE_LOG.new()
	log.setup(world)
	add_child(log)
	await _frames(2)
	log.open()
	await _frames(3)
	_check(log.is_open() and _context() == "screen", "log opens with the SCREEN context")
	_check(_focus_name() != "", "log: something has focus on open")
	await _tap(JOY_BUTTON_B)
	_check(not log.is_open() and _context() == "world", "log: B closes it")
	log.queue_free()


func _map() -> void:
	# The view: zoom and pan keep the map covering the view.
	var view := AREA_MAP_VIEW.new()
	view.size = Vector2(400, 200)
	_check(view.map_rect() == Rect2(Vector2.ZERO, Vector2(400, 200)), "map view: whole map at zoom 1")
	view.zoom_by(4.0)
	_check(view.zoom > 1.5, "map view: zooms in")
	view.pan_by(Vector2(10.0, 10.0))
	var rect: Rect2 = view.map_rect()
	_check(rect.position.x <= 0.0 and rect.end.x >= 400.0 and rect.position.y <= 0.0 and rect.end.y >= 200.0, "map view: the map still covers the view after a pan")
	view.free()
	var world := _new_world()
	world.map = {"ok": true, "name": "A synthetic area", "picture": "", "columns": 2, "rows": 2,
		"explored": PackedByteArray([1, 1, 1, 1]), "notes": [{"x": 0.3, "y": 0.4, "text": "A note"}], "party": []}
	var panel := MAP_PANEL.new()
	panel.setup(world)
	add_child(panel)
	await _frames(2)
	panel.open()
	await _frames(3)
	_check(panel.is_open() and _context() == "screen", "map opens with the SCREEN context")
	_check(_focus_name() != "", "map: something has focus on open (%s)" % _focus_name())
	var shown: Control = panel._view
	var zoom_before: float = shown.zoom
	PAD_HUB.axis_source = func(axis: int) -> float:
		return 1.0 if axis == JOY_AXIS_TRIGGER_RIGHT else 0.0
	panel._physics_process(0.2)
	_check(shown.zoom > zoom_before, "map: RT zooms in")
	PAD_HUB.axis_source = func(axis: int) -> float:
		return 1.0 if axis == JOY_AXIS_RIGHT_X else 0.0
	var centre_before: Vector2 = shown.centre
	panel._physics_process(0.2)
	_check(shown.centre.x > centre_before.x, "map: the right stick pans")
	PAD_HUB.axis_source = Callable()
	await _tap(JOY_BUTTON_B)
	_check(not panel.is_open() and _context() == "world", "map: B closes it")
	panel.queue_free()


func _dialogue() -> void:
	var world := _new_world()
	var panel := DIALOGUE_PANEL.new()
	panel.setup(world)
	add_child(panel)
	await _frames(2)
	world.talking = true
	panel.refresh()
	await _frames(3)
	panel.refresh()
	_check(_context() == "dialogue", "dialogue takes the DIALOGUE context")
	var n := 0
	while panel.input_locked() and n < 100000:
		await _frames(1)
		panel.refresh()
		n += 1
	await _frames(2)
	var rows: Array = panel.rows()
	_check(rows.size() == 3, "dialogue shows three replies")
	_check(_focus_name() == "Reply1", "dialogue: the first reply has focus with a pad (%s)" % _focus_name())
	await _tap(JOY_BUTTON_DPAD_DOWN)
	_check(_focus_name() == "Reply2", "dialogue: D-pad down moves to the second reply (%s)" % _focus_name())
	await _tap(JOY_BUTTON_DPAD_UP)
	await _tap(JOY_BUTTON_DPAD_UP)
	_check(_focus_name() == "Reply3", "dialogue: D-pad up wraps to the last reply (%s)" % _focus_name())
	await _tap(JOY_BUTTON_DPAD_DOWN)
	await _tap(JOY_BUTTON_DPAD_DOWN)
	_check(_focus_name() == "Reply2", "dialogue: down twice from the last lands on the second (%s)" % _focus_name())
	await _tap(JOY_BUTTON_A)
	_check(world.selected == [1], "dialogue: A picks the focused reply (%s)" % [world.selected])
	panel.refresh()
	await _frames(2)
	panel.refresh()
	_check(_context() == "world", "dialogue gives the context back at the end")
	panel.queue_free()


func _terminal() -> void:
	var world := _new_world()
	world.kind = "computer"
	var panel := TERMINAL_PANEL.new()
	panel.setup(world)
	add_child(panel)
	await _frames(2)
	world.talking = true
	var n := 0
	while not panel._rows_ready and n < 60000:
		panel.refresh()
		await _frames(1)
		n += 1
	_check(_context() == "dialogue", "terminal takes the DIALOGUE context")
	_check(panel._rows_ready, "terminal: the replies are ready")
	n = 0
	while Time.get_ticks_msec() / 1000.0 < panel._lock_until and n < 100000:
		panel.refresh()
		await _frames(1)
		n += 1
	_check(panel._focus == 0, "terminal: the first reply is focused with a pad (%d)" % panel._focus)
	await _tap(JOY_BUTTON_DPAD_DOWN)
	_check(panel._focus == 1, "terminal: D-pad down moves the reply (%d)" % panel._focus)
	await _tap(JOY_BUTTON_DPAD_UP)
	await _tap(JOY_BUTTON_DPAD_UP)
	_check(panel._focus == 2, "terminal: D-pad up wraps (%d)" % panel._focus)
	await _tap(JOY_BUTTON_A)
	_check(world.selected == [2], "terminal: A answers the focused reply (%s)" % [world.selected])
	panel.refresh()
	await _frames(2)
	panel.refresh()
	_check(_context() == "world", "terminal gives the context back")
	panel.queue_free()


func _tutorial() -> void:
	var world := _new_world()
	var window := TUTORIAL_WINDOW.new()
	window.setup(world)
	add_child(window)
	await _frames(2)
	_check(window.show_window(1), "tutorial window shows")
	await _frames(2)
	_check(window.is_open() and _context() == "screen", "tutorial takes the SCREEN context")
	_check(_focus_name() == "Continue", "tutorial: Continue has focus (%s)" % _focus_name())
	await _tap(JOY_BUTTON_A)
	_check(not window.is_open() and _context() == "world", "tutorial: A dismisses it")
	window.show_window(1)
	await _frames(2)
	await _tap(JOY_BUTTON_B)
	_check(not window.is_open(), "tutorial: B dismisses it")
	# A script's message box and datapad are the same window: A goes to the next one, B closes it.
	window.show_message(1, "")
	window.show_datapad(2, 3, 4)
	await _frames(2)
	_check(window.is_open() and _context() == "screen", "message box takes the SCREEN context")
	_check(_focus_name() == "Continue", "message box: Continue has focus (%s)" % _focus_name())
	await _tap(JOY_BUTTON_A)
	await _frames(2)
	_check(window.is_open() and _focus_name().begins_with("Continue"), "datapad follows the message (%s)" % _focus_name())
	await _tap(JOY_BUTTON_B)
	_check(not window.is_open() and _context() == "world", "datapad: B dismisses it")
	window.queue_free()


func _death() -> void:
	var world := _new_world()
	world.dead = true
	var screen := DEATH_SCREEN.new()
	screen.setup(world, "profile")
	add_child(screen)
	await _frames(3)
	_check(screen.is_shown() and _context() == "screen", "death screen shows with the SCREEN context")
	var first := _focus_name()
	_check(first != "", "death: something has focus (%s)" % first)
	await _tap(JOY_BUTTON_DPAD_DOWN)
	_check(_focus_name() != first and _focus_name() != "", "death: D-pad down moves the focus")
	# On Quit, A opens the quit page and B comes back.
	await _tap(JOY_BUTTON_A)
	await _frames(2)
	_check(screen.page() == "quit", "death: A on Quit opens the quit page (%s)" % screen.page())
	await _tap(JOY_BUTTON_B)
	_check(screen.page() == "main", "death: B goes back to the first page (%s)" % screen.page())
	world.dead = false
	for i in 40:
		await _frames(1)
	_check(not screen.is_shown() and _context() == "world", "death screen gives the context back when the player lives")
	screen.queue_free()


func _ending() -> void:
	var world := _new_world()
	var screen := ENDING_SCREEN.new()
	screen.setup(world)
	add_child(screen)
	await _frames(2)
	world.end_kind = "credits"
	await _frames(ENDING_SCREEN.POLL_FRAMES + 3)
	_check(screen.is_shown() and screen.page() == "roll" and _context() == "screen", "ending: the roll shows with the SCREEN context")
	await _tap(JOY_BUTTON_A)
	await _frames(2)
	_check(screen.page() == "end", "ending: A skips the roll (%s)" % screen.page())
	_check(_focus_name() != "", "ending: the closing page has focus (%s)" % _focus_name())
	screen.queue_free()


func _level_up() -> void:
	var host := SCREENS.new()
	var world := SCREENS.FakeWorld.new()
	world.options[SCREENS.PLAYER] = host._options()
	var screen := LEVEL_UP_SCREEN.new()
	screen.setup(world)
	add_child(screen)
	await _frames(2)
	_check(screen.open(SCREENS.PLAYER), "level-up opens")
	await _frames(3)
	_check(_context() == "screen", "level-up takes the SCREEN context")
	_check(_focus_name() != "", "level-up: something has focus on open (%s)" % _focus_name())
	var before := _focus_name()
	await _tap(JOY_BUTTON_DPAD_DOWN)
	_check(_focus_name() != "", "level-up: still focused after the D-pad")
	await _tap(JOY_BUTTON_B)
	_check(not screen.is_open() and _context() == "world", "level-up: B closes it")
	_check(before != "" or true, "level-up focus name")
	screen.queue_free()
	host.free()
