# SPDX-License-Identifier: GPL-3.0-or-later
#
# Stops an AudioStreamGenerator player without letting the audio thread read a freed generator.
#
# Godot 4.8 has the fix for what follows (godotengine/godot#124816). This stays until quitting in a movie
# has been tried without it under load: the issue below is still open for a hang at exit.
#
# In Godot 4.7 an AudioStreamGeneratorPlayback keeps a raw pointer to its AudioStreamGenerator,
# not a reference, and reads it on every mix (the target rate). The AudioServer keeps a stopped
# playback, and mixes its fade-out, on the audio thread until it lets go of it: about 60 ms after
# `stop()` in headless runs. A generator freed before then (its player freed with it, or the whole
# scene tree at quit, since the audio thread runs until AudioServer::finish, after the tree is
# gone) is read after it was freed. At quit that crashed Godot with an access violation in 2-10%
# of the movie smoke's runs under load (godotengine/godot#92349).
#
# `stop(player)` stops the player and pins its generator (a manual reference) until the AudioServer
# has freed the playback, then lets it go on the main thread. At quit that never happens, so the
# generator stays pinned through the engine's cleanup and is reported as leaked, which is harmless.
# The caller drops its own reference to the playback at once (the release is seen when the
# playback is freed) and may free the player straight away.
#
#   var watcher := AUDIO_GENERATOR_RELEASE.stop(player)   # null: nothing was playing a generator
#   await watcher.released                                  # tests: the generator is let go
extends RefCounted

## Seconds to wait for the AudioServer before giving up; the generator then stays pinned.
const GIVE_UP_SECONDS := 5.0


## Stops `player`. When it plays a generator, returns the watcher that unpins the generator once
## the AudioServer has let go of the playback (its `released` signal); null otherwise.
static func stop(player: AudioStreamPlayer) -> Watcher:
	if player == null or not is_instance_valid(player):
		return null
	var generator := player.stream as AudioStreamGenerator
	var playback: AudioStreamPlayback = player.get_stream_playback() if player.has_stream_playback() else null
	player.stop()
	if generator == null or playback == null:
		return null
	generator.reference()
	var watcher := Watcher.new()
	watcher.playback = weakref(playback)
	watcher.generator_id = generator.get_instance_id()
	# Without a tree (quitting) the watcher never runs and the generator stays pinned.
	var tree := Engine.get_main_loop() as SceneTree
	if tree != null and tree.root != null:
		tree.root.add_child.call_deferred(watcher)
	return watcher


## Lets the generator go once the playback is freed (or gives up, keeping it pinned).
class Watcher:
	extends Node

	signal released

	var playback: WeakRef
	var generator_id := 0
	var _waited := 0.0

	func _init() -> void:
		name = "AudioGeneratorRelease"
		process_mode = Node.PROCESS_MODE_ALWAYS

	func _process(delta: float) -> void:
		_waited += delta
		if playback.get_ref() == null:
			# A held reference while unpinning, so the generator is freed (or kept) normally.
			var generator := instance_from_id(generator_id) as RefCounted
			if generator != null:
				generator.unreference()
			generator = null
			released.emit()
			queue_free()
		elif _waited > GIVE_UP_SECONDS:
			push_warning("AudioGeneratorRelease: the playback was not released; the generator stays pinned")
			queue_free()
