# SPDX-License-Identifier: GPL-3.0-or-later
#
# The movie layer: shows the install's Bink movies (CotoroidMovie, crates/cotoroid-godot/src/
# movie_player_api.rs) full screen, over everything, and says when they are done. Presentation
# only: the core only announces movies and blocks nothing; this layer is what makes the world
# wait (the stepper holds its clock while a movie is pending, `set_movie_hold`, which module.gd turns on where it shows movies).
# It needs no world, so the start-up movies and a Movies menu can use it too.
#
# * `play(resrefs, skippable)` shows the movies one after the other and emits `finished` after
#   the last; a movie that cannot be opened logs a warning and the next one starts (never a
#   hang). `started` is emitted when the layer comes up, for the caller to silence the rest.
# * `poll_world(world)` (module.gd, every frame): when a CotoroidWorld has a movie pending and
#   this layer is idle, plays `movie_current_name()` and calls `movie_done()` when it ends or
#   is skipped; the next pending movie follows in the same frame, so the world does not show
#   between two movies.
# * Layer 95: above the loading screen (start_veil.gd, 90) and every panel, the death and
#   ending screens (30, 31); the FPS counter (100) stays on top. It runs while the tree is
#   paused (a module change rebuilds under the loading screen with the tree paused), and the
#   movie over that loading screen plays while the area builds.
# * The picture is fitted inside a centred 16:9 area at the movie's own aspect (640x272 is
#   2.35:1 and gets bars above and below, 640x480 is 4:3 and gets bars at the sides); on a
#   screen narrower than 16:9 the area is the full width (3).
#   The rest is opaque black.
# * Skipping: Esc, Space, Enter and the skip-cutscene key, a left click, or a pad face button or Start, when the movie
#   is skippable. Every key, click and wheel event is consumed while a layer is up (in
#   `_input`, before the world or any menu sees it), and the release of a key or button whose
#   press was consumed is consumed once more after the movie, so nothing leaks through.
# * Sound: its own AudioStreamPlayer on the "Voice" bus (so the master and the dialogue
#   volume apply; the music bus defaults to half and the sound-effects bus is for scripted
#   sounds), else "Master". The time follows what the speakers played; if that clock does
#   not start (no audio device) the movie is driven by the wall clock, and a movie never
#   runs longer than its length plus a few seconds.
# * Seen list: every movie that ends or is skipped is recorded in movies_seen.gd (the Movies
#   menu item reads it), whoever started it: the world, the start-up run or a menu.
# * Upscaling: shaders/movie.gdshader, the setting "graphics/movie_upscaling" read at the
#   start of each movie (sharp, smooth, off).
extends CanvasLayer

const KEYMAP := preload("res://scripts/keymap.gd")
const SETTINGS := preload("res://scripts/settings.gd")
const MOVIES_SEEN := preload("res://scripts/movies_seen.gd")
const AUDIO_GENERATOR_RELEASE := preload("res://scripts/audio_generator_release.gd")
const SHADER := preload("res://shaders/movie.gdshader")

signal started
## After the last movie of a `play` (or of one world movie).
signal finished

const LAYER := 95
## The aspect of the area the picture is fitted in.
const AREA_ASPECT := 16.0 / 9.0
## Seconds the last picture stays after the pictures end, so the end of the sound is heard
## (the generator holds half a second).
const TAIL_SECONDS := 0.5
## Seconds past a movie's length after which it is ended whatever the clocks say.
const GRACE_SECONDS := 5.0
## Seconds the audio clock may stay at the start before the wall clock drives the picture.
const AUDIO_STALL_SECONDS := 1.5

var _active := false
var _skippable := true
var _queue := PackedStringArray()
var _movie: CotoroidMovie
var _player: AudioStreamPlayer
var _playback: AudioStreamGeneratorPlayback
var _root: ColorRect
var _picture: ColorRect
var _material: ShaderMaterial
var _wall := 0.0
var _wall_clock := 0.0
var _use_wall_clock := false
var _tail := -1.0
var _world
var _from_world := false
# Keys and mouse buttons whose press was consumed: their release is consumed too.
var _held_keys := {}
var _held_buttons := {}
## Pad buttons share _held_buttons, offset so they never meet a mouse button.
const PAD_HELD := 1000
## The content profile and config file the movies are looked up in (empty: the configured ones);
## the title scene sets them from its own.
var config_file := ""
var profile := ""
## Movies opened since the last `play` (the start-up run sets its flag only if one showed).
var shown := 0
var _current := ""


func _init() -> void:
	name = "MovieScreen"
	layer = LAYER
	process_mode = Node.PROCESS_MODE_ALWAYS
	visible = false
	_root = ColorRect.new()
	_root.color = Color.BLACK
	_root.set_anchors_preset(Control.PRESET_FULL_RECT)
	_root.mouse_filter = Control.MOUSE_FILTER_STOP
	add_child(_root)
	_picture = ColorRect.new()
	_picture.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_material = ShaderMaterial.new()
	_material.shader = SHADER
	_picture.material = _material
	_root.add_child(_picture)
	set_process(false)


func _ready() -> void:
	get_viewport().size_changed.connect(_layout)


func _exit_tree() -> void:
	_close_movie()


## True from `play` until the last movie has ended.
func is_playing() -> bool:
	return _active


## The picture's rectangle in a viewport of `view` pixels for a movie of `movie_size`:
## fitted in a centred 16:9 area (the whole width when the view is narrower than 16:9).
static func fit(view: Vector2, movie_size: Vector2) -> Rect2:
	if view.x <= 0.0 or view.y <= 0.0 or movie_size.x <= 0.0 or movie_size.y <= 0.0:
		return Rect2(Vector2.ZERO, Vector2.ZERO)
	var area := Vector2(view.y * AREA_ASPECT, view.y)
	if view.x < area.x:
		area = Vector2(view.x, view.x / AREA_ASPECT)
	var scale := minf(area.x / movie_size.x, area.y / movie_size.y)
	var size := movie_size * scale
	return Rect2((view - size) * 0.5, size)


## The shader's `mode` for a value of the setting.
static func upscaling_mode(value: Variant) -> int:
	match str(value):
		"off":
			return 0
		"smooth":
			return 1
	return 2


## Shows `resrefs` in turn. While a layer is up the movies are appended to the list.
func play(resrefs: PackedStringArray, skippable := true) -> void:
	if _active:
		_queue.append_array(resrefs)
		return
	_queue = resrefs.duplicate()
	shown = 0
	_skippable = skippable
	_from_world = false
	_world = null
	_begin()
	_next()


## Plays the movie the world has pending, when idle; see the header.
func poll_world(w) -> void:
	if _active or w == null or not w.movie_pending():
		return
	_world = w
	_play_world()


func _play_world() -> void:
	_queue = PackedStringArray([_world.movie_current_name()])
	_skippable = bool(_world.movie_current_skippable())
	_from_world = true
	_begin()
	_next()


func _begin() -> void:
	if _active:
		return
	_active = true
	visible = true
	set_process(true)
	started.emit()


## Ends the current movie now when it is skippable. True when it was skipped.
func skip() -> bool:
	if not _active or not _skippable:
		return false
	_end_current()
	return true


## Ends everything at once (a caller going away), without asking the world.
func stop() -> void:
	_queue = PackedStringArray()
	_current = ""
	_close_movie()
	_active = false
	_from_world = false
	_world = null
	visible = false
	set_process(false)


# Opens the next movie of the list, or ends the run when there is none left.
func _next() -> void:
	_close_movie()
	while not _queue.is_empty():
		var resref := _queue[0]
		_queue.remove_at(0)
		if _open(resref):
			return
		push_warning("MovieScreen: cannot play movie '%s'" % resref)
	if _from_world:
		_end_current()
		return
	_run_ended()


func _open(resref: String) -> bool:
	var movie := CotoroidMovie.new()
	movie.config_file = config_file
	movie.profile = profile
	if resref.is_empty() or not movie.open(resref):
		return false
	_movie = movie
	_current = resref
	shown += 1
	_wall = 0.0
	_wall_clock = 0.0
	_use_wall_clock = false
	_tail = -1.0
	_material.set_shader_parameter("tex_y", movie.texture_y())
	_material.set_shader_parameter("tex_u", movie.texture_u())
	_material.set_shader_parameter("tex_v", movie.texture_v())
	_material.set_shader_parameter("mode", upscaling_mode(SETTINGS.get_value("graphics/movie_upscaling")))
	_layout()
	if movie.has_audio():
		var generator := AudioStreamGenerator.new()
		generator.mix_rate = float(movie.audio_sample_rate())
		generator.buffer_length = 0.5
		_player = AudioStreamPlayer.new()
		_player.stream = generator
		_player.bus = "Voice" if AudioServer.get_bus_index("Voice") >= 0 else "Master"
		_player.process_mode = Node.PROCESS_MODE_ALWAYS
		add_child(_player)
		# Started before the first update_audio, which learns the generator's size.
		_player.play()
		_playback = _player.get_stream_playback() as AudioStreamGeneratorPlayback
	return true


func _close_movie() -> void:
	_playback = null
	if _player != null:
		# The generator outlives the audio thread's last mix of it (audio_generator_release.gd).
		AUDIO_GENERATOR_RELEASE.stop(_player)
		_player.queue_free()
		_player = null
	if _movie != null:
		_movie.close()
		_movie = null


func _layout() -> void:
	if _movie == null:
		return
	var rect := fit(_root.get_viewport_rect().size, Vector2(_movie.width(), _movie.height()))
	_picture.position = rect.position
	_picture.size = rect.size


func _process(delta: float) -> void:
	if not _active or _movie == null:
		return
	_wall += delta
	if _tail >= 0.0:
		_tail += delta
		if _tail >= TAIL_SECONDS:
			_end_current()
		return
	if _movie.has_audio() and _playback != null:
		if _use_wall_clock:
			_wall_clock += delta
			_movie.audio_push(_playback)
			_movie.update(_wall_clock)
		else:
			_movie.update_audio(_playback, delta)
			if _wall > AUDIO_STALL_SECONDS and _movie.clock_seconds() < 0.05:
				# The speakers are not playing (no audio device): the wall clock takes over.
				_use_wall_clock = true
				_wall_clock = _movie.clock_seconds()
	else:
		_movie.update_wall(delta)
	var length := _movie.duration_seconds()
	if _wall > length + GRACE_SECONDS or (_use_wall_clock and _wall_clock >= length + TAIL_SECONDS):
		_end_current()
	elif _movie.finished():
		if _movie.has_audio() and not _use_wall_clock:
			_tail = 0.0
		else:
			_end_current()


# The current movie ended or was skipped.
func _end_current() -> void:
	if _current != "":
		MOVIES_SEEN.add(_current)
		_current = ""
	if _from_world:
		_close_movie()
		if _world != null and is_instance_valid(_world):
			_world.movie_done()
			# The next pending movie follows at once, so the world does not show between two.
			if _world.movie_pending():
				_play_world()
				return
		_run_ended()
		return
	_next()


func _run_ended() -> void:
	_close_movie()
	_active = false
	_from_world = false
	_world = null
	visible = false
	set_process(false)
	finished.emit()


# Everything is consumed while a movie shows; the skip keys and a click skip a skippable one.
func _input(event: InputEvent) -> void:
	if not _active:
		_swallow_release(event)
		return
	if event is InputEventKey:
		var key := event as InputEventKey
		var code: int = key.physical_keycode if key.keycode == KEY_NONE else key.keycode
		if key.pressed:
			_held_keys[code] = true
			if not key.echo and (code in [KEY_ESCAPE, KEY_SPACE, KEY_ENTER, KEY_KP_ENTER] or KEYMAP.matches(key, KEYMAP.SKIP_CUTSCENE)):
				skip()
		else:
			_held_keys.erase(code)
		get_viewport().set_input_as_handled()
	elif event is InputEventMouseButton:
		var button := event as InputEventMouseButton
		if button.pressed:
			_held_buttons[button.button_index] = true
			if button.button_index == MOUSE_BUTTON_LEFT:
				skip()
		else:
			_held_buttons.erase(button.button_index)
		get_viewport().set_input_as_handled()
	elif event is InputEventJoypadButton:
		var pad := event as InputEventJoypadButton
		if pad.pressed:
			_held_buttons[PAD_HELD + pad.button_index] = true
			if pad.button_index in [JOY_BUTTON_A, JOY_BUTTON_B, JOY_BUTTON_X, JOY_BUTTON_Y, JOY_BUTTON_START]:
				skip()
		else:
			_held_buttons.erase(PAD_HELD + pad.button_index)
		get_viewport().set_input_as_handled()
	elif event is InputEventMouseMotion:
		get_viewport().set_input_as_handled()


# The release of a key or button whose press was consumed during a movie (a key held when the
# movie ended): consumed once, so the world or a menu does not get a stray key-up.
func _swallow_release(event: InputEvent) -> void:
	if _held_keys.is_empty() and _held_buttons.is_empty():
		return
	if event is InputEventKey and not event.pressed:
		var code: int = event.physical_keycode if event.keycode == KEY_NONE else event.keycode
		if _held_keys.erase(code):
			get_viewport().set_input_as_handled()
	elif event is InputEventMouseButton and not event.pressed:
		if _held_buttons.erase(event.button_index):
			get_viewport().set_input_as_handled()
	elif event is InputEventJoypadButton and not event.pressed:
		if _held_buttons.erase(PAD_HELD + event.button_index):
			get_viewport().set_input_as_handled()
