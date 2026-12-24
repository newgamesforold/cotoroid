# SPDX-License-Identifier: GPL-3.0-or-later
#
# A drop-down with a search field, for the effects board's hero and enemy (smoke/effects_board.gd).
# The button shows the choice; pressing it opens a list under it with a search field that has the
# focus. Typing filters the list; Up/Down move, Enter or a click picks, Esc closes.
# `set_items([[text, id], ...])`, `select_id(id)`, signal `picked(id)`.
extends Button

const UI := preload("res://scripts/ui_kit.gd")

signal picked(id: int)

var _items: Array = []        # [text, id]
var _chosen := -1
var _popup: PopupPanel
var _search: LineEdit
var _list: ItemList


func _init() -> void:
	alignment = HORIZONTAL_ALIGNMENT_LEFT
	text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	clip_text = true
	focus_mode = Control.FOCUS_NONE
	pressed.connect(open)
	_popup = PopupPanel.new()
	_popup.add_theme_stylebox_override("panel", UI.box(UI.PANEL, UI.CYAN, 1.0, 6.0, 6))
	var box := VBoxContainer.new()
	_popup.add_child(box)
	_search = LineEdit.new()
	_search.placeholder_text = "Search"
	_search.clear_button_enabled = true
	_search.text_changed.connect(func(_t: String) -> void: _fill())
	_search.text_submitted.connect(func(_t: String) -> void: _pick_current())
	_search.gui_input.connect(_on_search_key)
	box.add_child(_search)
	_list = ItemList.new()
	_list.focus_mode = Control.FOCUS_NONE
	_list.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_list.custom_minimum_size = Vector2(0, 320)
	_list.item_clicked.connect(func(idx: int, _at: Vector2, _button: int) -> void: _pick(idx))
	box.add_child(_list)
	add_child(_popup)


## The choices: an array of [text, id].
func set_items(items: Array) -> void:
	_items = items
	_show_choice()


## Shows `id` as the choice (no signal).
func select_id(id: int) -> void:
	_chosen = id
	_show_choice()


func chosen_id() -> int:
	return _chosen


func item_count() -> int:
	return _items.size()


## Opens the list under the button, with the search field focused and cleared.
func open() -> void:
	_search.text = ""
	_fill()
	var at := get_screen_position() + Vector2(0, size.y)
	_popup.popup(Rect2i(Vector2i(at), Vector2i(int(maxf(size.x, 320.0)), 380)))
	_search.grab_focus()


func is_open() -> bool:
	return _popup.visible


## Filters by `query` and picks the first match (as typing and Enter do); false when none matches.
func pick_first(query: String) -> bool:
	_search.text = query
	_fill()
	if _list.item_count == 0:
		return false
	_pick(0)
	return true


func _show_choice() -> void:
	text = "Choose..."
	for it in _items:
		if int(it[1]) == _chosen:
			text = str(it[0]) + "  ▾"
			tooltip_text = str(it[0])
			return


func _fill() -> void:
	var q := _search.text.strip_edges().to_lower()
	_list.clear()
	for it in _items:
		if q != "" and not str(it[0]).to_lower().contains(q):
			continue
		var idx := _list.add_item(str(it[0]))
		_list.set_item_metadata(idx, int(it[1]))
		if int(it[1]) == _chosen:
			_list.select(idx)
	if not _list.is_anything_selected() and _list.item_count > 0:
		_list.select(0)
	if _list.is_anything_selected():
		_list.ensure_current_is_visible()


func _on_search_key(e: InputEvent) -> void:
	if not (e is InputEventKey and e.pressed):
		return
	var k := (e as InputEventKey).keycode
	if k == KEY_DOWN or k == KEY_UP:
		var n := _list.item_count
		if n == 0:
			return
		var cur := _list.get_selected_items()[0] if _list.is_anything_selected() else -1
		cur = clampi(cur + (1 if k == KEY_DOWN else -1), 0, n - 1)
		_list.select(cur)
		_list.ensure_current_is_visible()
		_search.accept_event()
	elif k == KEY_ESCAPE:
		_popup.hide()
		_search.accept_event()


func _pick_current() -> void:
	if _list.is_anything_selected():
		_pick(_list.get_selected_items()[0])


func _pick(idx: int) -> void:
	var id := int(_list.get_item_metadata(idx))
	_popup.hide()
	_chosen = id
	_show_choice()
	picked.emit(id)
