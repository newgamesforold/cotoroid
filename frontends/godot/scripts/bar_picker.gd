# SPDX-License-Identifier: GPL-3.0-or-later
#
# The action bar picker:
# a modal panel where the player chooses which attack, attack mode or Force power each of the
# current character's ten bar slots (keys 1 to 0) holds. Presentation only: it edits a layout
# that combat_bar.gd keeps and stores as a frontend preference (user://action_bars.cfg, not in
# saves), and the bar only chooses which already-legal command a key sends. The core still
# accepts or refuses the command, so nothing here decides an outcome.
#
# Top: the character's name and their ten slots, each with its key, picture and small text as on
# the bar. Below: what can go on it, in sections: Attacks (Attack and every attack mode the
# character has, marked when the weapon in hand does not fit it) and, only for a character who
# knows a power, Force: against enemies and Force: support. An entry already on the bar shows its
# key. An id sits on the bar once: putting it elsewhere moves it.
#
# Three ways to assign, all working:
#   1. Drag an entry onto a slot; drag one slot onto another to swap or move.
#   2. Click an entry, then a slot; or a slot, then an entry (a slot, then another slot, swaps).
#   3. Point at an entry and press the key of the slot it should go to.
# Right-click a slot, or drag it off the row, to clear it. "Reset to automatic" forgets the
# character's layout. Esc, the picker key or Close shuts it. A change is written when it is made
# and applies at once, in a fight too.
#
# Opening it holds the core's clock (CotoroidWorld.set_inventory_open, as the journal and the
# log do) and releases every held key. It edits the bar of the party leader; Tab (the next
# party member) is not wired here: taking control of another member is a command the held clock
# would not apply, so switch leader first.
extends CanvasLayer

const UI := preload("res://scripts/ui_kit.gd")
const KEYMAP := preload("res://scripts/keymap.gd")
const PAD_HUB := preload("res://scripts/pad_hub.gd")
const BAR := preload("res://scripts/combat_bar.gd")

const SECTIONS := [
	["attack", "Attacks"],
	["force_hostile", "Force: against enemies"],
	["force_support", "Force: support"],
]
const COLUMNS := 3
## The panel's width and the width inside its padding, in units.
const PANEL_UNITS := 58.0
const INNER_UNITS := 55.0
const HINT := "Drag a card onto a slot, or click a card then a slot, or point at a card and press the slot's key. Right-click a slot, or drag it off the row, to clear it."

# A CotoroidWorld (untyped so that a smoke can pass a stand-in).
var world
## Returns the combat HUD (null before it exists): the bar model, the leader's row, whether a
## fight is on.
var hud_of := Callable()

## The entry the pointer is over ("" for none): the slot keys assign it.
var hover_entry := ""
## The picked-up entry id, or the picked slot (0-based, -1 for none): the next click completes.
var selected_id := ""
var _focus_pending := false
var selected_slot := -1

var _open := false
var _root: Control
var _panel: PanelContainer
var _body: VBoxContainer
var _title: Label
var _slots_row: HBoxContainer
var _list: VBoxContainer
var _status: Label
var _hint: Label
var _reset: Button
var _sig := ""
var _recheck_hover := false

var _bar
var _leader := -1
var _key := ""
var _combat := false
var _name := ""
var _slots: Array = []
var _catalog: Array = []
var _slot_nodes: Array = []
var _entry_nodes := {}


## The full-window backdrop. Dropping a dragged slot anywhere that is not a slot clears it.
class Backdrop extends Control:
	var picker

	func _can_drop_data(_at: Vector2, data: Variant) -> bool:
		return picker.can_clear_by_drop(data)

	func _drop_data(_at: Vector2, data: Variant) -> void:
		picker.drop_off_row(data)


## One of the ten slots: a drag source and a drop target.
class SlotButton extends Button:
	var picker
	var index := 0

	func _get_drag_data(_at: Vector2) -> Variant:
		var data: Variant = picker.slot_drag_data(index)
		if data != null:
			set_drag_preview(picker.make_preview(data))
		return data

	func _can_drop_data(_at: Vector2, data: Variant) -> bool:
		return picker.can_drop_on_slot(index, data)

	func _drop_data(_at: Vector2, data: Variant) -> void:
		picker.drop_on_slot(index, data)


## A card in the list of what can go on the bar: a drag source; a slot dropped on it clears.
class EntryButton extends Button:
	var picker
	var id := ""

	func _get_drag_data(_at: Vector2) -> Variant:
		var data: Variant = picker.entry_drag_data(id)
		set_drag_preview(picker.make_preview(data))
		return data

	func _can_drop_data(_at: Vector2, data: Variant) -> bool:
		return picker.can_clear_by_drop(data)

	func _drop_data(_at: Vector2, data: Variant) -> void:
		picker.drop_off_row(data)


func setup(w, hud_getter: Callable) -> void:
	world = w
	hud_of = hud_getter
	name = "BarPicker"
	# With the other screens: above the HUD and the item panels, under the pause menu.
	layer = 9
	var backdrop := Backdrop.new()
	backdrop.picker = self
	_root = backdrop
	_root.set_anchors_preset(Control.PRESET_FULL_RECT)
	_root.mouse_filter = Control.MOUSE_FILTER_STOP
	_root.theme = UI.theme()
	_root.visible = false
	var dim := ColorRect.new()
	dim.color = UI.BODY_DIM
	dim.set_anchors_preset(Control.PRESET_FULL_RECT)
	dim.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_root.add_child(dim)
	var centre := CenterContainer.new()
	centre.set_anchors_preset(Control.PRESET_FULL_RECT)
	centre.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_root.add_child(centre)
	_panel = PanelContainer.new()
	_panel.name = "Panel"
	_panel.mouse_filter = Control.MOUSE_FILTER_PASS
	UI.frame(_panel, UI.DEEP, UI.LINE, 1.5, 0.9, 1.1)
	UI.min_size(_panel, PANEL_UNITS)
	centre.add_child(_panel)
	_body = VBoxContainer.new()
	_body.name = "Body"
	_body.mouse_filter = Control.MOUSE_FILTER_PASS
	UI.gap(_body, 0.55)
	_panel.add_child(_body)
	add_child(_root)
	UI.adopt(_root)


func is_open() -> bool:
	return _open


## Opens on the leader's bar. False when it cannot: it is open already, there is no world or HUD,
## or a conversation is going.
func open() -> bool:
	if _open or world == null or not world.has_module() or world.dialogue_active():
		return false
	if not _context():
		return false
	_open = true
	world.input_release_all()
	world.set_inventory_open(true)
	selected_id = ""
	selected_slot = -1
	hover_entry = ""
	_sig = ""
	_root.visible = true
	PAD_HUB.hold(self, true)
	refresh()
	_focus_pending = true
	_restore_focus.call_deferred("")
	return true


func close() -> void:
	if not _open:
		return
	_open = false
	world.set_inventory_open(false)
	_root.visible = false
	hover_entry = ""
	PAD_HUB.hold(self, false)
	var hud = hud_of.call() if hud_of.is_valid() else null
	if hud != null:
		hud.wake()


func _exit_tree() -> void:
	if _open and is_instance_valid(world):
		world.set_inventory_open(false)


func _process(_delta: float) -> void:
	if not _open:
		return
	refresh()
	if _recheck_hover:
		_recheck_hover = false
		var mouse := get_viewport().get_mouse_position()
		for id in _entry_nodes:
			if (_entry_nodes[id] as Control).get_global_rect().has_point(mouse):
				hover_entry = id


# ---- what is being edited ----

# Reads the leader and the bar model from the HUD. False when there is none.
func _context() -> bool:
	var hud = hud_of.call() if hud_of.is_valid() else null
	if hud == null:
		return false
	var row: Dictionary = hud.leader_row()
	if row.is_empty():
		return false
	_bar = hud.bar
	_leader = int(row["entity"])
	_key = BAR.character_key(row)
	_combat = hud.in_combat()
	_name = str(row.get("name", ""))
	if _name == "":
		_name = "Player" if bool(row.get("player", false)) else str(row.get("tag", ""))
	return true


## The ten slots as shown now (each a slot dictionary of combat_bar.gd).
func shown_slots() -> Array:
	return _slots


## Rebuilds the panel when what it shows has changed. Called every frame while open.
func refresh() -> void:
	if not _open or not _context():
		return
	_slots = _bar.ten(world, _leader, _key, _combat)
	_catalog = _bar.catalog(world, _key)
	var vp := get_viewport().get_visible_rect().size
	var sig := "%s|%d|%s|%d|%d|%d|%d|" % [_key, int(vp.y), selected_id, selected_slot, int(vp.x), 1 if _bar.is_custom(_key) else 0, int(UI.u)]
	for s in _slots:
		sig += "%s,%s,%s;" % [s["id"], s["enabled"], s["label"]]
	for e in _catalog:
		sig += "%s,%s,%s;" % [e["id"], e["fits"], e["enabled"]]
	if sig == _sig:
		return
	_sig = sig
	_rebuild(vp)


# ---- editing ----

## Puts entry `id` in slot `slot` (0-based).
func assign_to(slot: int, id: String) -> bool:
	if not _open or not _context():
		return false
	var ok: bool = _bar.assign(world, _leader, _key, slot, id, _combat)
	_edited()
	return ok


## Swaps slots `a` and `b` (a move when one is empty).
func swap_slots(a: int, b: int) -> bool:
	if not _open or not _context():
		return false
	var ok: bool = _bar.swap(world, _leader, _key, a, b, _combat)
	_edited()
	return ok


## Empties slot `slot`.
func clear_slot(slot: int) -> bool:
	if not _open or not _context():
		return false
	var ok: bool = _bar.clear_slot(world, _leader, _key, slot, _combat)
	_edited()
	return ok


## "Reset to automatic": forgets the character's layout.
func reset_to_automatic() -> void:
	if not _open or not _context():
		return
	_bar.reset_character(_key)
	_edited()


func _edited() -> void:
	selected_id = ""
	selected_slot = -1
	_sig = ""
	var hud = hud_of.call() if hud_of.is_valid() else null
	if hud != null:
		hud.wake()
	refresh()


## A click on a card.
func click_entry(id: String) -> void:
	if selected_slot >= 0:
		assign_to(selected_slot, id)
	elif selected_id == id:
		selected_id = ""
		_sig = ""
	else:
		selected_id = id
		_sig = ""


## A click on a slot.
func click_slot(index: int) -> void:
	if selected_id != "":
		assign_to(index, selected_id)
	elif selected_slot < 0:
		selected_slot = index
		_sig = ""
	elif selected_slot == index:
		selected_slot = -1
		_sig = ""
	else:
		swap_slots(selected_slot, index)


## A slot's key pressed while the pointer is over a card: the card goes there. False when the
## pointer is over none.
func press_slot_key(number: int) -> bool:
	if hover_entry == "" or number < 1 or number > BAR.MAX_KEYED:
		return false
	assign_to(number - 1, hover_entry)
	return true


# ---- drag and drop ----

func slot_drag_data(index: int) -> Variant:
	if index < 0 or index >= _slots.size() or _slots[index]["id"] == "":
		return null
	return {"bar_picker": true, "from": "slot", "index": index, "id": _slots[index]["id"]}


func entry_drag_data(id: String) -> Dictionary:
	return {"bar_picker": true, "from": "entry", "index": -1, "id": id}


func can_drop_on_slot(index: int, data: Variant) -> bool:
	if not (data is Dictionary) or not data.get("bar_picker", false):
		return false
	return not (data["from"] == "slot" and int(data["index"]) == index)


func drop_on_slot(index: int, data: Variant) -> void:
	if not can_drop_on_slot(index, data):
		return
	if data["from"] == "slot":
		swap_slots(int(data["index"]), index)
	else:
		assign_to(index, str(data["id"]))


func can_clear_by_drop(data: Variant) -> bool:
	return data is Dictionary and data.get("bar_picker", false) and data["from"] == "slot"


func drop_off_row(data: Variant) -> void:
	if can_clear_by_drop(data):
		clear_slot(int(data["index"]))


func make_preview(data: Dictionary) -> Control:
	var panel := PanelContainer.new()
	UI.frame(panel, UI.DEEP, UI.GOLD, 1.5, 0.45, 0.4)
	panel.mouse_filter = Control.MOUSE_FILTER_IGNORE
	panel.add_child(UI.text(_label_of(str(data["id"])), "body", UI.GOLD))
	return panel


func _label_of(id: String) -> String:
	for s in _slots:
		if s["id"] == id:
			return str(s["label"])
	for e in _catalog:
		if e["id"] == id:
			return str(e["label"])
	return id


# ---- input ----

# Keys come through `_unhandled_key_input` (the key handler of old, which tests call), the pad through `_unhandled_input`.
func _unhandled_key_input(event: InputEvent) -> void:
	_handle_unhandled(event)


func _unhandled_input(event: InputEvent) -> void:
	if not (event is InputEventKey):
		_handle_unhandled(event)


func _handle_unhandled(event: InputEvent) -> void:
	if not _open:
		return
	if PAD_HUB.cancel(event):
		# B puts a picked card or slot down first, then closes.
		if selected_id != "" or selected_slot >= 0:
			selected_id = ""
			selected_slot = -1
			refresh()
		else:
			close()
		get_viewport().set_input_as_handled()
		return
	if not (event is InputEventKey) or not event.pressed or event.echo:
		return
	if KEYMAP.matches(event, KEYMAP.CLOSE_PANEL) or KEYMAP.matches(event, KEYMAP.OPEN_BAR_PICKER):
		close()
	else:
		var number := KEYMAP.bar_slot(event)
		if number == 0:
			return
		press_slot_key(number)
	get_viewport().set_input_as_handled()


func _on_slot_gui_input(event: InputEvent, index: int) -> void:
	if event is InputEventMouseButton and event.pressed and event.button_index == MOUSE_BUTTON_RIGHT:
		if index < _slots.size() and _slots[index]["id"] != "":
			clear_slot(index)
		get_viewport().set_input_as_handled()


# After a rebuild the focus goes back to the control that had it (by name); on opening, to the first card, else
# the first slot, so the picker is usable from the pad alone.
func _restore_focus(keep: String) -> void:
	if not _open or not is_instance_valid(_root):
		return
	if keep == "" and not _focus_pending:
		return
	_focus_pending = false
	var target: Control = null
	if keep != "":
		target = _root.find_child(keep, true, false) as Control
	if target == null and not _entry_nodes.is_empty():
		target = _entry_nodes.values()[0] as Control
	if target == null and not _slot_nodes.is_empty():
		target = _slot_nodes[0] as Control
	UI.focus(target)


# ---- drawing ----

func _rebuild(vp: Vector2) -> void:
	var keep := UI.focused_name(_root)
	# The panel and its list keep inside the window: narrower or shorter than the design when the
	# window, at this unit, is too small for it (the slot row and the cards still set a floor).
	var wide := clampf(vp.x / float(UI.u) - 3.5, 50.0, PANEL_UNITS)
	UI.min_size(_panel, wide)
	var list_rows := clampf(vp.y / float(UI.u) - 21.0, 5.0, 13.0)
	for node in _body.get_children():
		_body.remove_child(node)
		node.queue_free()
	_slot_nodes = []
	_entry_nodes = {}

	var head := HBoxContainer.new()
	UI.gap(head, 0.8)
	_title = UI.text("Action bar", "title")
	head.add_child(_title)
	var who := UI.text(_name, "name")
	who.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	head.add_child(who)
	_body.add_child(head)

	_slots_row = HBoxContainer.new()
	_slots_row.name = "Slots"
	_slots_row.mouse_filter = Control.MOUSE_FILTER_PASS
	_slots_row.alignment = BoxContainer.ALIGNMENT_CENTER
	UI.gap(_slots_row, 0.3)
	_body.add_child(_slots_row)
	for i in _slots.size():
		var b := _slot_button(i)
		_slots_row.add_child(b)
		_slot_nodes.append(b)

	_status = UI.as_role(Label.new(), _status_text(), "small", UI.GOLD)
	_status.name = "Status"
	_body.add_child(_status)

	var scroll := ScrollContainer.new()
	scroll.follow_focus = true
	scroll.name = "Scroll"
	scroll.mouse_filter = Control.MOUSE_FILTER_PASS
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	UI.min_size(scroll, minf(INNER_UNITS, wide - 3.0), list_rows)
	_list = VBoxContainer.new()
	_list.name = "List"
	_list.mouse_filter = Control.MOUSE_FILTER_PASS
	_list.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.gap(_list, 0.35)
	scroll.add_child(_list)
	_body.add_child(scroll)
	for section in SECTIONS:
		_add_section(section[0], section[1])

	_hint = UI.as_role(Label.new(), HINT, "small", Color.TRANSPARENT, true)
	UI.min_size(_hint, minf(INNER_UNITS, wide - 3.0))
	_body.add_child(_hint)

	var buttons := HBoxContainer.new()
	buttons.mouse_filter = Control.MOUSE_FILTER_PASS
	UI.gap(buttons, 0.5)
	_reset = UI.button("Reset to automatic", reset_to_automatic)
	_reset.name = "Reset"
	_reset.disabled = not _bar.is_custom(_key)
	buttons.add_child(_reset)
	var spacer := Control.new()
	spacer.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	spacer.mouse_filter = Control.MOUSE_FILTER_IGNORE
	buttons.add_child(spacer)
	var close_button := UI.button(("Close (%s)" % KEYMAP.hint(KEYMAP.CLOSE_PANEL)) if UI.pad_node() != null and UI.pad_node().is_pad() else "Close (%s or Esc)" % KEYMAP.label(KEYMAP.OPEN_BAR_PICKER), close)
	close_button.name = "Close"
	close_button.alignment = HORIZONTAL_ALIGNMENT_CENTER
	buttons.add_child(close_button)
	_body.add_child(buttons)
	_recheck_hover = true
	_restore_focus.call_deferred(keep)


func _status_text() -> String:
	if selected_id != "":
		return "%s picked up: click a slot, or press its key." % _label_of(selected_id)
	if selected_slot >= 0:
		return "Slot %s picked: click a card, or another slot to swap." % KEYMAP.hint(KEYMAP.ACTION_BAR[selected_slot])
	return " "


# A slot or a card is a toggle in the kit's tab look: the picked one shows in the chosen state.
func _chosen_look(b: Button, picked: bool) -> void:
	b.theme_type_variation = "TabButton"
	b.toggle_mode = true
	b.set_pressed_no_signal(picked)


# One slot of the row: key badge, picture, small text; the whole button is the drop target.
func _slot_button(i: int) -> Button:
	var s: Dictionary = _slots[i]
	var b := SlotButton.new()
	b.picker = self
	b.index = i
	b.name = "slot_%d" % (i + 1)
	UI.min_size(b, 4.6, 5.4)
	b.clip_contents = true
	_chosen_look(b, i == selected_slot)
	var face := VBoxContainer.new()
	face.name = "Face"
	face.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	face.alignment = BoxContainer.ALIGNMENT_CENTER
	UI.gap(face, 0.0)
	face.mouse_filter = Control.MOUSE_FILTER_IGNORE
	b.add_child(face)
	var pic := TextureRect.new()
	pic.name = "Icon"
	pic.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	pic.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	UI.min_size(pic, 2.6, 2.6)
	pic.size_flags_horizontal = Control.SIZE_SHRINK_CENTER
	pic.mouse_filter = Control.MOUSE_FILTER_IGNORE
	pic.texture = _icon(str(s["icon"]))
	pic.visible = pic.texture != null
	face.add_child(pic)
	var caption := UI.as_role(Label.new(), str(s["label"]), "small", UI.TEXT, true)
	caption.name = "Caption"
	caption.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	caption.max_lines_visible = 2
	caption.mouse_filter = Control.MOUSE_FILTER_IGNORE
	face.add_child(caption)
	face.modulate.a = 1.0 if bool(s["enabled"]) else 0.45
	var key_name: String = KEYMAP.hint(KEYMAP.ACTION_BAR[i]) if InputMap.has_action(KEYMAP.ACTION_BAR[i]) else str((i + 1) % 10)
	var badge := UI.as_role(Label.new(), key_name, "small", UI.GOLD)
	badge.name = "Key"
	badge.position = Vector2(UI.u * 0.3, UI.u * 0.1)
	badge.mouse_filter = Control.MOUSE_FILTER_IGNORE
	b.add_child(badge)
	if s["id"] == "":
		b.modulate.a = 0.6
	b.pressed.connect(click_slot.bind(i))
	b.gui_input.connect(_on_slot_gui_input.bind(i))
	return b


func _add_section(section: String, title: String) -> void:
	var entries: Array = _catalog.filter(func(e: Dictionary) -> bool: return e["section"] == section)
	if entries.is_empty():
		return
	_list.add_child(UI.section(title))
	var grid := GridContainer.new()
	grid.columns = COLUMNS
	grid.mouse_filter = Control.MOUSE_FILTER_PASS
	grid.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	var gap := int(UI.u * 0.35)
	grid.add_theme_constant_override("h_separation", gap)
	grid.add_theme_constant_override("v_separation", gap)
	_list.add_child(grid)
	for e in entries:
		var card := _entry_button(e)
		grid.add_child(card)
		_entry_nodes[e["id"]] = card


func _entry_button(e: Dictionary) -> Button:
	var b := EntryButton.new()
	b.picker = self
	b.id = str(e["id"])
	b.name = "entry_%s" % str(e["id"]).replace(":", "_")
	b.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.min_size(b, 0.0, 3.5)
	b.clip_contents = true
	_chosen_look(b, b.id == selected_id)
	var row := HBoxContainer.new()
	row.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT, Control.PRESET_MODE_MINSIZE, int(UI.u * 0.3))
	UI.gap(row, 0.4)
	row.mouse_filter = Control.MOUSE_FILTER_IGNORE
	b.add_child(row)
	var pic := TextureRect.new()
	pic.name = "Icon"
	pic.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	pic.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	UI.min_size(pic, 2.3, 2.3)
	pic.mouse_filter = Control.MOUSE_FILTER_IGNORE
	pic.texture = _icon(str(e["icon"]))
	pic.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	row.add_child(pic)
	var texts := VBoxContainer.new()
	texts.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	texts.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	UI.gap(texts, 0.0)
	texts.mouse_filter = Control.MOUSE_FILTER_IGNORE
	row.add_child(texts)
	var name_label := UI.as_role(Label.new(), str(e["label"]), "body")
	name_label.name = "Name"
	name_label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	name_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	texts.add_child(name_label)
	var sub := UI.as_role(Label.new(), _sub_text(e), "small")
	sub.name = "Sub"
	sub.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	sub.mouse_filter = Control.MOUSE_FILTER_IGNORE
	texts.add_child(sub)
	var on_bar := _slot_of(b.id)
	if on_bar >= 0:
		var mark := UI.as_role(Label.new(), "On bar: %s" % KEYMAP.hint(KEYMAP.ACTION_BAR[on_bar]), "small", UI.GOLD)
		mark.name = "OnBar"
		mark.mouse_filter = Control.MOUSE_FILTER_IGNORE
		row.add_child(mark)
	if not bool(e["fits"]):
		row.modulate.a = 0.55
	b.pressed.connect(click_entry.bind(b.id))
	b.mouse_entered.connect(func() -> void: hover_entry = b.id)
	b.mouse_exited.connect(func() -> void:
		if hover_entry == b.id:
			hover_entry = "")
	return b


func _sub_text(e: Dictionary) -> String:
	if e["kind"] == "power":
		return "Force %d" % int(e["cost"])
	if not bool(e["fits"]):
		return "Not for the weapon in hand"
	if e["kind"] == "mode":
		return "Attack mode"
	return "Weapon attack"


# The slot (0-based) an id is on, or -1.
func _slot_of(id: String) -> int:
	for i in _slots.size():
		if _slots[i]["id"] == id:
			return i
	return -1


func _icon(path: String) -> Texture2D:
	var hud = hud_of.call() if hud_of.is_valid() else null
	if hud == null or path == "":
		return null
	return hud.icon_texture(path)
