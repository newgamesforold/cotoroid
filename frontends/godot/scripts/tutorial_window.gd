# SPDX-License-Identifier: GPL-3.0-or-later
#
# The windows a script pops up with a text to read. Presentation only. Three routines share it:
#
#  * the tutorial window (ShowTutorialWindow, protocol Presentation `TutorialWindow { window }`;
#    effects-gaps ADR-0029 amendment 6);
#  * KotOR II's message box (DisplayMessageBox, `MessageBox { strref, icon }`; amendment 28): the
#    text of a string reference, with the picture the script names beside it and no title;
#  * KotOR II's datapad (DisplayDatapad, `Datapad { item, text }`; amendment 28): an item's name
#    as the title and its description. The core sends the last two at every call.
#
# A tutorial window's text is `tutorial.2da`: `CotoroidWorld.tutorial_window(window)` names the row from the window
# the script gave (KotOR I's three windows by label, KotOR II's by row number) and returns the
# talk-table text of its messages as pages, all shown together as paragraphs. A key placeholder in
# the text ("<ActionUp>") shows the key bound to that action now (`KEYMAP.fill_keys`).
# The core sends the event once per window (its record is saved), so a repeat call never reaches
# this screen. A window with no text (no table, no such row, no talk-table text) is counted,
# warned about, and nothing opens.
#
# A message or a datapad with no text is counted and warned about in the same way.
#
# While one is open the core's clock is held (as every panel does) and the key presses are released;
# Enter, Space, Esc or the Continue button closes it. Several that arrive together queue and show
# one after the other.
#
# PROVISIONAL: that the window holds the game, and showing all of a row's messages
# in one window (only Return_To_Base has more than one).
extends CanvasLayer

const UI := preload("res://scripts/ui_kit.gd")
const KEYMAP := preload("res://scripts/keymap.gd")
const PAD_HUB := preload("res://scripts/pad_hub.gd")

## Above every panel the player can have open, under the pause menu (journal 9).
const LAYER := 12
const WIDTH := 28.0

var world

## The side of a message's picture, in units.
const PICTURE := 5.0

## Counters: shown, no_text (a window that names no text).
var counts := {"shown": 0, "no_text": 0}

var _root: Control
var _body: VBoxContainer
var _open := false
var _queue: Array = []
## The pictures shown so far, by path (ui_kit.gd `picture`).
var _pictures := {}
## The clock was already held when we opened, so closing must not release it.
var _hold_was_ours := false


func setup(w) -> void:
	world = w
	name = "TutorialWindow"
	layer = LAYER
	var made: Array = UI.modal(WIDTH)
	_root = made[0]
	_body = made[1]
	_root.visible = false
	add_child(_root)


func is_open() -> bool:
	return _open


## Queues window `window`; opens it now when none is open. Returns true when it has text.
func show_window(window: int) -> bool:
	var info: Dictionary = world.tutorial_window(window) if world != null and world.has_method("tutorial_window") else {}
	info["title"] = "Tutorial"
	info["icon"] = ""
	return _enqueue(info, "window %d has no text (tutorial.2da or its talk-table text is missing)" % window)


## Queues the message box with the text of `strref` and the picture `icon` names ("" for none).
func show_message(strref: int, icon: String) -> bool:
	var info: Dictionary = world.message_box(strref, icon) if world != null and world.has_method("message_box") else {}
	return _enqueue(info, "message %d has no talk-table text" % strref)


## Queues the datapad `item` with the references of its texts (-1 for none).
func show_datapad(item: int, name_ref: int, description_ref: int) -> bool:
	var info: Dictionary = world.datapad(item, name_ref, description_ref) if world != null and world.has_method("datapad") else {}
	return _enqueue(info, "datapad %d has no text" % item)


# Queues a window `{ok, title, pages, icon}`; `missing` says what has no text when it is not ok.
func _enqueue(info: Dictionary, missing: String) -> bool:
	if not bool(info.get("ok", false)):
		counts["no_text"] += 1
		push_warning("tutorial_window: " + missing)
		return false
	_queue.append(info)
	if not _open:
		_next()
	return true


func _next() -> void:
	if _queue.is_empty():
		_close()
		return
	var info: Dictionary = _queue.pop_front()
	UI.clear(_body)
	var title := str(info.get("title", ""))
	if title != "":
		# An item's name may be long.
		var heading := UI.text(title, "title", UI.CYAN, true)
		heading.name = "Title"
		UI.min_size(heading, WIDTH - 3.0)
		_body.add_child(heading)
		_body.add_child(UI.rule())
	# The pages scroll when they would run past the window (a large unit, a small window).
	var scroll := ScrollContainer.new()
	scroll.follow_focus = true
	scroll.name = "Pages"
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	var pages := VBoxContainer.new()
	pages.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.gap(pages, 0.4)
	scroll.add_child(pages)
	var text_width := WIDTH - 3.0
	var picture := UI.picture(str(info.get("icon", "")), _pictures)
	if picture == null:
		_body.add_child(scroll)
	else:
		# A message's picture stands left of its text.
		var row := HBoxContainer.new()
		UI.gap(row, 1.0)
		var image := TextureRect.new()
		image.name = "Picture"
		image.texture = picture
		image.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		image.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
		image.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		UI.min_size(image, PICTURE, PICTURE)
		row.add_child(image)
		scroll.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		row.add_child(scroll)
		_body.add_child(row)
		text_width -= PICTURE + 1.0
	for page in info["pages"]:
		var paragraph := UI.text(KEYMAP.fill_keys(String(page)), "body", UI.TEXT, true)
		UI.min_size(paragraph, text_width)
		pages.add_child(paragraph)
	var button := UI.primary("Continue", dismiss)
	button.name = "Continue"
	_body.add_child(button)
	_fit_pages.call_deferred(scroll, pages)
	if not _open:
		_open = true
		_hold_was_ours = world != null and not world.inventory_open()
		if world != null:
			world.input_release_all()
			world.set_inventory_open(true)
		_root.visible = true
		PAD_HUB.hold(self, true)
	UI.focus(button)
	counts["shown"] += 1


## Closes the window in front; the next queued one opens.
func dismiss() -> void:
	if not _open:
		return
	_next()


func _close() -> void:
	_open = false
	PAD_HUB.hold(self, false)
	_root.visible = false
	if world != null and _hold_was_ours:
		world.set_inventory_open(false)


func _input(event: InputEvent) -> void:
	if _open and event is InputEventJoypadButton and event.pressed:
		# A or B dismisses; the window holds the rest of the pad while it is open.
		get_viewport().set_input_as_handled()
		if PAD_HUB.pad_pressed(event, &"ui_accept") or PAD_HUB.cancel(event):
			dismiss()
		return
	if not _open or not (event is InputEventKey) or not event.pressed or event.echo:
		return
	if event.keycode in [KEY_ENTER, KEY_KP_ENTER, KEY_SPACE, KEY_ESCAPE]:
		get_viewport().set_input_as_handled()
		dismiss()
	else:
		# The window holds the keyboard while it is open.
		get_viewport().set_input_as_handled()


# Sizes the pages' scroll to its text, up to what the window leaves under the title and button.
# The text's height is known one frame after it is wrapped.
func _fit_pages(scroll: ScrollContainer, pages: Control) -> void:
	await get_tree().process_frame
	if not is_instance_valid(scroll) or not is_instance_valid(pages):
		return
	var room := get_viewport().get_visible_rect().size.y * 0.92 - UI.u * 10.0
	scroll.custom_minimum_size.y = minf(pages.get_combined_minimum_size().y, maxf(room, UI.u * 4.0))
