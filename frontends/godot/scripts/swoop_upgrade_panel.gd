# SPDX-License-Identifier: GPL-3.0-or-later
#
# The swoop upgrade screen (protocol v46, ADR-0066, KotOR II). A workspace screen
# (specs/ui-design-language.md section 6): the core opens it as its own modal context (a script's
# ShowSwoopUpgradeScreen sets PlayContext::SwoopUpgradeScreen) and the panel is shown exactly while
# the core says it is open; it goes with SwoopUpgradeScreenClosed.
#
# Three slots, one pane each: Engine, Accelerator and Frame. A pane names what the slot holds now
# and lists the parts that fit it (the stock part, which fits every slot, and the parts of the
# slot's own group): name, level, and the description under the name; the one equipped is marked and
# a part the party lacks is greyed and cannot be chosen. Presentation only: the core lists the parts,
# decides every fit and every refusal. Choosing a row sends EquipSwoopPart (the core takes the part
# from the pack and puts the one it replaces back) and the panel reads the view again when the core says something changed; a refusal shows in the footer in
# player words. Esc, the pad's back button and Close send CloseSwoopUpgradeScreen. The windowed
# scene holds the core's clock while the screen is open (CotoroidWorld.set_hold_clock_for_screens;
# a headless run does not). Nothing is shown during a conversation.
extends CanvasLayer

const KEYMAP := preload("res://scripts/keymap.gd")
const PAD_HUB := preload("res://scripts/pad_hub.gd")
const UI := preload("res://scripts/ui_kit.gd")
const TILE := preload("res://scripts/ui_tile.gd")

## The slots by the core's numbering: the part group each takes is the slot's own number.
const SLOT_NAMES := ["Engine", "Accelerator", "Frame"]

# Any object with the calls of CotoroidWorld it uses (a smoke passes a stand-in).
var world

var _root: Control
var _message: Label
var _close_button: Button
var _panes := []
var _seen := ""
var _opening_serial := -1
var _was_shown := false


func setup(w) -> void:
	world = w
	name = "SwoopUpgrade"
	# With the upgrade bench: above the HUD text and the item panels.
	layer = 8
	var made: Dictionary = UI.workspace("Upgrade swoop", close_screen)
	_root = made["root"]
	_root.visible = false
	add_child(_root)
	_close_button = made["close_button"]
	_message = made["message"]
	UI.key_hints(made["hints"], [[&"ui_updown", "Browse"], [&"ui_accept", "Fit part"], [KEYMAP.CLOSE_PANEL, "Close"]])
	var panes := HBoxContainer.new()
	panes.size_flags_vertical = Control.SIZE_EXPAND_FILL
	UI.gap(panes, 1.0)
	made["body"].add_child(panes)
	for i in SLOT_NAMES.size():
		_panes.append(_pane(panes, SLOT_NAMES[i]))


# One slot's pane: a heading over a scrolling well. Returns {head, equipped, list}.
func _pane(panes: Control, heading: String) -> Dictionary:
	var pane := VBoxContainer.new()
	pane.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.gap(pane, 0.25)
	pane.add_child(UI.section(heading))
	var equipped := UI.text("", "name", UI.GOLD, true)
	pane.add_child(equipped)
	var holder := PanelContainer.new()
	UI.frame(holder, UI.DEEP, UI.LINE, 1.0, 0.5, 0.3)
	holder.size_flags_vertical = Control.SIZE_EXPAND_FILL
	var scroll := ScrollContainer.new()
	scroll.follow_focus = true
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	var list := VBoxContainer.new()
	list.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.gap(list, 0.2)
	scroll.add_child(list)
	holder.add_child(scroll)
	pane.add_child(holder)
	panes.add_child(pane)
	return {"equipped": equipped, "list": list}


func panel_visible() -> bool:
	return _root != null and _root.visible


## Sends CloseSwoopUpgradeScreen; the core closes the screen and the panel goes with it.
func close_screen() -> int:
	return world.close_swoop_upgrade_screen()


## Sends EquipSwoopPart for part row `row` in slot `slot`; the core decides.
func equip(slot: int, row: int) -> int:
	return world.equip_swoop_part(slot, row)


func _process(_delta: float) -> void:
	if world == null or not world.has_module():
		return
	var wanted: bool = world.swoop_screen_open() and not world.dialogue_active()
	_root.visible = wanted
	PAD_HUB.hold(self, wanted)
	if not wanted:
		_seen = ""
		_opening_serial = -1
		_was_shown = false
		return
	var sig := "%d/%d" % [world.swoop_screen_serial(), world.swoop_change_serial()]
	if sig == _seen:
		return
	_fill()
	_seen = sig
	if not _was_shown:
		_was_shown = true
		_refocus.bind(_first_row()).call_deferred()


func _fill() -> void:
	var focused := get_viewport().gui_get_focus_owner()
	var refocus := ""
	if focused != null and focused.has_meta("key"):
		refocus = str(focused.get_meta("key"))
	var view: Dictionary = world.swoop_screen_view()
	var slots: Array = view.get("slots", [])
	var parts: Array = view.get("parts", [])
	for i in _panes.size():
		_fill_slot(i, _panes[i], slots, parts)
	var message := str(world.swoop_message())
	_message.text = _player_message(message)
	if refocus != "":
		_refocus.bind(_row_for(refocus)).call_deferred()


func _fill_slot(slot: int, pane: Dictionary, slots: Array, parts: Array) -> void:
	var list: VBoxContainer = pane["list"]
	UI.clear(list)
	var held := -1
	var held_level := 0
	for s in slots:
		if int(s["slot"]) == slot:
			held = int(s["equipped"])
			held_level = int(s["level"])
	var held_name := ""
	for p in parts:
		if int(p["row"]) == held:
			held_name = str(p["name"])
	(pane["equipped"] as Label).text = "%s (level %d)" % [held_name if held_name != "" else "Stock part", held_level] if held >= 0 else ""
	var any := false
	for p in parts:
		# The core's rule: the stock part (row 0) fits every slot, any other only its own group.
		if int(p["row"]) != 0 and int(p["group"]) != slot:
			continue
		any = true
		var row := int(p["row"])
		var on := row == held
		var owned: bool = on or bool(p["held"])
		var b = TILE.new("row")
		b.text = str(p["name"]) if str(p["name"]) != "" else "Part %d" % row
		b.sub = "Equipped" if on else (("Level %d" if owned else "Level %d, not owned") % int(p["level"]))
		b.disabled = not owned
		b.initial = b.text.substr(0, 1)
		b.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		UI.min_size(b, 0.0, 2.6)
		b.set_pressed_no_signal(on)
		b.set_meta("key", "part/%d/%d" % [slot, row])
		b.set_meta("row", row)
		b.set_meta("slot", slot)
		b.pressed.connect(equip.bind(slot, row))
		list.add_child(b)
		var desc := str(p["description"])
		if desc != "":
			b.tooltip_text = desc
			var d := UI.text(desc, "small", UI.DIM, true)
			d.name = "Description"
			list.add_child(d)
	if not any:
		list.add_child(UI.empty("No parts fit this slot"))


# The core's refusal, in player words ("" for none).
func _player_message(raw: String) -> String:
	if raw == "":
		return ""
	if raw.contains("wrong_slot"):
		return "That part does not fit this slot."
	if raw.contains("not_held"):
		return "You do not have that part."
	if raw.contains("not_listed"):
		return "That part is not available."
	if raw.contains("no_swoop_upgrade_screen"):
		return "The upgrade screen is not open."
	return "That part could not be fitted."


func _first_row() -> Control:
	for pane in _panes:
		for c in (pane["list"] as Node).find_children("*", "Button", true, false):
			if c.has_meta("key"):
				return c
	return _close_button


func _row_for(key: String) -> Control:
	for pane in _panes:
		for c in (pane["list"] as Node).find_children("*", "Button", true, false):
			if c.has_meta("key") and str(c.get_meta("key")) == key:
				return c
	return _first_row()


# Puts the focus back on a rebuilt row.
func _refocus(control: Control) -> void:
	UI.focus(control)


# Esc closes the screen (the core keeps it open until CloseSwoopUpgradeScreen is accepted).
# Keys come through `_unhandled_key_input` (the key handler of old, which tests call), the pad through `_unhandled_input`.
func _unhandled_key_input(event: InputEvent) -> void:
	_handle_unhandled(event)


func _unhandled_input(event: InputEvent) -> void:
	if not (event is InputEventKey):
		_handle_unhandled(event)


func _handle_unhandled(event: InputEvent) -> void:
	if panel_visible() and (PAD_HUB.cancel(event) or (event is InputEventKey and event.pressed and not event.echo and KEYMAP.matches(event, KEYMAP.CLOSE_PANEL))):
		close_screen()
		get_viewport().set_input_as_handled()
