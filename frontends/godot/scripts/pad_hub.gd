# SPDX-License-Identifier: GPL-3.0-or-later
#
# PadHub: the controller's hub (Start in the world). A slim tab strip over whichever player screen is open:
# Inventory, Character, Abilities, Journal, Map, Party, Log, Options. LB / RB switch the screen (the open one
# closes, the next opens through the same calls the keys use), Start closes the hub and the screen, B at the
# top level of a screen closes it as the screen's own Esc does and the hub goes with it. The strip is
# clickable too. It is shown only when the pad opened it: the keys keep opening single screens.
#
# The hub knows no screen. The scene (module.gd) hands over the tabs, each {id, label, node, is_open, open,
# close}: `is_open` -> bool, `open` -> bool (false when the screen cannot open now), `close`. `node` is the
# screen's script, so the strip can keep its workspace clear of the strip. `busy` answers whether any screen
# is still up (the hub ends when none is). Presentation only: nothing of the core is decided here.
#
# Also the home of two helpers every pad-aware screen uses:
#   PAD_HUB.cancel(event)  a joypad B press (the ui_cancel action) -- the screens' Esc on the pad
#   PAD_HUB.hold(holder, on, ctx)  take or give back a PadInput context, once per change
extends CanvasLayer

const UI := preload("res://scripts/ui_kit.gd")

signal opened
signal closed
signal tab_changed(index: int)

## The strip sits this many units from the top; the workspaces are kept below it.
const STRIP_TOP := 0.3
const STRIP_HEIGHT := 2.3
const LAYER := 21

var tabs: Array = []
var busy: Callable
## The tab the hub opens on (the last one used).
var last_tab := 0

var _open := false
var _tab := -1
var _root: Control
var _strip: PanelContainer
var _row: HBoxContainer
var _buttons: Array[Button] = []
var _lb: Control
var _rb: Control
var _switching := false


## Whether `event` is a joypad B press (the screens' Esc on the pad).
static func cancel(event: InputEvent) -> bool:
	return event is InputEventJoypadButton and event.pressed and event.is_action_pressed(&"ui_cancel")


## Whether `event` is a joypad button press of the ui_* action `action` (A is ui_accept...).
static func pad_pressed(event: InputEvent, action: StringName) -> bool:
	return event is InputEventJoypadButton and event.pressed and event.is_action_pressed(action)


## Tests: answers `axis` (a JOY_AXIS_*) in place of the real pad. Empty reads Input.
static var axis_source := Callable()


## An axis of the first connected pad (0 when none), after a dead zone of 0.2.
static func axis(which: int) -> float:
	var v := 0.0
	if axis_source.is_valid():
		v = float(axis_source.call(which))
	else:
		var pads := Input.get_connected_joypads()
		if not pads.is_empty():
			v = Input.get_joy_axis(pads[0], which)
	return v if absf(v) > 0.2 else 0.0


## The right stick.
static func right_stick() -> Vector2:
	return Vector2(axis(JOY_AXIS_RIGHT_X), axis(JOY_AXIS_RIGHT_Y))


## RT less LT (-1 to 1): zoom in, zoom out.
static func trigger_balance() -> float:
	return axis(JOY_AXIS_TRIGGER_RIGHT) - axis(JOY_AXIS_TRIGGER_LEFT)


## Whether the last input came from a pad.
static func using_pad() -> bool:
	var pad := UI.pad_node()
	return pad != null and bool(pad.call("is_pad"))


## Footer hints: `pairs` as UI.key_hints takes them, plus `pad_pairs` ([glyph text, what it does], such as ["X", "Take all"])
## drawn only while a pad is in use (inputs that have no key) and `kb_pairs` only while it is not. Redraws on a device change.
static func hints(box: Control, pairs: Array, pad_pairs := [], kb_pairs := []) -> void:
	draw_hints(box, pairs, pad_pairs, kb_pairs)
	if box.has_meta(&"pad_hints"):
		var known: HintFollower = box.get_meta(&"pad_hints")
		known.pairs = pairs
		known.pad_pairs = pad_pairs
		known.kb_pairs = kb_pairs
		return
	var pad := UI.pad_node()
	if pad == null:
		return
	var follower := HintFollower.new()
	follower.box = box
	follower.pairs = pairs
	follower.pad_pairs = pad_pairs
	follower.kb_pairs = kb_pairs
	follower.redraw = draw_hints
	box.set_meta(&"pad_hints", follower)
	pad.device_changed.connect(follower.on_change, CONNECT_DEFERRED)


static func draw_hints(box: Control, pairs: Array, pad_pairs: Array, kb_pairs: Array) -> void:
	if not using_pad():
		UI.key_hints(box, kb_pairs + pairs)
		return
	UI.key_hints(box, pairs)
	for p in pad_pairs:
		var chip := UI.pad_cap(String(p[0]), float(UI.u))
		chip.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		box.add_child(chip)
		box.add_child(UI.text(String(p[1]), "small"))
		var space := Control.new()
		UI.min_size(space, 0.5)
		box.add_child(space)


## Holds a hint box's device connection in its meta (freed with the box).
class HintFollower extends RefCounted:
	var box: Control
	var pairs: Array = []
	var pad_pairs: Array = []
	var kb_pairs: Array = []
	var redraw: Callable

	func on_change(_pad: bool) -> void:
		if is_instance_valid(box):
			redraw.call(box, pairs, pad_pairs, kb_pairs)


## Takes (`on`) or gives back the pad context `ctx` for `holder`. Safe to call every frame: it acts on a change.
static func hold(holder: Object, on: bool, ctx := &"screen") -> void:
	var held: bool = holder.get_meta(&"pad_ctx_held", false)
	if on == held:
		return
	holder.set_meta(&"pad_ctx_held", on)
	var pad := UI.pad_node()
	if pad == null:
		return
	if on:
		pad.push_context(ctx, holder)
	else:
		pad.pop_context(holder)


func setup(tab_list: Array, is_busy: Callable) -> void:
	tabs = tab_list
	busy = is_busy
	name = "PadHub"
	layer = LAYER
	_root = Control.new()
	_root.name = "Root"
	_root.set_anchors_preset(Control.PRESET_FULL_RECT)
	_root.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_root.visible = false
	add_child(_root)
	_strip = PanelContainer.new()
	_strip.name = "Strip"
	UI.frame(_strip, Color(UI.DEEP, 0.92), UI.LINE, 1.0, 0.6, 0.35)
	_strip.anchor_left = 0.5
	_strip.anchor_right = 0.5
	_strip.grow_horizontal = Control.GROW_DIRECTION_BOTH
	_root.add_child(_strip)
	_row = HBoxContainer.new()
	UI.gap(_row, 0.4)
	_strip.add_child(_row)
	_lb = UI.pad_cap("LB", float(UI.u))
	_row.add_child(_lb)
	for i in tabs.size():
		var b := UI.tab(String(tabs[i]["label"]), _on_tab_pressed.bind(i), false)
		b.name = "Tab_%s" % String(tabs[i]["id"])
		b.focus_mode = Control.FOCUS_NONE
		_row.add_child(b)
		_buttons.append(b)
	_rb = UI.pad_cap("RB", float(UI.u))
	_row.add_child(_rb)
	_root.set_meta("ui_on_unit", func() -> void: _place())
	UI.adopt(_root)
	var pad := UI.pad_node()
	if pad != null:
		pad.device_changed.connect(func(_on: bool) -> void: _show_glyphs())
	_show_glyphs()


func is_open() -> bool:
	return _open


## The index of the tab shown (-1 when closed).
func current() -> int:
	return _tab if _open else -1


func tab_ids() -> Array:
	var ids: Array = []
	for t in tabs:
		ids.append(String(t["id"]))
	return ids


## The strip's bottom edge in pixels (the workspaces start below it).
func strip_bottom() -> float:
	return (STRIP_TOP + STRIP_HEIGHT) * float(UI.u)


## Opens the hub on tab `index` (the last used one when -1); a tab that cannot open is skipped. False when
## no tab opened.
func open(index := -1) -> bool:
	if _open or tabs.is_empty():
		return false
	var start := last_tab if index < 0 else index
	_open = true
	_root.visible = true
	hold(self, true, &"hub")
	_place()
	if not _show_tab(clampi(start, 0, tabs.size() - 1), 1):
		_end()
		return false
	opened.emit()
	return true


## Closes the screen that is open and the hub.
func close() -> void:
	if not _open:
		return
	if _tab >= 0 and _tab < tabs.size():
		var t: Dictionary = tabs[_tab]
		if bool(t["is_open"].call()):
			t["close"].call()
	_end()


func _end() -> void:
	_open = false
	_tab = -1
	_root.visible = false
	hold(self, false, &"hub")
	closed.emit()


## Shows tab `index`: the open screen closes, then it opens. `step` (1 or -1) is the direction to try on when the
## tab cannot open. False when none could.
func _show_tab(index: int, step: int) -> bool:
	_switching = true
	if _tab >= 0 and _tab < tabs.size() and bool(tabs[_tab]["is_open"].call()):
		tabs[_tab]["close"].call()
	var shown := false
	for n in tabs.size():
		var i := posmod(index + n * step, tabs.size())
		var t: Dictionary = tabs[i]
		if bool(t["open"].call()) and bool(t["is_open"].call()):
			_tab = i
			last_tab = i
			shown = true
			break
	_switching = false
	if shown:
		for i in _buttons.size():
			_buttons[i].set_pressed_no_signal(i == _tab)
		_clear_workspace()
		tab_changed.emit(_tab)
	return shown


## LB / RB: the next (+1) or previous (-1) tab.
func step(direction: int) -> void:
	if not _open:
		return
	# A screen the hub does not own (the level-up wizard) is up: the shoulders leave it alone.
	if _tab >= 0 and _tab < tabs.size() and not bool(tabs[_tab]["is_open"].call()):
		return
	_show_tab(posmod(_tab + direction, tabs.size()), direction)


func _on_tab_pressed(index: int) -> void:
	if not _open or index == _tab:
		if index >= 0 and index < _buttons.size():
			_buttons[index].set_pressed_no_signal(index == _tab)
		return
	_show_tab(index, 1)


func _input(event: InputEvent) -> void:
	if not _open:
		return
	if event is InputEventJoypadButton and event.pressed:
		if event.button_index == JOY_BUTTON_START:
			close()
		elif event.is_action_pressed(&"ui_page_up"):
			step(-1)
		elif event.is_action_pressed(&"ui_page_down"):
			step(1)
		else:
			return
		get_viewport().set_input_as_handled()


func _process(_delta: float) -> void:
	if not _open or _switching:
		return
	if not bool(busy.call()):
		_end()
		return
	_clear_workspace()


func _show_glyphs() -> void:
	var pad := UI.pad_node()
	var on := pad != null and bool(pad.call("is_pad"))
	if _lb != null:
		_lb.visible = on
	if _rb != null:
		_rb.visible = on


func _place() -> void:
	if _strip == null:
		return
	_strip.offset_top = STRIP_TOP * float(UI.u)
	_strip.offset_bottom = _strip.offset_top
	_clear_workspace()


# Keeps the open screen's workspace under the strip.
func _clear_workspace() -> void:
	if _tab < 0 or _tab >= tabs.size():
		return
	var node: Variant = tabs[_tab].get("node")
	if not (node is Node) or not is_instance_valid(node):
		return
	var work := (node as Node).find_child("Workspace", true, false)
	if work is Control and (work as Control).visible:
		var edge := strip_bottom() + float(UI.u) * 0.3
		if (work as Control).offset_top < edge:
			(work as Control).offset_top = edge
