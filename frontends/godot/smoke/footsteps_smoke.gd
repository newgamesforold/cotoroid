# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke test of the footsteps node (scripts/footsteps.gd):
# a stub world, a stub module with real AnimationPlayers driven by hand, a stub
# sink and synthetic model files written to user://; no game content.
# Checks: the interval rule (forward, wrap, equal endpoints, backward, stored
# order, a wrap with an event at the loop point); the event reader (.gltf and
# .glb, other event names ignored, unreadable files empty); delivery while a
# loop plays (the exact count over 2.5 s, at twice the speed, off screen);
# nothing on a first look, a seek, a clip change, equal endpoints, a held clock,
# a staged or dead creature, a module change; variants chosen from the cell,
# never the same twice running; pitch and volume within bounds; silence when
# the creature or surface has no sound; steps too far to hear. Audit B7: the
# `snd_hitground` reader and body landings (the surface's step, lower; silence, far, held), and the
# rolling loop of a droid (starts when it moves, follows it, stops after a grace, not when held,
# far, dead or without a rolling cell). Prints FOOTSTEPS_SMOKE_OK.
extends Node

const FOOTSTEPS := preload("res://scripts/footsteps.gd")
const DT := 1.0 / 60.0

var _failures := 0


class StubWorld extends RefCounted:
	var held := false
	var serial := 1
	var count := 2
	var dead := {}
	var staged := {}
	var models := {0: "walker", 1: "walker"}
	var paths := {}
	var surface := {0: 1, 1: 1}
	var appearance := {0: 5, 1: 5}
	var sounds := {"sounds": PackedStringArray(["fs_a", "fs_b", "fs_c"]), "pitch_offset": 0.0}
	var positions := {0: Vector3(2, 0, 0), 1: Vector3(500, 0, 0)}
	var lookups := 0

	func module_serial() -> int:
		return serial

	func clock_held() -> bool:
		return held

	func entity_count() -> int:
		return count

	func entity_alive(i: int) -> bool:
		return not dead.has(i)

	func entity_is_staged(i: int) -> bool:
		return staged.has(i)

	func entity_model(i: int) -> String:
		return models.get(i, "")

	func model_path(model: String) -> String:
		return paths.get(model, "")

	func entity_footstep_surface(i: int) -> int:
		return surface.get(i, -1)

	func entity_footstep_appearance(i: int) -> int:
		return appearance.get(i, -1)

	func footstep_sounds(_appearance: int, _surface: int) -> Dictionary:
		lookups += 1
		return sounds

	func interpolated_position(i: int) -> Vector3:
		return positions.get(i, Vector3.ZERO)


class StubModule extends RefCounted:
	var players := {}
	var nodes := {}

	func get_entity_body_player(i: int) -> AnimationPlayer:
		return players.get(i)

	func get_entity_node(i: int) -> Node3D:
		return nodes.get(i)


class StubSink extends RefCounted:
	var plays: Array = []
	var accept := true
	var loops := {}
	var moves := 0

	func play_loop_cue(resref: String, position: Vector3, token: String, pitch_milli: int, volume: int, min_mm: int, max_mm: int) -> bool:
		if accept:
			loops[token] = {"resref": resref, "position": position, "pitch": pitch_milli, "volume": volume, "min_mm": min_mm, "max_mm": max_mm}
		return accept

	func move_loop_cue(token: String, position: Vector3) -> void:
		if loops.has(token):
			loops[token]["position"] = position
			moves += 1

	func stop_loop_cue(token: String) -> void:
		loops.erase(token)

	func play_footstep(resref: String, position: Vector3, pitch_milli: int, volume: int, max_mm: int) -> bool:
		plays.append({"resref": resref, "position": position, "pitch": pitch_milli, "volume": volume, "max_mm": max_mm})
		return accept


func _ready() -> void:
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("footsteps_smoke FAIL: %s" % what)


func _run() -> void:
	_check_interval_rule()
	_check_reader()
	await _check_delivery()
	await _check_body_landings()
	await _check_rolling()
	if _failures == 0:
		print("FOOTSTEPS_SMOKE_OK")
	get_tree().quit(0 if _failures == 0 else 1)


func _ints(values: PackedInt32Array) -> Array:
	var out := []
	for v in values:
		out.append(v)
	return out


func _check_interval_rule() -> void:
	var t := PackedFloat32Array([0.25, 0.5, 0.75, 1.0])
	# Forward: previous < t <= new.
	_check(_ints(FOOTSTEPS.due_events(t, 0.2, 0.6, 1.0, false)) == [0, 1], "forward selects (0.2, 0.6]")
	_check(_ints(FOOTSTEPS.due_events(t, 0.25, 0.5, 1.0, false)) == [1], "previous is excluded, new included")
	_check(_ints(FOOTSTEPS.due_events(t, 0.0, 1.0, 1.0, false)) == [0, 1, 2, 3], "the whole clip")
	# Equal endpoints select nothing, on an event or off it.
	_check(FOOTSTEPS.due_events(t, 0.5, 0.5, 1.0, false).is_empty(), "equal endpoints on an event select nothing")
	_check(FOOTSTEPS.due_events(t, 0.6, 0.6, 1.0, false).is_empty(), "equal endpoints select nothing")
	# Backward without a wrap is not playback.
	_check(FOOTSTEPS.due_events(t, 0.6, 0.2, 1.0, false).is_empty(), "a backward step selects nothing")
	# A wrap: (previous, length] then (0, new], stored order within each.
	_check(_ints(FOOTSTEPS.due_events(t, 0.9, 0.3, 1.0, true)) == [3, 0], "a wrap splits at the loop point")
	_check(_ints(FOOTSTEPS.due_events(t, 0.6, 0.1, 1.0, true)) == [2, 3], "a wrap with nothing early")
	_check(_ints(FOOTSTEPS.due_events(t, 0.99, 0.01, 1.0, true)) == [3], "a short wrap delivers the loop-point event once")
	# Stored order, also for equal times.
	var same := PackedFloat32Array([0.3, 0.3, 0.4])
	_check(_ints(FOOTSTEPS.due_events(same, 0.2, 0.5, 1.0, false)) == [0, 1, 2], "stored order")
	_check(FOOTSTEPS.due_events(PackedFloat32Array(), 0.0, 1.0, 1.0, false).is_empty(), "no events")


func _write(path: String, bytes: PackedByteArray) -> void:
	var file := FileAccess.open(path, FileAccess.WRITE)
	file.store_buffer(bytes)
	file.close()


func _model_json(clips: Dictionary) -> String:
	var animations := []
	for name in clips:
		animations.append({"name": name, "extras": {"kotor": {"length": 1.0, "events": clips[name]}}})
	return JSON.stringify({"asset": {"version": "2.0"}, "animations": animations})


func _glb(json_text: String) -> PackedByteArray:
	var json := json_text.to_utf8_buffer()
	while json.size() % 4 != 0:
		json.append(0x20)
	var out := StreamPeerBuffer.new()
	out.put_u32(0x46546C67)
	out.put_u32(2)
	out.put_u32(12 + 8 + json.size())
	out.put_u32(json.size())
	out.put_u32(0x4E4F534A)
	out.put_data(json)
	return out.data_array


func _check_reader() -> void:
	var clips := {
		"walk": [[0.25, "snd_footstep"], [0.5, "snd_hitground"], [0.75, "SND_Footstep"], [1.0, "snd_footstep"]],
		"run": [[0.5, "snd_footstep"]],
		"stand": [[0.1, "snd_hitground"]],
		"idle": [],
	}
	var json := _model_json(clips)
	_write("user://fs_model.gltf", json.to_utf8_buffer())
	_write("user://fs_model.glb", _glb(json))
	for path in ["user://fs_model.gltf", "user://fs_model.glb"]:
		var table: Dictionary = FOOTSTEPS.read_footstep_events(path)
		_check(table.has("walk") and table.has("run"), "%s: clips with footstep events are read" % path)
		_check(not table.has("stand") and not table.has("idle"), "%s: clips without footstep events are left out" % path)
		_check(table.get("walk") == PackedFloat32Array([0.25, 0.75, 1.0]), "%s: only footstep events, case-insensitive, stored order" % path)
		_check(table.get("run") == PackedFloat32Array([0.5]), "%s: a one-event clip" % path)
	for path in ["user://fs_model.gltf", "user://fs_model.glb"]:
		var events: Dictionary = FOOTSTEPS.read_clip_events(path)
		_check(events.get("snd_hitground", {}).get("walk") == PackedFloat32Array([0.5]) and events.get("snd_hitground", {}).get("stand") == PackedFloat32Array([0.1]), "%s: the landing events are read per clip" % path)
		_check(not events.get("snd_hitground", {}).has("run") and events.get("snd_footstep", {}).get("walk") == PackedFloat32Array([0.25, 0.75, 1.0]), "%s: and kept apart from the footsteps" % path)
	_check(FOOTSTEPS.read_clip_events("user://fs_missing.glb") == {"snd_footstep": {}, "snd_hitground": {}}, "a missing file reads two empty tables")
	_check(FOOTSTEPS.read_footstep_events("user://fs_missing.glb").is_empty(), "a missing file reads empty")
	_write("user://fs_bad.glb", PackedByteArray([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21]))
	_check(FOOTSTEPS.read_footstep_events("user://fs_bad.glb").is_empty(), "a malformed .glb reads empty")
	_write("user://fs_bad.gltf", "not json".to_utf8_buffer())
	_check(FOOTSTEPS.read_footstep_events("user://fs_bad.gltf").is_empty(), "a malformed .gltf reads empty")
	_write("user://fs_old.gltf", JSON.stringify({"animations": [{"name": "walk"}]}).to_utf8_buffer())
	_check(FOOTSTEPS.read_footstep_events("user://fs_old.gltf").is_empty(), "a model without events (an older cache) reads empty")


func _player(root: Node, lengths: Dictionary) -> AnimationPlayer:
	var player := AnimationPlayer.new()
	player.callback_mode_process = AnimationMixer.ANIMATION_CALLBACK_MODE_PROCESS_MANUAL
	root.add_child(player)
	var library := AnimationLibrary.new()
	for name in lengths:
		var animation := Animation.new()
		animation.length = float(lengths[name])
		animation.loop_mode = Animation.LOOP_LINEAR
		library.add_animation(name, animation)
	player.add_animation_library("", library)
	return player


func _step(player_set: Array, footsteps: Node, frames: int) -> void:
	for _f in frames:
		for p in player_set:
			p.advance(DT)
		footsteps.process(DT)


func _check_delivery() -> void:
	var world := StubWorld.new()
	var module := StubModule.new()
	var sink := StubSink.new()
	var scene := Node3D.new()
	add_child(scene)
	var camera := Camera3D.new()
	scene.add_child(camera)
	camera.make_current()
	var players := []
	for i in 2:
		var node := Node3D.new()
		node.position = world.positions[i]
		scene.add_child(node)
		module.nodes[i] = node
		var player := _player(scene, {"walk": 1.0, "run": 0.8, "stand": 1.0})
		module.players[i] = player
		players.append(player)
	# The walker's clips have footstep events only (a landing in the walk clip would add a sound).
	_write("user://fs_walker.glb", _glb(_model_json({"walk": [[0.25, "snd_footstep"], [0.75, "SND_Footstep"], [1.0, "snd_footstep"]], "run": [[0.5, "snd_footstep"]], "stand": [], "idle": []})))
	world.paths["walker"] = "user://fs_walker.glb"
	var footsteps: Node = FOOTSTEPS.new()
	add_child(footsteps)
	footsteps.setup(world, module, sink)
	footsteps.seed_rng(1234)
	var heard := []
	footsteps.footstep.connect(func(i: int, clip: String, t: float, resref: String) -> void: heard.append([i, clip, t, resref]))
	_check(not footsteps.is_processing(), "the node leaves the frame order to its caller")

	# The model's events are read on a worker thread; the test waits for it.
	footsteps.prefetch("walker")
	footsteps.wait_for_tables()
	# A first look only re-bases, even though the clip is mid-way.
	players[0].play("walk")
	players[0].advance(0.4)
	footsteps.process(DT)
	_check(footsteps.fired == 0, "nothing is delivered on a first look")

	# 2.5 s of a looping walk from the start: the events at 0.25, 0.75, 1.0,
	# 1.25, 1.75, 2.0 and 2.25 s, whatever the rounding at the loop point.
	players[0].play("walk")
	players[0].seek(0.0, true)
	players[0].advance(0.0)
	footsteps.process(DT)
	footsteps.fired = 0
	footsteps.played = 0
	heard.clear()
	_step([players[0]], footsteps, 150)
	_check(footsteps.fired == 7, "150 frames of the walk loop deliver 7 steps (got %d)" % footsteps.fired)
	_check(footsteps.played == 7 and sink.plays.size() == 7, "every audible step is played once (got %d, %d)" % [footsteps.played, sink.plays.size()])
	var expected_times := [0.25, 0.75, 1.0, 0.25, 0.75, 1.0, 0.25]
	var ok_times := heard.size() == expected_times.size()
	for k in mini(heard.size(), expected_times.size()):
		ok_times = ok_times and absf(float(heard[k][2]) - float(expected_times[k])) < 0.001 and heard[k][1] == "walk" and heard[k][0] == 0
	_check(ok_times, "the events come in clip order, wrapping at the loop point (got %d)" % heard.size())

	# The sound: a variant of the cell, never the same twice running, spatial, bounded.
	var previous := ""
	var ok_variants := true
	var ok_repeat := true
	var ok_bounds := true
	for p in sink.plays:
		ok_variants = ok_variants and ["fs_a", "fs_b", "fs_c"].has(p.resref)
		ok_repeat = ok_repeat and p.resref != previous
		previous = p.resref
		ok_bounds = ok_bounds and p.pitch >= 950 and p.pitch <= 1050 and p.volume >= 85 and p.volume <= 100
		ok_bounds = ok_bounds and p.max_mm == FOOTSTEPS.MAX_DISTANCE_MM
		ok_bounds = ok_bounds and absf(p.position.x - 2.0) < 0.001 and p.position.y > 0.0
	_check(ok_variants, "every sound is one of the cell's variants")
	_check(ok_repeat, "a creature never plays the same variant twice running")
	_check(ok_bounds, "pitch and volume stay inside the jitter; the step is at the creature")

	# The creature off screen keeps its events, but the far step is not made.
	players[1].play("walk")
	players[1].seek(0.0, true)
	players[1].advance(0.0)
	footsteps.process(DT)
	var fired_before: int = footsteps.fired
	var plays_before := sink.plays.size()
	_step([players[1]], footsteps, 62)
	_check(footsteps.fired - fired_before >= 3, "an entity off screen still gets its events (%d)" % (footsteps.fired - fired_before))
	_check(footsteps.far >= 3 and sink.plays.size() == plays_before, "its steps are beyond the audible distance and make no player (far %d)" % footsteps.far)

	# Equal endpoints: no frame of the player, no step.
	players[0].play("walk")
	players[0].seek(0.1, true)
	players[0].advance(0.0)
	footsteps.process(DT)
	fired_before = footsteps.fired
	for _f in 5:
		footsteps.process(DT)
	_check(footsteps.fired == fired_before, "a clip that does not advance delivers nothing")

	# A seek over events delivers nothing; the loop goes on afterwards.
	players[0].seek(0.9, true)
	footsteps.process(DT)
	_check(footsteps.fired == fired_before, "a seek delivers nothing")
	_step([players[0]], footsteps, 10)
	_check(footsteps.fired == fired_before + 1, "the step after the seek is the loop-point event (got %d)" % (footsteps.fired - fired_before))

	# A clip change re-bases: the run clip starts mid-way and delivers nothing on that frame.
	fired_before = footsteps.fired
	players[0].play("run")
	players[0].seek(0.45, true)
	players[0].advance(0.0)
	footsteps.process(DT)
	_check(footsteps.fired == fired_before, "a clip change delivers nothing")
	_step([players[0]], footsteps, 6)
	_check(footsteps.fired == fired_before + 1, "the run clip's event at 0.5 s follows (got %d)" % (footsteps.fired - fired_before))

	# A clip with no footstep events delivers nothing.
	players[0].play("stand")
	players[0].advance(0.0)
	footsteps.process(DT)
	fired_before = footsteps.fired
	_step([players[0]], footsteps, 90)
	_check(footsteps.fired == fired_before, "a clip without footstep events delivers nothing")

	# Twice the speed: the same stretch of clip in half the time.
	players[0].play("walk")
	players[0].speed_scale = 2.0
	players[0].seek(0.0, true)
	players[0].advance(0.0)
	footsteps.process(DT)
	fired_before = footsteps.fired
	_step([players[0]], footsteps, 31)
	_check(footsteps.fired - fired_before == 3, "half a second at twice the speed covers the clip's 3 events (got %d)" % (footsteps.fired - fired_before))
	players[0].speed_scale = 1.0

	# A held clock freezes delivery; nothing is owed on release.
	players[0].play("walk")
	players[0].seek(0.0, true)
	players[0].advance(0.0)
	footsteps.process(DT)
	fired_before = footsteps.fired
	world.held = true
	_step([players[0]], footsteps, 60)
	_check(footsteps.fired == fired_before, "a held clock delivers nothing")
	world.held = false
	_step([players[0]], footsteps, 30)
	_check(footsteps.fired - fired_before >= 1, "delivery resumes on release (got %d)" % (footsteps.fired - fired_before))

	# Staged and dead creatures, and a module change.
	players[0].play("walk")
	players[0].seek(0.0, true)
	players[0].advance(0.0)
	footsteps.process(DT)
	fired_before = footsteps.fired
	world.staged[0] = true
	_step([players[0]], footsteps, 60)
	_check(footsteps.fired == fired_before, "a staged creature delivers nothing")
	world.staged.erase(0)
	world.dead[0] = true
	_step([players[0]], footsteps, 60)
	_check(footsteps.fired == fired_before, "a dead creature delivers nothing")
	world.dead.erase(0)
	footsteps.process(DT)
	world.serial = 2
	players[0].seek(0.0, true)
	footsteps.process(DT)
	players[0].seek(0.6, true)
	footsteps.process(DT)
	_check(footsteps.fired == fired_before, "a module change re-bases and delivers nothing")

	# Silence: a creature or surface with no sound, an unknown surface, a refusing sink.
	footsteps.reset()
	world.sounds = {"sounds": PackedStringArray(), "pitch_offset": 0.0}
	players[0].play("walk")
	players[0].seek(0.0, true)
	players[0].advance(0.0)
	footsteps.process(DT)
	fired_before = footsteps.fired
	var silent_before: int = footsteps.silent
	var plays_now := sink.plays.size()
	_step([players[0]], footsteps, 62)
	_check(footsteps.fired - fired_before == 3 and footsteps.silent - silent_before == 3, "a cell with no sound is a silent step (got %d silent)" % (footsteps.silent - silent_before))
	_check(sink.plays.size() == plays_now, "a silent step makes no player")
	world.sounds = {"sounds": PackedStringArray(["fs_a"]), "pitch_offset": 0.3}
	footsteps.reset()
	world.surface[0] = -1
	players[0].play("walk")
	players[0].seek(0.0, true)
	players[0].advance(0.0)
	footsteps.process(DT)
	silent_before = footsteps.silent
	_step([players[0]], footsteps, 62)
	_check(footsteps.silent - silent_before == 3, "a creature that was never over a surface is silent")
	world.surface[0] = 1
	footsteps.reset()
	players[0].seek(0.0, true)
	players[0].advance(0.0)
	footsteps.process(DT)
	plays_now = sink.plays.size()
	_step([players[0]], footsteps, 30)
	_check(sink.plays.size() > plays_now, "the creature steps again once it is over a surface")
	var last: Dictionary = sink.plays[sink.plays.size() - 1]
	_check(last.resref == "fs_a" and last.pitch >= 1250 and last.pitch <= 1350, "the row's pitch offset shifts the pitch (got %d)" % last.pitch)
	sink.accept = false
	silent_before = footsteps.silent
	_step([players[0]], footsteps, 60)
	_check(footsteps.silent > silent_before, "a sink that refuses makes the step silent")
	sink.accept = true

	# The sound lookups are cached per appearance and surface.
	# 6 for the steps; the rolling check looks up each appearance once more after a reset.
	_check(world.lookups <= 8, "the adapter lookup is cached (%d calls)" % world.lookups)

	# A model read on the worker thread joins the cache; a model with no file is empty.
	world.paths["late"] = "user://fs_model.gltf"
	footsteps.prefetch("late")
	footsteps.prefetch("nofile")
	footsteps.wait_for_tables()
	_check(footsteps._tables.has("late") and footsteps._tables["late"].has("walk"), "a prefetched model's events are cached")
	_check(footsteps._tables.has("nofile") and footsteps._tables["nofile"].is_empty(), "a model with no file caches nothing")
	_check(footsteps._pending.is_empty(), "no read is left pending")

	footsteps.queue_free()
	scene.queue_free()


## Audit B7: `snd_hitground` makes the surface's step sound, a third lower, at full volume.
func _check_body_landings() -> void:
	_write("user://fs_faller.glb", _glb(_model_json({"fall": [[0.4, "snd_hitground"], [0.6, "snd_hitground"]], "walk": [[0.5, "snd_footstep"]]})))
	var world := StubWorld.new()
	world.count = 1
	world.models = {0: "faller"}
	world.paths = {"faller": "user://fs_faller.glb"}
	world.positions = {0: Vector3(2, 0, 0)}
	world.sounds = {"sounds": PackedStringArray(["fs_a", "fs_b"]), "pitch_offset": 0.0}
	var module := StubModule.new()
	var sink := StubSink.new()
	var scene := Node3D.new()
	add_child(scene)
	var camera := Camera3D.new()
	scene.add_child(camera)
	camera.make_current()
	var node := Node3D.new()
	node.position = world.positions[0]
	scene.add_child(node)
	module.nodes[0] = node
	var player := _player(scene, {"fall": 1.0, "walk": 1.0})
	module.players[0] = player
	var footsteps: Node = FOOTSTEPS.new()
	add_child(footsteps)
	footsteps.setup(world, module, sink)
	footsteps.seed_rng(99)
	var landed := []
	footsteps.body_landed.connect(func(i: int, clip: String, t: float, resref: String) -> void: landed.append([i, clip, t, resref]))
	footsteps.prefetch("faller")
	footsteps.wait_for_tables()

	player.play("fall")
	player.seek(0.0, true)
	player.advance(0.0)
	footsteps.process(DT)
	_step([player], footsteps, 62)
	_check(footsteps.ground_fired == 2 and footsteps.fired == 0, "the fall clip delivers its two landings and no step (got %d, %d)" % [footsteps.ground_fired, footsteps.fired])
	_check(footsteps.ground_played == 2 and sink.plays.size() == 2, "each landing makes one sound")
	var ok := landed.size() == 2 and absf(float(landed[0][2]) - 0.4) < 0.001 and absf(float(landed[1][2]) - 0.6) < 0.001
	_check(ok, "the landings come in clip order")
	var bounds := true
	for p in sink.plays:
		bounds = bounds and ["fs_a", "fs_b"].has(p.resref) and p.pitch >= 620 and p.pitch <= 720 and p.volume == 100
		bounds = bounds and absf(p.position.x - 2.0) < 0.001
	_check(bounds, "the sound is a variant of the surface's cell, a third lower, at full volume, at the creature")

	# Silence: no sound for the creature and surface; a landing too far away; a pitch offset adds.
	world.sounds = {"sounds": PackedStringArray(), "pitch_offset": 0.0}
	footsteps.reset()
	player.seek(0.0, true)
	player.advance(0.0)
	footsteps.process(DT)
	var silent_before: int = footsteps.ground_silent
	_step([player], footsteps, 62)
	_check(footsteps.ground_silent - silent_before == 2, "a cell with no sound is a silent landing, counted")
	world.sounds = {"sounds": PackedStringArray(["fs_a"]), "pitch_offset": 0.3}
	world.positions[0] = Vector3(500, 0, 0)
	node.position = world.positions[0]
	footsteps.reset()
	player.seek(0.0, true)
	player.advance(0.0)
	footsteps.process(DT)
	var plays_before := sink.plays.size()
	_step([player], footsteps, 62)
	_check(footsteps.ground_far == 2 and sink.plays.size() == plays_before, "a landing beyond earshot is counted and makes no player")
	world.positions[0] = Vector3(2, 0, 0)
	node.position = world.positions[0]
	footsteps.reset()
	player.seek(0.0, true)
	player.advance(0.0)
	footsteps.process(DT)
	_step([player], footsteps, 62)
	var last: Dictionary = sink.plays[sink.plays.size() - 1]
	_check(last.pitch >= 920 and last.pitch <= 1010, "the row's pitch offset adds to the landing's (got %d)" % last.pitch)
	# A clock held, or a staged creature: nothing.
	var fired_before: int = footsteps.ground_fired
	world.held = true
	player.seek(0.0, true)
	_step([player], footsteps, 62)
	world.held = false
	world.staged[0] = true
	player.seek(0.0, true)
	_step([player], footsteps, 62)
	_check(footsteps.ground_fired == fired_before, "a held clock and a staged creature deliver no landing")
	footsteps.queue_free()
	scene.queue_free()


## Audit B7: the rolling loop of a droid row. Heard while the droid moves, a grace after it halts.
func _check_rolling() -> void:
	var world := StubWorld.new()
	world.count = 1
	world.models = {}
	world.appearance = {0: 8}
	world.positions = {0: Vector3(2, 0, 0)}
	world.sounds = {"sounds": PackedStringArray(), "pitch_offset": 0.3, "rolling": "fs_wheel"}
	var module := StubModule.new()
	var sink := StubSink.new()
	var scene := Node3D.new()
	add_child(scene)
	var camera := Camera3D.new()
	scene.add_child(camera)
	camera.make_current()
	var footsteps: Node = FOOTSTEPS.new()
	add_child(footsteps)
	footsteps.setup(world, module, sink)
	footsteps.process(DT)
	_check(sink.loops.is_empty() and footsteps.rolling_started == 0, "a droid that has not moved makes no sound")
	for _f in 10:
		world.positions[0].x += 0.05
		footsteps.process(DT)
	_check(sink.loops.has("roll:0") and footsteps.rolling_started == 1, "it starts rolling when it moves")
	var loop: Dictionary = sink.loops.get("roll:0", {})
	_check(loop.get("resref") == "fs_wheel" and loop.get("pitch") == 1300 and loop.get("volume") == 100, "the row's loop at the row's pitch shift")
	_check(sink.moves > 0 and absf(loop.get("position", Vector3.ZERO).x - world.positions[0].x) < 0.001, "the loop follows the droid")
	# Halting: it keeps rolling through the grace, then stops.
	for _f in 8:
		footsteps.process(DT)
	_check(sink.loops.has("roll:0"), "a halt shorter than the grace does not stop it")
	for _f in 20:
		footsteps.process(DT)
	_check(not sink.loops.has("roll:0") and footsteps.rolling_stopped == 1, "a halt past the grace stops it, counted")
	for _f in 10:
		world.positions[0].x += 0.05
		footsteps.process(DT)
	_check(sink.loops.has("roll:0") and footsteps.rolling_started == 2, "moving again starts it again")
	# A held clock leaves it as it is; a dead droid stops it.
	world.held = true
	for _f in 60:
		footsteps.process(DT)
	_check(sink.loops.has("roll:0"), "a held clock does not stop it (the frontend pauses it)")
	world.held = false
	world.dead[0] = true
	footsteps.process(DT)
	_check(not sink.loops.has("roll:0"), "a dead droid stops it")
	world.dead.erase(0)
	# Out of earshot: not started. A row without a rolling cell: never.
	world.positions[0] = Vector3(500, 0, 0)
	footsteps.process(DT)
	for _f in 10:
		world.positions[0].x += 0.05
		footsteps.process(DT)
	_check(not sink.loops.has("roll:0"), "a droid out of earshot is not heard")
	footsteps.reset()
	world.sounds = {"sounds": PackedStringArray(["fs_a"]), "pitch_offset": 0.0, "rolling": ""}
	world.positions[0] = Vector3(2, 0, 0)
	footsteps.process(DT)
	for _f in 10:
		world.positions[0].x += 0.05
		footsteps.process(DT)
	_check(sink.loops.is_empty(), "a row without a rolling cell never rolls")
	footsteps.queue_free()
	scene.queue_free()
