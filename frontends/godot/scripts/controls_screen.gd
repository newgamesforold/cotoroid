# SPDX-License-Identifier: GPL-3.0-or-later
#
# The Controls page's layout, apart from its wiring: a page of the Settings workspace
# (settings_screen.gd `page`: the page list on the left, a card on the right) that draws a model the
# wiring (controls_page.gd) hands it: the presets as a segmented choice, a status line, and the
# actions grouped under section headings, each a label with its two binding slots in a column on the
# right. Layout only: it reads no key map and changes nothing; a click is reported through the
# callbacks.
#
# The model (`refresh`):
#   presets   [[name, label, current]]          the preset buttons
#   status    String, status_error  bool        the line under the presets
#   groups    [{title, rows: [row]}]
#   row       {action, label, locked, slots: [{text, capturing}, {text, capturing}],
#              choice: {} or {note, other}}      a clash waits for Swap / Clear / Cancel
#   focus     [action, slot] (optional)          the slot button to focus after a rebuild
# The callbacks (`ctl`): on_preset(name), on_reset(), on_slot(action, slot),
# on_clear(action, slot), on_swap(), on_clear_other(), on_cancel_choice().
#
# The Gamepad section (below the key rows, in the Control system layout) draws the model's `pad`:
#   pad       {note, rows: [{action, label, text, capturing, is_default, choice: {} or {note, other}}],
#              fixed: [[label, glyph]]}
#   pad_focus StringName (optional)             the pad button to focus after a rebuild
# and the callbacks on_pad_slot(action), on_pad_reset(action), on_pad_reset_all(), on_pad_swap(),
# on_pad_clear_other(), on_pad_cancel().
extends RefCounted

const UI := preload("res://scripts/ui_kit.gd")
const SETTINGS_SCREEN := preload("res://scripts/settings_screen.gd")

## Sizes in units: a binding slot's button, the clear button, the "Fixed" tag, the gap above a group.
const SLOT_WIDTH := 10.0
const CLEAR_WIDTH := 2.4
const TAG_WIDTH := 3.5
const GROUP_GAP := 0.6


## Builds the frame in `body` and returns {first, presets, status, rows, scroll}: the
## containers `refresh` fills. `first` is the control to focus. `pages` is the page list's map of
## page key -> Callable (see settings_screen.gd `page`).
## `system` (optional) draws the Control system section above the key presets (branch
## action-camera): {"rows": the settings rows other than the style (sliders, checkboxes),
## "value_of": Callable(key), "on_change": Callable(key, value), "note": String}. The style's own
## choice is drawn by `refresh` from the model's `styles`.
static func fill(body: VBoxContainer, on_back: Callable, pages := {}, system := {}) -> Dictionary:
	var made := SETTINGS_SCREEN.page(body, "controls", "Controls",
		"Choose how the mouse works, then the keys. Click a key, then press the new one (Esc cancels). Each action has two keys.", pages, on_back)
	var card: VBoxContainer = made["card"]
	var style_tabs: HBoxContainer = null
	var style_note: Label = null
	if not system.is_empty():
		# The section, the presets and the key rows scroll together, so the page fits a small window
		# at a large interface scale; the status line stays in view under them.
		var list := SETTINGS_SCREEN.scroll_list(card)
		UI.gap(list, 0.3)
		var box := VBoxContainer.new()
		box.name = "control_system"
		UI.gap(box, 0.3)
		list.add_child(box)
		box.add_child(UI.section("Control system"))
		style_tabs = HBoxContainer.new()
		style_tabs.name = "control_system_choice"
		UI.gap(style_tabs, 0.0)
		box.add_child(style_tabs)
		style_note = UI.text("", "small", Color(0, 0, 0, 0), true)
		style_note.name = "control_system_blurb"
		UI.min_size(style_note, SETTINGS_SCREEN.NOTE_WIDTH)
		box.add_child(style_note)
		for row in system["rows"]:
			var control_name := String(row[0]).replace("/", "_")
			match String(row[2]):
				"slider":
					SETTINGS_SCREEN._slider_row(box, row, control_name, system["value_of"], system["on_change"])
				"bool":
					SETTINGS_SCREEN._check_row(box, row, system["value_of"], system["on_change"], control_name)
		if String(system.get("note", "")) != "":
			var note := UI.text(system["note"], "small", Color(0, 0, 0, 0), true)
			UI.min_size(note, SETTINGS_SCREEN.NOTE_WIDTH)
			box.add_child(note)
		list.add_child(UI.section("Key presets"))
		var key_presets := HBoxContainer.new()
		UI.gap(key_presets, 1.0)
		list.add_child(key_presets)
		var key_rows := VBoxContainer.new()
		key_rows.name = "key_rows"
		UI.gap(key_rows, 0.3)
		list.add_child(key_rows)
		list.add_child(UI.section("Gamepad"))
		var pad_note := UI.text("", "small", Color(0, 0, 0, 0), true)
		pad_note.name = "pad_note"
		UI.min_size(pad_note, SETTINGS_SCREEN.NOTE_WIDTH)
		list.add_child(pad_note)
		var pad_rows := VBoxContainer.new()
		pad_rows.name = "pad_rows"
		UI.gap(pad_rows, 0.3)
		list.add_child(pad_rows)
		var status_line := UI.text("", "small", UI.OK, true)
		UI.min_size(status_line, SETTINGS_SCREEN.NOTE_WIDTH)
		card.add_child(status_line)
		return {"first": made["back"], "presets": key_presets, "status": status_line, "rows": key_rows,
			"scroll": list.get_parent() as ScrollContainer, "styles": style_tabs, "style_note": style_note,
			"pad_rows": pad_rows, "pad_note": pad_note}
	var presets := HBoxContainer.new()
	UI.gap(presets, 1.0)
	card.add_child(presets)
	var status := UI.text("", "small", UI.OK, true)
	UI.min_size(status, SETTINGS_SCREEN.NOTE_WIDTH)
	card.add_child(status)
	var rows := SETTINGS_SCREEN.scroll_list(card)
	UI.gap(rows, 0.3)
	var scroll := rows.get_parent() as ScrollContainer
	return {"first": made["back"], "presets": presets, "status": status, "rows": rows, "scroll": scroll, "styles": style_tabs}


## Redraws the page from `model`. The scroll position is kept.
static func refresh(view: Dictionary, model: Dictionary, ctl: Dictionary) -> void:
	var presets: HBoxContainer = view["presets"]
	var status: Label = view["status"]
	var rows: VBoxContainer = view["rows"]
	var scroll: ScrollContainer = view["scroll"]

	var style_tabs: HBoxContainer = view.get("styles")
	if style_tabs != null:
		UI.clear(style_tabs)
		for style in model.get("styles", []):
			var style_tab := UI.tab(style[1], func() -> void: ctl["on_style"].call(style[0]), bool(style[2]))
			style_tab.name = "control_system_" + String(style[0])
			style_tabs.add_child(style_tab)
			if bool(style[2]) and view.get("style_note") != null:
				(view["style_note"] as Label).text = String(style[3]) if style.size() > 3 else ""

	UI.clear(presets)
	var choice := HBoxContainer.new()
	UI.gap(choice, 0.0)
	for preset in model["presets"]:
		var text: String = preset[1] + ("  (current)" if preset[2] else "")
		choice.add_child(UI.tab(text, func() -> void: ctl["on_preset"].call(preset[0]), bool(preset[2])))
	presets.add_child(choice)
	presets.add_child(UI.button("Reset to defaults", func() -> void: ctl["on_reset"].call()))

	status.text = model["status"]
	status.add_theme_color_override("font_color", UI.ERROR if model["status_error"] else UI.OK)

	# Hold the height while the rows are rebuilt so the scroll position is not clamped.
	var held := scroll.scroll_vertical
	rows.custom_minimum_size = Vector2(0.0, rows.size.y)
	UI.clear(rows)
	var focus_button: Button = null
	var focus: Array = model.get("focus", [])
	var first_group := true
	for group in model["groups"]:
		if not first_group:
			var gap := Control.new()
			UI.min_size(gap, 0.0, GROUP_GAP)
			rows.add_child(gap)
		first_group = false
		rows.add_child(UI.section(group["title"]))
		for row in group["rows"]:
			var made := _row(row, ctl)
			rows.add_child(made[0])
			if focus.size() == 2 and focus[0] == row["action"]:
				focus_button = made[1][focus[1]]
	_release.bind(rows, scroll, held).call_deferred()
	var pad_button := _refresh_pad(view, model, ctl, held)
	if focus_button != null:
		Callable(UI, "focus").bind(focus_button).call_deferred()
	elif pad_button != null:
		Callable(UI, "focus").bind(pad_button).call_deferred()


# The Gamepad section: the rebindable actions with their button, then the fixed layout. Returns the
# button to focus (the model's `pad_focus`), or null.
static func _refresh_pad(view: Dictionary, model: Dictionary, ctl: Dictionary, held: int) -> Button:
	var pad_rows: VBoxContainer = view.get("pad_rows")
	if pad_rows == null or not model.has("pad"):
		return null
	var pad: Dictionary = model["pad"]
	(view["pad_note"] as Label).text = String(pad["note"])
	pad_rows.custom_minimum_size = Vector2(0.0, pad_rows.size.y)
	UI.clear(pad_rows)
	var focus_button: Button = null
	for row in pad["rows"]:
		var action: StringName = row["action"]
		var box := VBoxContainer.new()
		UI.gap(box, 0.3)
		var line := HBoxContainer.new()
		UI.gap(line, 0.5)
		box.add_child(line)
		var label := UI.text(row["label"], "body")
		label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		label.clip_text = true
		line.add_child(label)
		var slot := UI.tab(row["text"] if row["text"] != "" else "(none)", func() -> void: ctl["on_pad_slot"].call(action), bool(row["capturing"]))
		slot.name = "pad_%s" % action
		slot.clip_text = true
		UI.min_size(slot, SLOT_WIDTH)
		line.add_child(slot)
		var reset := UI.button("x", func() -> void: ctl["on_pad_reset"].call(action), bool(row["is_default"]))
		reset.name = "pad_%s_reset" % action
		reset.alignment = HORIZONTAL_ALIGNMENT_CENTER
		reset.tooltip_text = "Back to the default button"
		UI.min_size(reset, CLEAR_WIDTH)
		line.add_child(reset)
		var tag := Control.new()
		UI.min_size(tag, TAG_WIDTH)
		line.add_child(tag)
		var choice: Dictionary = row["choice"]
		if not choice.is_empty():
			var note := UI.text(choice["note"], "small", UI.ERROR, true)
			UI.min_size(note, SETTINGS_SCREEN.NOTE_WIDTH)
			box.add_child(note)
			var choose := HBoxContainer.new()
			UI.gap(choose, 0.5)
			var swap := UI.button("Swap", func() -> void: ctl["on_pad_swap"].call())
			swap.name = "pad_swap"
			choose.add_child(swap)
			var clear_other := UI.button("Clear %s" % choice["other"], func() -> void: ctl["on_pad_clear_other"].call())
			clear_other.name = "pad_clear_other"
			choose.add_child(clear_other)
			var cancel := UI.button("Cancel", func() -> void: ctl["on_pad_cancel"].call())
			cancel.name = "pad_cancel"
			choose.add_child(cancel)
			box.add_child(choose)
		pad_rows.add_child(box)
		if model.get("pad_focus", &"") == action:
			focus_button = slot
	var reset_all := UI.button("Reset the gamepad buttons", func() -> void: ctl["on_pad_reset_all"].call())
	reset_all.name = "pad_reset_all"
	pad_rows.add_child(reset_all)
	pad_rows.add_child(UI.text("Fixed", "small", UI.DIM))
	for fixed in pad["fixed"]:
		var line := HBoxContainer.new()
		UI.gap(line, 0.5)
		var label := UI.text(fixed[0], "body", UI.DIM)
		label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		label.clip_text = true
		line.add_child(label)
		var caps := HBoxContainer.new()
		caps.name = "pad_fixed_caps"
		UI.gap(caps, 0.3)
		for glyph in String(fixed[1]).split(" / "):
			caps.add_child(UI.pad_cap(glyph, float(UI.u)))
		line.add_child(caps)
		pad_rows.add_child(line)
	_release.bind(pad_rows, view["scroll"], held).call_deferred()
	return focus_button


static func _release(rows: Control, scroll: ScrollContainer, held: int) -> void:
	if is_instance_valid(rows):
		rows.custom_minimum_size = Vector2.ZERO
	if is_instance_valid(scroll):
		scroll.scroll_vertical = held


# One action: [the row's control, [slot button 0, slot button 1]].
static func _row(row: Dictionary, ctl: Dictionary) -> Array:
	var box := VBoxContainer.new()
	UI.gap(box, 0.3)
	var line := HBoxContainer.new()
	UI.gap(line, 0.5)
	box.add_child(line)
	var name_label := UI.text(row["label"], "body", UI.DIM if row["locked"] else UI.TEXT)
	name_label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	name_label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	name_label.clip_text = true
	line.add_child(name_label)
	var buttons: Array = []
	for slot in row["slots"].size():
		var data: Dictionary = row["slots"][slot]
		var action: StringName = row["action"]
		var shown: String = data["text"] if data["text"] != "" else "(none)"
		var cell := HBoxContainer.new()
		UI.gap(cell, 0.25)
		var button := UI.tab(shown, func() -> void: ctl["on_slot"].call(action, slot), bool(data["capturing"]))
		button.disabled = row["locked"]
		button.clip_text = true
		UI.min_size(button, SLOT_WIDTH)
		button.name = "%s_%d" % [action, slot]
		cell.add_child(button)
		buttons.append(button)
		if row["locked"]:
			var fixed := Control.new()
			UI.min_size(fixed, CLEAR_WIDTH)
			cell.add_child(fixed)
		else:
			var clear := UI.button("x", func() -> void: ctl["on_clear"].call(action, slot), data["text"] == "" or data["capturing"])
			clear.alignment = HORIZONTAL_ALIGNMENT_CENTER
			clear.tooltip_text = "Clear this key"
			clear.name = "%s_%d_clear" % [action, slot]
			UI.min_size(clear, CLEAR_WIDTH)
			cell.add_child(clear)
		line.add_child(cell)
	var tag := UI.text("Fixed" if row["locked"] else "", "small")
	UI.min_size(tag, TAG_WIDTH)
	line.add_child(tag)
	var choice: Dictionary = row["choice"]
	if not choice.is_empty():
		var note := UI.text(choice["note"], "small", UI.ERROR, true)
		UI.min_size(note, SETTINGS_SCREEN.NOTE_WIDTH)
		box.add_child(note)
		var choose := HBoxContainer.new()
		UI.gap(choose, 0.5)
		var swap := UI.button("Swap", func() -> void: ctl["on_swap"].call())
		swap.name = "swap"
		choose.add_child(swap)
		var clear_other := UI.button("Clear %s" % choice["other"], func() -> void: ctl["on_clear_other"].call())
		clear_other.name = "clear_other"
		choose.add_child(clear_other)
		choose.add_child(UI.button("Cancel", func() -> void: ctl["on_cancel_choice"].call()))
		box.add_child(choose)
	return [box, buttons]
