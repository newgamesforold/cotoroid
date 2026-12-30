# SPDX-License-Identifier: GPL-3.0-or-later
extends Node

const CREATURE_VOICE := preload("res://scripts/creature_voice.gd")
const ROOM_REVERB := preload("res://scripts/room_reverb.gd")

## Presentation-only playback for ordered core event batches. Resource lookup
## and conversion happen on demand through CotoroidWorld, never in core ticks.

var world: CotoroidWorld
var _cache: Dictionary = {}
var _missing_reported: Dictionary = {}
var _missing_audio_count := 0
var _players: Dictionary = {}
var _active_sfx: Dictionary = {}
var _sound_volume_overrides: Dictionary = {}
# Playback rate (pitch scale) a script gave a sound object, by sound key (`SoundObjectSetFixedVariance`: the race
# engine sounds). The core already mapped the meter value to a rate; this only plays it.
var _sound_rate_overrides: Dictionary = {}
var _one_shot_serial := 0
var _object_sounds: Dictionary = {}
var _effect_sounds: Dictionary = {}
var _effect_timers: Array[Dictionary] = []
var _combat_serial := 0
var _fades: Array[Dictionary] = []
var _muted := {"Music": false, "Voice": false, "SFX": false, "Ambient": false}
var _module := ""
var _background_resref := ""
var _battle_resref := ""
var _ambient_resref := ""
var _background_enabled := true
var _battle_playing := false
var _background_delay_ms := 0
var _music_delay_generation := 0
var _voice_paused := false
# A movie is on screen (movie_screen.gd): music, ambient, voice and sounds stand still.
var _movie_hold := false
# Players asked to play during that hold: they start when it ends (`_begin`).
var _waiting: Array = []
var _cached_output_latency := 0.0
var _presented_voice_time := 0.0
# The conversation node whose line started the voice playing (-1: none). The voice runs on under the
# lines after it that have none of their own, and the subtitle pages follow it (dialogue_panel.gd).
var _voice_node := -1
var _install_serial := -1
# Creature voices: sound-set lines for attacks, pain, death, clicks, lock results.
var _creature_voice
# The smoothed `AmbientScale`, moved toward the room's value over 1.0 s.
var _ambient_scale := 1.0
# Room reverb on the SFX and Voice buses.
var _room_reverb
# Conversation music: a DLG's `AmbientTrack` plays on its own player while the
# conversation lasts; the area music is paused under it and resumes at the end, however it ends.
var _dialogue_music_owner := -1
var _dialogue_music_resref := ""
# Day and night: the core has no day clock, so the world is always day.
var _background_night_resref := ""
var _ambient_night_resref := ""
var _ambient_night_volume := -1
# Effect sounds that follow a kept effect: {kept effect id -> state}.
var _kept_effect_sounds: Dictionary = {}
## What the sound code did that no one would otherwise see (no silent failures; the smokes read these).
var counts := {
	"dialogue_music_started": 0, "dialogue_music_ended": 0, "dialogue_music_missing": 0,
	"night_cues_held": 0,
	"effect_loops_ended": 0, "effect_loops_backstop": 0, "effect_holder_gone": 0,
}


func _process(delta: float) -> void:
	if world == null:
		return
	sync_install_lifecycle()
	_sync_battle_music()
	_update_linear_voices()
	if _room_reverb != null:
		_room_reverb.update(delta)
	_update_ambient_scale(delta)
	var held := world.audio_clock_held() or _movie_hold
	for token in _active_sfx.keys():
		var players: Array = _active_sfx.get(token, [])
		if str(token).begins_with("entity:"):
			var parts := str(token).split(":")
			if parts.size() == 3:
				var live_index := world.entity_index_for_id(int(parts[1]), int(parts[2]))
				if live_index < 0 or not world.entity_alive(live_index):
					_stop_sfx(str(token))
					continue
		for player in players.duplicate():
			if player == null or not is_instance_valid(player):
				_forget_sfx(str(token), player)
				continue
			if player is AudioStreamPlayer3D:
				(player as AudioStreamPlayer3D).stream_paused = held
			else:
				(player as AudioStreamPlayer).stream_paused = held
	if not held:
		_tick_effect_timers(delta)
		_tick_kept_effect_sounds(delta)
		for fade_index in range(_fades.size() - 1, -1, -1):
			# Stopping a faded sound can drop other fades of the same token.
			if fade_index >= _fades.size():
				continue
			var fade: Dictionary = _fades[fade_index]
			var fading: Variant = fade.get("player")
			if fading == null or not is_instance_valid(fading):
				_fades.remove_at(fade_index)
				continue
			var player: Node = fading
			fade.elapsed = minf(float(fade.elapsed) + delta, float(fade.duration))
			var ratio := float(fade.elapsed) / maxf(float(fade.duration), 0.001)
			var volume_db := lerpf(float(fade.start_db), -80.0, ratio)
			if player is AudioStreamPlayer3D:
				(player as AudioStreamPlayer3D).volume_db = volume_db
			else:
				(player as AudioStreamPlayer).volume_db = volume_db
			if ratio >= 1.0:
				_stop_sfx_player(str(fade.token), player)
	# The spoken line stands still with the world: the pause menu, the tactical pause and every
	# other screen that holds the clock pause it where it is, and it resumes from there.
	var voice: AudioStreamPlayer = _players.get("Voice")
	if voice != null:
		voice.stream_paused = _voice_paused or held


## While a movie shows, or a loading screen covers the world (module.gd `_sync_sound_hold`), the
## world is silent: what plays is paused where it is, and what is asked for waits unstarted. Ending
## the hold resumes the first and starts the second. May be set before `setup`, so that an area's
## sounds wait from the start. Presentation only.
func set_movie_hold(on: bool) -> void:
	if _movie_hold == on:
		return
	_movie_hold = on
	for key in ["Music", "Battle", "Ambient", "Dialogue"]:
		var p: AudioStreamPlayer = _players.get(key)
		if p != null:
			# The area music stays paused under a conversation's own.
			p.stream_paused = on or (key == "Music" and _dialogue_music_owner >= 0)
	if on:
		# At once: `_process` may be a long frame away, or not run at all in a paused tree.
		for players in _active_sfx.values():
			for player in players:
				if is_instance_valid(player):
					player.set("stream_paused", true)
	else:
		var starting := _waiting
		_waiting = []
		for player in starting:
			if is_instance_valid(player) and not player.is_queued_for_deletion():
				player.call("play")
	var voice: AudioStreamPlayer = _players.get("Voice")
	if voice != null:
		voice.stream_paused = _voice_paused or on


# Plays `player`, or during a hold keeps it for the hold's end. Godot has no paused start: a player
# paused right after `play` is still heard for a moment, and one in a paused tree (the build under
# the loading screen) for as long as that lasts.
func _begin(player: Node) -> void:
	if not _movie_hold:
		player.call("play")
	elif not _waiting.has(player):
		_waiting.append(player)


# Whether `player` plays, or will when the hold ends.
func _is_on(player: Node) -> bool:
	return bool(player.get("playing")) or _waiting.has(player)


func setup(core_world: CotoroidWorld) -> void:
	world = core_world
	_cached_output_latency = AudioServer.get_output_latency()
	_creature_voice = CREATURE_VOICE.new()
	_creature_voice.setup(self, core_world)
	_room_reverb = ROOM_REVERB.new()
	_room_reverb.setup(core_world)
	# "Dialogue" is the music a conversation brings (a DLG's AmbientTrack); it shares the Music bus.
	for pair in [["Music", true], ["Battle", true], ["Dialogue", true], ["Voice", false], ["Ambient", true]]:
		var player := AudioStreamPlayer.new()
		player.name = "%sPlayer" % pair[0]
		player.bus = "Music" if pair[0] == "Battle" or pair[0] == "Dialogue" else pair[0]
		player.process_mode = Node.PROCESS_MODE_ALWAYS if pair[1] else Node.PROCESS_MODE_INHERIT
		add_child(player)
		_players[pair[0]] = player
		if pair[0] == "Music":
			player.finished.connect(_on_background_finished)
	# Callbacks perform resource I/O; defer them until gdext has released the
	# mutable CotoroidWorld borrow from physics_process. Godot queues signals FIFO.
	world.step_events.connect(_on_step_events, CONNECT_DEFERRED)
	world.scheduled_audio.connect(_on_scheduled_audio, CONNECT_DEFERRED)
	reset_from_world()


## Plays one combat sound: a resref the combat content resolver
## chose, positional on the SFX bus at `position`. The player is registered under
## a `combat:N` token, so the held-clock pause in `_process` freezes it with the
## world; a sound already playing is allowed to finish. A missing or unplayable
## resource is reported once per resref (`_report_missing`). Returns false when
## nothing started (empty resref, SFX muted, resource missing).
func play_combat_cue(resref: String, position: Vector3) -> bool:
	if resref.is_empty() or world == null or is_muted("SFX"):
		return false
	_combat_serial += 1
	return _play(
		"SFX", resref, position, "combat:%d" % _combat_serial, 1000, 100, false,
		{"max_distance_mm": 40000}
	)


## Plays one creature line: a resref the creature voice policy chose, on the Voice bus, positional at `at` or in the listener's ears when `at` is null. The player registers under `token` (`voice:N`), so the held-clock pause freezes it with the world. Returns false when nothing started (empty resref, Voice muted, resource missing).
## With `cutoff_m` > 0 and a position, the line fades linearly from full gain at `full_m` to silence at `cutoff_m` metres from the listener; otherwise Godot's own distance model applies.
func play_voice_cue(resref: String, at: Variant, token: String, volume_percent: int = 100, pitch_milli: int = 1000, full_m: float = 0.0, cutoff_m: float = 0.0) -> bool:
	if resref.is_empty() or world == null or is_muted("Voice"):
		return false
	var options := {"min_distance_mm": 3000, "max_distance_mm": 40000, "bus_name": "Voice"}
	if cutoff_m > 0.0 and at is Vector3:
		options = {"max_distance_mm": int(cutoff_m * 1000.0), "bus_name": "Voice", "linear_full_m": full_m, "linear_cutoff_m": cutoff_m}
	return _play("SFX", resref, at, token, pitch_milli, volume_percent, false, options)


## The room's `AmbientScale` scales only non-positional ambient sound objects; positional sounds,
## the area's day and night streams, music, effects, the interface and voice-over keep multiplier 1.0. The
## scale glides toward the room's value over 1.0 s, a frame counting at most 0.1 s. PROVISIONAL: the research
## names the stream types (4 and 21); the cue does not carry them, so every non-positional sound object counts.
func _update_ambient_scale(delta: float) -> void:
	var target := 1.0
	if _room_reverb != null:
		target = float(_room_reverb.ambient_scale_target)
	if is_equal_approx(_ambient_scale, target) and is_equal_approx(target, 1.0):
		return
	_ambient_scale = move_toward(_ambient_scale, target, minf(delta, 0.1))
	for token in _active_sfx.keys():
		if not str(token).begins_with("entity:"):
			continue
		for player in _active_sfx.get(token, []):
			if is_instance_valid(player) and player is AudioStreamPlayer:
				(player as AudioStreamPlayer).volume_db = _ambient_db(player)


func _ambient_db(player: Node) -> float:
	return float(player.get_meta("ambient_base_db", (player as AudioStreamPlayer).volume_db)) + linear_to_db(maxf(_ambient_scale, 0.0001))


## Cuts the creature line `token` short (a channel that interrupts).
func stop_voice_cue(token: String) -> void:
	_stop_sfx(token)


## Linear gain: 1.0 inside `full_m`, 0.0 at `cutoff_m`, a straight line between.
static func linear_voice_gain(distance_m: float, full_m: float, cutoff_m: float) -> float:
	if distance_m >= cutoff_m:
		return 0.0
	if distance_m <= full_m:
		return 1.0
	return (cutoff_m - distance_m) / maxf(cutoff_m - full_m, 0.001)


func _update_linear_voices() -> void:
	var camera := get_viewport().get_camera_3d() if is_inside_tree() else null
	for token in _active_sfx.keys():
		for player in _active_sfx.get(token, []):
			if is_instance_valid(player) and player is AudioStreamPlayer3D and (player as Node).has_meta("linear_voice"):
				var info: Array = (player as Node).get_meta("linear_voice")
				var gain := 1.0
				if camera != null:
					gain = linear_voice_gain((player as AudioStreamPlayer3D).global_position.distance_to(camera.global_position), float(info[0]), float(info[1]))
				(player as AudioStreamPlayer3D).volume_db = linear_to_db(maxf(gain * float(info[2]), 0.0001))


## Starts a looping positional sound under `token` (the rolling droids): a `_stop_sfx(token)` or
## `stop_loop_cue(token)` ends it, and the held-clock pause freezes it with the world. Returns false
## when nothing started (empty resref, SFX muted, resource missing).
func play_loop_cue(resref: String, at: Vector3, token: String, pitch_milli: int = 1000, volume_percent: int = 100, min_distance_mm: int = 2000, max_distance_mm: int = 18000) -> bool:
	if resref.is_empty() or token.is_empty() or world == null or is_muted("SFX"):
		return false
	_stop_sfx(token)
	return _play("SFX", resref, at, token, pitch_milli, volume_percent, true, {"min_distance_mm": min_distance_mm, "max_distance_mm": max_distance_mm})


## Moves the loop `token` (see `play_loop_cue`) to `at`.
func move_loop_cue(token: String, at: Vector3) -> void:
	_move_sfx(token, at)


## Stops the loop `token`.
func stop_loop_cue(token: String) -> void:
	_stop_sfx(token)


## A creature line is still playing under `token`.
func is_voice_cue_active(token: String) -> bool:
	return _active_sfx.has(token)


func _restart_active_sound_objects() -> void:
	var initial: Variant = JSON.parse_string(world.active_sound_objects_json())
	if initial is Array:
		for item in initial:
			if item is Dictionary:
				_start_sound_object(int(item.get("entity_index", -1)), item.get("entity", {}))


func _sync_battle_music() -> void:
	var active := world.audio_battle_music_active()
	if active == _battle_playing:
		return
	_battle_playing = active
	_stop("Music")
	_stop("Battle")
	if active:
		if not _battle_resref.is_empty():
			_play("Battle", _battle_resref, null, "", 1000, 100, true)
	elif _background_enabled:
		_start_background()


func sync_install_lifecycle() -> void:
	var serial := world.audio_install_serial()
	if serial == _install_serial:
		return
	reset_from_world()


func reset_from_world() -> void:
	if world == null:
		return
	_install_serial = world.audio_install_serial()
	_music_delay_generation += 1
	if _creature_voice != null:
		_creature_voice.reset()
	for bus in ["Voice", "Music", "Battle", "Dialogue", "SFX", "Ambient"]:
		_stop(bus)
	_dialogue_music_owner = -1
	_dialogue_music_resref = ""
	_kept_effect_sounds.clear()
	_background_night_resref = ""
	_ambient_night_resref = ""
	_ambient_night_volume = -1
	if _room_reverb != null:
		_room_reverb.reset()
	for player in _players.values():
		(player as AudioStreamPlayer).stream = null
	_fades.clear()
	_cache.clear()
	_missing_reported.clear()
	_sound_volume_overrides.clear()
	_sound_rate_overrides.clear()
	_object_sounds.clear()
	_effect_sounds.clear()
	_effect_timers.clear()
	_voice_paused = false
	_presented_voice_time = 0.0
	_module = str(world.module_name())
	_background_resref = world.area_audio_default("music")
	_battle_resref = world.area_audio_default("battle")
	_ambient_resref = world.area_audio_default("ambient")
	var audio := _area_audio()
	var state := _audio_presentation()
	var music: Dictionary = state.get("music", {}) if state.get("music", {}) is Dictionary else {}
	var ambient: Dictionary = state.get("ambient", {}) if state.get("ambient", {}) is Dictionary else {}
	var sounds: Variant = state.get("sounds", [])
	if music.get("day_track") is int:
		var day := world.audio_track_resref("music", int(music.day_track))
		if not day.is_empty():
			_background_resref = day
	if music.get("battle_track") is int:
		var battle := world.audio_track_resref("music", int(music.battle_track))
		if not battle.is_empty():
			_battle_resref = battle
	if ambient.get("day_track") is int:
		var day := world.audio_track_resref("ambient", int(ambient.day_track))
		if not day.is_empty():
			_ambient_resref = day
	var music_volume := clampf(_audio_number(music.get("volume_permille"), 1000.0) / 1000.0, 0.0, 1.0)
	var ambient_volume := clampf(
		_audio_number(ambient.get("day_volume"), _audio_number(audio.get("ambient_day_volume"), 127.0)) / 127.0,
		0.0, 1.0
	)
	AudioServer.set_bus_volume_db(AudioServer.get_bus_index("Music"), _volume_db(music_volume))
	AudioServer.set_bus_volume_db(AudioServer.get_bus_index("Ambient"), _volume_db(ambient_volume))
	_background_delay_ms = int(_audio_number(music.get("delay"), _audio_number(audio.get("music_delay"), 0.0)))
	_background_enabled = _enum_name(music.get("background", "Default")) != "Stopped"
	_battle_playing = bool(music.get("battle_music_active", _enum_name(music.get("battle", "Default")) == "Playing"))
	if _battle_playing and not _battle_resref.is_empty():
		_play("Battle", _battle_resref, null, "", 1000, 100, true)
	elif _background_enabled and not _background_resref.is_empty():
		_start_background()
	if _enum_name(ambient.get("switch", "Default")) != "Stopped" and not _ambient_resref.is_empty():
		_play("Ambient", _ambient_resref, null, "", 1000, 100, true)
	if sounds is Array:
		for sound in sounds:
			if not sound is Dictionary:
				continue
			var identity: Variant = sound.get("entity", {})
			if identity is Dictionary and sound.get("volume") is int:
				var key := "entity:%d:%d" % [int(identity.get("index", -1)), int(identity.get("generation", -1))]
				_sound_volume_overrides[key] = clampf(float(sound.volume) / 127.0, 0.0, 1.0)
	var dialogue: Variant = state.get("dialogue")
	if dialogue is Dictionary and _enum_name(dialogue.get("phase")) == "Speaking":
		var voice: Variant = dialogue.get("voice_resref")
		if voice is String and not voice.is_empty():
			# A script's conversation pause does not hold the voice (ADR-0018 amendment 16):
			# the line keeps counting in the core while it plays.
			_play("Voice", voice)
			_voice_node = int(dialogue.get("node", -1))
			_voice_paused = false
			(_players["Voice"] as AudioStreamPlayer).stream_paused = false
	_restart_active_sound_objects()


func set_muted(bus: String, muted: bool) -> void:
	if not _muted.has(bus):
		return
	_muted[bus] = muted
	var index := AudioServer.get_bus_index(bus)
	if index >= 0:
		AudioServer.set_bus_mute(index, muted)


func is_muted(bus: String) -> bool:
	return bool(_muted.get(bus, false))


## The conversation node whose voice is playing now, or -1.
func voice_line_node() -> int:
	return _voice_node if is_voice_playing() else -1


## How far the voice playing is: x the seconds heard, y the clip's length (both 0 when none plays).
func voice_progress() -> Vector2:
	var player: AudioStreamPlayer = _players.get("Voice")
	if player == null or not _is_on(player) or player.stream == null:
		return Vector2.ZERO
	return Vector2(maxf(0.0, get_voice_playback_time()), player.stream.get_length())


func get_voice_playback_time() -> float:
	var player: AudioStreamPlayer = _players.get("Voice")
	if player == null or not _is_on(player):
		return -1.0
	if is_voice_paused():
		return _presented_voice_time
	var stream_length := player.stream.get_length() if player.stream != null else 0.0
	var time_since_mix := AudioServer.get_time_since_last_mix()
	var audible_time := player.get_playback_position() + time_since_mix - _cached_output_latency
	_presented_voice_time = clampf(maxf(_presented_voice_time, audible_time), 0.0, stream_length)
	return _presented_voice_time


func is_voice_playing() -> bool:
	var player: AudioStreamPlayer = _players.get("Voice")
	return player != null and _is_on(player)


## The sound of voice `resref`, as `_play` has it (null when there is none).
func voice_stream(resref: String) -> AudioStream:
	return _load_stream(resref.to_lower())


## Whether the spoken line stands still: a script's pause, a movie, or a held clock (the pause
## menu, the tactical pause, a screen). Mouth sync freezes with it.
func is_voice_paused() -> bool:
	return _voice_paused or _movie_hold or (world != null and world.audio_clock_held())


## Lets the voice stand still or go on at once, not only in the next frame: a line that has to wait must not be heard
## for a moment first.
func sync_voice_hold() -> void:
	var player: AudioStreamPlayer = _players.get("Voice")
	if player != null:
		player.stream_paused = is_voice_paused()


func get_voice_player() -> AudioStreamPlayer:
	return _players.get("Voice") as AudioStreamPlayer


func _on_step_events(events_json: String) -> void:
	var parsed: Variant = JSON.parse_string(events_json)
	if not parsed is Array:
		return
	if _creature_voice != null:
		_creature_voice.on_events(parsed)
	for event in parsed:
		if not event is Dictionary or event.is_empty():
			continue
		var kind: String = event.keys()[0]
		var payload: Dictionary = event[kind]
		match kind:
			"DialogueStarted":
				# A new conversation does not speak over the last one's voice (a bark plays beside it).
				if _enum_name(payload.get("kind")) != "Bark":
					_stop("Voice")
				_begin_dialogue_music(payload)
			"DialogueNodeEntered":
				# Only a line with a voice of its own cuts the one playing. A cutscene's narration is
				# one clip that runs on under the lines after it, which carry text but no voice (the
				# Dantooine training montage); a skip or an abort still stops it.
				_voice_paused = false
				var voice_value: Variant = payload.get("voice_resref")
				if voice_value is String and not voice_value.is_empty():
					_stop("Voice")
					_play("Voice", voice_value)
					_voice_node = int(payload.get("node", -1))
			"DialogueNodeSkipped":
				_stop("Voice")
			"DialoguePauseChanged":
				# The voice plays on through a script's pause (ADR-0018 amendment 16):
				# the pause only keeps the line from ending.
				pass
			"DialogueEnded":
				# However it ended (finished, aborted, owner gone, content changed) the area music returns.
				_end_dialogue_music(int(payload.get("conversation", -1)))
				var reason := _enum_name(payload.get("reason"))
				_voice_paused = false
				if reason == "PlayerAbort" or reason == "OwnerGone" or reason == "ContentChanged":
					_stop("Voice")
			"ModuleChanged":
				_voice_paused = false
				world.set_audio_module(str(payload.get("module", "")))
				reset_from_world()
			"Presentation":
				_handle_presentation(payload.get("change", {}))
			"EffectRemoved":
				# The look and the sounds of a kept effect end with it, as visual_fx.gd ends the look.
				_end_kept_effect_sound(int(payload.get("effect", -1)), true)
			"OpenStateChanged":
				_play_object_sound(payload.get("entity", {}), "opened" if bool(payload.get("open", false)) else "closed")
			"InteractionCompleted":
				var effect := _enum_name(payload.get("effect"))
				if effect == "Locked":
					_play_object_sound(payload.get("target", {}), "locked")
				elif effect == "Used":
					_play_object_sound(payload.get("target", {}), "used")


## The door or placeable sounds of `placeableobjsnds.2da` (via the object's
## `soundapptype`): opened, closed, used, locked. Positional on the SFX bus;
## silent when the row names none. The lookup reads the resource stack, so it
## is cached per entity until the next reset.
func _play_object_sound(identity: Variant, which: String) -> bool:
	if not identity is Dictionary or world == null:
		return false
	var index := world.entity_index_for_id(int(identity.get("index", -1)), int(identity.get("generation", -1)))
	if index < 0 or not world.entity_alive(index):
		return false
	var key := "%d:%d" % [int(identity.get("index", -1)), int(identity.get("generation", -1))]
	if not _object_sounds.has(key):
		_object_sounds[key] = world.object_sounds(index)
	var sounds: Dictionary = _object_sounds[key]
	var resref := str(sounds.get(which, ""))
	if resref.is_empty():
		return false
	_one_shot_serial += 1
	return _play(
		"SFX", resref, _entity_position(index), "oneshot:%d" % _one_shot_serial, 1000, 100, false,
		{"min_distance_mm": 3000, "max_distance_mm": 40000}
	)


func _handle_presentation(change: Variant) -> void:
	if not change is Dictionary or change.is_empty():
		return
	var cue_kind: String = change.keys()[0]
	var cue: Variant = change[cue_kind]
	if not cue is Dictionary:
		cue = {}
	match cue_kind:
		"NamedSound":
			var name: String = str(cue.get("name", ""))
			var caller: Dictionary = cue.get("caller", {})
			var index := world.entity_index_for_id(
				int(caller.get("index", -1)), int(caller.get("generation", -1))
			)
			if not name.is_empty() and index >= 0 and world.entity_alive(index):
				_one_shot_serial += 1
				_play("SFX", name, _entity_position(index), "oneshot:%d" % _one_shot_serial)
		"Sound":
			var entity: Dictionary = cue.get("entity", {})
			var index := world.entity_index_for_id(
				int(entity.get("index", -1)), int(entity.get("generation", -1))
			)
			if index < 0 or not world.entity_alive(index):
				return
			var sound_cue: Variant = cue.get("cue")
			var sound_kind := _enum_name(sound_cue)
			var key := "entity:%d:%d" % [int(entity.get("index", -1)), int(entity.get("generation", -1))]
			var audio: Variant = JSON.parse_string(world.sound_audio_json(index))
			if not audio is Dictionary:
				return
			if sound_kind == "Stop":
				world.set_audio_object_active(int(entity.get("index", -1)), int(entity.get("generation", -1)), false)
				_stop_sfx(key)
			elif sound_kind == "Play":
				world.set_audio_object_active(int(entity.get("index", -1)), int(entity.get("generation", -1)), true)
				_stop_sfx(key)
				_start_sound_object(index, entity)
			elif sound_kind == "FadeAndStop":
				var fade: Variant = _enum_payload(sound_cue)
				world.set_audio_object_active(int(entity.get("index", -1)), int(entity.get("generation", -1)), false)
				_fade_sfx(key, int(fade.get("ticks", 0)) if fade is Dictionary else 0)
			elif sound_kind == "Volume":
				var volume := clampf(float(_enum_payload(sound_cue)) / 127.0, 0.0, 1.0)
				_sound_volume_overrides[key] = volume
				_set_sfx_volume(key, volume)
			elif sound_kind == "PlaybackRate":
				var payload: Variant = _enum_payload(sound_cue)
				var rate := 1.0
				if payload is Dictionary:
					rate = clampf(float(payload.get("rate_milli", 1000)) / 1000.0, 0.5, 2.0)
				_sound_rate_overrides[key] = rate
				_set_sfx_rate(key, rate)
			elif sound_kind == "Position":
				# SoundObjectSetPosition: what it is playing goes with it; later sounds start there.
				_move_sfx(key, _entity_position(index) + Vector3(0.0, _audio_number(audio.get("elevation_mm"), 0.0) / 1000.0, 0.0))
		"VisualEffectAtLocation":
			var at_position: Variant = cue.get("position", {})
			if at_position is Dictionary:
				_play_effect_sounds(
					int(cue.get("effect", -1)),
					world.core_point_m(int(at_position.get("x_mm", 0)), int(at_position.get("y_mm", 0)), int(at_position.get("z_mm", 0))),
					bool(cue.get("permanent", false)), int(cue.get("ticks", 0))
				)
		"VisualEffectOnObject":
			var on_entity: Dictionary = cue.get("entity", {})
			var on_index := world.entity_index_for_id(int(on_entity.get("index", -1)), int(on_entity.get("generation", -1)))
			if on_index >= 0 and world.entity_alive(on_index):
				_play_effect_sounds(
					int(cue.get("effect", -1)), _entity_position(on_index) + Vector3(0.0, 1.0, 0.0),
					bool(cue.get("permanent", false)), int(cue.get("ticks", 0)),
					int(cue.get("kept", -1)) if cue.get("kept") != null else -1, on_entity
				)
		"Music":
			_handle_music(cue.get("cue", {}))
		"Ambient":
			_handle_ambient(cue.get("cue", {}))


## The sounds of a script-driven visual effect (`visualeffects.2da` `soundimpact`,
## `soundduration`, `soundcessastion`, via the effect's `VFX_*` row). The impact
## is heard when the effect starts. An effect the core keeps (`kept` is the id of
## the kept effect, as in `VisualEffectOnObject.kept`) is ruled by the core: its
## duration sound loops from the start, whatever its length or whether it is
## permanent, and the loop ends and the cessation sound plays at the effect's
## `EffectRemoved` (removed, expired, cleared or its holder died), through
## `_end_kept_effect_sound`. A timed effect the core does not keep
## (`ticks` > 0, on a location or a door) loops until its time has run out, then
## plays the cessation sound; an instant or permanent one of those plays the
## duration sound once, and only when it has no impact sound (nothing says when
## it ends). Positional on the SFX bus, silent for a row with no sound. Which
## rows have sounds is the table's business: nothing here names an effect.
func _play_effect_sounds(effect: int, at: Vector3, permanent: bool, ticks: int, kept: int = -1, holder: Variant = null) -> void:
	if effect < 0 or world == null:
		return
	if not _effect_sounds.has(effect):
		_effect_sounds[effect] = world.visual_effect_sounds(effect)
	var sounds: Dictionary = _effect_sounds[effect]
	var impact := str(sounds.get("impact", ""))
	var duration := str(sounds.get("duration", ""))
	var cessation := str(sounds.get("cessation", ""))
	var options := {"min_distance_mm": 4000, "max_distance_mm": 60000}
	if not impact.is_empty():
		_one_shot_serial += 1
		_play("SFX", impact, at, "oneshot:%d" % _one_shot_serial, 1000, 100, false, options)
	if kept >= 0 and (not duration.is_empty() or not cessation.is_empty()):
		var token := ""
		if not duration.is_empty():
			token = "effect:kept:%d" % kept
			_stop_sfx(token)
			_play("SFX", duration, at, token, 1000, 100, true, options)
		# A timed one also has a backstop a second past its time, in case its EffectRemoved never comes.
		var backstop := float(ticks) / 60.0 + 1.0 if ticks > 0 and not permanent else -1.0
		_kept_effect_sounds[kept] = {
			"token": token, "cessation": cessation, "at": at, "holder": holder, "left": backstop,
		}
		return
	if not duration.is_empty() and ticks > 0 and not permanent:
		_one_shot_serial += 1
		var token := "effect:%d" % _one_shot_serial
		_play("SFX", duration, at, token, 1000, 100, true, options)
		_effect_timers.append({"left": float(ticks) / 60.0, "token": token, "cessation": cessation, "at": at})
	elif not duration.is_empty() and impact.is_empty():
		_one_shot_serial += 1
		_play("SFX", duration, at, "oneshot:%d" % _one_shot_serial, 1000, 100, false, options)
	if not cessation.is_empty() and ticks > 0 and not permanent and duration.is_empty():
		_effect_timers.append({"left": float(ticks) / 60.0, "token": "", "cessation": cessation, "at": at})


## Ends the sounds of kept effect `kept`: stops its duration loop and, when `with_cessation`, plays
## the cessation sound where the effect last was. A kept effect with no sounds is not in the table
## and is left alone.
func _end_kept_effect_sound(kept: int, with_cessation: bool) -> void:
	if not _kept_effect_sounds.has(kept):
		return
	var state: Dictionary = _kept_effect_sounds[kept]
	_kept_effect_sounds.erase(kept)
	counts["effect_loops_ended"] += 1
	if not str(state.token).is_empty():
		_stop_sfx(str(state.token))
	var cessation := str(state.cessation)
	if with_cessation and not cessation.is_empty():
		_one_shot_serial += 1
		_play("SFX", cessation, state.at, "oneshot:%d" % _one_shot_serial, 1000, 100, false, {"min_distance_mm": 4000, "max_distance_mm": 60000})


## Moves the loops of kept effects with their holders, and ends the ones whose holder is gone
## (a destroyed object drops its effects without an EffectRemoved: the loop stops, quietly, and
## is counted) or whose backstop ran out (counted).
func _tick_kept_effect_sounds(delta: float) -> void:
	for kept in _kept_effect_sounds.keys():
		var state: Dictionary = _kept_effect_sounds[kept]
		var holder: Variant = state.holder
		if holder is Dictionary:
			var index := world.entity_index_for_id(int(holder.get("index", -1)), int(holder.get("generation", -1)))
			if index < 0 or not world.entity_alive(index):
				counts["effect_holder_gone"] += 1
				_end_kept_effect_sound(int(kept), false)
				continue
			state.at = _entity_position(index) + Vector3(0.0, 1.0, 0.0)
			if not str(state.token).is_empty():
				_move_sfx(str(state.token), state.at)
		if float(state.left) >= 0.0:
			state.left = float(state.left) - delta
			if float(state.left) <= 0.0:
				counts["effect_loops_backstop"] += 1
				_end_kept_effect_sound(int(kept), true)


## Moves the live positional players of `token`.
func _move_sfx(token: String, at: Vector3) -> void:
	for player in _active_sfx.get(token, []):
		if is_instance_valid(player) and player is AudioStreamPlayer3D:
			(player as AudioStreamPlayer3D).position = at


## Ends the timed effects whose time has run out: stops the duration loop and
## plays the cessation sound.
func _tick_effect_timers(delta: float) -> void:
	for i in range(_effect_timers.size() - 1, -1, -1):
		var timer: Dictionary = _effect_timers[i]
		timer.left = float(timer.left) - delta
		if float(timer.left) > 0.0:
			continue
		_effect_timers.remove_at(i)
		if not str(timer.token).is_empty():
			_stop_sfx(str(timer.token))
		if not str(timer.cessation).is_empty():
			_one_shot_serial += 1
			_play("SFX", str(timer.cessation), timer.at, "oneshot:%d" % _one_shot_serial, 1000, 100, false, {"min_distance_mm": 4000, "max_distance_mm": 60000})


func _handle_music(cue: Variant) -> void:
	var kind := _enum_name(cue)
	if kind.is_empty():
		return
	if kind == "BackgroundStop":
		_background_enabled = false
		_music_delay_generation += 1
		_stop("Music")
	elif kind == "BackgroundPlay":
		_background_enabled = true
		_start_background()
	elif kind == "BackgroundDay":
		_background_resref = world.audio_track_resref("music", _enum_payload(cue))
		if _background_enabled and not _battle_playing:
			_stop("Music")
			_start_background()
	elif kind == "BackgroundNight":
		# Kept for the night; by day it changes nothing (`_is_night`).
		_background_night_resref = world.audio_track_resref("music", _enum_payload(cue))
		if _is_night():
			_background_resref = _background_night_resref
			if _background_enabled and not _battle_playing:
				_stop("Music")
				_start_background()
		else:
			counts["night_cues_held"] += 1
	elif kind == "BackgroundDelay":
		_background_delay_ms = int(_enum_payload(cue))
	elif kind == "BattleStop":
		_battle_playing = false
		_stop("Battle")
		if _background_enabled:
			_start_background()
	elif kind == "BattlePlay":
		_battle_playing = true
		_stop("Music")
		if not _battle_resref.is_empty():
			_play("Battle", _battle_resref, null, "", 1000, 100, true)
	elif kind == "BattleTrack":
		_battle_resref = world.audio_track_resref("music", _enum_payload(cue))
		if _battle_playing and not _battle_resref.is_empty():
			_stop("Battle")
			_play("Battle", _battle_resref, null, "", 1000, 100, true)
	elif kind == "Volume":
		var volume := clampf(float(_enum_payload(cue)) / 1000.0, 0.0, 1.0)
		AudioServer.set_bus_volume_db(AudioServer.get_bus_index("Music"), _volume_db(volume))


func _handle_ambient(cue: Variant) -> void:
	var kind := _enum_name(cue)
	if kind.is_empty():
		return
	if kind == "Stop":
		_stop("Ambient")
	elif kind == "Play":
		if not _ambient_resref.is_empty():
			_play("Ambient", _ambient_resref, null, "", 1000, 100, true)
	elif kind == "DayTrack":
		_ambient_resref = world.audio_track_resref("ambient", _enum_payload(cue))
		if not _ambient_resref.is_empty():
			_play("Ambient", _ambient_resref, null, "", 1000, 100, true)
	elif kind == "NightTrack":
		# Kept for the night; by day the day track keeps playing (`_is_night`).
		_ambient_night_resref = world.audio_track_resref("ambient", _enum_payload(cue))
		if _is_night():
			_ambient_resref = _ambient_night_resref
			if not _ambient_resref.is_empty():
				_play("Ambient", _ambient_resref, null, "", 1000, 100, true)
		else:
			counts["night_cues_held"] += 1
	elif kind == "DayVolume":
		var volume := clampf(float(_enum_payload(cue)) / 127.0, 0.0, 1.0)
		AudioServer.set_bus_volume_db(AudioServer.get_bus_index("Ambient"), _volume_db(volume))
	elif kind == "NightVolume":
		# The one ambient bus carries day and night alike: the night level is kept and set only at night.
		_ambient_night_volume = int(_enum_payload(cue))
		if _is_night():
			var night_volume := clampf(float(_ambient_night_volume) / 127.0, 0.0, 1.0)
			AudioServer.set_bus_volume_db(AudioServer.get_bus_index("Ambient"), _volume_db(night_volume))
		else:
			counts["night_cues_held"] += 1


func _on_scheduled_audio(cues_json: String) -> void:
	var cues: Variant = JSON.parse_string(cues_json)
	if not cues is Array:
		return
	for cue in cues:
		if not cue is Dictionary:
			continue
		_play_scheduled_cue(cue)


func _play_scheduled_cue(cue: Dictionary) -> void:
	var entity := int(cue.get("entity_index", -1))
	var identity: Dictionary = cue.get("entity", {})
	var resources: Array = cue.get("resources", [])
	var resource_index := int(cue.get("resource_index", -1))
	if entity < 0 or resource_index < 0 or resource_index >= resources.size():
		return
	if world.entity_index_for_id(int(identity.get("index", -1)), int(identity.get("generation", -1))) != entity or not world.entity_alive(entity):
		return
	var position := _entity_position(entity) + Vector3(0.0, float(cue.get("elevation_mm", 0)) / 1000.0, 0.0)
	var offset: Variant = cue.get("position_offset_mm")
	if offset is Array and offset.size() == 2:
		position += Vector3(float(offset[0]) / 1000.0, 0.0, -float(offset[1]) / 1000.0)
	var at: Variant = position if bool(cue.get("positional", false)) else null
	var looped := resources.size() == 1 and bool(cue.get("continuous", false))
	var sound_key := "entity:%d:%d" % [int(identity.get("index", -1)), int(identity.get("generation", -1))]
	var volume_percent := int(round(float(cue.get("volume", 127)) * 100.0 / 127.0))
	if _sound_volume_overrides.has(sound_key):
		volume_percent = int(round(float(_sound_volume_overrides[sound_key]) * 100.0))
	var pitch_milli := int(cue.get("pitch_milli", 1000))
	if _sound_rate_overrides.has(sound_key):
		pitch_milli = int(round(float(_sound_rate_overrides[sound_key]) * 1000.0))
	var started := _play(
		"SFX",
		str(resources[resource_index]),
		at,
		sound_key,
		pitch_milli,
		volume_percent,
		looped,
		{
			"min_distance_mm": cue.get("min_distance_mm", 0),
			"max_distance_mm": cue.get("max_distance_mm", 1000),
			"entity": identity,
			"resource_index": resource_index,
			"token": sound_key if looped else ""
		}
	)
	if not started:
		world.audio_playback_failed(
			int(identity.get("index", -1)), int(identity.get("generation", -1)),
			resource_index, int(cue.get("tick", world.audio_tick()))
		)


func _start_sound_object(entity_index: int, identity: Dictionary) -> void:
	if entity_index < 0:
		return
	var cue: Variant = JSON.parse_string(world.start_audio_object(
		int(identity.get("index", -1)), int(identity.get("generation", -1))
	))
	if not cue is Dictionary:
		return
	_play_scheduled_cue(cue)


## Whether the area is in its night state. The core has no day clock (`GetIsDay` and friends are
## unhandled, `GetTimeHour` runs at real time for a minigame only) and no area file sets `IsNight`
## so the world is always day and a script's night change is only kept: the night
## track, the night volume and the night music play if a night state ever exists. This is the one
## place that would say so; nothing here invents a clock.
func _is_night() -> bool:
	return false


## A conversation starts: when its DLG names an `AmbientTrack` (a stream-music resref) that track
## plays on its own player over the paused area music. A bark brings none; a conversation
## without the field leaves the area music alone. An unplayable track is counted and warned about
## once, and the area music then plays on.
func _begin_dialogue_music(payload: Dictionary) -> void:
	if world == null or _enum_name(payload.get("kind")) == "Bark":
		return
	var track := str(world.dialogue_ambient_track(str(payload.get("dialogue", ""))))
	if track.is_empty():
		return
	var owner := int(payload.get("conversation", -1))
	if _dialogue_music_owner >= 0:
		_stop("Dialogue")
	elif _players.has("Music"):
		(_players["Music"] as AudioStreamPlayer).stream_paused = true
	if not _play("Dialogue", track, null, "", 1000, 100, true):
		counts["dialogue_music_missing"] += 1
		push_warning("conversation music %s could not be played; the area music goes on" % track)
		if _dialogue_music_owner < 0 and _players.has("Music"):
			(_players["Music"] as AudioStreamPlayer).stream_paused = _movie_hold
		return
	# Area music still waiting for a hold to end does not start over this track; it starts at the
	# conversation's end.
	_waiting.erase(_players.get("Music"))
	_dialogue_music_owner = owner
	_dialogue_music_resref = track
	counts["dialogue_music_started"] += 1


## The conversation `conversation` ended, for any reason: its music stops and the area music resumes
## where it was (or restarts, if it had run out meanwhile). Another conversation's end, such as a
## bark in the middle of this one, changes nothing.
func _end_dialogue_music(conversation: int) -> void:
	if _dialogue_music_owner < 0 or conversation != _dialogue_music_owner:
		return
	_dialogue_music_owner = -1
	_dialogue_music_resref = ""
	_stop("Dialogue")
	counts["dialogue_music_ended"] += 1
	var area: AudioStreamPlayer = _players.get("Music")
	if area == null:
		return
	area.stream_paused = _movie_hold
	if _background_enabled and not _battle_playing and not _is_on(area):
		_start_background()


func _start_background() -> void:
	if not _background_enabled or _battle_playing or _background_resref.is_empty():
		return
	# A conversation's own music is on: the area music starts again when the conversation ends.
	if _dialogue_music_owner >= 0:
		return
	_music_delay_generation += 1
	_play("Music", _background_resref, null, "", 1000, 100, false)


func _on_background_finished() -> void:
	if not _background_enabled or _battle_playing or _background_resref.is_empty():
		return
	_music_delay_generation += 1
	var generation := _music_delay_generation
	if _background_delay_ms > 0:
		await get_tree().create_timer(float(_background_delay_ms) / 1000.0).timeout
	if generation == _music_delay_generation and _background_enabled and not _battle_playing:
		_start_background()


func _volume_db(volume: float) -> float:
	return linear_to_db(volume) if volume > 0.0 else -80.0


func _area_audio() -> Dictionary:
	var parsed: Variant = JSON.parse_string(world.area_audio_json())
	return parsed if parsed is Dictionary else {}


func _audio_presentation() -> Dictionary:
	var parsed: Variant = JSON.parse_string(world.audio_presentation_json())
	return parsed if parsed is Dictionary else {}


func _audio_number(value: Variant, fallback: float) -> float:
	if value is int or value is float:
		return float(value)
	return fallback


func _entity_position(index: int) -> Vector3:
	if index < 0 or index >= world.entity_count():
		return Vector3.ZERO
	return world.interpolated_position(index)


func _enum_name(value: Variant) -> String:
	if value is String:
		return value
	if value is Dictionary and not value.is_empty():
		return str(value.keys()[0])
	return ""


func _enum_payload(value: Variant) -> Variant:
	if value is Dictionary and not value.is_empty():
		return value.values()[0]
	return null


func _load_stream(resref: String) -> AudioStream:
	if _cache.has(resref):
		return _cache[resref]
	var asset: Dictionary = world.prepare_audio(resref)
	if asset.is_empty():
		_report_missing(resref, "missing or unsupported")
		return null
	var stream: AudioStream
	if asset.get("encoding", "") == "mp3":
		stream = AudioStreamMP3.load_from_file(str(asset.get("path", "")))
	else:
		stream = AudioStreamWAV.load_from_file(str(asset.get("path", "")))
	if stream == null:
		_report_missing(resref, "Godot could not load prepared audio")
		return null
	_cache[resref] = stream
	return stream


func _report_missing(resref: String, reason: String) -> void:
	if _missing_reported.has(resref):
		return
	_missing_reported[resref] = true
	_missing_audio_count += 1
	push_warning("Audio resource %s: %s" % [reason, resref])


func _play(
	bus: String,
	resref: String,
	at: Variant = null,
	token: String = "",
	pitch_milli: int = 1000,
	volume_percent: int = 100,
	looped: bool = false,
	options: Dictionary = {}
) -> bool:
	var stream := _load_stream(resref.to_lower())
	if stream == null or (bus != "SFX" and not _players.has(bus)):
		return false
	if looped:
		stream = stream.duplicate() as AudioStream
		if stream is AudioStreamMP3:
			(stream as AudioStreamMP3).loop = true
		elif stream is AudioStreamWAV:
			var wav := stream as AudioStreamWAV
			wav.loop_begin = 0
			# Prepared PCM WAVs are interleaved frames. Godot's loop endpoints
			# are frame indices, so make the loop cover the complete stream.
			var bytes_per_sample := 2 if wav.format == AudioStreamWAV.FORMAT_16_BITS else 1
			var channel_count := 2 if wav.stereo else 1
			wav.loop_end = int(wav.data.size() / (bytes_per_sample * channel_count))
			wav.loop_mode = AudioStreamWAV.LOOP_FORWARD
	var player: Node
	if bus == "SFX":
		if at is Vector3:
			player = AudioStreamPlayer3D.new()
			(player as AudioStreamPlayer3D).position = at
			(player as AudioStreamPlayer3D).bus = str(options.get("bus_name", bus))
			(player as AudioStreamPlayer3D).stream = stream
			if options.has("min_distance_mm"):
				(player as AudioStreamPlayer3D).unit_size = maxf(float(options.min_distance_mm) / 1000.0, 0.1)
			if options.has("max_distance_mm"):
				(player as AudioStreamPlayer3D).max_distance = maxf(float(options.max_distance_mm) / 1000.0, 0.0)
			if options.has("linear_cutoff_m"):
				(player as AudioStreamPlayer3D).attenuation_model = AudioStreamPlayer3D.ATTENUATION_DISABLED
				(player as Node).set_meta("linear_voice", [float(options.linear_full_m), float(options.linear_cutoff_m), clampf(float(volume_percent) / 100.0, 0.0, 1.0)])
		else:
			player = AudioStreamPlayer.new()
			(player as AudioStreamPlayer).bus = str(options.get("bus_name", bus))
			(player as AudioStreamPlayer).stream = stream
		add_child(player)
		if player is AudioStreamPlayer3D:
			(player as AudioStreamPlayer3D).finished.connect(Callable(player, "queue_free"))
		else:
			(player as AudioStreamPlayer).finished.connect(Callable(player, "queue_free"))
		if not token.is_empty():
			if not _active_sfx.has(token):
				_active_sfx[token] = []
			_active_sfx[token].append(player)
			var cleanup := func() -> void: _forget_sfx(token, player)
			if player is AudioStreamPlayer3D:
				(player as AudioStreamPlayer3D).finished.connect(cleanup)
			else:
				(player as AudioStreamPlayer).finished.connect(cleanup)
	else:
		player = _players[bus]
		(player as AudioStreamPlayer).stream = stream
		if bus == "Voice":
			_cached_output_latency = AudioServer.get_output_latency()
			_presented_voice_time = 0.0
	if str(token).begins_with("entity:") and player is AudioStreamPlayer:
		player.set_meta("ambient_base_db", linear_to_db(clampf(float(volume_percent) / 100.0, 0.0, 1.0)))
	if player is AudioStreamPlayer3D:
		(player as AudioStreamPlayer3D).pitch_scale = float(pitch_milli) / 1000.0
		(player as AudioStreamPlayer3D).volume_db = linear_to_db(clampf(float(volume_percent) / 100.0, 0.0, 1.0))
	else:
		(player as AudioStreamPlayer).pitch_scale = float(pitch_milli) / 1000.0
		(player as AudioStreamPlayer).volume_db = linear_to_db(clampf(float(volume_percent) / 100.0, 0.0, 1.0))
	_begin(player)
	if bus == "Voice":
		sync_voice_hold()
	if options.has("entity") and options.has("resource_index"):
		var identity: Dictionary = options.entity
		var duration := ceilf(stream.get_length() / maxf(float(pitch_milli) / 1000.0, 0.001) * 60.0)
		world.audio_playback_started(
			int(identity.get("index", -1)), int(identity.get("generation", -1)),
			int(options.resource_index), int(duration)
		)
	return true


func _stop(bus: String) -> void:
	if _players.has(bus):
		(_players[bus] as AudioStreamPlayer).stop()
		_waiting.erase(_players[bus])
		if bus == "Voice":
			_presented_voice_time = 0.0
			_voice_node = -1
	if bus == "SFX":
		for token in _active_sfx.keys():
			_stop_sfx(str(token))


func _stop_sfx(token: String) -> void:
	var players: Array = _active_sfx.get(token, [])
	for player in players.duplicate():
		_stop_sfx_player(token, player)
	_active_sfx.erase(token)


func _stop_sfx_player(token: String, player: Node) -> void:
	if player != null and is_instance_valid(player):
		if player is AudioStreamPlayer3D:
			(player as AudioStreamPlayer3D).stop()
		else:
			(player as AudioStreamPlayer).stop()
		_waiting.erase(player)
		player.queue_free()
	var players: Array = _active_sfx.get(token, [])
	players.erase(player)
	if players.is_empty():
		_active_sfx.erase(token)
	else:
		_active_sfx[token] = players
	for i in range(_fades.size() - 1, -1, -1):
		if _fades[i].get("player") == player:
			_fades.remove_at(i)


func _forget_sfx(token: String, player: Node) -> void:
	var players: Array = _active_sfx.get(token, [])
	players.erase(player)
	if players.is_empty():
		_active_sfx.erase(token)
	else:
		_active_sfx[token] = players


func _set_sfx_volume(token: String, volume: float) -> void:
	var players: Array = _active_sfx.get(token, [])
	var db := linear_to_db(clampf(volume, 0.0, 1.0)) if volume > 0.0 else -80.0
	for player in players:
		if player == null or not is_instance_valid(player):
			continue
		if player is AudioStreamPlayer3D:
			(player as AudioStreamPlayer3D).volume_db = db
		else:
			(player as Node).set_meta("ambient_base_db", db)
			(player as AudioStreamPlayer).volume_db = _ambient_db(player)


## Sets the playback rate of a sound object's live players (the engine loop follows the race script's meter).
func _set_sfx_rate(token: String, rate: float) -> void:
	for player in _active_sfx.get(token, []):
		if player == null or not is_instance_valid(player):
			continue
		if player is AudioStreamPlayer3D:
			(player as AudioStreamPlayer3D).pitch_scale = rate
		else:
			(player as AudioStreamPlayer).pitch_scale = rate


func _fade_sfx(token: String, ticks: int) -> void:
	var players: Array = _active_sfx.get(token, [])
	var duration := maxf(float(ticks) / 60.0, 0.0)
	if duration == 0.0:
		_stop_sfx(token)
		return
	for player in players:
		if player == null or not is_instance_valid(player):
			continue
		_fades.append({
			"token": token,
			"player": player,
			"start_db": player.volume_db,
			"duration": duration,
			"elapsed": 0.0
		})
