# SPDX-License-Identifier: GPL-3.0-or-later
#
# The loading screen, and the veil over the first moments of a game (the first moments of a new game).
# An opaque screen with the word LOADING goes up before the
# blocking work starts and stays until the first picture is the right one, then fades out.
# The load takes the main thread, so no frame comes by itself once it starts, and a new
# control draws only in a frame. So the scene either waits for frames after `cover` (a start)
# or keeps one built with `cover_hidden`, drawn but transparent, for `show_now` (a load in the
# running scene). Without it the player saw a black window during the load, and then the scene's
# default orbit camera (a view from above the ceiling of the first room) for the few ticks
# before the opening conversation took the camera.
#
# After `lift_when_ready` the screen lifts when a content camera is in force (the opening
# cutscene's first shot), or after the given world ticks without one, or after
# MAX_WAIT_SECONDS of real time if the clock is held and no tick comes. It then fades out
# over FADE_SECONDS and frees itself. Presentation only: nothing here is core state, a hash
# or a save, and no gameplay waits for it. Never made headless (module.gd).
#
# The bar shows how much of the load is done (load_progress.gd): the load's steps tell `progress`,
# and the bar follows it, so it only moves when work is done and is full when the screen lifts.
extends CanvasLayer

const UI := preload("res://scripts/ui_kit.gd")
const LOAD_PROGRESS := preload("res://scripts/load_progress.gd")
const SHADER_WARMUP := preload("res://scripts/shader_warmup.gd")

## World ticks of waiting for a content camera in a new game. end_m01aa's opening takes the
## camera at tick 8 (measured with smoke/content_camera.tscn); the core ticks at 60 Hz, so
## this is half a second.
const GRACE_TICKS := 30
## The same for a restored save: its camera is in the save, and the player should not lose
## time under the screen.
const GRACE_TICKS_RESTORED := 2
## Real-time cap on the wait, whatever the clock does.
const MAX_WAIT_SECONDS := 2.0
## Real-time cap on the wait while a movie holds the clock, a safety against a movie that never
## ends (the movie layer ends its own movies: a watchdog, not a timer).
const MAX_MOVIE_WAIT_SECONDS := 600.0
## Frames really drawn with the scene built (RenderingServer.frame_post_draw) before the fade
## starts, so the first-frame compile and upload hitch happens under the screen. 0 turns it off.
const MIN_DRAWN_FRAMES := 3
## Real-time cap on that wait, counted from lift_when_ready: if the draw signal does not come the
## screen lifts as it did before.
const DRAW_WAIT_MSEC := 1500
## The fade-in once the veil lifts.
const FADE_SECONDS := 0.3
## The longest frame time the veil counts.
const MAX_STEP_SECONDS := 0.05
## How fast the bar closes on the load's progress: the share of the gap left after a second is
## e^-BAR_RATE. Only a smoothing of the steps between two frames.
const BAR_RATE := 12.0
## The bar's size in units.
const BAR_UNITS := Vector2(24.0, 0.28)

# A CotoroidWorld (untyped so a smoke can stand a stub in for it).
var world
## How far the load is, told by whatever runs it (module.gd, threaded_load.gd).
var progress := LOAD_PROGRESS.new()
var _root: ColorRect
var _bar: ColorRect
var _bar_size := Vector2.ZERO
var _track: ColorRect
var _labels: Array = []  # [Label, drop in units]
var _note: Label
var _grace := GRACE_TICKS
var _start_tick := 0
var _waited := 0.0
var _movie_waited := 0.0
# The part of the bar shown as done, 0 to 1.
var _shown := 0.0
var _fade_left := -1.0
var _armed := true
var _drawn := 0
var _drawn_since_msec := 0


## Builds a screen that shows from the next frame on. Call once the node is in the tree.
func cover() -> void:
	# The autosave waits while a screen covers the world (autosave.gd).
	add_to_group("loading_veil")
	# Above the HUD and every panel.
	layer = 90
	_root = ColorRect.new()
	_root.name = "StartVeil"
	_root.mouse_filter = Control.MOUSE_FILTER_STOP
	_root.set_anchors_preset(Control.PRESET_FULL_RECT)
	_root.color = Color.BLACK
	add_child(_root)
	# The kit's theme and unit, set now: this is drawn before any layout runs. The sizes below
	# are laid out again whenever the unit changes (a resize or the Interface scale).
	_root.set_meta("ui_on_unit", _lay)
	UI.adopt(_root)
	_root.add_child(_centred(UI.text("Loading", "title"), -1.5))
	_track = ColorRect.new()
	_track.color = Color(UI.LINE, 0.4)
	_track.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_root.add_child(_track)
	_bar = ColorRect.new()
	_bar.color = UI.CYAN
	_bar.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_track.add_child(_bar)
	get_viewport().size_changed.connect(_lay)
	_lay()


## Says under the bar what the load waits for, when that is not the usual (save_check.gd); empty
## takes the words away.
func note(words: String) -> void:
	if _note == null:
		if words == "":
			return
		_note = _centred(UI.text("", "body"), 3.4)
		_note.name = "Note"
		_root.add_child(_note)
		_lay()
	_note.text = words


## `cover`, transparent and letting clicks through until `show_now`.
func cover_hidden() -> void:
	cover()
	_armed = false
	_root.modulate.a = 0.0
	_root.mouse_filter = Control.MOUSE_FILTER_IGNORE


## Whether the screen covers the world now (shown, not yet freed; a kept `cover_hidden` one does not).
func covering() -> bool:
	return _root != null and _armed and not is_queued_for_deletion()


## Shows a `cover_hidden` screen and draws it now, before the caller blocks. Needs one frame
## since `cover_hidden`.
func show_now() -> void:
	_armed = true
	_root.modulate.a = 1.0
	_root.mouse_filter = Control.MOUSE_FILTER_STOP
	RenderingServer.force_draw()


## Starts the wait for the first picture: `grace` world ticks at most.
func lift_when_ready(w, grace := GRACE_TICKS) -> void:
	world = w
	_grace = grace
	_start_tick = world.tick()
	_waited = 0.0
	_movie_waited = 0.0
	_drawn = 0
	_drawn_since_msec = Time.get_ticks_msec()
	progress.enter("settle")
	# Frames the scene is really drawn in, counted from here (the scene is built by now). Headless
	# there is no drawing, so the old rule alone applies.
	if _needs_draws():
		if not RenderingServer.frame_post_draw.is_connected(_on_drawn):
			RenderingServer.frame_post_draw.connect(_on_drawn)
		# Compile the effect shaders under this screen, once per session (no-op headless).
		SHADER_WARMUP.begin(get_viewport())


## Whether this run draws at all (false headless): only then are drawn frames required.
func _needs_draws() -> bool:
	return MIN_DRAWN_FRAMES > 0 and DisplayServer.get_name() != "headless"


func _on_drawn() -> void:
	# Only a frame that really drew this screen counts.
	if _root != null and _armed and is_inside_tree():
		_drawn += 1


## Whether the picture has been drawn enough times to lift (always true headless, or when the
## draw signal does not come within DRAW_WAIT_MSEC of the other conditions being met).
func _drawn_enough() -> bool:
	if not _needs_draws() or _drawn >= MIN_DRAWN_FRAMES:
		return true
	return Time.get_ticks_msec() - _drawn_since_msec >= DRAW_WAIT_MSEC


## How much of the wait for the first picture is over, 0 to 1: its ticks and its drawn frames.
func _settled() -> float:
	var ticks := clampf(float(world.tick() - _start_tick) / float(maxi(1, _grace)), 0.0, 1.0)
	if not _needs_draws():
		return ticks
	return (ticks + clampf(float(_drawn) / float(MIN_DRAWN_FRAMES), 0.0, 1.0)) * 0.5


## Whether the veil is still fully opaque (waiting for the first picture).
func is_waiting() -> bool:
	return _fade_left < 0.0


## Whether the world's music, ambience and sounds wait under this screen: while it is shown and
## still opaque. The area's music would otherwise start under the word LOADING, before a movie the
## first ticks announce (the new game's opening crawl). They start
## with the fade.
func holds_sound() -> bool:
	return _root != null and _armed and is_waiting() and not is_queued_for_deletion()


# A label across the screen with its text in the middle, `drop` units below the centre. No
# container: a container lays out a frame later, and this is drawn straight away.
func _centred(l: Label, drop: float) -> Label:
	l.anchor_left = 0.0
	l.anchor_right = 1.0
	l.anchor_top = 0.5
	l.anchor_bottom = 0.5
	l.offset_left = 0.0
	l.offset_right = 0.0
	l.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	l.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	_labels.append([l, drop])
	return l


# Sizes and places the labels and the bar from the current unit and window.
func _lay() -> void:
	if _root == null or _track == null:
		return
	var vp := _root.get_viewport_rect().size
	var u := float(UI.u)
	for pair in _labels:
		var l: Label = pair[0]
		l.offset_top = float(pair[1]) * u - u * 1.5
		l.offset_bottom = float(pair[1]) * u + u * 1.5
	_bar_size = (BAR_UNITS * u).max(Vector2(u * 0.3, u * 0.1))
	_track.size = _bar_size
	_track.position = Vector2((vp.x - _bar_size.x) * 0.5, vp.y * 0.5 + u * 1.2)
	_place_bar()


func _place_bar() -> void:
	_bar.size = Vector2(_bar_size.x * _shown, _bar_size.y)


## The part of the bar shown as done, 0 to 1.
func bar_fraction() -> float:
	return _shown


func _process(delta: float) -> void:
	# A hitching frame (the scene was built just before) must not eat the fade.
	delta = minf(delta, MAX_STEP_SECONDS)
	if _root == null or not _armed:
		return
	_shown = lerpf(_shown, progress.value(), 1.0 - exp(-BAR_RATE * delta))
	_place_bar()
	# While the screen is up, compile the effect shaders one a frame, in the frames no model parse
	# runs (`prepare_step` skips the others: the two waiting on each other froze a new game);
	# `lift_when_ready` compiles what is left and draws them once.
	if _fade_left < 0.0:
		SHADER_WARMUP.prepare_step()
	if _fade_left >= 0.0:
		_fade_left -= delta
		if _fade_left <= 0.0:
			queue_free()
			return
		_root.modulate.a = _fade_left / FADE_SECONDS
		return
	if world == null:
		return
	# A movie announced with the module change plays over this screen and holds the core's clock
	# (movie_screen.gd), so no tick comes and the 2 s cap would run out under it; the screen would
	# then be gone when the movie ends and show the leader at the entry point for the frames before
	# the content's first fade or shot (the Taris opening). The wait
	# resumes when the movie is done, and the ticks it needs are counted from there.
	if world.movie_pending() and _movie_waited < MAX_MOVIE_WAIT_SECONDS:
		_movie_waited += delta
		return
	_waited += delta
	progress.part(_settled())
	if (world.camera_is_content() or world.tick() - _start_tick >= _grace or _waited >= MAX_WAIT_SECONDS) \
			and _drawn_enough():
		if RenderingServer.frame_post_draw.is_connected(_on_drawn):
			RenderingServer.frame_post_draw.disconnect(_on_drawn)
		_fade_left = FADE_SECONDS
		progress.finish()
		_shown = 1.0
		_place_bar()
		# The fade lets clicks through at once.
		_root.mouse_filter = Control.MOUSE_FILTER_IGNORE
