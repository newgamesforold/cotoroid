# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the sound gaps of the audit, B3 to B6, and of the hold of a loading screen or a
# movie: room reverb,
# the music a conversation brings, effect sounds that follow a kept effect, and night audio. It
# runs the real adapter on the synthetic module of audio_smoke (hand-written area rooms, DLGs and
# tone WAVs; no game content) and, for the reverb glide, a stub world. Prints AUDIO_GAPS_SMOKE_OK.
extends Node3D

const AudioFrontendScript = preload("res://scripts/audio_frontend.gd")
const ROOM_REVERB := preload("res://scripts/room_reverb.gd")

var _world: CotoroidWorld
var _audio: Node
var _failures := 0


class StubWorld extends RefCounted:
	var leader := 0
	var answers: Array = []
	var asked := 0

	func leader_index() -> int:
		return leader

	func entity_room_reverb(_i: int) -> Dictionary:
		asked += 1
		return answers[0] if not answers.is_empty() else {"ok": false, "reason": "no_world"}


func _ready() -> void:
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("audio_gaps_smoke FAIL: %s" % what)


func _fail(message: String) -> void:
	printerr("audio_gaps_smoke FAIL: %s" % message)
	get_tree().quit(1)


func _run() -> void:
	var args := {}
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--content="):
			args.content = arg.substr(10)
		elif arg.begins_with("--cache="):
			args.cache = arg.substr(8)
		elif arg.begins_with("--module="):
			args.module = arg.substr(9)
	if not args.has("content") or not args.has("cache") or not args.has("module"):
		_fail("missing content, cache, or module argument")
		return
	_world = CotoroidWorld.new()
	_world.record = true
	add_child(_world)
	if not _world.load_module_dir(args.content, args.cache, args.module):
		_fail("module load failed: %s" % _world.last_error())
		return
	_audio = AudioFrontendScript.new()
	add_child(_audio)
	_audio.setup(_world)
	await get_tree().process_frame

	_check_reverb_glide()
	_check_reverb_from_the_world()
	await _check_dialogue_music()
	_check_night()
	await _check_kept_effect_sounds()
	await _check_moved_sound_object()
	await _check_voice_holds_with_the_clock()
	await _check_the_hold_is_silent()

	if _failures == 0:
		print("AUDIO_GAPS_SMOKE_OK")
	get_tree().quit(0 if _failures == 0 else 1)


# --- B3 -----------------------------------------------------------------------------------------

func _answer(env: int, size: float, wet: float) -> Dictionary:
	return {"ok": true, "env": env, "name": "x", "room_size": size, "damping": 0.5,
		"predelay_msec": 20.0, "spread": 1.0, "wet": wet}


func _reverb_effects(bus: String) -> int:
	var index := AudioServer.get_bus_index(bus)
	var n := 0
	for i in AudioServer.get_bus_effect_count(index):
		var e := AudioServer.get_bus_effect(index, i)
		if e is AudioEffectReverb and e.has_meta(ROOM_REVERB.META):
			n += 1
	return n


func _check_reverb_glide() -> void:
	var stub := StubWorld.new()
	var reverb = ROOM_REVERB.new()
	reverb.setup(stub)
	# The frontend made its own pair at setup; a second node reuses them, never stacks.
	_check(_reverb_effects("SFX") == 1 and _reverb_effects("Voice") == 1, "one reverb per bus, however often it is set up (SFX %d, Voice %d)" % [_reverb_effects("SFX"), _reverb_effects("Voice")])
	_check(reverb.effect_of("SFX") != null and reverb.effect_of("Voice") != null, "the node holds an effect on the SFX and the Voice bus")
	_check(reverb.wet_on("SFX") == 0.0, "no room known: no reverb")

	# A first room: the wet level glides in, it does not jump.
	stub.answers = [_answer(12, 0.4, 0.2)]
	reverb.update(0.25)
	_check(reverb.current_env == 12 and reverb.counts.changes == 1, "the first poll names the room's environment")
	var previous := reverb.wet_on("SFX")
	var biggest_step := previous
	for _f in 60:
		reverb.update(1.0 / 60.0)
		var wet: float = reverb.wet_on("SFX")
		biggest_step = maxf(biggest_step, absf(wet - previous))
		previous = wet
	_check(biggest_step < 0.05, "the wet level glides in (largest step %f)" % biggest_step)
	_check(absf(reverb.wet_on("SFX") - 0.2) < 0.001, "it ends at the room's wet level (got %f)" % reverb.wet_on("SFX"))
	_check(absf(reverb.wet_on("Voice") - 0.1) < 0.001, "the Voice bus gets half of it (got %f)" % reverb.wet_on("Voice"))
	_check(absf(reverb.effect_of("SFX").room_size - 0.4) < 0.001 and reverb.effect_of("SFX").dry == 1.0, "room size follows; the dry signal stays full")

	# The same room again changes nothing; a new room glides, with a halfway state in between.
	reverb.update(0.25)
	_check(reverb.counts.changes == 1, "the same environment is not a change")
	stub.answers = [_answer(15, 0.8, 0.3)]
	reverb.update(0.25)
	_check(reverb.current_env == 15 and reverb.counts.changes == 2, "a new room is a change")
	reverb.update(0.4)
	var half: float = reverb.effect_of("SFX").room_size
	_check(half > 0.4 and half < 0.8, "halfway through the glide the room size is between the two (%f)" % half)
	# A long frame moves the glide 0.1 s at most: one 0.6 s frame is not the rest of it.
	reverb.update(0.6)
	_check(absf(reverb.effect_of("SFX").room_size - 0.8) > 0.001, "a long frame is clamped to 0.1 s")
	for _f in 12:
		reverb.update(0.1)
	_check(absf(reverb.effect_of("SFX").room_size - 0.8) < 0.001, "the glide ends at the new room")

	# What cannot be named is counted and leaves the reverb as it was; an unknown value warns once.
	stub.answers = [{"ok": false, "reason": "unknown_env", "env": 88}]
	reverb.update(0.25)
	reverb.update(0.25)
	_check(reverb.current_env == 15 and reverb.counts.unknown_env == 2, "an unknown environment keeps the last one and is counted (%d)" % reverb.counts.unknown_env)
	stub.answers = [{"ok": false, "reason": "off_mesh"}]
	reverb.update(0.25)
	stub.answers = [{"ok": false, "reason": "no_room"}]
	reverb.update(0.25)
	_check(reverb.counts.off_mesh == 1 and reverb.counts.no_room == 1 and reverb.current_env == 15, "off the mesh and a room without a value are counted")

	# Strength scales the wet level; reset fades the reverb out until a room is named again.
	reverb.strength = 0.0
	reverb.update(0.01)
	reverb.finish_glide()
	_check(reverb.wet_on("SFX") == 0.0, "strength 0 mutes the reverb")
	reverb.strength = 1.0
	reverb.reset()
	reverb.finish_glide()
	_check(reverb.current_env == -1 and reverb.wet_on("SFX") == 0.0, "a reset forgets the room and fades out")
	stub.answers = []
	# Leave the real frontend's pair as it was.
	reverb.update(0.0)


func _check_reverb_from_the_world() -> void:
	var leader := int(_world.leader_index())
	var room: Dictionary = _world.entity_room_reverb(leader)
	_check(bool(room.get("ok", false)) and int(room.get("env", -1)) == 12 and str(room.get("name", "")) == "hallway", "the leader stands in the room whose EnvAudio is 12 (got %s)" % str(room))
	var wet := float(room.get("wet", -1.0))
	_check(wet >= 0.05 and wet <= 0.35 and float(room.get("room_size", 0.0)) > 0.1, "the mapped parameters are inside Godot's ranges (wet %f)" % wet)
	var gone: Dictionary = _world.entity_room_reverb(99999)
	_check(not bool(gone.get("ok", true)) and str(gone.get("reason", "")) == "no_entity", "an entity that does not exist has no room")
	_check(_world.reverb_unknown_environments() == {88: 1}, "the one room with an unknown value is counted (%s)" % str(_world.reverb_unknown_environments()))
	# The frontend polls the real world and reaches that room.
	_audio._room_reverb.reset()
	_audio._room_reverb.poll_now()
	_audio._room_reverb.finish_glide()
	_check(_audio._room_reverb.current_env == 12, "the audio frontend follows the leader to environment 12")
	_check(_audio._room_reverb.wet_on("SFX") > 0.0 and absf(_audio._room_reverb.wet_on("Voice") * 2.0 - _audio._room_reverb.wet_on("SFX")) < 0.001, "the SFX bus has the reverb, the Voice bus half of it")


# --- B4 -----------------------------------------------------------------------------------------

func _started(conversation: int, dialogue: String, kind: String = "Cinematic") -> Dictionary:
	return {"DialogueStarted": {"conversation": conversation, "dialogue": dialogue, "kind": kind}}


func _ended(conversation: int, reason: String) -> Dictionary:
	return {"DialogueEnded": {"conversation": conversation, "reason": reason}}


func _emit(events: Array) -> void:
	_world.step_events.emit(JSON.stringify(events))


func _check_dialogue_music() -> void:
	_check(str(_world.dialogue_ambient_track("syn_talk")) == "tone", "the DLG's AmbientTrack is read")
	_check(str(_world.dialogue_ambient_track("syn_quiet")).is_empty() and str(_world.dialogue_ambient_track("no_such_dlg")).is_empty(), "no field, and no file, are no track")
	var area: AudioStreamPlayer = _audio._players["Music"]
	var dialogue: AudioStreamPlayer = _audio._players["Dialogue"]
	_audio._background_enabled = true
	_audio._battle_playing = false
	_audio._background_resref = "voice_a"
	_audio._start_background()
	_check(area.playing and not area.stream_paused and not dialogue.playing, "the area music plays before the conversation")

	# Every way a conversation can end brings the area music back.
	for reason in ["Finished", "PlayerAbort", "OwnerGone", "ContentChanged", "NoStartingEntry"]:
		_emit([_started(7, "syn_talk")])
		await get_tree().process_frame
		_check(dialogue.playing and dialogue.stream != null, "%s: the conversation's music plays" % reason)
		_check(area.stream_paused, "%s: the area music is paused under it" % reason)
		_emit([_ended(7, reason)])
		await get_tree().process_frame
		_check(not dialogue.playing and area.playing and not area.stream_paused, "%s: the conversation's music stops and the area music resumes" % reason)
	_check(_audio.counts.dialogue_music_started == 5 and _audio.counts.dialogue_music_ended == 5, "five conversations, five starts and ends")

	# A bark brings no music, a conversation without the field leaves the area music alone, and
	# the end of some other conversation changes nothing.
	_emit([_started(8, "syn_talk", "Bark")])
	_emit([_started(9, "syn_quiet")])
	await get_tree().process_frame
	_check(not dialogue.playing and not area.stream_paused, "a bark and a conversation without a track leave the area music alone")
	_emit([_started(10, "syn_talk")])
	_emit([_ended(8, "Finished")])
	await get_tree().process_frame
	_check(dialogue.playing and area.stream_paused, "a bark ending during a conversation does not end its music")

	# An area music change during the conversation waits for its end.
	_audio._handle_music({"BackgroundDay": 4})
	_check(dialogue.playing and not area.playing, "a music change under a conversation does not start over its music")
	_emit([_ended(10, "Finished")])
	await get_tree().process_frame
	_check(not dialogue.playing and area.playing and not area.stream_paused, "the changed area music starts when the conversation ends")

	# A track that cannot be played is counted and warned about; the area music goes on.
	var missing_before: int = _audio.counts.dialogue_music_missing
	_emit([_started(11, "syn_lost")])
	await get_tree().process_frame
	_check(_audio.counts.dialogue_music_missing == missing_before + 1 and not dialogue.playing and not area.stream_paused, "an unplayable track is counted and the area music goes on")
	_emit([_ended(11, "Finished")])
	# A module change while a conversation's music plays ends it.
	_emit([_started(12, "syn_talk")])
	await get_tree().process_frame
	_audio.reset_from_world()
	_check(not dialogue.playing and _audio._dialogue_music_owner == -1, "a reset ends the conversation's music")


# --- B6 -----------------------------------------------------------------------------------------

# --- Spoken lines and the pause --------------------------------------------------------------------

# A held clock (the pause menu, the tactical pause, any screen) pauses the spoken line where it is,
# and it resumes from there when the clock runs again.
func _check_voice_holds_with_the_clock() -> void:
	var voice: AudioStreamPlayer = _audio._players["Voice"]
	_check(_audio._play("Voice", "voice_a"), "a spoken line starts")
	await get_tree().process_frame
	_check(voice.playing and not voice.stream_paused and not _audio.is_voice_paused(), "the line plays while the clock runs")
	_world.set_hold_clock_for_screens(true)
	_world.set_tactical_pause(true)
	_check(_world.audio_clock_held(), "the tactical pause holds the clock")
	await get_tree().process_frame
	_check(voice.has_stream_playback() and voice.stream_paused and _audio.is_voice_paused(), "the line is paused, not stopped, while the clock is held")
	_world.set_tactical_pause(false)
	_world.set_inventory_open(true)
	await get_tree().process_frame
	_check(voice.stream_paused and _audio.is_voice_paused(), "a screen's hold (the pause menu) pauses the line too")
	_world.set_inventory_open(false)
	_world.set_hold_clock_for_screens(false)
	await get_tree().process_frame
	_check(voice.playing and not voice.stream_paused and not _audio.is_voice_paused(), "the line resumes when the clock runs again")
	voice.stop()


# The hold of a loading screen or a movie: nothing asked for during it is heard before it ends, also
# when the tree is unpaused meanwhile (the end of the build under the loading screen), and all of
# it starts at the end.
func _check_the_hold_is_silent() -> void:
	_audio.queue_free()
	await get_tree().process_frame
	var capture := AudioEffectCapture.new()
	capture.buffer_length = 5.0
	AudioServer.add_bus_effect(0, capture)
	await _wait_for_silence(capture)
	get_tree().paused = true
	_audio = AudioFrontendScript.new()
	add_child(_audio)
	# As module.gd does: held before the setup starts the area's sounds.
	_audio.set_movie_hold(true)
	_audio.setup(_world)
	_check(_audio._play("SFX", "tone", null, "test:flat", 1000, 100, true), "a sound without a place is taken")
	_check(_audio._play("SFX", "tone", Vector3.ZERO, "test:placed", 1000, 100, true), "a placed sound is taken")
	_check(_audio._play("SFX", "tone", null, "test:gone", 1000, 100, true), "a sound that ends during the hold is taken")
	_audio._background_enabled = true
	_audio._background_resref = "voice_a"
	_audio._start_background()
	_check(_audio._play("Ambient", "voice_b", null, "", 1000, 100, true), "the ambience is taken")
	_check(_audio._play("Voice", "voice_a"), "a spoken line is taken")
	_audio._stop_sfx("test:gone")
	var silent := func(when: String) -> void:
		for player in _audio.get_children():
			if player is AudioStreamPlayer or player is AudioStreamPlayer3D:
				_check(not player.playing and not player.has_stream_playback(), "%s: %s has not started" % [when, player.name])
	silent.call("under the paused tree")
	await get_tree().create_timer(0.2).timeout
	get_tree().paused = false
	silent.call("as the tree is unpaused")
	for _f in 3:
		await get_tree().physics_frame
	await get_tree().create_timer(0.2).timeout
	silent.call("in the running tree")
	_check(_audio.is_voice_playing() and _audio.is_voice_paused() and _audio.get_voice_playback_time() == 0.0, "the line counts as on, standing at its start")
	var heard := _peak(capture)
	_check(heard == 0.0, "nothing reaches the speakers during the hold (peak %f)" % heard)

	_audio.set_movie_hold(false)
	for key in ["Music", "Ambient", "Voice"]:
		_check(_audio._players[key].playing, "%s starts when the hold ends" % key)
	for _f in 3:
		await get_tree().physics_frame
	await get_tree().process_frame
	for token in ["test:flat", "test:placed"]:
		_check(_audio._active_sfx.has(token) and _audio._active_sfx[token][0].playing, "%s starts when the hold ends" % token)
	_check(not _audio._active_sfx.has("test:gone") and _audio._waiting.is_empty(), "a sound stopped during the hold does not start")
	await get_tree().create_timer(0.2).timeout
	# Without a mixing driver nothing is captured at all, so the silence above says nothing either.
	if capture.get_pushed_frames() > 0:
		_check(_peak(capture) > 0.01, "the world is heard after the hold")
	else:
		print("audio_gaps_smoke: no mixing driver, the hold's silence was checked on the players only")

	# A second hold pauses what plays at once, without waiting for a frame.
	_audio.set_movie_hold(true)
	_check(_audio._active_sfx["test:flat"][0].stream_paused and _audio._players["Music"].stream_paused, "what plays is paused as a hold starts")
	# A conversation with its own music that starts during the hold keeps the area music down after it.
	_emit([_started(20, "syn_talk")])
	await get_tree().process_frame
	_audio.set_movie_hold(false)
	_check(_audio._players["Dialogue"].playing and _audio._players["Music"].stream_paused, "the conversation's music plays alone after the hold")
	_emit([_ended(20, "Finished")])
	await get_tree().process_frame
	_check(_audio._players["Music"].playing and not _audio._players["Music"].stream_paused, "the area music returns at its end")
	AudioServer.remove_bus_effect(0, AudioServer.get_bus_effect_count(0) - 1)


# Waits until what played before has left the mixer: its thread fades a freed player out in its own
# time, later on a busy machine. Quiet is two captures in a row with frames in them, all silent.
func _wait_for_silence(capture: AudioEffectCapture) -> void:
	var quiet := 0
	var pushed := 0
	for i in 50:
		await get_tree().create_timer(0.1).timeout
		var heard := _peak(capture)
		if capture.get_pushed_frames() == pushed:
			# Nothing mixed meanwhile; after a second without any, there is no mixing driver.
			if pushed == 0 and i >= 10:
				return
			continue
		pushed = capture.get_pushed_frames()
		quiet = quiet + 1 if heard == 0.0 else 0
		if quiet == 2:
			return
	_check(false, "the mixer falls silent before the hold")


func _peak(capture: AudioEffectCapture) -> float:
	var peak := 0.0
	for frame in capture.get_buffer(capture.get_frames_available()):
		peak = maxf(peak, maxf(absf(frame.x), absf(frame.y)))
	return peak


func _check_night() -> void:
	var held_before: int = _audio.counts.night_cues_held
	_audio._background_resref = "voice_a"
	_audio._ambient_resref = "voice_b"
	var ambient_db := AudioServer.get_bus_volume_db(AudioServer.get_bus_index("Ambient"))
	_audio._handle_music({"BackgroundNight": 6})
	_audio._handle_ambient({"NightTrack": 8})
	_audio._handle_ambient({"NightVolume": 20})
	_check(_audio._background_resref == "voice_a" and _audio._ambient_resref == "voice_b", "a night change does not replace the day tracks by day")
	_check(_audio._background_night_resref == "tone" and _audio._ambient_night_resref == "tone" and _audio._ambient_night_volume == 20, "the night music, ambient track and volume are kept")
	_check(AudioServer.get_bus_volume_db(AudioServer.get_bus_index("Ambient")) == ambient_db, "the night volume does not set the ambient bus by day")
	_check(_audio.counts.night_cues_held == held_before + 3, "each held night change is counted (%d)" % (_audio.counts.night_cues_held - held_before))
	_audio._handle_ambient({"DayVolume": 127})
	_check(absf(AudioServer.get_bus_volume_db(AudioServer.get_bus_index("Ambient"))) < 0.01, "the day volume sets the bus")
	_check(not _audio._is_night(), "the world is day: the core has no day clock")


# --- B5 -----------------------------------------------------------------------------------------

func _callers() -> Array[Dictionary]:
	var callers: Array[Dictionary] = []
	for index in range(_world.entity_count()):
		if _world.entity_index_for_id(index, 0) == index:
			callers.append({"index": index, "generation": 0})
			if callers.size() == 2:
				break
	return callers


func _visual(effect: int, entity: Dictionary, permanent: bool, ticks: int, kept: Variant) -> Dictionary:
	var body := {"effect": effect, "entity": entity, "permanent": permanent, "ticks": ticks}
	if kept != null:
		body["kept"] = kept
	return {"Presentation": {"change": {"VisualEffectOnObject": body}}}


func _oneshots() -> int:
	var n := 0
	for token in _audio._active_sfx.keys():
		if str(token).begins_with("oneshot:"):
			n += 1
	return n


# A script moves a sound object (SoundObjectSetPosition): what it is playing stands where it stands.
func _check_moved_sound_object() -> void:
	for index in range(_world.entity_count()):
		if not JSON.parse_string(_world.sound_audio_json(index)) is Dictionary:
			continue
		var key := "entity:%d:0" % index
		var kept: Variant = _audio._active_sfx.get(key)
		var player := AudioStreamPlayer3D.new()
		player.position = Vector3(500.0, 0.0, 500.0)
		_audio.add_child(player)
		_audio._active_sfx[key] = [player]
		_emit([{"Presentation": {"change": {"Sound": {"entity": {"index": index, "generation": 0}, "cue": {"Position": {"position": {"x_mm": 0, "y_mm": 0, "z_mm": 0}}}}}}}])
		await get_tree().process_frame
		var there: Vector3 = _audio._entity_position(index)
		_check(Vector2(player.position.x - there.x, player.position.z - there.z).length() < 0.01, "a playing sound goes with its object (%s, not %s)" % [player.position, there])
		if kept == null:
			_audio._active_sfx.erase(key)
		else:
			_audio._active_sfx[key] = kept
		player.free()
		return
	_check(false, "the module has a sound object")


func _check_kept_effect_sounds() -> void:
	var callers := _callers()
	if callers.size() < 2:
		_fail("the synthetic module did not provide two valid callers")
		return
	_audio._stop("SFX")
	# A permanent kept effect: its duration sound loops until the core removes it, then the
	# cessation sound plays. (Row 2026: duration voice_a, cessation voice_b, no impact.)
	_emit([_visual(2026, callers[0], true, 0, 5)])
	await get_tree().process_frame
	_check(_audio._active_sfx.has("effect:kept:5"), "a permanent kept effect loops its duration sound")
	for _f in 3:
		await get_tree().process_frame
	_check(_audio._active_sfx.has("effect:kept:5"), "and goes on looping (the old code played it once)")
	var shots := _oneshots()
	_emit([{"EffectRemoved": {"effect": 6}}])
	await get_tree().process_frame
	_check(_audio._active_sfx.has("effect:kept:5"), "another effect's removal does not end it")
	_emit([{"EffectRemoved": {"effect": 5}}])
	await get_tree().process_frame
	_check(not _audio._active_sfx.has("effect:kept:5") and _oneshots() == shots + 1, "its removal ends the loop and plays the cessation sound")
	_check(_audio.counts.effect_loops_ended == 1, "the end is counted")

	# A timed kept effect ends at its EffectRemoved too, not at a timer.
	_emit([_visual(2026, callers[1], false, 600, 6)])
	await get_tree().process_frame
	_check(_audio._active_sfx.has("effect:kept:6") and _audio._effect_timers.is_empty(), "a timed kept effect has no timer of its own")
	_emit([{"EffectRemoved": {"effect": 6}}])
	await get_tree().process_frame
	_check(not _audio._active_sfx.has("effect:kept:6"), "its removal (an expiry or a Remove) ends the loop")

	# A holder that is gone drops its effects without an EffectRemoved: the loop stops, counted.
	_emit([_visual(2026, callers[0], true, 0, 7)])
	await get_tree().process_frame
	_audio._kept_effect_sounds[7].holder = {"index": callers[0].index, "generation": 2147483647}
	_audio._tick_kept_effect_sounds(0.016)
	_check(not _audio._active_sfx.has("effect:kept:7") and _audio.counts.effect_holder_gone == 1, "a vanished holder ends the loop, counted")

	# A backstop ends a timed one whose EffectRemoved never came, counted.
	_emit([_visual(2026, callers[0], false, 6, 8)])
	await get_tree().process_frame
	_audio._tick_kept_effect_sounds(0.5)
	_check(_audio._active_sfx.has("effect:kept:8"), "inside its time plus a second it still loops")
	_audio._tick_kept_effect_sounds(2.0)
	_check(not _audio._active_sfx.has("effect:kept:8") and _audio.counts.effect_loops_backstop == 1, "past it the backstop ends it, counted")

	# An effect the core does not keep keeps its timer (a door or a place): loop, then cessation.
	_emit([_visual(2026, callers[0], false, 600, null)])
	await get_tree().process_frame
	_check(_audio._effect_timers.size() == 1, "a timed effect that is not kept keeps its timer")
	_audio._effect_timers.clear()
	# A kept effect of a row with no sound is not tracked.
	_emit([_visual(1001, callers[0], true, 0, 9)])
	await get_tree().process_frame
	_check(not _audio._kept_effect_sounds.has(9), "a kept effect whose row has no duration or cessation sound is not tracked")
