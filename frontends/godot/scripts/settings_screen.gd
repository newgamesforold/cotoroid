# SPDX-License-Identifier: GPL-3.0-or-later
#
# The Settings screen's layout, apart from its wiring: a workspace (specs/ui-design-language.md
# section 6) with the pages down the left (General, Graphics, Audio, Combat, Controls) and the chosen
# page's rows in a scroll on the right: each setting is its label with its description under it in
# small text, and its control in a column at the right. Layout only: it reads values through a
# Callable and reports a change through another; the caller (the pause menu, or the main menu) does
# the rest and supplies the workspace's frame and its Close button.
# Later settings are rows of settings.gd's table. The Graphics page (63b) draws the "graphics/" rows,
# the Audio page (65) the "audio/" rows and the Combat page the "combat/" rows, each by its own
# `fill_*`; the Controls page (controls_page.gd, 58e) is laid out by controls_screen.gd inside the same
# frame (`page` and `scroll_list` below).
extends RefCounted

const UI := preload("res://scripts/ui_kit.gd")
const GRAPHICS := preload("res://scripts/settings_graphics.gd")
const AUDIO := preload("res://scripts/settings_audio.gd")
const SETTINGS := preload("res://scripts/settings.gd")

## The pages in the list, [key, label]. A page shows only when the caller gave it a way there.
const PAGES := [
	["general", "General"], ["graphics", "Graphics"], ["audio", "Audio"], ["combat", "Combat"], ["controls", "Controls"],
	["gamefiles", "Game files"],
]

## Sizes in units: the page list's width, a row's control column, a scroll's least height.
const LIST_WIDTH := 11.0
const CONTROL_WIDTH := 16.0
const SCROLL_HEIGHT := 12.0  # 16 overflowed the Controls page at 720p and 150%
const NOTE_WIDTH := 10.0
## A row's text starts this far in, so that it lines up with a checkbox's text.
const INDENT := 0.45


## The frame of a page of the Settings workspace, added to `body`: the page list on the left (a
## button per key of `pages`, a map of page key -> Callable, the current page chosen; and Back,
## which calls `on_back`) and a card on the right holding `heading` and `intro`. Returns
## {"card": the card's body, to add the rest to, "back": the Back button}.
static func page(body: VBoxContainer, current: String, heading: String, intro: String, pages: Dictionary, on_back: Callable) -> Dictionary:
	var panes := HBoxContainer.new()
	panes.name = "Panes"
	panes.size_flags_vertical = Control.SIZE_EXPAND_FILL
	UI.gap(panes, 1.0)
	body.add_child(panes)
	var side := VBoxContainer.new()
	side.name = "Pages"
	UI.gap(side, 0.25)
	UI.min_size(side, LIST_WIDTH)
	panes.add_child(side)
	for entry in PAGES:
		if not pages.has(entry[0]):
			continue
		var here: bool = entry[0] == current
		var tab := UI.tab(entry[1], (func() -> void: pass) if here else pages[entry[0]], here)
		tab.name = "%s_button" % entry[0]
		tab.alignment = HORIZONTAL_ALIGNMENT_LEFT
		if here:
			# The page you are on stays chosen when it is pressed again.
			tab.pressed.connect(tab.set_pressed_no_signal.bind(true))
		side.add_child(tab)
	var spacer := Control.new()
	spacer.size_flags_vertical = Control.SIZE_EXPAND_FILL
	side.add_child(spacer)
	var back := UI.button("Back", on_back)
	back.name = "%s_back" % current
	side.add_child(back)
	var made: Array = UI.card()
	made[0].name = "Page"
	made[0].size_flags_horizontal = Control.SIZE_EXPAND_FILL
	panes.add_child(made[0])
	made[1].add_child(UI.section(heading))
	if intro != "":
		var note := UI.text(intro, "small", Color(0, 0, 0, 0), true)
		UI.min_size(note, NOTE_WIDTH)
		made[1].add_child(note)
	made[1].add_child(UI.rule())
	return {"card": made[1], "back": back}


## A scrolling column of rows in `card`, returned. `scroll_name` names the scroll.
static func scroll_list(card: VBoxContainer, scroll_name := "") -> VBoxContainer:
	var scroll := ScrollContainer.new()
	if scroll_name != "":
		scroll.name = scroll_name
	scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	scroll.follow_focus = true
	UI.min_size(scroll, 0.0, SCROLL_HEIGHT)
	card.add_child(scroll)
	var list := VBoxContainer.new()
	list.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.gap(list, 0.4)
	scroll.add_child(list)
	return list


## Fills `body` with the General page: the table's rows that no other page draws. `table` is
## settings.gd's TABLE, `value_of(key)` the current value, `on_change(key, value)` is called when the
## player changes one, `on_controls()` opens the Controls page, `on_back()` returns to the pause
## menu, `on_graphics()`, `on_audio()` and `on_combat()` (optional) open those pages. Returns the
## first control, to focus.
static func fill(body: VBoxContainer, table: Array, value_of: Callable, on_change: Callable, on_controls: Callable, on_back: Callable, on_graphics := Callable(), on_audio := Callable(), on_combat := Callable(), on_gamefiles := Callable()) -> Control:
	var pages := {"general": on_back}
	if on_graphics.is_valid():
		pages["graphics"] = on_graphics
	if on_audio.is_valid():
		pages["audio"] = on_audio
	if on_combat.is_valid():
		pages["combat"] = on_combat
	pages["controls"] = on_controls
	if on_gamefiles.is_valid():
		pages["gamefiles"] = on_gamefiles
	var made := page(body, "general", "General", "Changes apply at once and are kept.", pages, on_back)
	var list := scroll_list(made["card"])
	var first: Control = null
	for row in table:
		var key: String = row[0]
		if GRAPHICS.is_graphics_key(key) or AUDIO.is_audio_key(key) or SETTINGS.is_combat_key(key) or SETTINGS.is_content_key(key) or SETTINGS.is_controls_key(key) or SETTINGS.is_hidden_key(key):
			continue
		var control: Control = null
		match String(row[2]):
			"bool":
				control = _check_row(list, row, value_of, on_change, "")
			"choice":
				var picker := _picker(row, key.replace("/", "_"), value_of, on_change)
				_row(list, row[1], row[4], picker)
				control = picker
			"slider":
				control = _slider_row(list, row, key.replace("/", "_"), value_of, on_change)["slider"]
		if first == null:
			first = control
	return first if first != null else made["back"]


## A labelled 0..100 slider row with its value beside it, for `row` (key, label, "slider", default,
## help). Returns {"slider", "refresh": re-reads the value without raising a change}.
static func _slider_row(list: Control, row: Array, control_name: String, value_of: Callable, on_change: Callable) -> Dictionary:
	var key: String = row[0]
	var slider := HSlider.new()
	slider.name = control_name
	slider.min_value = 0.0
	slider.max_value = 100.0
	slider.step = 1.0
	slider.value = float(value_of.call(key))
	slider.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	slider.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	UI.min_size(slider, 9.0)
	var shown := UI.text("%d" % int(slider.value), "body")
	shown.name = control_name + "_value"
	shown.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	UI.min_size(shown, 3.0)
	slider.value_changed.connect(func(v: float) -> void:
		shown.text = "%d" % int(v)
		on_change.call(key, int(v)))
	var refresh := func() -> void:
		slider.set_value_no_signal(float(value_of.call(key)))
		shown.text = "%d" % int(slider.value)
	var cell := HBoxContainer.new()
	UI.gap(cell, 0.5)
	cell.add_child(slider)
	cell.add_child(shown)
	_row(list, row[1], row[4], cell)
	return {"slider": slider, "refresh": refresh}


## Fills `body` with the Graphics page: the table's "graphics/" rows in a scrolling list.
## Returns {"first": the first control, to focus, "refresh": a Callable that re-reads every
## value into its control without raising a change (after a preset changed other rows)}.
## The controls are named after their keys ("graphics/aa" -> `graphics_aa`). `pages` is the page
## list's map of page key -> Callable (see `page`).
static func fill_graphics(body: VBoxContainer, table: Array, value_of: Callable, on_change: Callable, on_back: Callable, pages := {}) -> Dictionary:
	var made := page(body, "graphics", "Graphics",
		"Changes apply at once and are kept. Turn the preset down for a slower PC.", pages, on_back)
	var list := scroll_list(made["card"], "graphics_scroll")
	var first: Control = null
	var refreshers: Array = []
	for row in table:
		var key: String = row[0]
		if not GRAPHICS.is_graphics_key(key):
			continue
		var control_name := key.replace("/", "_")
		var control: Control = null
		match String(row[2]):
			"choice":
				var picker := _picker(row, control_name, value_of, on_change)
				refreshers.append(func() -> void: _select_option(picker, row[5], value_of.call(key)))
				_row(list, row[1], row[4], picker)
				control = picker
			"bool":
				var box := _check_row(list, row, value_of, on_change, control_name)
				refreshers.append(func() -> void: _set_check(box, bool(value_of.call(key))))
				control = box
			"slider":
				var made_slider := _slider_row(list, row, control_name, value_of, on_change)
				refreshers.append(made_slider["refresh"])
				control = made_slider["slider"]
		if first == null:
			first = control
	var refresh := func() -> void:
		for r in refreshers:
			r.call()
	# Alt+Enter changes the window mode while the page is open.
	var keys := (Engine.get_main_loop() as SceneTree).root.get_node_or_null(^"WindowKeys")
	if keys != null:
		keys.connect(&"changed", refresh)
		(made["back"] as Node).tree_exiting.connect(keys.disconnect.bind(&"changed", refresh), CONNECT_ONE_SHOT)
	return {"first": first if first != null else made["back"], "refresh": refresh}


## Fills `body` with the Audio page: one labelled slider (0 to 100 %, steps of 5) per
## "audio/" row. Returns the first slider, to focus. The sliders are named after their keys
## ("audio/music" -> `audio_music`), their percent labels `audio_music_value`.
static func fill_audio(body: VBoxContainer, table: Array, value_of: Callable, on_change: Callable, on_back: Callable, pages := {}) -> Control:
	var made := page(body, "audio", "Audio", "Changes apply at once and are kept.", pages, on_back)
	var list := scroll_list(made["card"])
	var first: Control = null
	for row in table:
		var key: String = row[0]
		if not AUDIO.is_audio_key(key):
			continue
		var control_name := key.replace("/", "_")
		var slider := HSlider.new()
		slider.name = control_name
		slider.min_value = 0.0
		slider.max_value = 100.0
		slider.step = 5.0
		slider.value = float(value_of.call(key))
		slider.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		slider.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		UI.min_size(slider, 9.0)
		var shown := UI.text("%d%%" % int(slider.value), "body")
		shown.name = control_name + "_value"
		shown.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
		UI.min_size(shown, 3.5)
		slider.value_changed.connect(func(v: float) -> void:
			shown.text = "%d%%" % int(v)
			on_change.call(key, int(v)))
		var cell := HBoxContainer.new()
		UI.gap(cell, 0.5)
		cell.add_child(slider)
		cell.add_child(shown)
		_row(list, row[1], row[4], cell)
		if first == null:
			first = slider
	return first if first != null else made["back"]


## Fills `body` with the Combat page: the table's "combat/" rows (checkboxes) in a scrolling
## list, each with its help line. Returns the first checkbox, to focus. The checkboxes are named
## after their keys ("combat/auto_next" -> `combat_auto_next`).
static func fill_combat(body: VBoxContainer, table: Array, value_of: Callable, on_change: Callable, on_back: Callable, pages := {}) -> Control:
	var made := page(body, "combat", "Combat",
		"Changes apply at once and are kept. The pauses work in the game window only.", pages, on_back)
	var list := scroll_list(made["card"], "combat_scroll")
	var first: Control = null
	for row in table:
		var key: String = row[0]
		if not SETTINGS.is_combat_key(key):
			continue
		var control: Control = null
		match String(row[2]):
			"bool":
				control = _check_row(list, row, value_of, on_change, key.replace("/", "_"))
			"choice":
				var picker := _picker(row, key.replace("/", "_"), value_of, on_change)
				_row(list, row[1], row[4], picker)
				control = picker
		if first == null:
			first = control
	return first if first != null else made["back"]


# ---- rows ----

# One setting: its label with the help under it on the left, `control` in the right-hand column.
static func _row(list: VBoxContainer, label: String, help: String, control: Control) -> void:
	var line := HBoxContainer.new()
	UI.gap(line, 1.0)
	var words := VBoxContainer.new()
	UI.gap(words, 0.1)
	words.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	words.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	var name_label := UI.text(label, "body", Color(0, 0, 0, 0), true)
	UI.min_size(name_label, NOTE_WIDTH)
	words.add_child(name_label)
	if help != "":
		var note := UI.text(help, "small", Color(0, 0, 0, 0), true)
		UI.min_size(note, NOTE_WIDTH)
		words.add_child(note)
	line.add_child(_indented(words))
	UI.min_size(control, CONTROL_WIDTH)
	control.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	line.add_child(control)
	line.add_child(UI.spacer(0.0))
	list.add_child(line)
	list.add_child(UI.rule())


# A yes or no setting: the checkbox is the row's label (its text), the mark sits in the right-hand
# column, and the help is under it. `control_name` names the checkbox (empty: unnamed).
static func _check_row(list: VBoxContainer, row: Array, value_of: Callable, on_change: Callable, control_name: String) -> CheckBox:
	var key: String = row[0]
	var box := CheckBox.new()
	if control_name != "":
		box.name = control_name
	box.text = row[1]
	box.layout_direction = Control.LAYOUT_DIRECTION_RTL
	box.alignment = HORIZONTAL_ALIGNMENT_RIGHT
	box.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	# The label stays the text colour when it is checked: gold is for the chosen, not for "on".
	for state in ["font_pressed_color", "font_hover_pressed_color"]:
		box.add_theme_color_override(state, UI.TEXT)
	box.add_theme_font_override("font", UI.font(500.0, 0.2))
	box.button_pressed = bool(value_of.call(key))
	box.toggled.connect(func(on: bool) -> void: on_change.call(key, on))
	var line := HBoxContainer.new()
	UI.gap(line, 1.0)
	line.add_child(box)
	line.add_child(UI.spacer(0.0))
	list.add_child(line)
	if String(row[4]) != "":
		var note := UI.text(row[4], "small", Color(0, 0, 0, 0), true)
		UI.min_size(note, NOTE_WIDTH)
		list.add_child(_indented(note))
	list.add_child(UI.rule())
	return box


# `control` with the row's indent before it.
static func _indented(control: Control) -> Control:
	var holder := HBoxContainer.new()
	UI.gap(holder, 0.0)
	holder.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	holder.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	holder.add_child(UI.spacer(INDENT))
	control.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	holder.add_child(control)
	return holder


static func _set_check(box: CheckBox, on: bool) -> void:
	box.set_pressed_no_signal(on)


# A drop-down of a "choice" row, set to the row's current value.
static func _picker(row: Array, control_name: String, value_of: Callable, on_change: Callable) -> OptionButton:
	var key: String = row[0]
	var options: Array = row[5]
	var picker := OptionButton.new()
	picker.name = control_name
	for i in options.size():
		picker.add_item(options[i][1], i)
	_select_option(picker, options, value_of.call(key))
	picker.item_selected.connect(func(index: int) -> void: on_change.call(key, options[index][0]))
	return picker


static func _select_option(picker: OptionButton, options: Array, current: Variant) -> void:
	for i in options.size():
		if typeof(options[i][0]) == typeof(current) and options[i][0] == current:
			picker.select(i)
			return
