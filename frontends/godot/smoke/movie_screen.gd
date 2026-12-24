# SPDX-License-Identifier: GPL-3.0-or-later
#
# The movie layer (scripts/movie_screen.gd) headless, against the install's shortest movie:
#   (a) it plays to the end and emits `finished`; a missing movie emits `finished` at once, no
#       hang; a simulated Esc skips a skippable movie and is consumed (nothing reaches an
#       `_unhandled_input` node), the key-up after it too, while the release of a key that was
#       never pressed passes; an unskippable movie ignores Esc;
#   (b) a stand-in world with two pending movies (one missing): `poll_world` plays them in turn,
#       calls `movie_done` for each, and a stand-in clock that follows the stepper's rule (it
#       ticks only while no movie is pending) stands still meanwhile and runs again after;
#   plus the picture fit and the upscaling setting's mapping.
# Prints MOVIE_SCREEN_OK, MOVIE_SCREEN_SKIPPED when the install has no movies (the Rust test then
# skips), MOVIE_SCREEN_FAIL: <why> with exit code 1. Counts only.
extends Node

const MOVIE_SCREEN := preload("res://scripts/movie_screen.gd")

# What a `_unhandled_input` node (the world, a menu) would see.
class Probe:
	extends Node
	var seen := 0

	func _unhandled_input(_event: InputEvent) -> void:
		seen += 1


# A CotoroidWorld's movie calls.
class FakeWorld:
	extends RefCounted
	var pending: Array = []
	var done_calls := 0
	var ticks := 0

	func movie_pending() -> bool:
		return not pending.is_empty()

	func movie_current_name() -> String:
		return pending[0][0] if not pending.is_empty() else ""

	func movie_current_skippable() -> bool:
		return pending[0][1] if not pending.is_empty() else false

	func movie_done() -> void:
		done_calls += 1
		if not pending.is_empty():
			pending.remove_at(0)


var _screen
var _probe: Probe
var _finished := 0


func _fail(message: String) -> void:
	printerr("MOVIE_SCREEN_FAIL: ", message)
	get_tree().quit(1)


func _ready() -> void:
	_run.call_deferred()


func _pad_button(button: int, pressed: bool) -> void:
	var event := InputEventJoypadButton.new()
	event.button_index = button
	event.pressed = pressed
	Input.parse_input_event(event)


func _frames(count: int) -> void:
	for i in count:
		await get_tree().process_frame


# Waits up to `seconds` of wall time for `_finished` to reach `count`; the elapsed seconds, or -1.
func _wait_finished(count: int, seconds: float) -> float:
	var start := Time.get_ticks_msec()
	while _finished < count:
		if (Time.get_ticks_msec() - start) / 1000.0 > seconds:
			return -1.0
		await get_tree().process_frame
	return (Time.get_ticks_msec() - start) / 1000.0


func _key(code: Key, pressed: bool) -> void:
	var event := InputEventKey.new()
	event.keycode = code
	event.physical_keycode = code
	event.pressed = pressed
	Input.parse_input_event(event)


func _run() -> void:
	var catalogue := CotoroidMovie.new()
	var names := catalogue.list()
	if names.is_empty():
		print("MOVIE_SCREEN_SKIPPED: no movies configured (%s)" % catalogue.last_error())
		get_tree().quit(0)
		return
	var shortest := ""
	var shortest_length := 1.0e9
	for name in names:
		var probe := CotoroidMovie.new()
		if probe.open(name) and probe.duration_seconds() > 0.2 and probe.duration_seconds() < shortest_length:
			shortest = name
			shortest_length = probe.duration_seconds()
		probe.close()
	if shortest == "":
		_fail("no movie could be opened")
		return
	print("MOVIE_SCREEN movies=%d shortest_seconds=%.1f" % [names.size(), shortest_length])

	# The fit and the setting's mapping.
	var wide: Rect2 = MOVIE_SCREEN.fit(Vector2(1920, 1080), Vector2(640, 272))
	var four_three: Rect2 = MOVIE_SCREEN.fit(Vector2(1920, 1080), Vector2(640, 480))
	var narrow: Rect2 = MOVIE_SCREEN.fit(Vector2(1000, 1000), Vector2(640, 272))
	var ultra: Rect2 = MOVIE_SCREEN.fit(Vector2(3440, 1440), Vector2(640, 480))
	if not (wide.size.is_equal_approx(Vector2(1920, 816)) and wide.position.is_equal_approx(Vector2(0, 132))):
		_fail("fit 2.35:1 in 16:9: %s" % wide)
		return
	if not (four_three.size.is_equal_approx(Vector2(1440, 1080)) and four_three.position.is_equal_approx(Vector2(240, 0))):
		_fail("fit 4:3 in 16:9: %s" % four_three)
		return
	if not (is_equal_approx(narrow.size.x, 1000.0) and is_equal_approx(narrow.get_center().y, 500.0)):
		_fail("fit on a narrow screen: %s" % narrow)
		return
	if not (is_equal_approx(ultra.size.y, 1440.0) and is_equal_approx(ultra.get_center().x, 1720.0)):
		_fail("fit on an ultrawide screen: %s" % ultra)
		return
	if MOVIE_SCREEN.upscaling_mode("sharp") != 2 or MOVIE_SCREEN.upscaling_mode("smooth") != 1 or MOVIE_SCREEN.upscaling_mode("off") != 0:
		_fail("upscaling modes")
		return
	print("MOVIE_SCREEN fit_ok modes_ok")

	_screen = MOVIE_SCREEN.new()
	add_child(_screen)
	_screen.finished.connect(func(): _finished += 1)
	_probe = Probe.new()
	add_child(_probe)
	if _screen.layer != 95 or _screen.visible or _screen.is_playing():
		_fail("a new layer is hidden and idle, layer 95")
		return

	# A missing movie ends at once.
	var started := Time.get_ticks_msec()
	_screen.play(PackedStringArray(["no_such_movie"]), true)
	if _finished != 1 or _screen.is_playing() or _screen.visible or Time.get_ticks_msec() - started > 2000:
		_fail("a missing movie must end at once (finished=%d)" % _finished)
		return
	print("MOVIE_SCREEN missing_ends_at_once")

	# A real movie plays to its end by itself.
	_screen.play(PackedStringArray([shortest]), true)
	if not _screen.is_playing() or not _screen.visible:
		_fail("play must show the layer")
		return
	var took: float = await _wait_finished(2, shortest_length + 12.0)
	if took < 0.0:
		_fail("the movie did not finish within its length + 12 s")
		return
	if _screen.is_playing() or _screen.visible:
		_fail("the layer must be hidden after the movie")
		return
	print("MOVIE_SCREEN played_seconds=%.1f length=%.1f" % [took, shortest_length])

	# Esc skips a skippable movie and nothing leaks; the key-up after it is consumed too.
	_screen.play(PackedStringArray([shortest, "no_such_movie"]), true)
	await _frames(10)
	_probe.seen = 0
	_key(KEY_ESCAPE, true)
	await _frames(2)
	# The first movie was skipped; the (missing) second one ended the run.
	if _finished != 3 or _screen.is_playing():
		_fail("Esc must skip to the end of the list (finished=%d)" % _finished)
		return
	_key(KEY_ESCAPE, false)
	await _frames(2)
	if _probe.seen != 0:
		_fail("the Escape press or its key-up reached the world (%d)" % _probe.seen)
		return
	_key(KEY_Q, false)
	await _frames(2)
	if _probe.seen != 1:
		_fail("the release of a key that was never pressed must pass (%d)" % _probe.seen)
		return
	print("MOVIE_SCREEN skipped_consumed")

	# A click skips too; other keys are consumed and skip nothing.
	_screen.play(PackedStringArray([shortest]), true)
	await _frames(5)
	_probe.seen = 0
	_key(KEY_W, true)
	_key(KEY_W, false)
	await _frames(2)
	if not _screen.is_playing() or _probe.seen != 0:
		_fail("an ordinary key must be consumed and skip nothing")
		return
	var click := InputEventMouseButton.new()
	click.button_index = MOUSE_BUTTON_LEFT
	click.pressed = true
	Input.parse_input_event(click)
	await _frames(2)
	if _screen.is_playing() or _finished != 4:
		_fail("a left click must skip")
		return
	click = InputEventMouseButton.new()
	click.button_index = MOUSE_BUTTON_LEFT
	click.pressed = false
	Input.parse_input_event(click)
	await _frames(2)
	if _probe.seen != 0:
		_fail("the click or its release reached the world")
		return
	print("MOVIE_SCREEN click_skips")

	# A pad face button (or Start) skips; other pad buttons are consumed and skip nothing; the release is consumed.
	_screen.play(PackedStringArray([shortest]), true)
	await _frames(5)
	_probe.seen = 0
	_pad_button(JOY_BUTTON_LEFT_SHOULDER, true)
	_pad_button(JOY_BUTTON_LEFT_SHOULDER, false)
	await _frames(2)
	if not _screen.is_playing() or _probe.seen != 0:
		_fail("a shoulder button must be consumed and skip nothing")
		return
	_pad_button(JOY_BUTTON_A, true)
	await _frames(2)
	if _screen.is_playing():
		_fail("a pad face button must skip")
		return
	_pad_button(JOY_BUTTON_A, false)
	await _frames(2)
	if _probe.seen != 0:
		_fail("the pad button or its release reached the world")
		return
	print("MOVIE_SCREEN pad_skips")

	# An unskippable movie ignores Esc (and stop() ends it for the caller).
	_screen.play(PackedStringArray([shortest]), false)
	await _frames(5)
	_key(KEY_ESCAPE, true)
	_key(KEY_ESCAPE, false)
	await _frames(3)
	if not _screen.is_playing() or _screen.skip():
		_fail("an unskippable movie must ignore Esc")
		return
	_screen.stop()
	if _screen.is_playing() or _screen.visible:
		_fail("stop() must end the layer")
		return
	print("MOVIE_SCREEN unskippable_ok")

	# (b) A stand-in world: two pending movies, the second missing. Its clock follows the stepper's
	# rule: it ticks only while no movie is pending.
	var fake := FakeWorld.new()
	fake.pending = [[shortest, true], ["no_such_movie", true]]
	var before := _finished
	var ticks_while_pending := 0
	var ticks_after := 0
	var start := Time.get_ticks_msec()
	var skipped := false
	while Time.get_ticks_msec() - start < int((shortest_length + 15.0) * 1000.0):
		if fake.movie_pending():
			_screen.poll_world(fake)
		else:
			fake.ticks += 1
			ticks_after += 1
			if ticks_after >= 5:
				break
		if fake.movie_pending() and not skipped and Time.get_ticks_msec() - start > 600:
			skipped = _screen.skip()
		if fake.movie_pending():
			ticks_while_pending += fake.ticks
		await get_tree().process_frame
	if ticks_after < 5:
		_fail("the stand-in world never ran again (done=%d, pending=%d)" % [fake.done_calls, fake.pending.size()])
		return
	if fake.done_calls != 2 or ticks_while_pending != 0 or _screen.is_playing():
		_fail("stand-in world: done=%d ticks_while_pending=%d playing=%s" % [fake.done_calls, ticks_while_pending, _screen.is_playing()])
		return
	if _finished <= before:
		_fail("finished must be emitted for world movies")
		return
	print("MOVIE_SCREEN world_done=%d ticks_while_pending=%d ticks_after=%d" % [fake.done_calls, ticks_while_pending, ticks_after])
	print("MOVIE_SCREEN_OK")
	get_tree().quit(0)
