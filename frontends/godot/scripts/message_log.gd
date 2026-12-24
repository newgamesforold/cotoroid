# SPDX-License-Identifier: GPL-3.0-or-later
#
# The message log (key L): a workspace (specs/ui-design-language.md section 6) holding one
# scrolling list of what the adapter gathers from the core's events, in the theme's text face. It is the HUD's combat text extended, not a
# second log: CotoroidWorld.combat_text shows the last twelve combat lines under
# the hit points, and message_log() is the same buffer with up to 400 lines,
# which also holds the commands the core refused, experience and levels, items
# taken, equipped and used, trades, credits, journal changes and lock attempts
# (stepper/combat_log.rs). Oldest line first, the newest at the bottom.
# Presentation only: the adapter formats, the core decided.
#
# Opening it holds the core's clock (CotoroidWorld.set_inventory_open, the hold
# of the inventory and store panels), so the log is still while it is read.
# The log key (L) or Esc or Close shuts it. A headless run does not hold (--hold-clock=1).
extends CanvasLayer

const KEYMAP := preload("res://scripts/keymap.gd")
const PAD_HUB := preload("res://scripts/pad_hub.gd")

const UI := preload("res://scripts/ui_kit.gd")

# A CotoroidWorld (untyped so that smoke/menus_smoke.gd can pass a stand-in).
var world

var _open := false
var _root: Control
var _text: RichTextLabel
var _seen := -1


func setup(w) -> void:
	world = w
	name = "MessageLog"
	# Above the HUD and the item panels, under the pause menu.
	layer = 9
	var made: Dictionary = UI.workspace("Messages", close)
	_root = made["root"]
	_root.visible = false
	add_child(_root)
	UI.key_hints(made["hints"], [[&"ui_updown", "Scroll"], [[KEYMAP.OPEN_LOG, KEYMAP.CLOSE_PANEL], "Close"]])
	var well: Array = UI.card()
	well[0].size_flags_vertical = Control.SIZE_EXPAND_FILL
	made["body"].add_child(well[0])
	_text = RichTextLabel.new()
	_text.bbcode_enabled = false
	_text.scroll_active = true
	_text.scroll_following = true
	_text.selection_enabled = true
	# Focus lets the arrow keys and Page Up and Down scroll it; the well's frame shows it.
	_text.focus_mode = Control.FOCUS_ALL
	_text.add_theme_stylebox_override("focus", StyleBoxEmpty.new())
	_text.focus_entered.connect(func() -> void: UI.frame(well[0], UI.PANEL, UI.CYAN, 1.5))
	_text.focus_exited.connect(func() -> void: UI.frame(well[0]))
	_text.size_flags_vertical = Control.SIZE_EXPAND_FILL
	well[1].add_child(_text)


func is_open() -> bool:
	return _open


func open() -> void:
	if _open or world == null:
		return
	_open = true
	world.input_release_all()
	world.set_inventory_open(true)
	PAD_HUB.hold(self, true)
	_root.visible = true
	_seen = -1
	_fill()
	Callable(UI, "focus").bind(_text).call_deferred()


func close() -> void:
	if not _open:
		return
	_open = false
	world.set_inventory_open(false)
	_root.visible = false
	PAD_HUB.hold(self, false)


func toggle() -> void:
	if _open:
		close()
	else:
		open()


# The lines now shown, oldest first.
func lines() -> PackedStringArray:
	return world.message_log()


func _process(delta: float) -> void:
	if _open and world.message_log_serial() != _seen:
		_fill()
	if _open and PAD_HUB.using_pad():
		# The right stick scrolls the lines.
		var bar := _text.get_v_scroll_bar()
		bar.value += PAD_HUB.right_stick().y * delta * float(UI.u) * 40.0


func _fill() -> void:
	_seen = world.message_log_serial()
	var all: PackedStringArray = world.message_log()
	if all.is_empty():
		_text.text = "(nothing yet)"
	else:
		_text.text = "\n".join(all)
	# Newest at the bottom: scroll there once the text has been laid out.
	_scroll_to_end.call_deferred()


func _scroll_to_end() -> void:
	if _text != null:
		_text.scroll_to_line(maxi(_text.get_line_count() - 1, 0))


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
		close()
		get_viewport().set_input_as_handled()
	elif event is InputEventKey and event.pressed and not event.echo:
		if KEYMAP.matches(event, KEYMAP.CLOSE_PANEL) or KEYMAP.matches(event, KEYMAP.OPEN_LOG):
			close()
			get_viewport().set_input_as_handled()
