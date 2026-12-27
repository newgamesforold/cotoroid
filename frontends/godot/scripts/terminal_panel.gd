# SPDX-License-Identifier: GPL-3.0-or-later
#
# The computer terminal screen: a conversation of kind "computer" (DLG ConversationType 1)
# shown as a console. The scene is dimmed, a centred chamfered frame holds the terminal's
# text in a monospace phosphor colour, typed out, and the replies appear as prompt rows
# ("> 1  ..."). Presentation only: the core owns the conversation (which node, which
# replies, when the line ends, what a reply does); this panel sends select_reply and
# skip_node and the core accepts or refuses. The typewriter is visual: it never holds up
# or speeds up the core's speaking phase, and a reply can be sent as soon as the core
# accepts one (the rows wait for the end of the typing so a press meant to finish the text
# cannot answer).
#
# Same interface as dialogue_panel.gd; the scene routes by world.dialogue_kind():
#   setup(world), refresh() every frame, handle_key(event) -> consumed, is_showing().
# `panel` is the full-screen root (it stops the mouse, so a click never reaches the world).
extends CanvasLayer

const UI := preload("res://scripts/ui_kit.gd")
const KEYMAP := preload("res://scripts/keymap.gd")
const PAD_HUB := preload("res://scripts/pad_hub.gd")
const SETTINGS := preload("res://scripts/settings.gd")

## The phosphor of the screen (a standard terminal, `comptypes.2da` row 0); the one colour to
## change for another tint.
const PHOSPHOR := Color("7cffc4")
## The same, dimmer: the idle prompt rows, the hint line, the header detail.
const PHOSPHOR_DIM := Color(0.486, 0.8, 0.659, 0.78)
## A Rakata terminal (`comptypes.2da` row 1, DLG `ComputerType` 1) is NOT tinted (a design decision,
## replacing the blue phosphor): `ComputerType` only picks the background texture
## (`ComputerBackground`: panel01 or panel02); colours, fonts, sounds and typing speed do not change.
## This screen draws no background texture, so both kinds look alike here.

## Typing speed (characters per second) and the longest a text may take to type; when the
## core is already waiting for a reply the text is shown faster still.
const TYPE_CPS := 90.0
const TYPE_MAX_SECONDS := 1.0
const TYPE_MAX_SECONDS_AWAITING := 0.33
## The open animation, seconds.
const OPEN_SECONDS := 0.2
# How much of the grid lies over the dimmed scene behind the screen.
const BACKDROP_STRENGTH := 0.1
## The tags the terminal and droid scripts look for (`GetItemPossessedBy(GetFirstPC(), tag)`)
## and spend. Repair parts have no base item of their own: base item 56 is the droid repair
## kit, which heals a droid and is not what a repair conversation spends.
const SPIKE_TAG := "k_computer_spike"
const PARTS_TAG := "k_repair_part"
## While a camera feed shows: the height of the console at the bottom of the screen, as a
## fraction of the screen, and its gap from the bottom edge in units.
const FEED_HEIGHT := 0.36
const FEED_GAP_UNITS := 1.2
## The console's size limits in units: width and height at least / at most.
const MIN_UNITS := Vector2(36.0, 21.0)
const MAX_WIDTH_UNITS := 64.0
const MIN_FEED_UNITS := 10.0

const SCANLINES := """
shader_type canvas_item;
uniform vec4 tint : source_color = vec4(0.0, 0.0, 0.0, 0.1);
void fragment() {
	float line = step(2.0, mod(floor(FRAGCOORD.y), 3.0));
	COLOR = vec4(tint.rgb, tint.a * line);
}
"""

## The full-screen root (visible only while the terminal is shown).
var panel: Control

var _world
var _dim: ColorRect
var _backdrop: ColorRect
## The phosphor in force, chosen by the conversation's computer type when the screen opens.
var _phosphor := PHOSPHOR
var _phosphor_dim := PHOSPHOR_DIM
var _frame: PanelContainer
var _title: Label
var _stats: Label
var _scroll: ScrollContainer
var _body: Label
var _rows_box: VBoxContainer
var _caret: Label
var _hint: Label
var _answered_frame := -1
var _rows: Array[Button] = []

var _showing := false
var _open := 0.0
var _last_usec := 0
var _node := -1
var _text := ""
var _typed := 0.0
var _type_speed := 0.0
var _reply_signature := ""
var _rows_ready := false
var _lock_until := 0.0
var _focus := -1
# Screens shown in this conversation, by text and replies: a revisit gets a new node number.
var _seen := {}
var _visit_key := ""
# The item serial the spike or parts line was read at: it is read again when what anyone
# holds changes (ADR-0025 amendment 17), as a repair or slice script spends them while the
# same screen stays up.
var _stats_items := -1
var _layout_key := ""
var _base_size := 16
# Whether a camera of the area or of the conversation is showing: the console moves out of
# the way (the terminal's "view" replies).
var _feed := false


func setup(world: Node) -> void:
	_world = world
	name = "Terminal"
	panel = Control.new()
	panel.name = "TerminalRoot"
	panel.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	panel.mouse_filter = Control.MOUSE_FILTER_STOP
	panel.visible = false
	panel.gui_input.connect(_on_gui_input)
	add_child(panel)

	_dim = ColorRect.new()
	_dim.color = UI.BODY_DIM
	_fill(_dim)
	panel.add_child(_dim)
	_backdrop = ColorRect.new()
	_backdrop.material = UI.shader(UI.BACKDROP)
	_backdrop.material.set_shader_parameter("strength", BACKDROP_STRENGTH)
	_fill(_backdrop)
	panel.add_child(_backdrop)

	_frame = PanelContainer.new()
	_frame.mouse_filter = Control.MOUSE_FILTER_PASS
	_frame.clip_contents = true
	UI.frame(_frame, UI.DEEP, UI.LINE, 1.5, 0.9, 1.4, Color(PHOSPHOR, 0.1))
	panel.add_child(_frame)

	var column := VBoxContainer.new()
	column.mouse_filter = Control.MOUSE_FILTER_PASS
	UI.gap(column, 0.5)
	_frame.add_child(column)

	var head := HBoxContainer.new()
	head.mouse_filter = Control.MOUSE_FILTER_PASS
	_title = Label.new()
	_title.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_title.clip_text = true
	head.add_child(_title)
	_stats = Label.new()
	_stats.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	head.add_child(_stats)
	column.add_child(head)
	column.add_child(UI.rule())

	_scroll = ScrollContainer.new()
	_scroll.follow_focus = true
	_scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	_scroll.mouse_filter = Control.MOUSE_FILTER_PASS
	column.add_child(_scroll)
	var content := VBoxContainer.new()
	content.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	content.mouse_filter = Control.MOUSE_FILTER_PASS
	UI.gap(content, 0.7)
	_scroll.add_child(content)
	_body = Label.new()
	_body.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_body.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_body.visible_characters_behavior = TextServer.VC_CHARS_AFTER_SHAPING
	_body.mouse_filter = Control.MOUSE_FILTER_IGNORE
	content.add_child(_body)
	_rows_box = VBoxContainer.new()
	_rows_box.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_rows_box.mouse_filter = Control.MOUSE_FILTER_PASS
	UI.gap(_rows_box, 0.2)
	content.add_child(_rows_box)
	_caret = Label.new()
	_caret.text = "█"
	_caret.mouse_filter = Control.MOUSE_FILTER_IGNORE
	content.add_child(_caret)

	_hint = Label.new()
	# One line, shortened: a wrapping label is tall before its first layout and would grow the hand-sized frame.
	_hint.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_hint.clip_text = true
	_hint.mouse_filter = Control.MOUSE_FILTER_IGNORE
	column.add_child(_hint)

	# Scanlines over the frame: static, faint, nothing flashes.
	var lines := ColorRect.new()
	lines.material = UI.shader(SCANLINES)
	lines.mouse_filter = Control.MOUSE_FILTER_IGNORE
	lines.color = Color.WHITE
	lines.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_frame.add_child(lines)
	UI.adopt(panel)


func _fill(c: Control) -> void:
	c.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	c.mouse_filter = Control.MOUSE_FILTER_IGNORE


func is_showing() -> bool:
	return _showing


## True while the text is still being typed out.
func is_revealing() -> bool:
	return _showing and _typed < float(_text.length())


## The reply rows (Buttons), whether visible or not.
func rows() -> Array[Button]:
	return _rows


## True when the rows are visible and answers are taken (after the typing and the core's
## line; the safety delay may still hold an answer back).
func rows_ready() -> bool:
	return _showing and _rows_ready


## The phosphor colour in force, as html (for the smoke).
func phosphor_html() -> String:
	return _phosphor.to_html(false)

## The terminal-side line under the header (for the smoke).
func title_text() -> String:
	return _title.text


## The spike or parts line of the header (for the smoke).
func stats_text() -> String:
	return _stats.text


## Whether the scene shows behind a console moved to the bottom (for the smoke).
func feed_showing() -> bool:
	return _showing and _feed


# ------------------------------------------------------------------ frame ----

func refresh() -> void:
	if _world == null or panel == null:
		return
	var now := Time.get_ticks_usec()
	var dt := minf(float(now - _last_usec) / 1000000.0, 0.1) if _last_usec != 0 else 0.0
	_last_usec = now
	var wanted: bool = _world.dialogue_active() and _world.dialogue_kind() == "computer" \
			and (_world.dialogue_panel_wanted() or _world.dialogue_reply_count() > 0)
	PAD_HUB.hold(self, wanted, &"dialogue")
	if not _world.dialogue_active():
		_seen.clear()
	if not wanted:
		if _showing:
			_close()
		return
	if not _showing:
		_open_screen()
	_sync_node()
	_refresh_stats()
	_advance(dt)
	_follow_camera()
	_layout()
	_animate_open(dt)
	_caret.modulate.a = 1.0 if int(Time.get_ticks_msec() / 500) % 2 == 0 else 0.15


func _open_screen() -> void:
	_phosphor = PHOSPHOR
	_phosphor_dim = PHOSPHOR_DIM
	UI.frame(_frame, UI.DEEP, UI.LINE, 1.5, 0.9, 1.4, Color(_phosphor, 0.1))
	_showing = true
	_open = 0.0
	_node = -1
	_text = ""
	_reply_signature = ""
	_layout_key = ""
	panel.visible = true


func _close() -> void:
	_showing = false
	_rows_ready = false
	_focus = -1
	panel.visible = false
	_clear_rows()


# A shot placed by content (not the usual one around the speakers) is what the player asked
# to see: nothing dims it and the console goes to the bottom.
func _follow_camera() -> void:
	var kind: String = _world.content_shot_kind()
	var feed := kind == "static" or kind == "animated"
	if feed == _feed:
		return
	_feed = feed
	_dim.visible = not feed
	_backdrop.visible = not feed
	_title.text = _heading()
	_layout_key = ""


func _animate_open(dt: float) -> void:
	_open = minf(_open + dt, OPEN_SECONDS)
	var e := _open / OPEN_SECONDS
	e = 1.0 - (1.0 - e) * (1.0 - e)
	_frame.modulate.a = e
	_frame.scale = Vector2.ONE * lerpf(0.96, 1.0, e)
	_dim.modulate.a = e


func _layout() -> void:
	var vp := panel.get_viewport_rect().size
	var scale: float = float(SETTINGS.get_value(SETTINGS.DIALOGUE_TEXT_SCALE))
	var key := "%s/%s/%s/%d" % [vp, scale, _feed, UI.u]
	if key == _layout_key:
		return
	_layout_key = key
	# The text follows the unit (and so the Interface scale), at the Normal setting one unit.
	var u := float(UI.u)
	_base_size = int(roundf(maxf(u, 13.0) * scale))
	var edge := u * 1.2
	var w := clampf(vp.x * 0.6, minf(MIN_UNITS.x * u, vp.x - edge), MAX_WIDTH_UNITS * u)
	var h := clampf(vp.y * 0.7, minf(MIN_UNITS.y * u, vp.y - edge), vp.y - edge)
	if _feed:
		h = clampf(vp.y * FEED_HEIGHT, minf(MIN_FEED_UNITS * u, vp.y - edge), vp.y - edge)
	_frame.size = Vector2(w, h)
	_frame.position = ((vp - _frame.size) * 0.5).round()
	if _feed:
		_frame.position.y = maxf(0.0, vp.y - h - FEED_GAP_UNITS * u)
	_frame.pivot_offset = _frame.size * 0.5
	_style_text()


func _style_text() -> void:
	var small := maxi(10, int(roundf(_base_size * 0.78)))
	UI.styled(_title, _base_size, 600.0, _phosphor, 0.12)
	_title.add_theme_font_override("font", UI.mono(600.0, _base_size * 0.1))
	_stats.add_theme_font_override("font", UI.mono(500.0))
	_stats.add_theme_font_size_override("font_size", small)
	_stats.add_theme_color_override("font_color", _phosphor_dim)
	_body.add_theme_font_override("font", UI.mono(400.0))
	_body.add_theme_font_size_override("font_size", _base_size)
	_body.add_theme_color_override("font_color", _phosphor)
	_caret.add_theme_font_override("font", UI.mono(400.0))
	_caret.add_theme_font_size_override("font_size", _base_size)
	_caret.add_theme_color_override("font_color", _phosphor)
	_hint.add_theme_font_override("font", UI.mono(400.0))
	_hint.add_theme_font_size_override("font_size", small)
	_hint.add_theme_color_override("font_color", _phosphor_dim)
	for b in _rows:
		_style_row(b, false)
	_style_rows()


# ------------------------------------------------------------------ state ----

# Follows the core: a new node restarts the typing and rebuilds the rows.
func _sync_node() -> void:
	var node: int = _world.dialogue_node()
	var entry: String = KEYMAP.fill_pick(_world.dialogue_entry_text())
	var awaiting: bool = _world.dialogue_awaiting_reply()
	if node != _node or entry != _text:
		_node = node
		_text = entry
		_body.text = entry
		_body.visible = entry != ""
		_typed = 0.0
		var instant := entry == "" or not bool(SETTINGS.get_value(SETTINGS.DIALOGUE_TYPEWRITER))
		if instant:
			_typed = float(entry.length())
		else:
			var seconds := minf(float(entry.length()) / TYPE_CPS,
					TYPE_MAX_SECONDS_AWAITING if awaiting else TYPE_MAX_SECONDS)
			_type_speed = float(entry.length()) / maxf(seconds, 0.001)
		_body.visible_characters = entry.length() if instant else 0
		_reply_signature = ""
		_rows_ready = false
		_title.text = _heading()
		_stats.text = _spike_text()
		_stats_items = _world.item_serial()
		_scroll.scroll_vertical = 0
	var count: int = _world.dialogue_reply_count()
	var signature := "%d:%d" % [node, count]
	if signature != _reply_signature:
		_reply_signature = signature
		_build_rows(count)


# The line is read when the node changes, and again when the pack changes under the same
# screen.
func _refresh_stats() -> void:
	var items: int = _world.item_serial()
	if items == _stats_items:
		return
	_stats_items = items
	_stats.text = _spike_text()


func _advance(dt: float) -> void:
	if is_revealing():
		_typed = minf(_typed + _type_speed * dt, float(_text.length()))
		_body.visible_characters = int(_typed)
	var ready: bool = not is_revealing() and _world.dialogue_awaiting_reply() and not _rows.is_empty()
	if ready and not _rows_ready:
		# The safety delay: not for a node already shown in this conversation.
		var lock := float(SETTINGS.get_value(SETTINGS.DIALOGUE_INPUT_LOCK))
		_lock_until = 0.0 if _seen.has(_visit_key) else Time.get_ticks_msec() / 1000.0 + lock
		_seen[_visit_key] = true
		_focus = -1
		if PAD_HUB.using_pad():
			_focus = 0
		_style_rows()
		_scroll.set_deferred("scroll_vertical", 1000000)
	_rows_ready = ready
	for b in _rows:
		b.visible = ready
		b.disabled = not ready
	_caret.visible = is_revealing() or ready or _world.dialogue_awaiting_reply()
	_hint.text = _hint_text()


func _heading() -> String:
	var who: String = _world.dialogue_speaker_name()
	var heading := who.to_upper() if who != "" else "TERMINAL"
	return heading + " · CAMERA FEED" if _feed else heading


# "SPIKES n · COMPUTER USE r", or "PARTS n · REPAIR r" for a droid's repair conversation, from
# what the adapter gives: the items of the party's shared pack with the tag the scripts look
# for, and the leader's character sheet. A part
# that cannot be read is left out.
func _spike_text() -> String:
	var repair: bool = _world.dialogue_terminal_skill() == "repair"
	var parts: Array[String] = []
	if _world.has_method("party_pack"):
		var wanted := PARTS_TAG if repair else SPIKE_TAG
		var count := 0
		for item in _world.party_pack():
			if String(item.get("tag", "")).to_lower() == wanted:
				count += maxi(1, int(item.get("stack", 1)))
		parts.append(("PARTS %d" if repair else "SPIKES %d") % count)
	var ranks := _skill_value("repair" if repair else "computeruse")
	if ranks >= 0:
		parts.append(("REPAIR %d" if repair else "COMPUTER USE %d") % ranks)
	return " · ".join(parts)


# The leader's value of a skill, -1 when the sheet does not list it. The skill is found by its
# row label in the sheet, not by a row number.
func _skill_value(wanted: String) -> int:
	if not _world.has_method("party_members") or not _world.has_method("character_sheet"):
		return -1
	for m in _world.party_members():
		if not bool(m.get("leader", false)):
			continue
		var sheet: Dictionary = _world.character_sheet(int(m["actor"]))
		for s in sheet.get("skills", []):
			var row: Dictionary = s.get("skill", {})
			var label := String(row.get("label", "")).to_lower().replace("_", "").replace(" ", "")
			if label == wanted:
				return int(s.get("value", s.get("ranks", 0)))
	return -1


func _hint_text() -> String:
	if is_revealing():
		return "any key or click: show all"
	var parts: Array[String] = []
	if _rows_ready:
		var last := mini(_rows.size(), 9)
		if not PAD_HUB.using_pad():
			parts.append("1–%d or click: select" % last if last > 1 else "1 or click: select")
		parts.append("D-pad A" if PAD_HUB.using_pad() else "↑↓ Enter")
	if _world.dialogue_can_skip():
		parts.append("Space: skip")
	return " · ".join(parts)


# ------------------------------------------------------------------- rows ----

func _clear_rows() -> void:
	for b in _rows:
		_rows_box.remove_child(b)
		b.queue_free()
	_rows.clear()


func _build_rows(count: int) -> void:
	_clear_rows()
	_focus = -1
	var visit := _text
	for i in count:
		var b := Button.new()
		var reply: String = KEYMAP.fill_pick(_world.dialogue_reply_text(i), i + 1)
		visit += "|" + reply
		# A reply with nothing left down its branch (ADR-0046) is quieter and has no prompt.
		var spent: bool = _world.dialogue_reply_exhausted(i)
		b.set_meta("spent", spent)
		b.text = "%s %d  %s" % ["·" if spent else ">", i + 1, reply]
		b.alignment = HORIZONTAL_ALIGNMENT_LEFT
		b.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
		b.focus_mode = Control.FOCUS_NONE
		b.mouse_filter = Control.MOUSE_FILTER_STOP
		b.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
		b.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		b.visible = false
		b.disabled = true
		b.pressed.connect(_on_row_pressed.bind(i))
		_style_row(b, false)
		_rows_box.add_child(b)
		_rows.append(b)
	_visit_key = visit


func _row_style(fill: Color, bar: Color) -> StyleBox:
	var s := UI.box(fill, bar, 1.0, 0.0, 0)
	s.content_margin_left = _base_size * 0.75
	s.content_margin_right = _base_size * 0.6
	s.content_margin_top = _base_size * 0.3
	s.content_margin_bottom = _base_size * 0.3
	return s


func _style_row(b: Button, focused: bool) -> void:
	var idle := _row_style(Color(_phosphor, 0.1 if focused else 0.0), _phosphor if focused else Color(_phosphor, 0.0))
	b.add_theme_stylebox_override("normal", idle)
	b.add_theme_stylebox_override("disabled", idle)
	b.add_theme_stylebox_override("focus", idle)
	b.add_theme_stylebox_override("hover", _row_style(Color(_phosphor, 0.1), _phosphor))
	var flash := _row_style(Color(UI.GOLD, 0.18), UI.GOLD)
	b.add_theme_stylebox_override("pressed", flash)
	b.add_theme_stylebox_override("hover_pressed", flash)
	b.add_theme_font_override("font", UI.mono(400.0))
	b.add_theme_font_size_override("font_size", _base_size)
	var spent: bool = b.get_meta("spent", false)
	var rest := _phosphor if focused else _phosphor_dim
	var hover := _phosphor
	if spent:
		rest = Color(_phosphor_dim, 0.55)
		hover = rest
	b.add_theme_color_override("font_color", rest)
	b.add_theme_color_override("font_disabled_color", rest)
	b.add_theme_color_override("font_focus_color", rest)
	b.add_theme_color_override("font_hover_color", hover)
	b.add_theme_color_override("font_pressed_color", UI.GOLD)
	b.add_theme_color_override("font_hover_pressed_color", UI.GOLD)


func _style_rows() -> void:
	for i in _rows.size():
		_style_row(_rows[i], i == _focus)


# ------------------------------------------------------------------ input ----

# True while this panel owns the conversation's keys (even when it shows nothing, as on a
# silent node): the digits are never a world key in a conversation.
func _owns() -> bool:
	return _world != null and _world.dialogue_active() and _world.dialogue_kind() == "computer"


## A key pressed during a conversation. Returns whether it was used: a digit answers (and is
## always used), Enter and Space finish the typing, answer the focused reply, skip the line
## or continue a single reply, Up and Down move the focus. The core validates the command.
func handle_key(event: InputEventKey) -> bool:
	if not _owns() or not event.pressed:
		return false
	var number := KEYMAP.reply_number(event) - 1
	var enter := event.keycode == KEY_ENTER or event.keycode == KEY_KP_ENTER
	var cont := KEYMAP.matches(event, KEYMAP.DIALOGUE_CONTINUE) or enter
	if number >= 0 or cont:
		if event.echo:
			return true
		if is_revealing():
			complete_reveal()
		elif number >= 0:
			_answer(number)
		elif enter and _focus >= 0:
			_answer(_focus)
		else:
			_continue()
		return true
	if event.keycode == KEY_UP or event.keycode == KEY_DOWN:
		if not _rows_ready:
			return false
		_move_focus(1 if event.keycode == KEY_DOWN else -1)
		return true
	return false


func _move_focus(step: int) -> void:
	var n := _rows.size()
	if n == 0:
		return
	if step > 0:
		_focus = 0 if _focus < 0 else (_focus + 1) % n
	else:
		_focus = n - 1 if _focus < 0 else (_focus + n - 1) % n
	_style_rows()


## The D-pad moves the focus across the replies and A answers the focused one (the pad's other buttons are the
## world pad's: it continues the line).
func _unhandled_input(event: InputEvent) -> void:
	if not _owns() or not _rows_ready:
		return
	if PAD_HUB.pad_pressed(event, &"ui_up") or PAD_HUB.pad_pressed(event, &"ui_down"):
		_move_focus(1 if event.is_action_pressed(&"ui_down") else -1)
		get_viewport().set_input_as_handled()
	elif PAD_HUB.pad_pressed(event, &"ui_accept") and _focus >= 0 and not is_revealing():
		_answer(_focus)
		get_viewport().set_input_as_handled()


## Shows the whole text at once.
func complete_reveal() -> void:
	_typed = float(_text.length())
	_body.visible_characters = _text.length()


func _on_row_pressed(i: int) -> void:
	_answer(i)


func _answer(i: int) -> void:
	if not _rows_ready or i < 0 or i >= _rows.size():
		return
	if Engine.get_process_frames() == _answered_frame:
		return
	if Time.get_ticks_msec() / 1000.0 < _lock_until:
		return
	_answered_frame = Engine.get_process_frames()
	_world.select_reply(i)


# Space, or a click on the text: skip the line, else continue a single reply.
func _continue() -> void:
	if _world.dialogue_can_skip():
		_world.skip_node()
	elif _world.dialogue_awaiting_reply() and _world.dialogue_reply_count() == 1:
		_answer(0)


func _on_gui_input(event: InputEvent) -> void:
	if event is InputEventMouseButton and event.pressed and event.button_index == MOUSE_BUTTON_LEFT:
		if is_revealing():
			complete_reveal()
		else:
			_continue()
		panel.accept_event()
