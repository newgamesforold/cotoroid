# SPDX-License-Identifier: GPL-3.0-or-later
#
# The conversation screen (cinematic and bark conversations; the computer terminal has its own,
# terminal_panel.gd): one cut-corner panel at the bottom with the speaker's name, the spoken line
# (italic), a divider, the numbered replies (Buttons) and a key hint, and a history log above it.
# Presentation only: the core owns the conversation (which entry, which replies, how long a line
# lasts, what a reply does); this shows what `world.dialogue_*` reports and sends the player's
# choices as commands (select_reply, skip_node), which the core accepts or refuses.
#
# Input: digits answer; Up/Down move the focus across the replies (wrapping) and Enter answers
# the focused one; with no reply focused Enter/Space skip the line (or continue a single reply);
# a click on a reply answers, a click elsewhere on the panel is Enter/Space, the wheel up over
# the panel and H open the history, H / Esc / a click outside close it. For a short time after
# the replies appear (Settings: reply safety delay) a reply cannot be chosen, so a press meant to
# skip the line cannot pick one; a node already shown earlier in the conversation is not locked.
#
# The module drives it: `refresh()` every frame, `handle_key(event)` for a pressed key while a
# conversation is active, `panel` (the visible frame) for the smokes.
extends CanvasLayer

const UI := preload("res://scripts/ui_kit.gd")
const KEYMAP := preload("res://scripts/keymap.gd")
const PAD_HUB := preload("res://scripts/pad_hub.gd")
const SETTINGS := preload("res://scripts/settings.gd")

const TEXT_UNITS := 0.81          # of the unit, the text size at the Normal setting (was 1.5 % of the height)
const MAX_WIDTH_EMS := 72.0       # the widest the panel gets, in text sizes (very wide windows)
const WIDTH_FRACTION := 0.72
const BAR_FRACTION := 0.12        # the letterbox bar of content_camera.gd, per side
const GAP_UNITS := 0.7           # between the panel and the bar / the screen edge, in units
const HISTORY_FRACTION := 0.45    # of the screen height, the most the history log takes
## What the adapter gives for a reply with no text (world.rs dialogue_reply_text).
const CONTINUE_REPLY := "[Continue]"

var panel: PanelContainer         # the visible frame

var world: Node
var audio: Node                   # audio_frontend.gd: the voice playing, which the pages follow
var _root: Control               # fills the window and keeps the kit's unit
var _stack: VBoxContainer         # the history log above the panel, bottom-anchored
var _catcher: Control             # behind the panel while the history is open: a click closes it
var _heading: Label
var _heading_row: HBoxContainer
var _line_tag: Label
var _line: Label
var _divider: ColorRect
var _rows_box: VBoxContainer
var _hint: Label
var _history_box: PanelContainer
var _history_scroll: ScrollContainer
var _history_list: VBoxContainer

var _rows: Array[ReplyRow] = []
var _reply_texts: Array[String] = []
## The text on screen names the button that picks a reply, so it changes with the input device.
var _names_button := false
var _signature := ""
var _node := -1                   # the entry being shown
var _was_awaiting := false
var _seen := {}                   # entry ids shown earlier in this conversation
var _node_locked := false         # this entry showing for the first time
var _lock_until := 0              # Time.get_ticks_msec() before which a reply is ignored
var _chosen_frame := -1              # the frame a reply was last sent
var _history: Array[Dictionary] = []   # {speaker, text, you}
var _history_open := false
var _tween: Tween
var _bottom := 0.0
var _base := 16
var _voiced_node := -1            # the entry whose line started the voice playing
var _voiced_rest := ""            # its pages after the first (`##` breaks kept), or ""
var _voiced_speaker := ""
var _carry_from := -1.0           # the voice's seconds when a line without text took over its rest
var _carry_recorded := false
var _shown_under_voice := {}      # texts lines showed while that voice played (not shown again)
var _rows_scroll: ScrollContainer   # the replies; scrolls when they would run past the window


## The check tags the game's text starts a line with, drawn as badges, and their colours.
const TAGS := {
	"persuade": UI.GOLD,
	"persuade/lie": UI.GOLD,
	"force persuade": UI.CYAN,
	"lie": UI.ERROR,
	"computer": UI.OK,
	"computer skill": UI.OK,
	"repair": UI.STEEL,
	"repair droid": UI.STEEL,
	"success": UI.OK,
	"failure": UI.ERROR,
}


## One reply: a Button (so `pressed`, focus and the controller work) drawn like the pack rows of
## the inventory: a number badge and the wrapped text, a 3 px bar and a lighter fill on hover or
## focus, gold when pressed.
class ReplyRow extends Button:
	var number := 1
	var body := ""
	## The check tag drawn as a badge before the text (empty: none) and its colour.
	var tag := ""
	var tag_colour := UI.STEEL
	## Nothing is left down this reply's branch (ADR-0046): quieter, still selectable.
	var spent := false
	var _lines := PackedStringArray()
	var px := 16
	var wrap_w := 100.0
	var text_x := 0.0
	var hover := 0.0:
		set(v):
			hover = v
			queue_redraw()
	var _tween: Tween

	func _init() -> void:
		focus_mode = Control.FOCUS_ALL
		mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
		for state in ["normal", "hover", "pressed", "hover_pressed", "focus", "disabled"]:
			add_theme_stylebox_override(state, StyleBoxEmpty.new())
		mouse_entered.connect(func(): _glow(1.0 if not disabled else 0.0))
		mouse_exited.connect(func(): _glow(1.0 if has_focus() else 0.0))
		focus_entered.connect(_glow.bind(1.0))
		focus_exited.connect(func(): _glow(1.0 if is_hovered() else 0.0))

	func _glow(to: float) -> void:
		if _tween != null and _tween.is_valid():
			_tween.kill()
		if not is_inside_tree():
			hover = to
			return
		_tween = create_tween()
		_tween.tween_property(self, "hover", to, 0.1)

	## Sizes the row for `width` pixels: the badge, then the text wrapped to what is left.
	func fit(width: float, font_px: int) -> void:
		px = font_px
		text_x = font_px * 0.9 + font_px * 1.7 + font_px * 0.6
		wrap_w = maxf(font_px * 3.0, width - text_x - font_px * 0.9)
		var f := _text_font()
		_lines = _wrap(f, wrap_w - _chip_width())
		custom_minimum_size = Vector2(0.0, f.get_height(px) * _lines.size() + px * 0.9)

	func _text_font() -> Font:
		return UI.font(400.0 if spent else 500.0, 0.2)

	func _chip_px() -> int:
		return int(round(px * 0.72))

	# The width the tag's badge takes from the first line.
	func _chip_width() -> float:
		if tag == "":
			return 0.0
		return UI.font(600.0, 0.6).get_string_size(tag, HORIZONTAL_ALIGNMENT_LEFT, -1, _chip_px()).x + px * 1.1

	# Word wrap by hand: the first line is `first_w` wide, the others `wrap_w`.
	func _wrap(f: Font, first_w: float) -> PackedStringArray:
		var out := PackedStringArray()
		var line := ""
		var limit := first_w
		for word in body.replace("
", " ").split(" ", false):
			var joined: String = word if line == "" else line + " " + word
			if line == "" or f.get_string_size(joined, HORIZONTAL_ALIGNMENT_LEFT, -1, px).x <= limit:
				line = joined
			else:
				out.append(line)
				line = word
				limit = wrap_w
		out.append(line)
		return out

	func _draw() -> void:
		var r := Rect2(Vector2.ZERO, size)
		var h := hover
		var down := get_draw_mode() == DRAW_PRESSED or get_draw_mode() == DRAW_HOVER_PRESSED
		var bg := Color(UI.DEEP, 0.5).lerp(UI.HOVER_FILL, h * 0.7)
		if down:
			bg = UI.CHOSEN_FILL
		draw_rect(r, bg)
		var accent := UI.GOLD if down else UI.CYAN
		if down or h > 0.01:
			draw_rect(Rect2(r.position, Vector2(3.0, r.size.y)), accent)
		if has_focus():
			draw_rect(r.grow(-1.0), UI.CYAN, false, 1.5)
		var f := _text_font()
		var pad := px * 0.45
		var asc := f.get_ascent(px)
		# The number badge, level with the first line.
		var bf := UI.font(600.0, 0.2)
		var badge := Rect2(Vector2(px * 0.9, pad - px * 0.12), Vector2(px * 1.7, f.get_height(px) + px * 0.25))
		if not spent:
			draw_rect(badge, Color(UI.STEEL, 0.14))
		draw_rect(badge, Color(UI.STEEL, 0.35 if spent else 0.6), false, 1.0)
		var n := str(number)
		var nw := bf.get_string_size(n, HORIZONTAL_ALIGNMENT_LEFT, -1, px).x
		draw_string(bf, Vector2(badge.position.x + (badge.size.x - nw) * 0.5, pad + asc), n,
				HORIZONTAL_ALIGNMENT_LEFT, -1, px, accent if h > 0.5 else UI.STEEL)
		var colour := UI.DIM if spent else UI.TEXT.lerp(UI.CYAN, h)
		if down:
			colour = UI.GOLD
		var indent := _chip_width()
		if tag != "":
			var cf := UI.font(600.0, 0.6)
			var cpx := _chip_px()
			var chip := UI.DIM if spent else tag_colour
			var chip_h := cf.get_height(cpx) + 2.0
			var chip_r := Rect2(Vector2(text_x, pad + asc - f.get_ascent(px) * 0.3 - chip_h * 0.5), Vector2(indent - px * 0.5, chip_h))
			draw_rect(chip_r, Color(chip, 0.12))
			draw_rect(chip_r, Color(chip, 0.7), false, 1.0)
			draw_string(cf, chip_r.position + Vector2(px * 0.3, px * 0.06 + cf.get_ascent(cpx)), tag, HORIZONTAL_ALIGNMENT_LEFT, -1, cpx, chip)
		var y := pad + asc
		for i in _lines.size():
			draw_string(f, Vector2(text_x + (indent if i == 0 else 0.0), y), _lines[i], HORIZONTAL_ALIGNMENT_LEFT, -1, px, colour)
			y += f.get_height(px)


## Splits a known check tag off the front of a line: `[Persuade] Text` gives
## ["PERSUADE", <its colour>, "Text"]. Any other text gives ["", STEEL, text]: stage directions
## such as `[Leave.]` stay as they are written.
static func split_tag(text: String) -> Array:
	var stripped := text.strip_edges(true, false)
	var close := stripped.find("]")
	if stripped.begins_with("[") and close > 0:
		var label := stripped.substr(1, close - 1)
		var key := label.to_lower()
		if TAGS.has(key):
			return [label.to_upper(), TAGS[key], stripped.substr(close + 1).strip_edges()]
	return ["", UI.STEEL, text]


func setup(w: Node) -> void:
	world = w
	name = "Dialogue"
	var pad := UI.pad_node()
	if pad != null:
		pad.device_changed.connect(_on_device_changed)
	layer = 10
	_root = Control.new()
	_root.name = "Root"
	_root.set_anchors_preset(Control.PRESET_FULL_RECT)
	_root.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_root)
	_catcher = Control.new()
	_catcher.set_anchors_preset(Control.PRESET_FULL_RECT)
	_catcher.mouse_filter = Control.MOUSE_FILTER_STOP
	_catcher.visible = false
	_catcher.gui_input.connect(_on_catcher_input)
	_root.add_child(_catcher)

	_stack = VBoxContainer.new()
	_stack.name = "Stack"
	_stack.mouse_filter = Control.MOUSE_FILTER_IGNORE
	UI.gap(_stack, 0.4)
	_stack.anchor_left = 0.5
	_stack.anchor_right = 0.5
	_stack.anchor_top = 1.0
	_stack.anchor_bottom = 1.0
	# Grows upwards from the bottom edge as the text and replies need room.
	_stack.grow_vertical = Control.GROW_DIRECTION_BEGIN
	_stack.visible = false
	_root.add_child(_stack)

	_history_box = PanelContainer.new()
	_history_box.name = "History"
	_history_box.visible = false
	_history_box.mouse_filter = Control.MOUSE_FILTER_STOP
	_history_scroll = ScrollContainer.new()
	_history_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	_history_list = VBoxContainer.new()
	_history_list.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.gap(_history_list, 0.5)
	_history_scroll.add_child(_history_list)
	_history_box.add_child(_history_scroll)
	_stack.add_child(_history_box)

	panel = PanelContainer.new()
	panel.name = "Panel"
	panel.mouse_filter = Control.MOUSE_FILTER_STOP
	panel.gui_input.connect(_on_panel_input)
	var box := VBoxContainer.new()
	box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	UI.gap(box, 0.4)
	_heading = UI.heading("", int(UI.u * 0.85))
	_heading.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_line = Label.new()
	_line.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_line.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_line.size_flags_horizontal = Control.SIZE_SHRINK_BEGIN
	_divider = UI.rule()
	_rows_box = VBoxContainer.new()
	_rows_box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	UI.gap(_rows_box, 0.15)
	_hint = Label.new()
	_hint.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_line_tag = Label.new()
	_line_tag.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_heading_row = HBoxContainer.new()
	_heading_row.mouse_filter = Control.MOUSE_FILTER_IGNORE
	UI.gap(_heading_row, 0.5)
	_heading_row.add_child(_heading)
	_heading_row.add_child(_line_tag)
	box.add_child(_heading_row)
	box.add_child(_line)
	box.add_child(_divider)
	_rows_box.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_rows_scroll = ScrollContainer.new()
	_rows_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	_rows_scroll.mouse_filter = Control.MOUSE_FILTER_PASS
	_rows_scroll.add_child(_rows_box)
	box.add_child(_rows_scroll)
	box.add_child(_hint)
	panel.add_child(box)
	_stack.add_child(panel)
	_stack.move_child(_history_box, 0)
	UI.adopt(_root)


# ---- the module's interface ----

func is_showing() -> bool:
	return _stack != null and _stack.visible


## The recorded history ({speaker, text, you} per line), for the smokes.
func history_entries() -> Array[Dictionary]:
	return _history


func history_open() -> bool:
	return _history_open


## The reply rows now offered (Buttons), for the smokes.
func rows() -> Array[ReplyRow]:
	return _rows


## Whether a reply chosen now would be ignored (the safety delay after the replies appear).
func input_locked() -> bool:
	return Time.get_ticks_msec() < _lock_until


func heading_label() -> Label:
	return _heading


func line_label() -> Label:
	return _line


## Called every frame: shows or hides the panel and refreshes it when the core's conversation
## state changed (a new node, the line ended, a pause) rather than every frame.
func refresh() -> void:
	if world == null:
		return
	PAD_HUB.hold(self, world.dialogue_active() and world.dialogue_kind() != "computer", &"dialogue")
	if not world.dialogue_active():
		if _node != -1 or not _history.is_empty() or _stack.visible:
			_end()
		return
	var node: int = world.dialogue_node()
	var awaiting: bool = world.dialogue_awaiting_reply()
	# A new entry: the core numbers every visit afresh, so an entry spoken again after a reply
	# that loops back to it is a new node too (a pause, which clears `awaiting`, is not).
	var fresh := node != _node
	if fresh:
		_node = node
		_node_locked = not _seen.has(node)
		_seen[node] = true
		var said: String = KEYMAP.fill_pick(world.dialogue_entry_text())
		if said != "":
			_record(world.dialogue_speaker_name(), said, false)
	if awaiting and (fresh or not _was_awaiting):
		var wait := float(SETTINGS.get_value(SETTINGS.DIALOGUE_INPUT_LOCK))
		_lock_until = Time.get_ticks_msec() + int(wait * 1000.0) if _node_locked and wait > 0.0 else 0
	_was_awaiting = awaiting
	_note_voice(node)
	if fresh and _voiced_node >= 0 and audio.voice_line_node() == _voiced_node:
		var own := String(world.dialogue_entry_text())
		if own != "":
			_shown_under_voice[own.strip_edges()] = true
	if not _carry_recorded and _carrying(node):
		_carry_recorded = true
		_record(_voiced_speaker, " ".join(_rest_left().split(" ## ")), false)
	var want: bool = world.dialogue_kind() != "computer" and (world.dialogue_panel_wanted() or _carrying(node))
	if not want:
		_hide()
		return
	var scale := float(SETTINGS.get_value(SETTINGS.DIALOGUE_TEXT_SCALE))
	var opacity := float(SETTINGS.get_value(SETTINGS.DIALOGUE_OPACITY))
	var vp := get_viewport().get_visible_rect().size
	var signature := "%d:%s:%s:%d:%s:%s:%s:%s:%d:%s" % [
		node, awaiting, world.dialogue_can_skip(), world.dialogue_reply_count(),
		world.dialogue_kind(), scale, opacity, vp, UI.u, _shown_text(),
	]
	if not _stack.visible:
		_show()
		_signature = ""
	if fresh or signature != _signature:
		_signature = signature
		_rebuild(awaiting, scale, opacity, vp)


## The line on screen now. A line shows its own text: for a cutscene line whose talk-table string
## holds a whole voice clip's transcript in `##` pages, its first page (the lines after it show
## the rest). A line with no text of its own shows the voiced line before it instead while that
## voice plays on, its later pages each for a share of the voice left by length (Cotoroid's choice,
## so the narration is never untitled: the Dantooine training montage).
func _shown_text() -> String:
	if _carrying(int(world.dialogue_node())):
		var heard: Vector2 = audio.voice_progress()
		if _carry_from < 0.0:
			_carry_from = heard.x
		if world.has_method("subtitle_page_at"):
			var done := int((heard.x - _carry_from) * 1000.0)
			var left := int((heard.y - _carry_from) * 1000.0)
			return String(world.subtitle_page_at(_rest_left(), done, left))
		return _rest_left()
	return String(world.dialogue_entry_text())


# Takes note of the line whose voice is playing, once it has started.
func _note_voice(node: int) -> void:
	if audio == null or not audio.has_method("voice_line_node"):
		return
	if audio.voice_line_node() == node and _voiced_node != node:
		_voiced_node = node
		_voiced_rest = String(world.dialogue_entry_rest()) if world.has_method("dialogue_entry_rest") else ""
		_voiced_speaker = String(world.dialogue_speaker_name())
		_carry_from = -1.0
		_carry_recorded = false
		_shown_under_voice.clear()


# The voiced line's later pages that no line has shown while its voice played (`##` breaks kept).
func _rest_left() -> String:
	var left: PackedStringArray = []
	for page in _voiced_rest.split(" ## ", false):
		if not _shown_under_voice.has(page.strip_edges()):
			left.append(page)
	return " ## ".join(left)


# Whether entry `node`, which has no text, shows the rest of the voiced line before it: its voice
# still plays and the line has pages left.
func _carrying(node: int) -> bool:
	return (
		audio != null and _voiced_node >= 0 and node != _voiced_node and _rest_left() != ""
		and audio.voice_line_node() == _voiced_node and String(world.dialogue_entry_text()) == ""
	)


## A pressed, non-echo key while this panel's conversation is active. Returns whether it was used.
func handle_key(event: InputEventKey) -> bool:
	if world == null:
		return false
	if _history_open and event.keycode == KEY_ESCAPE:
		_set_history(false)
		return true
	if KEYMAP.matches(event, KEYMAP.DIALOGUE_HISTORY):
		_set_history(not _history_open)
		return true
	var number := KEYMAP.reply_number(event) - 1
	if number >= 0:
		# A digit is never a world key in a conversation, used or not.
		if world.dialogue_awaiting_reply() and number < world.dialogue_reply_count():
			_choose(number)
		return true
	if (event.keycode == KEY_UP or event.keycode == KEY_DOWN) and not _rows.is_empty() and world.dialogue_awaiting_reply():
		_move_focus(1 if event.keycode == KEY_DOWN else -1)
		return true
	if KEYMAP.matches(event, KEYMAP.DIALOGUE_CONTINUE):
		var focused := _focused_index()
		if focused >= 0 and world.dialogue_awaiting_reply():
			_choose(focused)
		else:
			_advance()
		return true
	return false


# ---- actions ----

# Skip the spoken line, or continue when a single reply is offered (Enter / Space / a click).
func _advance() -> void:
	if world.dialogue_can_skip():
		world.skip_node()
	elif world.dialogue_awaiting_reply() and world.dialogue_reply_count() == 1:
		_choose(0)


# Answer with reply `i`, unless the safety delay is running. The core validates the command.
func _choose(i: int) -> void:
	if not world.dialogue_awaiting_reply() or i < 0 or i >= world.dialogue_reply_count():
		return
	if input_locked():
		return
	# One answer per frame: a pad's A can reach both the focused button and the continue key.
	if Engine.get_process_frames() == _chosen_frame:
		return
	_chosen_frame = Engine.get_process_frames()
	var said: String = _reply_texts[i] if i < _reply_texts.size() else world.dialogue_reply_text(i)
	# The placeholder of a reply with no text is not something the player said.
	if said != CONTINUE_REPLY:
		_record("", said, true)
	world.select_reply(i)


func _focused_index() -> int:
	for i in _rows.size():
		if is_instance_valid(_rows[i]) and _rows[i].has_focus():
			return i
	return -1


func _move_focus(step: int) -> void:
	var n := _rows.size()
	if n == 0:
		return
	var cur := _focused_index()
	var next := (0 if step > 0 else n - 1) if cur < 0 else posmod(cur + step, n)
	_rows[next].grab_focus()


func _record(speaker: String, text: String, you: bool) -> void:
	_history.append({"speaker": speaker, "text": text, "you": you})
	if _history_open:
		_build_history()


func _on_row_pressed(i: int) -> void:
	_choose(i)


# A key sent to a focused row: the panel decides, so it happens once (the module's unhandled
# input never sees a key a focused Button got) and the Button's own Enter / arrows stay quiet.
func _on_row_input(event: InputEvent, row: ReplyRow) -> void:
	if PAD_HUB.pad_pressed(event, &"ui_up") or PAD_HUB.pad_pressed(event, &"ui_down"):
		_move_focus(1 if event.is_action_pressed(&"ui_down") else -1)
		row.accept_event()
		return
	if event is InputEventKey and event.pressed and not event.echo:
		if handle_key(event):
			row.accept_event()


func _on_device_changed(pad: bool) -> void:
	if _names_button:
		_signature = ""
	if pad and world != null and not _rows.is_empty() and _stack.visible and _focused_index() < 0 and world.dialogue_awaiting_reply():
		UI.focus(_rows[0])


## The D-pad moves through the replies when none has the focus yet (a focused reply handles its own).
func _unhandled_input(event: InputEvent) -> void:
	if world == null or _rows.is_empty() or not world.dialogue_awaiting_reply() or world.dialogue_kind() == "computer":
		return
	if PAD_HUB.pad_pressed(event, &"ui_up") or PAD_HUB.pad_pressed(event, &"ui_down"):
		_move_focus(1 if event.is_action_pressed(&"ui_down") else -1)
		get_viewport().set_input_as_handled()


func _on_panel_input(event: InputEvent) -> void:
	if event is InputEventMouseButton and event.pressed:
		if event.button_index == MOUSE_BUTTON_LEFT:
			_advance()
			panel.accept_event()
		elif event.button_index == MOUSE_BUTTON_WHEEL_UP and not _history_open:
			_set_history(true)
			panel.accept_event()


func _on_catcher_input(event: InputEvent) -> void:
	if event is InputEventMouseButton and event.pressed:
		_set_history(false)


# ---- showing, hiding, building ----

func _show() -> void:
	_stack.visible = true
	_stack.modulate.a = 0.0
	var drop := UI.u * 0.5
	_slide(drop)
	if _tween != null and _tween.is_valid():
		_tween.kill()
	_tween = create_tween().set_parallel(true)
	_tween.tween_property(_stack, "modulate:a", 1.0, 0.16)
	_tween.tween_method(_slide, drop, 0.0, 0.16).set_ease(Tween.EASE_OUT)


func _hide() -> void:
	if _tween != null and _tween.is_valid():
		_tween.kill()
	_stack.visible = false
	_catcher.visible = false
	_signature = ""


# The conversation ended: forget everything of it.
func _end() -> void:
	_hide()
	_history.clear()
	_seen.clear()
	_history_open = false
	_history_box.visible = false
	_node = -1
	_was_awaiting = false
	_node_locked = false
	_lock_until = 0
	_rows.clear()
	_reply_texts.clear()
	_voiced_node = -1
	_voiced_rest = ""
	_voiced_speaker = ""
	_carry_from = -1.0
	_carry_recorded = false
	_shown_under_voice.clear()


# Places the stack: `_bottom` above the screen's bottom edge, `off` pixels lower (the slide-in).
func _slide(off: float) -> void:
	_stack.offset_top = -_bottom + off
	_stack.offset_bottom = -_bottom + off


func _rebuild(awaiting: bool, scale: float, opacity: float, vp: Vector2) -> void:
	_base = int(round(maxf(UI.u * TEXT_UNITS, 12.0) * scale))
	var cinematic: bool = world.dialogue_kind() == "cinematic"
	var width := minf(_base * MAX_WIDTH_EMS, vp.x * WIDTH_FRACTION)
	_bottom = GAP_UNITS * _base + (vp.y * BAR_FRACTION if cinematic else 0.0)
	_stack.offset_left = -width * 0.5
	_stack.offset_right = width * 0.5
	if _tween == null or not _tween.is_valid():
		_slide(0.0)
	var margin := int(round(UI.u * 1.1))
	UI.frame(panel, Color(UI.PANEL, opacity), UI.LINE, 1.0, 0.9, 1.1)
	UI.frame(_history_box, Color(UI.DEEP, minf(1.0, opacity + 0.06)), UI.LINE, 1.0, 0.9, 0.8)
	var inner := width - margin * 2.0

	var who: String = _voiced_speaker if _carrying(_node) else String(world.dialogue_speaker_name())
	_heading.visible = who != ""
	_heading.text = who.to_upper()
	UI.styled(_heading, int(round(_base * 0.85)), 600.0, UI.CYAN, 0.14)

	var line_text := _shown_text()
	_names_button = line_text.containsn(KEYMAP.PICK_BUTTON)
	var split := split_tag(KEYMAP.fill_pick(line_text))
	var said: String = split[2]
	_line_tag.visible = split[0] != ""
	_line_tag.text = split[0]
	UI.styled(_line_tag, int(round(_base * 0.8)), 600.0, split[1], 0.08)
	_line_tag.add_theme_stylebox_override("normal", UI.box(Color(split[1], 0.12), Color(split[1], 0.7), 1.0, UI.u * 0.25, int(round(UI.u * 0.2))))
	_heading_row.visible = who != "" or split[0] != ""
	_line.visible = said != ""
	_line.text = said
	var line_px := int(round(_base * 1.05))
	_line.add_theme_font_override("font", UI.italic(400.0))
	_line.add_theme_font_size_override("font_size", line_px)
	_line.add_theme_color_override("font_color", UI.TEXT)
	_line.custom_minimum_size.x = inner

	var had_focus := _focused_index()
	for child in _rows_box.get_children():
		_rows_box.remove_child(child)
		child.queue_free()
	_rows.clear()
	_reply_texts.clear()
	var count: int = world.dialogue_reply_count()
	for r in count:
		var raw: String = world.dialogue_reply_text(r)
		_names_button = _names_button or raw.containsn(KEYMAP.PICK_BUTTON)
		var text: String = KEYMAP.fill_pick(raw, r + 1)
		_reply_texts.append(text)
		var row := ReplyRow.new()
		row.name = "Reply%d" % (r + 1)
		row.number = r + 1
		var parts_of := split_tag(text)
		row.tag = parts_of[0]
		row.tag_colour = parts_of[1]
		row.body = parts_of[2]
		row.spent = world.dialogue_reply_exhausted(r)
		row.fit(inner, _base)
		# The replies can be chosen once the line has been spoken.
		row.disabled = not awaiting
		row.modulate.a = 1.0 if awaiting else 0.45
		row.pressed.connect(_on_row_pressed.bind(r))
		row.gui_input.connect(_on_row_input.bind(row))
		_rows_box.add_child(row)
		_rows.append(row)
	# With a pad a reply always holds the focus (the one that had it, else the first).
	if awaiting and count > 0 and (had_focus >= 0 or PAD_HUB.using_pad()):
		UI.focus.call_deferred(_rows[maxi(had_focus, 0)])
	_rows_scroll.visible = count > 0
	_divider.visible = count > 0 and (said != "" or _heading_row.visible)

	var parts: PackedStringArray = []
	if awaiting:
		parts.append("1–9 or click: answer")
	elif world.dialogue_can_skip():
		parts.append("%s: skip line" % _key(KEYMAP.DIALOGUE_CONTINUE))
		parts.append("%s twice: skip scene" % _key(KEYMAP.SKIP_CUTSCENE))
	if not _history.is_empty():
		parts.append("%s: history" % _key(KEYMAP.DIALOGUE_HISTORY))
	_hint.visible = not parts.is_empty()
	_hint.text = " · ".join(parts)
	_hint.add_theme_font_override("font", UI.font(500.0, 0.2))
	_hint.add_theme_font_size_override("font_size", int(round(_base * 0.8)))
	_hint.add_theme_color_override("font_color", UI.DIM)

	_history_scroll.custom_minimum_size.x = inner
	if _history_open:
		_build_history()
	_fit_rows.call_deferred(vp.y)


# Caps the replies' height so the panel never runs past the window (large text, a high Interface
# scale, a small window): what does not fit scrolls. Runs a frame after the rebuild, once the
# line and the rows have their wrapped sizes.
func _fit_rows(screen_h: float) -> void:
	if not is_instance_valid(_rows_scroll) or not _stack.visible:
		return
	var want := _rows_box.get_combined_minimum_size().y
	_rows_scroll.custom_minimum_size.y = 0.0
	var others := panel.get_combined_minimum_size().y
	var room := screen_h - _bottom - others - UI.u * 0.5
	_rows_scroll.custom_minimum_size.y = clampf(want, 0.0, maxf(room, UI.u * 4.0))


func _key(action: StringName) -> String:
	return KEYMAP.label(action).replace("Escape", "Esc")


# ---- the history log ----

func _set_history(open: bool) -> void:
	_history_open = open and _stack.visible
	_history_box.visible = _history_open
	_catcher.visible = _history_open
	if _history_open:
		_build_history()


func _build_history() -> void:
	for child in _history_list.get_children():
		_history_list.remove_child(child)
		child.queue_free()
	var vp := get_viewport().get_visible_rect().size
	_history_list.add_child(UI.section("Conversation so far"))
	for h in _history:
		if h["you"]:
			var you := UI.styled(Label.new(), _base, 500.0, UI.GOLD.lerp(UI.TEXT, 0.3))
			you.text = "YOU — %s" % h["text"]
			you.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
			_history_list.add_child(you)
			continue
		var item := VBoxContainer.new()
		UI.gap(item, 0.1)
		if h["speaker"] != "":
			item.add_child(UI.section(h["speaker"]))
		var said := Label.new()
		said.text = h["text"]
		said.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
		said.add_theme_font_override("font", UI.italic(400.0))
		said.add_theme_font_size_override("font_size", _base)
		said.add_theme_color_override("font_color", UI.TEXT)
		item.add_child(said)
		_history_list.add_child(item)
	# Up to 45 % of the screen; the scroll sits at the bottom (the latest line).
	_history_scroll.custom_minimum_size.y = 0.0
	_fit_history.call_deferred(vp.y * HISTORY_FRACTION)


func _fit_history(limit: float) -> void:
	if not _history_open or not is_instance_valid(_history_list):
		return
	# Never more than the room above the panel, whatever the text size.
	var room := get_viewport().get_visible_rect().size.y - _bottom - panel.get_combined_minimum_size().y - UI.u * 3.0
	_history_scroll.custom_minimum_size.y = minf(_history_list.get_combined_minimum_size().y, minf(limit, maxf(room, UI.u * 4.0)))
	await get_tree().process_frame
	if _history_open and is_instance_valid(_history_scroll):
		_history_scroll.scroll_vertical = int(_history_scroll.get_v_scroll_bar().max_value)
