# SPDX-License-Identifier: GPL-3.0-or-later
#
# The Map screen (ADR-0048, specs/area-map.md, key M). A workspace screen
# (specs/ui-design-language.md section 6): the area's map on the left, its notes on the right.
# Presentation only: everything comes from CotoroidWorld.area_map. Opening it holds the core's
# clock like the journal; the map key, Esc or Close shuts it. The scene (module.gd) opens it when
# nothing else is open and no conversation is going.
#
# Rapid transit (ADR-0048 amendment 1): the button in the top bar is the original's
# return button. A script shows it and names it ("Return to Hideout", "Transit Back"), so label,
# enabled come from CotoroidWorld.area_map's return_* keys. v0.2.0: the button is always shown,
# dimmed when the core's admission gate fails or the content hid it; pressing a dimmed button
# opens an OK-only modal with the refusal text, pressing a live one opens an OK/Cancel modal that
# always appears. OK closes the map and sends CotoroidWorld.rapid_transit; the core
# validates it and runs the content's script (a missing one is ignored).
extends CanvasLayer

const KEYMAP := preload("res://scripts/keymap.gd")
const PAD_HUB := preload("res://scripts/pad_hub.gd")
const UI := preload("res://scripts/ui_kit.gd")
const VIEW := preload("res://scripts/area_map_view.gd")

var world
var _root: Control
var _open := false
var _close_button: Button
var _view: Control
var _holder: AspectRatioContainer
var _name: Label
var _notes: VBoxContainer
var _none: Label
var _panes: Control
var _icons := {}
var _return: Button
var _confirm: Control
var _confirm_text: Label
var _refuse: Control
var _refuse_text: Label
var _yes: Button
var _no: Button
var _ok: Button
var _pending := -1
var _opening := -1

## A refused transit (the text is a sentence for the player; the map is already closed).
signal transit_refused(text: String)


func setup(w) -> void:
	world = w
	name = "MapPanel"
	# Above the HUD and the item panels, under the pause menu.
	layer = 9
	var made: Dictionary = UI.workspace("Map", close)
	_root = made["root"]
	_return = UI.button("", _press_return)
	_return.name = "Return"
	_return.alignment = HORIZONTAL_ALIGNMENT_CENTER
	_return.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_return.visible = true
	made["top"].add_child(_return)
	_close_button = made["close_button"]
	_root.visible = false
	add_child(_root)
	UI.key_hints(made["hints"], [[&"ui_updown", "Notes"], [&"ui_page", "Zoom"], [[KEYMAP.OPEN_MAP, KEYMAP.CLOSE_PANEL], "Close"]])
	_build_confirm()
	_none = UI.empty("This area has no map.")
	made["body"].add_child(_none)
	_panes = HBoxContainer.new()
	_panes.size_flags_vertical = Control.SIZE_EXPAND_FILL
	UI.gap(_panes, 1.0)
	made["body"].add_child(_panes)
	_holder = AspectRatioContainer.new()
	_holder.ratio = VIEW.DEFAULT_DOMAIN.x / VIEW.DEFAULT_DOMAIN.y
	_holder.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_holder.size_flags_stretch_ratio = 3.0
	_panes.add_child(_holder)
	_view = VIEW.new()
	_view.name = "MapView"
	_view.hoverable = true
	_view.world = world
	_view.mouse_filter = Control.MOUSE_FILTER_PASS
	_holder.add_child(_view)
	var card: Array = UI.card()
	card[0].size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_panes.add_child(card[0])
	_name = UI.text("", "name", UI.GOLD, true)
	card[1].add_child(_name)
	card[1].add_child(UI.section("Map notes"))
	var scroll := ScrollContainer.new()
	scroll.follow_focus = true
	scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	_notes = VBoxContainer.new()
	_notes.name = "Notes"
	_notes.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.gap(_notes, 0.25)
	scroll.add_child(_notes)
	card[1].add_child(scroll)


func is_open() -> bool:
	return _open


func open() -> bool:
	if _open or world == null or not world.has_module():
		return false
	if world.dialogue_active():
		return false
	# A script can turn the map off (KotOR II's `DisableMap`).
	if world.has_method("map_disabled") and world.map_disabled():
		return false
	_open = true
	world.input_release_all()
	world.set_inventory_open(true)
	PAD_HUB.hold(self, true)
	_root.visible = true
	_fill()
	_ask_open_script()
	return true


func close() -> void:
	if not _open:
		return
	_hide_confirm()
	_open = false
	world.set_inventory_open(false)
	_root.visible = false
	PAD_HUB.hold(self, false)


func toggle() -> void:
	if _open:
		close()
	else:
		open()


# The right stick pans the map and the triggers zoom it (RT in, LT out) while the pad is in use.
func _physics_process(delta: float) -> void:
	if not _open or _view == null or not _panes.visible or not PAD_HUB.using_pad():
		return
	var zoom_way := PAD_HUB.trigger_balance()
	if zoom_way != 0.0:
		_view.zoom_by(zoom_way * delta * 4.0)
	var stick := PAD_HUB.right_stick()
	if stick != Vector2.ZERO:
		_view.pan_by(stick * delta * 0.8)


func _fill() -> void:
	var map: Dictionary = world.area_map()
	var ok: bool = map.get("ok", false)
	_fill_return(map)
	_none.visible = not ok
	_panes.visible = ok
	UI.clear(_notes)
	if not ok:
		UI.focus.call_deferred(_close_button)
		return
	_view.zoom = 1.0
	_view.centre = Vector2(0.5, 0.5)
	_view.chosen_note = -1
	# The game's own domain sets the proportions of the picture (KotOR II is 2:1).
	var domain: Vector2 = VIEW.domain_of(map)
	_holder.ratio = domain.x / domain.y
	_view.show_map(map, UI.picture(str(map.get("picture", "")), _icons))
	_name.text = str(map.get("name", ""))
	var first_note: Control = null
	var notes: Array = map.get("notes", [])
	if notes.is_empty():
		_notes.add_child(UI.empty("No notes on the ground explored so far."))
	for i in notes.size():
		var note_tab := UI.tab(str(notes[i]["text"]), select_note.bind(i))
		note_tab.alignment = HORIZONTAL_ALIGNMENT_LEFT
		note_tab.clip_text = true
		note_tab.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		note_tab.tooltip_text = str(notes[i]["text"])
		_notes.add_child(note_tab)
		if i == 0:
			first_note = note_tab
	UI.focus.call_deferred(first_note if first_note != null else _close_button)


## Picks a note of the list: the map shows it in gold.
func select_note(index: int) -> void:
	_view.chosen_note = index
	_view.queue_redraw()
	var row := 0
	for b in _notes.get_children():
		if b is Button:
			(b as Button).set_pressed_no_signal(row == index)
			row += 1


# Keys come through `_unhandled_key_input` (the key handler of old, which tests call), the pad through `_unhandled_input`.
func _unhandled_key_input(event: InputEvent) -> void:
	_handle_unhandled(event)


func _unhandled_input(event: InputEvent) -> void:
	if not (event is InputEventKey):
		_handle_unhandled(event)


func _handle_unhandled(event: InputEvent) -> void:
	if not _open:
		return
	var pad := PAD_HUB.cancel(event)
	if pad or (event is InputEventKey and event.pressed and not event.echo):
		if (_confirm.visible or _refuse.visible) and (pad or KEYMAP.matches(event, KEYMAP.CLOSE_PANEL)):
			_hide_confirm()
			get_viewport().set_input_as_handled()
			return
		if pad or KEYMAP.matches(event, KEYMAP.CLOSE_PANEL) or KEYMAP.matches(event, KEYMAP.OPEN_MAP):
			close()
			get_viewport().set_input_as_handled()


# ------------------------------------------------------------------------ rapid transit ----

func _build_confirm() -> void:
	var made: Array = UI.modal(420.0)
	_confirm = made[0]
	_confirm.name = "TransitConfirm"
	_confirm.visible = false
	_root.add_child(_confirm)
	_confirm_text = UI.label("", UI.TEXT, true)
	made[1].add_child(_confirm_text)
	var row := HBoxContainer.new()
	UI.gap(row, 0.6)
	row.alignment = BoxContainer.ALIGNMENT_END
	made[1].add_child(row)
	_no = UI.button("Cancel", _hide_confirm)
	_no.name = "No"
	_no.alignment = HORIZONTAL_ALIGNMENT_CENTER
	row.add_child(_no)
	_yes = UI.primary("OK", _go)
	_yes.name = "Yes"
	row.add_child(_yes)
	# A refusal is a one-button modal (OK, no Cancel, no dispatch).
	var refuse: Array = UI.modal(420.0)
	_refuse = refuse[0]
	_refuse.name = "TransitRefusal"
	_refuse.visible = false
	_root.add_child(_refuse)
	_refuse_text = UI.label("", UI.TEXT, true)
	refuse[1].add_child(_refuse_text)
	var refuse_row := HBoxContainer.new()
	UI.gap(refuse_row, 0.6)
	refuse_row.alignment = BoxContainer.ALIGNMENT_END
	refuse[1].add_child(refuse_row)
	_ok = UI.primary("OK", _hide_confirm)
	_ok.name = "Ok"
	refuse_row.add_child(_ok)


## Shows, names and enables the button from the map dictionary. It is always
## visible; a button that cannot be used is dimmed, never hidden. OK and Cancel are the talk
## table's own words (strrefs 1580 and 1581), resolved at display time.
func _fill_return(map: Dictionary) -> void:
	_return.visible = true
	var label := str(map.get("return_label", ""))
	_return.text = label if label != "" else "Return"
	var enabled: bool = map.get("return_enabled", false)
	_return.modulate = Color(1, 1, 1, 1.0 if enabled else 0.5)
	_return.tooltip_text = ""
	_return.set_meta("enabled", enabled)
	_return.set_meta("query", str(map.get("return_query", "")))
	_return.set_meta("refusal", str(map.get("return_refusal_text", "")))
	_return.set_meta("reason", str(map.get("return_reason", "")))
	_yes.text = _talk(1580, "OK")
	_ok.text = _yes.text
	_no.text = _talk(1581, "Cancel")


func _talk(strref: int, fallback: String) -> String:
	if world != null and world.has_method("strref_text"):
		var t := str(world.strref_text(strref))
		if t != "":
			return t
	return fallback


func _press_return() -> void:
	if not _open:
		return
	if not bool(_return.get_meta("enabled", false)):
		# A single-button refusal; the body is the core's refusal text.
		_refuse_text.text = str(_return.get_meta("refusal", ""))
		_refuse.visible = true
		UI.focus(_ok)
		return
	# The confirmation always appears, even with an empty query.
	_confirm_text.text = str(_return.get_meta("query", ""))
	_confirm.visible = true
	UI.focus(_yes)


func _hide_confirm() -> void:
	_confirm.visible = false
	_refuse.visible = false


## Closes the map and asks the core for the transit (the core runs the content's script).
func _go() -> void:
	_hide_confirm()
	if world == null or not world.has_method("rapid_transit"):
		return
	close()
	_pending = world.rapid_transit()
	set_process(_pending >= 0)


func _process(_delta: float) -> void:
	if _opening >= 0:
		# The content's open script decides the button: read it once the core has applied the
		# command (the next frame while the map holds the clock), not before.
		var opened: Dictionary = world.rapid_transit_result(_opening)
		if str(opened.get("state", "pending")) != "pending":
			_opening = -1
			if _open:
				_fill_return(world.area_map())
	if _pending < 0:
		set_process(_opening >= 0)
		return
	var answer: Dictionary = world.rapid_transit_result(_pending)
	var state := str(answer.get("state", "pending"))
	if state == "pending":
		return
	_pending = -1
	set_process(_opening >= 0)
	if state == "refused":
		transit_refused.emit(str(answer.get("text", "")))


## Tells the core the map opened: the content's open script may show, name or hide the return
## button, so the button stays hidden until the core has answered (no stale first frame).
func _ask_open_script() -> void:
	if world == null or not world.has_method("map_opened"):
		return
	var id: int = world.map_opened()
	if id < 0:
		return
	_opening = id
	_return.visible = false
	set_process(true)
