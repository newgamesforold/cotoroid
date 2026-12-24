# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of scripts/audio_generator_release.gd, with no install: a player plays an
# AudioStreamGenerator, is stopped through the helper and freed at once. While the AudioServer
# still holds the playback the generator must stay alive (the audio thread reads it through a raw
# pointer); once the playback is freed the watcher says so and the generator is freed too (no
# leak). A player of another stream, or none, gives no watcher.
# One `audio_generator_release: name=value` line per check; AUDIO_GENERATOR_RELEASE_OK when all
# passed.
#   godot --headless --path frontends/godot res://smoke/audio_generator_release.tscn
extends Node

const AUDIO_GENERATOR_RELEASE := preload("res://scripts/audio_generator_release.gd")
const RELEASE_MS := 3000

var _failed := 0


func _ready() -> void:
	_run.call_deferred()


func _check(name: String, ok: bool, detail: Variant = "") -> void:
	print("audio_generator_release: %s=%s" % [name, "pass" if ok else "FAIL %s" % str(detail)])
	if not ok:
		_failed += 1


func _run() -> void:
	await _generator()
	_others()
	if _failed == 0:
		print("AUDIO_GENERATOR_RELEASE_OK")
	get_tree().quit(0 if _failed == 0 else 1)


func _generator() -> void:
	var generator := AudioStreamGenerator.new()
	generator.mix_rate = 22050.0
	generator.buffer_length = 0.2
	var player := AudioStreamPlayer.new()
	player.stream = generator
	add_child(player)
	player.play()
	var playback := player.get_stream_playback() as AudioStreamGeneratorPlayback
	var silence := PackedVector2Array()
	for i in 5:
		silence.resize(playback.get_frames_available())
		playback.push_buffer(silence)
		await get_tree().process_frame
	var generator_ref: WeakRef = weakref(generator)
	var playback_ref: WeakRef = weakref(playback)
	generator = null
	playback = null
	var watcher := AUDIO_GENERATOR_RELEASE.stop(player)
	player.queue_free()
	_check("generator_gives_watcher", watcher != null)
	if watcher == null:
		return
	var done := [false]
	watcher.released.connect(func() -> void: done[0] = true)
	var orphaned := 0
	var frames := 0
	var started := Time.get_ticks_msec()
	while not done[0] and Time.get_ticks_msec() - started < RELEASE_MS:
		await get_tree().process_frame
		frames += 1
		if playback_ref.get_ref() != null and generator_ref.get_ref() == null:
			orphaned += 1
	_check("pinned_while_mixed", orphaned == 0, "%d frames with the playback alive and the generator freed" % orphaned)
	_check("released", done[0], "not within %d ms (%d frames)" % [RELEASE_MS, frames])
	_check("playback_freed", playback_ref.get_ref() == null)
	await get_tree().process_frame
	_check("generator_freed_after", generator_ref.get_ref() == null, "the generator leaked")


func _others() -> void:
	var player := AudioStreamPlayer.new()
	var wav := AudioStreamWAV.new()
	var data := PackedByteArray()
	data.resize(2048)
	wav.data = data
	player.stream = wav
	add_child(player)
	player.play()
	_check("other_stream_no_watcher", AUDIO_GENERATOR_RELEASE.stop(player) == null and not player.playing)
	player.queue_free()
	_check("null_player_no_watcher", AUDIO_GENERATOR_RELEASE.stop(null) == null)
