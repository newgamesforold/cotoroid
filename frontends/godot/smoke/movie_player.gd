# SPDX-License-Identifier: GPL-3.0-or-later
#
# CotoroidMovie against the real install: opens a movie by resref (no world), runs the
# wall-clock path for about a second, checks the pictures moved and the textures have the right
# sizes, and that missing names fail without a panic. Prints counts only. Prints
# MOVIE_PLAYER_SKIPPED when the install has no movies (the Rust test then skips).
# Before quitting it stops the sound through audio_generator_release.gd and waits until the
# AudioServer has let go of the generator: quitting with it still mixed crashed Godot at exit.
extends Node

const RUN_MS := 1000
const MAX_MS := 8000
const RELEASE_MS := 3000
const AUDIO_GENERATOR_RELEASE := preload("res://scripts/audio_generator_release.gd")

var _movie: CotoroidMovie
var _started_ms := 0
var _player: AudioStreamPlayer
var _playback: AudioStreamGeneratorPlayback
var _pushed := 0


func _fail(message: String) -> void:
	printerr("MOVIE_PLAYER_FAIL: ", message)
	get_tree().quit(1)


func _ready() -> void:
	_movie = CotoroidMovie.new()
	var names := _movie.list()
	if names.is_empty():
		print("MOVIE_PLAYER_SKIPPED: no movies configured (%s)" % _movie.last_error())
		get_tree().quit(0)
		return
	print("MOVIE_PLAYER movies=%d" % names.size())
	if _movie.open("no_such_movie") or _movie.last_error() == "" or _movie.is_open():
		_fail("a missing movie must fail with a reason")
		return
	# Case-insensitive: the files have mixed case, the name here is upper case.
	var name := String(names[0]).to_upper()
	if not _movie.open(name):
		_fail("open(%s) failed: %s" % [names[0], _movie.last_error()])
		return
	var w := _movie.width()
	var h := _movie.height()
	var ty := _movie.texture_y()
	var tu := _movie.texture_u()
	var tv := _movie.texture_v()
	if ty.get_width() != w or ty.get_height() != h:
		_fail("luma texture size %dx%d vs %dx%d" % [ty.get_width(), ty.get_height(), w, h])
		return
	if tu.get_width() != (w + 1) / 2 or tv.get_height() != (h + 1) / 2:
		_fail("chroma texture size %dx%d / %dx%d" % [tu.get_width(), tu.get_height(), tv.get_width(), tv.get_height()])
		return
	if ty.get_format() != Image.FORMAT_L8:
		_fail("luma format is not L8")
		return
	print("MOVIE_PLAYER open size=%dx%d fps=%.3f frames=%d duration=%.2f audio=%s %d Hz x%d" % [
		w, h, _movie.fps(), _movie.frame_count(), _movie.duration_seconds(),
		_movie.has_audio(), _movie.audio_sample_rate(), _movie.audio_channels()])
	if _movie.has_audio():
		var generator := AudioStreamGenerator.new()
		generator.mix_rate = _movie.audio_sample_rate()
		generator.buffer_length = 0.5
		var player := AudioStreamPlayer.new()
		player.stream = generator
		add_child(player)
		player.play()
		_player = player
		_playback = player.get_stream_playback() as AudioStreamGeneratorPlayback
	_started_ms = Time.get_ticks_msec()


func _process(delta: float) -> void:
	if _movie == null or not _movie.is_open():
		return
	_movie.update_wall(delta)
	if _playback != null:
		_pushed += _movie.audio_push(_playback)
	var elapsed := Time.get_ticks_msec() - _started_ms
	if elapsed < RUN_MS and not _movie.finished():
		return
	# Many movies open on black: look at the luma until something shows, up to MAX_MS.
	if _luma_range() < 8 and elapsed < MAX_MS and not _movie.finished():
		return
	_check()


func _luma_range() -> int:
	var data := _movie.luma_image().get_data()
	var low := 255
	var high := 0
	for i in range(0, data.size(), 97):
		low = mini(low, data[i])
		high = maxi(high, data[i])
	return high - low


func _check() -> void:
	var shown := _movie.frames_shown()
	var current := _movie.current_frame()
	print("MOVIE_PLAYER ran shown=%d dropped=%d current=%d clock=%.3f audio_frames_pushed=%d errors=%d" % [
		shown, _movie.frames_dropped(), current, _movie.clock_seconds(), _pushed, _movie.decode_errors()])
	if shown < 3 or current < 3:
		_fail("the picture did not move (shown %d, current %d)" % [shown, current])
		return
	if _movie.decode_errors() != 0:
		_fail("decode errors")
		return
	var range_ := _luma_range()
	print("MOVIE_PLAYER luma range %d at frame %d" % [range_, _movie.current_frame()])
	if range_ < 8:
		_fail("the luma plane is flat")
		return
	if _playback != null and _movie.has_audio() and _pushed <= 0:
		_fail("no audio was pushed")
		return
	_movie.close()
	if _movie.is_open() or _movie.update_wall(0.1) or _movie.finished():
		_fail("close() must leave a closed movie")
		return
	if _player != null and not await _release_audio():
		_fail("the audio generator was not released within %d ms" % RELEASE_MS)
		return
	print("MOVIE_PLAYER_OK")
	get_tree().quit(0)


# Stops the sound and waits until the AudioServer has let go of the generator.
func _release_audio() -> bool:
	_playback = null
	var watcher := AUDIO_GENERATOR_RELEASE.stop(_player)
	_player.queue_free()
	_player = null
	if watcher == null:
		return false
	var done := [false]
	watcher.released.connect(func() -> void: done[0] = true)
	var started := Time.get_ticks_msec()
	while not done[0] and Time.get_ticks_msec() - started < RELEASE_MS:
		await get_tree().process_frame
	print("MOVIE_PLAYER audio released=%s after %d ms" % [done[0], Time.get_ticks_msec() - started])
	return done[0]
