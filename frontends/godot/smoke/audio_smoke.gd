# SPDX-License-Identifier: GPL-3.0-or-later
extends Node3D

const AudioFrontendScript = preload("res://scripts/audio_frontend.gd")

var _world: CotoroidWorld
var _audio: Node


func _ready() -> void:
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

	var sfx_bus := AudioServer.get_bus_index("SFX")
	if sfx_bus < 0:
		_fail("SFX bus is missing")
		return
	var capture := AudioEffectCapture.new()
	AudioServer.add_bus_effect(sfx_bus, capture)

	var callers: Array[Dictionary] = []
	for index in range(_world.entity_count()):
		if _world.entity_index_for_id(index, 0) == index:
			callers.append({"index": index, "generation": 0})
			if callers.size() == 2:
				break
	if callers.size() < 2:
		_fail("synthetic module did not provide two valid callers")
		return
	var listener := AudioListener3D.new()
	listener.position = _world.interpolated_position(int(callers[0].index))
	add_child(listener)
	listener.make_current()
	get_viewport().set_as_audio_listener_3d(true)
	var camera := Camera3D.new()
	camera.position = listener.position + Vector3(0.0, 0.25, 1.0)
	add_child(camera)
	camera.make_current()

	# Exercise the actual deferred step_events signal and resource preparation.
	_world.step_events.emit(JSON.stringify([
		_presentation("tone", callers[0]),
		_presentation("tone", callers[0]),
		_presentation("tone", callers[1]),
		_presentation("missing_audio", callers[0]),
		_presentation("missing_audio", callers[1]),
		_presentation("tone", {"index": callers[0].index, "generation": 2147483647})
	]))
	await get_tree().process_frame
	await get_tree().process_frame
	if _audio._active_sfx.size() != 3:
		_fail("expected three overlapping SFX, including repeated same-caller cues, and stale caller suppression; got %d active" % _audio._active_sfx.size())
		return
	if _audio._cache.size() != 1 or not _audio._missing_reported.has("missing_audio"):
		_fail("audio preparation cache or missing-resource warning deduplication failed")
		return
	var driver := AudioServer.get_driver_name()
	if driver.to_lower() != "dummy":
		for players in _audio._active_sfx.values():
			for player in players:
				if not player is AudioStreamPlayer3D or not player.playing:
					_fail("a named-sound 3D player was not active during mix capture")
					return
		var peak := 0.0
		var deadline_msec := Time.get_ticks_msec() + 1000
		while peak <= 0.0001 and Time.get_ticks_msec() < deadline_msec:
			await get_tree().create_timer(0.025).timeout
			var available := capture.get_frames_available()
			if available > 0:
				for sample in capture.get_buffer(available):
					peak = maxf(peak, maxf(absf(sample.x), absf(sample.y)))
		if peak <= 0.0001:
			_fail("audio driver %s produced no nonzero samples from named 3D SFX" % driver)
			return
		print("AUDIO_MIX_OK: driver=%s peak=%f" % [driver, peak])

	# Natural completion keeps the selected node's voice alive; replacement and
	# an explicit skip stop it through the ordered event stream.
	_world.step_events.emit(JSON.stringify([_dialogue_enter("voice_a")]))
	await get_tree().process_frame
	var voice: AudioStreamPlayer = _audio._players["Voice"]
	if not voice.playing:
		_fail("voice did not start")
		return
	_world.step_events.emit(JSON.stringify([{"DialogueEnded": {"reason": "Finished"}}]))
	await get_tree().process_frame
	if not voice.playing:
		_fail("natural dialogue finish stopped the voice tail")
		return
	_world.step_events.emit(JSON.stringify([_dialogue_enter("voice_b")]))
	await get_tree().process_frame
	if not voice.playing or voice.stream != _audio._cache.get("voice_b"):
		_fail("entering a replacement dialogue node did not replace the voice")
		return
	# A line without a voice of its own lets the narration run on under it (a cutscene's one clip
	# spans several lines: a training montage cutscene).
	_world.step_events.emit(JSON.stringify([{"DialogueNodeEntered": {"voice_resref": null}}]))
	await get_tree().process_frame
	if not voice.playing or voice.stream != _audio._cache.get("voice_b"):
		_fail("a line without a voice cut the voice that was playing")
		return
	_world.step_events.emit(JSON.stringify([{"DialogueNodeSkipped": {}}]))
	await get_tree().process_frame
	if voice.playing:
		_fail("explicit DialogueNodeSkipped did not stop the voice")
		return
	# A new conversation does not speak over the last one's tail; a bark does not cut it.
	_world.step_events.emit(JSON.stringify([_dialogue_enter("voice_a")]))
	await get_tree().process_frame
	_world.step_events.emit(JSON.stringify([{"DialogueStarted": {"kind": "Bark"}}]))
	await get_tree().process_frame
	if not voice.playing:
		_fail("a bark starting stopped the conversation voice")
		return
	_world.step_events.emit(JSON.stringify([{"DialogueStarted": {"kind": "Cinematic"}}]))
	await get_tree().process_frame
	if voice.playing:
		_fail("a new conversation started over the last one's voice")
		return
	for reason in ["PlayerAbort", "OwnerGone", "ContentChanged"]:
		_world.step_events.emit(JSON.stringify([_dialogue_enter("voice_a")]))
		await get_tree().process_frame
		if not voice.playing:
			_fail("voice did not start before %s" % reason)
			return
		_world.step_events.emit(JSON.stringify([{"DialogueEnded": {"reason": reason}}]))
		await get_tree().process_frame
		if voice.playing:
			_fail("DialogueEnded(%s) did not stop the voice" % reason)
			return

	# Music and ambient transitions use the same ordered presentation adapter as
	# normal events. The temporary tables map these rows to the synthetic tone.
	_audio._background_resref = "tone"
	_audio._battle_resref = "tone"
	_audio._ambient_resref = "tone"
	_audio._handle_music({"BackgroundDelay": 23})
	if _audio._background_delay_ms != 23:
		_fail("background delay cue was not retained")
		return
	_audio._handle_music({"BackgroundStop": null})
	if (_audio._players["Music"] as AudioStreamPlayer).playing:
		_fail("BackgroundStop left music playing")
		return
	_audio._handle_music({"BackgroundPlay": null})
	_audio._handle_music({"BackgroundDay": 4})
	if _audio._background_resref != "tone" or not (_audio._players["Music"] as AudioStreamPlayer).playing:
		_fail("BackgroundDay did not resolve and play its synthetic track")
		return
	_audio._handle_music({"BackgroundNight": 5})
	if _audio._background_resref != "tone":
		_fail("BackgroundNight changed the day track without an authoritative day/night state")
		return
	_audio._handle_music({"BattlePlay": null})
	if not (_audio._players["Battle"] as AudioStreamPlayer).playing or (_audio._players["Music"] as AudioStreamPlayer).playing:
		_fail("BattlePlay did not replace background music")
		return
	_audio._handle_music({"BattleStop": null})
	if (_audio._players["Battle"] as AudioStreamPlayer).playing or not (_audio._players["Music"] as AudioStreamPlayer).playing:
		_fail("BattleStop did not resume background music")
		return
	_audio._handle_ambient({"DayTrack": 7})
	if _audio._ambient_resref != "tone" or not (_audio._players["Ambient"] as AudioStreamPlayer).playing:
		_fail("ambient day track did not resolve and play")
		return
	_audio._handle_ambient({"NightTrack": 8})
	if _audio._ambient_resref != "tone" or not (_audio._players["Ambient"] as AudioStreamPlayer).playing:
		_fail("ambient night track did not resolve and play")
		return

	# Finishing an older fade must only stop the player it captured, even after a
	# newer player has been added under the same sound-object token.
	var fade_token := "fade:identity"
	_audio._play("SFX", "tone", Vector3.ZERO, fade_token)
	var fading_player: AudioStreamPlayer3D = _audio._active_sfx[fade_token][0]
	_audio._fade_sfx(fade_token, 2)
	_audio._play("SFX", "tone", Vector3.ZERO, fade_token)
	var newer_player: AudioStreamPlayer3D = _audio._active_sfx[fade_token][1]
	_audio._process(1.0)
	if _audio._active_sfx.get(fade_token, []).size() != 1 or _audio._active_sfx[fade_token][0] != newer_player or newer_player == fading_player:
		_fail("an older fade stopped or replaced the newer sound-object player")
		return

	# Combat cues: positional SFX under a `combat:N` token, a
	# missing resource reported once, silence while SFX is muted.
	var combat_before: int = _audio._active_sfx.size()
	if not _audio.play_combat_cue("tone", Vector3(1.0, 0.0, 2.0)):
		_fail("play_combat_cue refused a resource the cache has")
		return
	var combat_tokens: Array = _audio._active_sfx.keys().filter(func(t: Variant) -> bool: return str(t).begins_with("combat:"))
	if combat_tokens.size() != 1 or _audio._active_sfx.size() != combat_before + 1:
		_fail("a combat cue was not registered under a combat token")
		return
	var combat_player: Variant = _audio._active_sfx[combat_tokens[0]][0]
	if not combat_player is AudioStreamPlayer3D or (combat_player as AudioStreamPlayer3D).bus != "SFX" \
			or not (combat_player as AudioStreamPlayer3D).position.is_equal_approx(Vector3(1.0, 0.0, 2.0)):
		_fail("a combat cue is not a positional player on the SFX bus")
		return
	var missing_before: int = _audio._missing_audio_count
	if _audio.play_combat_cue("missing_combat_cue", Vector3.ZERO) or _audio.play_combat_cue("missing_combat_cue", Vector3.ZERO):
		_fail("play_combat_cue started a missing resource")
		return
	if _audio._missing_audio_count != missing_before + 1:
		_fail("a missing combat resource was not reported exactly once")
		return
	if _audio.play_combat_cue("", Vector3.ZERO):
		_fail("an empty combat resref played")
		return
	# Creature voices: events the core sends play lines of the creature's sound set.
	var voice_ok := await _check_creature_voice()
	if not voice_ok:
		return
	if not await _check_ui_sound():
		return

	_audio.set_muted("SFX", true)
	var muted_count: int = _audio._active_sfx.size()
	if _audio.play_combat_cue("tone", Vector3.ZERO) or _audio._active_sfx.size() != muted_count:
		_fail("a combat cue played while SFX was muted")
		return
	_audio.set_muted("SFX", false)

	# Door and placeable sounds (data: genericdoors/placeables `soundapptype`
	# -> placeableobjsnds): an open or close event, a locked refusal and a
	# placeable's use each play the row's WAV positionally on the SFX bus;
	# a column with no sound and a stale entity play nothing.
	var door := -1
	var box := -1
	var box_silent := -1
	for index in range(_world.entity_count()):
		var kind := str(_world.entity_kind(index))
		if kind == "door" and door < 0:
			door = index
		elif kind == "placeable":
			if box < 0:
				box = index
			elif box_silent < 0:
				box_silent = index
	if door < 0 or box < 0 or box_silent < 0:
		_fail("synthetic module has no door and two placeables (%d %d %d)" % [door, box, box_silent])
		return
	var door_sounds: Dictionary = _world.object_sounds(door)
	if door_sounds.get("opened") != "voice_a" or door_sounds.get("closed") != "voice_b" \
			or door_sounds.get("locked") != "tone" or door_sounds.get("used") != "":
		_fail("door sounds from the tables are wrong: %s" % str(door_sounds))
		return
	if not _world.object_sounds(box_silent).values().all(func(v: Variant) -> bool: return str(v) == ""):
		_fail("a placeable with no sound row is not silent")
		return
	var door_id := {"index": door, "generation": 0}
	var box_id := {"index": box, "generation": 0}
	var before_door: int = _audio._active_sfx.size()
	_world.step_events.emit(JSON.stringify([{"OpenStateChanged": {"tick": 1, "entity": door_id, "open": true, "by": null}}]))
	await get_tree().process_frame
	var door_player := _newest_oneshot()
	if _audio._active_sfx.size() != before_door + 1 or door_player == null \
			or door_player.stream != _audio._cache.get("voice_a") or door_player.bus != "SFX" \
			or not door_player.position.is_equal_approx(_world.interpolated_position(door)):
		_fail("a door opening did not play its opened sound at the door")
		return
	_world.step_events.emit(JSON.stringify([{"OpenStateChanged": {"tick": 2, "entity": door_id, "open": false, "by": null}}]))
	await get_tree().process_frame
	if _newest_oneshot().stream != _audio._cache.get("voice_b"):
		_fail("a door closing did not play its closed sound")
		return
	var before_lock: int = _audio._active_sfx.size()
	_world.step_events.emit(JSON.stringify([{"InteractionCompleted": {"tick": 3, "target": door_id, "effect": "Locked"}}]))
	await get_tree().process_frame
	if _audio._active_sfx.size() != before_lock + 1 or _newest_oneshot().stream != _audio._cache.get("tone"):
		_fail("a locked refusal did not play the locked sound")
		return
	var before_use: int = _audio._active_sfx.size()
	_world.step_events.emit(JSON.stringify([{"InteractionCompleted": {"tick": 4, "target": door_id, "effect": "Used"}}]))
	_world.step_events.emit(JSON.stringify([{"InteractionCompleted": {"tick": 4, "target": door_id, "effect": "DoorOpened"}}]))
	_world.step_events.emit(JSON.stringify([{"OpenStateChanged": {"tick": 4, "entity": {"index": door, "generation": 2147483647}, "open": true, "by": null}}]))
	await get_tree().process_frame
	if _audio._active_sfx.size() != before_use:
		_fail("a sound-less column, another effect or a stale entity played a door sound")
		return
	_world.step_events.emit(JSON.stringify([{"InteractionCompleted": {"tick": 5, "target": box_id, "effect": "Used"}}]))
	await get_tree().process_frame
	if _newest_oneshot().stream != _audio._cache.get("voice_b"):
		_fail("using a placeable did not play its used sound")
		return

	# Visual-effect sounds (`visualeffects.2da` soundimpact / soundduration /
	# soundcessastion): an effect's impact sound plays where it happens; a timed
	# effect loops its duration sound and plays the cessation sound at its end;
	# an effect with no sound, or an unknown one, stays silent.
	var vfx_before: int = _audio._active_sfx.size()
	var vfx_at := {"x_mm": 2500, "y_mm": 4000, "z_mm": 0}
	_world.step_events.emit(JSON.stringify([_visual_effect("VisualEffectAtLocation", {"effect": 3003, "position": vfx_at, "permanent": false, "ticks": 0})]))
	await get_tree().process_frame
	var boom := _newest_oneshot()
	if _audio._active_sfx.size() != vfx_before + 1 or boom == null or boom.stream != _audio._cache.get("tone") \
			or not boom.position.is_equal_approx(_world.core_point_m(2500, 4000, 0)):
		_fail("an effect at a location did not play its impact sound there")
		return
	_world.step_events.emit(JSON.stringify([_visual_effect("VisualEffectAtLocation", {"effect": 1001, "position": vfx_at, "permanent": false, "ticks": 0})]))
	_world.step_events.emit(JSON.stringify([_visual_effect("VisualEffectAtLocation", {"effect": 9999, "position": vfx_at, "permanent": false, "ticks": 0})]))
	_world.step_events.emit(JSON.stringify([_visual_effect("VisualEffectOnObject", {"effect": 3003, "entity": {"index": box, "generation": 2147483647}, "permanent": false, "ticks": 0})]))
	await get_tree().process_frame
	if _audio._active_sfx.size() != vfx_before + 1:
		_fail("a silent row, an unknown row or a stale entity played an effect sound")
		return
	_world.step_events.emit(JSON.stringify([_visual_effect("VisualEffectOnObject", {"effect": 2026, "entity": box_id, "permanent": false, "ticks": 120})]))
	await get_tree().process_frame
	var loops: Array = _audio._active_sfx.keys().filter(func(t: Variant) -> bool: return str(t).begins_with("effect:"))
	if loops.size() != 1 or _audio._active_sfx[loops[0]][0].stream.get("loop_mode") != AudioStreamWAV.LOOP_FORWARD:
		_fail("a timed effect did not loop its duration sound")
		return
	_audio._process(1.0)
	if not _audio._active_sfx.has(loops[0]):
		_fail("a timed effect's duration sound ended before its time")
		return
	_audio._process(1.5)
	if _audio._active_sfx.has(loops[0]) or _newest_oneshot() == null or _newest_oneshot().stream != _audio._cache.get("voice_b"):
		_fail("a timed effect did not stop its loop and play its cessation sound at its end")
		return
	var perm_before: int = _audio._active_sfx.size()
	_world.step_events.emit(JSON.stringify([_visual_effect("VisualEffectAtLocation", {"effect": 2026, "position": vfx_at, "permanent": true, "ticks": 0})]))
	await get_tree().process_frame
	if _audio._active_sfx.size() != perm_before + 1 or _audio._effect_timers.size() != 0:
		_fail("a permanent effect looped a sound nothing can stop")
		return

	_audio.set_muted("SFX", true)
	if not _audio.is_muted("SFX") or not AudioServer.is_bus_mute(sfx_bus):
		_fail("SFX mute state did not reach AudioServer")
		return
	_audio.set_muted("SFX", false)
	if _audio.is_muted("SFX") or AudioServer.is_bus_mute(sfx_bus):
		_fail("SFX unmute state did not reach AudioServer")
		return

	# A Dummy driver can verify signal/player state but cannot provide a real mix.
	if driver.to_lower() == "dummy":
		print("AUDIO_MIX_SKIPPED: Dummy audio driver")
	print("AUDIO_SMOKE_OK: door and placeable sounds, effect sounds, same-caller overlap, voice aborts, music/ambient transitions, fade identity, stale caller, missing dedup, mute")
	get_tree().quit(0)


func _newest_oneshot() -> AudioStreamPlayer3D:
	var list: Array = _audio._active_sfx.get("oneshot:%d" % _audio._one_shot_serial, [])
	return list[0] as AudioStreamPlayer3D if not list.is_empty() else null


func _presentation(resref: String, caller: Dictionary) -> Dictionary:
	return {"Presentation": {
		"tick": 0,
		"change": {"NamedSound": {"name": resref, "caller": caller}}
	}}


func _visual_effect(kind: String, payload: Dictionary) -> Dictionary:
	return {"Presentation": {"tick": 0, "change": {kind: payload}}}


func _dialogue_enter(resref: String) -> Dictionary:
	return {"DialogueNodeEntered": {"voice_resref": resref}}


func _fail(message: String) -> void:
	printerr("AUDIO_SMOKE_FAILED: %s" % message)
	get_tree().quit(3)


func _id(index: int) -> Dictionary:
	return {"index": index, "generation": 0}


func _voice_counter(name: String) -> int:
	return int(_audio._creature_voice.counters().get(name, 0))


## The voice policy against a hand-built sound set. Fails without the voice code: no
## `voice:` player starts and the counters stay empty.
func _check_creature_voice() -> bool:
	var voice = _audio._creature_voice
	if voice == null:
		_fail("the audio frontend has no creature voice")
		return false
	var speaker := -1
	var player := -1
	for index in range(_world.entity_count()):
		if _world.entity_kind(index) == "player":
			player = index
		elif _world.entity_kind(index) == "creature" and not (_world.creature_voice(index).lines as Dictionary).is_empty():
			speaker = index
	if speaker < 0:
		_fail("no creature has a voice: the SoundSetFile chain did not resolve")
		return false
	var lines: Dictionary = _world.creature_voice(speaker).lines
	if lines.size() != 8 or str(lines.get("pain_grunt_1", "")) != "voice_b" or not lines.has("unlock_success"):
		_fail("the sound set resolved to the wrong lines: %s" % str(lines))
		return false
	# The created player has no template; the default player is female and takes her set.
	var player_lines: Dictionary = _world.creature_voice(player).lines if player >= 0 else {}
	if player_lines.size() != 1 or str(player_lines.get("pain_grunt_1", "")) != "voice_b":
		_fail("the created player did not take the sound set of their gender: %s" % str(player_lines))
		return false
	var groups: Dictionary = _world.voice_priority_groups()
	if int(groups.get("player_chat", {}).get("max_playing", 0)) != 1 or int(groups.get("non_player_chat", {}).get("max_playing", 0)) != 2:
		_fail("the priority groups were not read: %s" % str(groups))
		return false
	var now := [100000]
	voice.clock_ms = func() -> int: return now[0]
	voice.reset()
	var who := _id(speaker)
	var attack := func(critical: bool) -> Dictionary:
		return {"AttackResolved": {"attacker": who, "target": _id(player), "round": 1, "critical": critical}}
	# The first attack of an action is a battle cry, on the Voice bus.
	_world.step_events.emit(JSON.stringify([attack.call(false)]))
	await get_tree().process_frame
	if _voice_counter("played_battle_cry") != 1 or not _audio._active_sfx.has("voice:1"):
		_fail("the first attack did not play a battle cry: %s" % voice.summary())
		return false
	var cry: Node = _audio._active_sfx["voice:1"][0]
	if cry.bus != &"Voice" or not cry is AudioStreamPlayer3D:
		_fail("a creature voice is not positional on the Voice bus")
		return false
	# Two seconds on, the next attack grunts; a third line while two play is dropped and counted.
	now[0] += 2000
	_world.step_events.emit(JSON.stringify([attack.call(false)]))
	_world.step_events.emit(JSON.stringify([{"Damaged": {"target": who, "applied": 4}}]))
	await get_tree().process_frame
	if _voice_counter("played_attack") != 1 or _voice_counter("dropped_cap_pain") != 1 or _voice_counter("played_pain") != 0:
		_fail("the group cap did not hold back pain: %s" % voice.summary())
		return false
	# The same cue again within its gap is dropped and counted.
	now[0] += 100
	_world.step_events.emit(JSON.stringify([attack.call(false)]))
	await get_tree().process_frame
	if _voice_counter("dropped_gap_attack") != 1 or _voice_counter("played") != 2:
		_fail("a repeated grunt inside its gap was not dropped: %s" % voice.summary())
		return false
	# Death, a click answer and a lock result are never dropped for a full group; a creature
	# that dies in the tick does not also cry out.
	_world.step_events.emit(JSON.stringify([
		{"Damaged": {"target": who, "applied": 9}},
		{"Died": {"entity": who}},
		{"LeaderChanged": {"to": who, "cause": "Command"}},
		{"UnlockAttempted": {"actor": who, "method": "Security", "success": true}},
		{"LeaderChanged": {"to": who, "cause": "Script"}},
	]))
	await get_tree().process_frame
	if _voice_counter("played_dead") != 1 or _voice_counter("played_select") != 1 or _voice_counter("played_unlock") != 1:
		_fail("death, select or unlock did not play: %s" % voice.summary())
		return false
	if _voice_counter("played_pain") != 0 or _voice_counter("dropped_cap_pain") != 1:
		_fail("a dying creature cried out in pain too: %s" % voice.summary())
		return false
	# A creature with no sound set is counted, not silently skipped: the player stands in for
	# one the core made without a template, whose answer is planted in the voice cache.
	if player >= 0:
		voice._voices[voice._key(_id(player))] = {"is_creature": true, "lines": {}, "has_template": false}
		_world.step_events.emit(JSON.stringify([{"Died": {"entity": _id(player)}}]))
		await get_tree().process_frame
		if _voice_counter("dropped_no_voice") != 1 or _voice_counter("creatures_without_template") != 1:
			_fail("a creature without a sound set was not counted: %s" % voice.summary())
			return false
	# Low health: the blow that takes a creature from a quarter of its maximum
	# (10 of 40) or more to below it says the low-health line instead of the pain grunt;
	# the event carries only what is left, the maximum is asked of the core. Fails without
	# the code: the first crossing plays a pain grunt and `played_low_health` stays 0.
	if _world.creature_max_hp(speaker) != 40:
		_fail("the maximum hit points of the speaker were not read: %d" % _world.creature_max_hp(speaker))
		return false
	# The earlier lines end and free the group. Stopped here rather than waited out: a 2 s clip under
	# a loaded parallel run can outlast any fixed real-time wait, and the cap then drops the next line.
	_end_creature_lines()
	now[0] += 20000
	var hurt := func(left: int, lost: int) -> void:
		_world.step_events.emit(JSON.stringify([{"Damaged": {"target": who, "applied": lost, "hit_points": left}}]))
	hurt.call(12, 5)  # 17 to 12: still above a quarter, a pain grunt
	await get_tree().process_frame
	if _voice_counter("played_pain") != 1 or _voice_counter("played_low_health") != 0:
		_fail("a blow above a quarter was not a plain pain grunt: %s" % voice.summary())
		return false
	now[0] += 3000
	hurt.call(8, 4)  # 12 to 8: crosses
	await get_tree().process_frame
	if _voice_counter("played_low_health") != 1 or _voice_counter("played_pain") != 1:
		_fail("crossing a quarter did not play the low-health line instead of pain: %s" % voice.summary())
		return false
	now[0] += 3000
	hurt.call(9, 5)  # a heal in between (14 to 9) crosses again, inside the 10 s gap
	await get_tree().process_frame
	if _voice_counter("dropped_gap_low_health") != 1 or _voice_counter("played_low_health") != 1 or _voice_counter("played_pain") != 1:
		_fail("a second crossing inside the gap was not dropped and counted: %s" % voice.summary())
		return false
	hurt.call(5, 4)  # already below: not a crossing, so the ordinary pain rule
	await get_tree().process_frame
	if _voice_counter("low_health_no_max") != 0 or _voice_counter("played_low_health") != 1:
		_fail("a blow below a quarter counted as a crossing: %s" % voice.summary())
		return false
	_end_creature_lines()
	now[0] += 11000
	hurt.call(7, 6)  # 13 to 7: a crossing after the gap
	await get_tree().process_frame
	if _voice_counter("played_low_health") != 2:
		_fail("a crossing after the gap did not play: %s" % voice.summary())
		return false
	print("CREATURE_VOICE: %s" % voice.summary())
	voice.clock_ms = Callable()
	return true


## The screens' sounds: a kit button clicks and hovers, focus alone is silent, a navigation
## key makes the focus change sound, a screen opening and closing sounds, a row of the table with
## no sound is counted. Fails without the kit hook: nothing plays.
func _check_ui_sound() -> bool:
	var UI = preload("res://scripts/ui_kit.gd")
	var node: Node = preload("res://scripts/ui_sound.gd").new()
	add_child(node)
	node.setup(_world)
	var now := [500000]
	node.clock_ms = func() -> int: return now[0]
	var pressed := [0]
	var holder := Control.new()
	add_child(holder)
	var button: Button = UI.button("Go", func() -> void: pressed[0] += 1)
	holder.add_child(button)
	button.pressed.emit()
	if pressed[0] != 1 or node.counters().played != 1:
		_fail("a kit button did not click: %s" % str(node.counters()))
		return false
	var click_stream = node._players[0].stream
	now[0] += 100
	button.mouse_entered.emit()
	if node.counters().played != 2 or node._players[1].stream == click_stream:
		_fail("the pointer entering a kit button did not play the hover sound: %s" % str(node.counters()))
		return false
	# Focus alone (a panel grabbing it, a row selected) is silent; with a navigation key it is not.
	now[0] += 100
	button.focus_entered.emit()
	if node.counters().played != 2 or node.counters().hover_skipped_focus != 1:
		_fail("a focus change alone played a hover sound: %s" % str(node.counters()))
		return false
	var key := InputEventAction.new()
	key.action = "ui_down"
	key.pressed = true
	node._input(key)
	button.focus_entered.emit()
	if node.counters().played != 3:
		_fail("focus moved by a key was silent: %s" % str(node.counters()))
		return false
	# A burst of hovers is rate limited, and counted.
	button.mouse_entered.emit()
	if node.counters().hover_skipped_rate != 1:
		_fail("hover sounds were not rate limited: %s" % str(node.counters()))
		return false
	var check := CheckBox.new()
	holder.add_child(check)
	var before: int = node.counters().played
	check.pressed.emit()
	if node.counters().played != before + 1:
		_fail("a check box did not sound")
		return false
	# A screen showing and hiding.
	var made: Dictionary = UI.workspace("Test", Callable())
	var root: Control = made.root
	root.visible = false
	add_child(root)
	before = node.counters().played
	root.visible = true
	if node.counters().played != before + 1:
		_fail("a screen opening was silent: %s" % str(node.counters()))
		return false
	var missing_before: int = node.counters().no_stream
	root.visible = false
	if node.counters().no_stream != missing_before + 1:
		_fail("a screen closing (a row with no sound) was not counted: %s" % str(node.counters()))
		return false
	print("UI_SOUND: %s" % str(node.counters()))
	node.queue_free()
	holder.queue_free()
	root.queue_free()
	return true


## Ends every live creature voice line, as the clip's `finished` signal does when it runs out.
func _end_creature_lines() -> void:
	for token in _audio._active_sfx.keys():
		if str(token).begins_with("voice:"):
			_audio.stop_voice_cue(str(token))
