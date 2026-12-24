# SPDX-License-Identifier: GPL-3.0-or-later
#
# The ending screen (ADR-0050): shown once a script has ended the game after it started the
# credit sequence (CotoroidWorld.game_end_kind() == "credits": the campaign's end, not a loss;
# a loss keeps the death screen). The core runs no sequence; this screen rolls what the
# content holds: the text of the profile's credits table (CotoroidWorld.credit_lines(), one
# block per row, from the talk table) over black, upward, once. It then shows a closing page
# with "Main menu" and "Quit to desktop". Esc, Enter or Space skips the roll to the closing
# page. A profile without the table, or a talk table that has none of its text, goes straight
# to the closing page. The movies the content queues (the original's final cinematic, queued before
# the credits) are shown first by the movie layer (scripts/movie_screen.gd; module.gd polls it, and
# the stepper holds the world meanwhile). The roll starts only once the world has no movie pending:
# `_refresh` waits for `movie_pending()` to turn false, then shows the screen, so the credits follow
# the film. A stand-in world without `movie_pending` has none.
#
# It only offers actions and never changes the core's state. While it is shown the core's
# clock is held (CotoroidWorld.set_inventory_open, the hold of every panel) and it takes Esc,
# so the pause menu does not open over it. The scene connects `menu_requested` (the title
# scene replaces the game) and `quit_requested`.
extends CanvasLayer

const UI := preload("res://scripts/ui_kit.gd")
const KEYMAP := preload("res://scripts/keymap.gd")
const PAD_HUB := preload("res://scripts/pad_hub.gd")

signal quit_requested
## "Main menu" was chosen (launch.gd takes the scene back to the title).
signal menu_requested

# Above the death screen (30) and every panel.
const LAYER := 31
# The roll's speed in units per second, and the width of its column in units.
const ROLL_SPEED := 2.4
const COLUMN := 30.0
# Frames between two looks at the core.
const POLL_FRAMES := 15
# The black behind the roll.
const BLACK := Color(0.0, 0.0, 0.0, 1.0)

# A CotoroidWorld (untyped so that smoke tests can pass a stand-in).
var world

var _shown := false
# The game has ended but a movie is still to be shown (checked every frame so the roll follows at once).
var _waiting_for_movies := false
var _page := ""
var _root: Control
var _roll: Control
var _column: VBoxContainer
var _body: VBoxContainer
var _panel: Control
var _closing: Control
var _frames := 0
var _offset := 0.0
var _lines := PackedStringArray()


func setup(w) -> void:
	world = w
	name = "EndingScreen"
	layer = LAYER
	_root = Control.new()
	_root.set_anchors_preset(Control.PRESET_FULL_RECT)
	_root.mouse_filter = Control.MOUSE_FILTER_STOP
	_root.visible = false
	var black := ColorRect.new()
	black.color = BLACK
	black.set_anchors_preset(Control.PRESET_FULL_RECT)
	black.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_root.add_child(black)
	_roll = Control.new()
	_roll.set_anchors_preset(Control.PRESET_FULL_RECT)
	_roll.clip_contents = true
	_roll.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_root.add_child(_roll)
	_column = VBoxContainer.new()
	_column.mouse_filter = Control.MOUSE_FILTER_IGNORE
	UI.gap(_column, 1.6)
	UI.min_size(_column, COLUMN)
	_roll.add_child(_column)
	var made: Array = UI.modal(1.0)
	var closing: Control = made[0]
	_body = made[1]
	_panel = _body.get_parent()
	_closing = closing
	closing.visible = false
	closing.name = "Closing"
	_root.add_child(closing)
	add_child(_root)
	UI.adopt(_root)
	_refresh()


func is_shown() -> bool:
	return _shown


## "roll" while the credits roll, "end" on the closing page, "" while not shown.
func page() -> String:
	return _page


## The lines of the roll (tests read it).
func lines() -> PackedStringArray:
	return _lines


func _process(delta: float) -> void:
	if world == null or not world.has_module():
		return
	if _page == "roll":
		_offset -= ROLL_SPEED * UI.u * delta
		_column.position = Vector2((_root.get_viewport_rect().size.x - _column.size.x) * 0.5, _offset)
		# The last line has left the top of the screen.
		if _offset < -(_column.get_combined_minimum_size().y + 2.0 * UI.u):
			show_page("end")
		return
	_frames += 1
	if _frames >= POLL_FRAMES or _waiting_for_movies:
		_frames = 0
		_refresh()


func _refresh() -> void:
	var ended: bool = world.has_module() and world.has_method("game_end_kind") and world.game_end_kind() == "credits"
	# The credits wait for the movies; the next frame looks again.
	_waiting_for_movies = ended and not _shown and world.has_method("movie_pending") and world.movie_pending()
	if _waiting_for_movies:
		return
	if ended and not _shown:
		_shown = true
		PAD_HUB.hold(self, true)
		world.input_release_all()
		world.set_inventory_open(true)
		_root.visible = true
		_lines = world.credit_lines() if world.has_method("credit_lines") else PackedStringArray()
		show_page("roll" if not _lines.is_empty() else "end")


# ---- pages: layout only ----

func show_page(page_name: String) -> void:
	_page = page_name
	if page_name == "roll":
		_fill_roll()
		_roll.visible = true
		_closing.visible = false
	else:
		_roll.visible = false
		_closing.visible = true
		_page_end()


# One block per row, centred, over black; the column starts below the bottom edge.
func _fill_roll() -> void:
	UI.clear(_column)
	for line in _lines:
		var l := UI.text(line, "body", UI.TEXT, true)
		l.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
		UI.min_size(l, COLUMN)
		_column.add_child(l)
	_column.size = Vector2.ZERO
	var view := _root.get_viewport_rect().size
	_column.position = Vector2((view.x - COLUMN * UI.u) * 0.5, view.y)
	_offset = view.y


func _page_end() -> void:
	UI.clear(_body)
	UI.min_size(_panel, 28.0)
	_body.add_child(UI.text("The end.", "title", UI.GOLD))
	_body.add_child(UI.rule())
	var first: Button = UI.primary("Main menu", menu_requested.emit)
	first.alignment = HORIZONTAL_ALIGNMENT_LEFT
	_body.add_child(first)
	_body.add_child(UI.button("Quit to desktop", quit_requested.emit))
	Callable(UI, "focus").bind(first).call_deferred()


## Skips the roll to the closing page; nothing on the closing page.
func skip() -> void:
	if _shown and _page == "roll":
		show_page("end")


# Esc, Enter and Space skip the roll; Esc is otherwise swallowed (no pause menu over this screen).
# Keys come through `_unhandled_key_input` (the key handler of old, which tests call), the pad through `_unhandled_input`.
func _unhandled_key_input(event: InputEvent) -> void:
	_handle_unhandled(event)


func _unhandled_input(event: InputEvent) -> void:
	if not (event is InputEventKey):
		_handle_unhandled(event)


func _handle_unhandled(event: InputEvent) -> void:
	if not _shown:
		return
	# A or B on the pad skips the roll (nothing has the focus then).
	if PAD_HUB.cancel(event) or PAD_HUB.pad_pressed(event, &"ui_accept"):
		if _page == "roll":
			skip()
		get_viewport().set_input_as_handled()
		return
	if event is InputEventKey and event.pressed and not event.echo:
		if KEYMAP.matches(event, KEYMAP.CLOSE_PANEL) or event.keycode in [KEY_ENTER, KEY_KP_ENTER, KEY_SPACE]:
			if _page == "roll":
				skip()
				get_viewport().set_input_as_handled()
			elif KEYMAP.matches(event, KEYMAP.CLOSE_PANEL):
				get_viewport().set_input_as_handled()
