# SPDX-License-Identifier: GPL-3.0-or-later
#
# Footsteps: a creature's walk
# and run clips carry `snd_footstep` events (the converter's
# `extras.kotor.events`, [time, name] pairs in stored order). While such a clip
# plays, the events whose time lies in (previous, new] of the clip's playback
# position are delivered, in stored order; each plays one footstep sound at the
# creature. Presentation only: nothing here reaches the core or a save.
#
# The interval rule (`due_events`, pure):
#   * forward, no wrap: previous < t <= new, stored order;
#   * a loop wrap splits it: (previous, length], then (0, new];
#   * equal endpoints select nothing; a backward step that is not a wrap, and a
#     step larger than one frame can explain (a seek, a clip change, a restart),
#     are not playback and select nothing. A clip change only re-bases.
#   * delivery does not depend on the pose being applied or the creature being
#     on screen: every creature with a body AnimationPlayer is read each
#     frame. The sound is spatial and not made beyond its audible distance.
#   * while the core's clock is held nothing is delivered (the players pause).
#
# Which sound (the adapter, `crates/cotoroid-frontend/src/footsteps.rs`): the
# creature's appearance footstep type, the surface material of the walkmesh
# face under it, the variants of that cell. One variant is chosen with
# presentation-only randomness (a private RandomNumberGenerator; never the
# core's, never in a save), never the one just played by that creature when
# there is another. A small pitch and volume jitter, plus the row's pitch
# offset (provisional).
#
# Two more cues of the same table (provisional, not yet confirmed against the original game):
#   * `snd_hitground`, an event of the falling, dying and knockdown clips (1,161 clips): the
#     body lands. It plays the footstep cell of the surface under the creature, a third lower and
#     at full volume; there is no body-fall sample in the content (a search of the sound names
#     found none), so this is the only candidate. Droid rows with no cells stay silent.
#   * `rolling`, the loop of the two droid rows that roll or float instead of stepping: it
#     plays at the droid while it moves (horizontal speed above ROLL_MIN_SPEED) and stops a moment
#     after it halts, is staged, dies or leaves; pitch shifted by the row's offset as steps are.
#   Not read: the `force1..3` columns -- what they sound for is not known.
#
# Hook (scripts/module.gd): `setup(world, self, _audio)` once, then
# `process(delta)` every frame after the entity animations are driven. The node
# does not process by itself, so the order is the caller's and a test can drive
# it by hand.
extends Node

const CLIP_SHARE := preload("res://scripts/clip_share.gd")

## A step was delivered: (entity index, clip, event time in the clip, resref
## chosen or "" for silence). Emitted whether or not the sound was audible.
signal footstep(entity_index: int, clip: String, event_time: float, resref: String)

## A body landed (`snd_hitground`): (entity index, clip, event time, resref chosen or "" for silence).
signal body_landed(entity_index: int, clip: String, event_time: float, resref: String)

const FOOTSTEP_EVENT := "snd_footstep"
const GROUND_EVENT := "snd_hitground"
## A body landing is the surface's step a third lower (provisional).
const GROUND_PITCH_OFFSET := -0.33
## A rolling droid is heard while it moves faster than this (m/s) and for ROLL_GRACE seconds after.
const ROLL_MIN_SPEED := 0.3
const ROLL_GRACE := 0.25
## Provisional: a step is heard out to this distance, with an
## inverse-distance fall-off from MIN_DISTANCE_MM.
const MAX_DISTANCE_MM := 18000
const MIN_DISTANCE_MM := 2000
## A frame explains a clip step of at most `1.5 * delta * speed + JUMP_SLACK`
## seconds; more is a seek.
const JUMP_SLACK := 0.05
const STEP_SPEED_TOLERANCE := 1.5
## Presentation jitter around the row's pitch, and the quietest step (percent).
const PITCH_JITTER := 0.04
const VOLUME_MIN_PERCENT := 85
## How high above the creature's feet the sound sits.
const EAR_HEIGHT := 0.1

var world: Object
var module: Object
var sink: Object

## Counters (the smoke reads these): events delivered, steps whose sound
## started, silent steps (no sound for this creature and surface, or the sink
## refused), steps too far to be audible.
var fired := 0
var played := 0
var silent := 0
var far := 0
## Body landings: events delivered, sounds started, silent ones, too far to hear.
var ground_fired := 0
var ground_played := 0
var ground_silent := 0
var ground_far := 0
## Rolling loops: started, stopped.
var rolling_started := 0
var rolling_stopped := 0

var _tables: Dictionary = {}
var _ground_tables: Dictionary = {}
## Rolling loops being heard: {entity index -> {token, position, still}}; and the rolling resref of an
## entity (cached per entity until a reset), "" for none.
var _rolling: Dictionary = {}
var _rolling_of: Dictionary = {}
var _rolling_last: Dictionary = {}
## Models whose events are being read on a worker thread: {model -> {task, holder}}.
var _pending: Dictionary = {}
var _state: Dictionary = {}
var _no_times := PackedFloat32Array()
# By body player (instance id): whether its model has footstep or ground events, once its tables
# are read. A model without (a door, most placeables) is skipped without asking the core or reading
# the player each frame. A new body is a new player.
var _has_events: Dictionary = {}
var _sound_cache: Dictionary = {}
var _module_serial := -1
var _serial := 0
var _rng := RandomNumberGenerator.new()


func setup(core_world: Object, module_node: Object, audio_sink: Object) -> void:
	world = core_world
	module = module_node
	sink = audio_sink
	_rng.randomize()
	set_process(false)


## Forgets every creature's playback position and the cached lookups (a new
## module, a loaded save). The next frame only re-bases.
func reset() -> void:
	_stop_all_rolling()
	_state.clear()
	_has_events.clear()
	_sound_cache.clear()
	_rolling_of.clear()
	_module_serial = -1


## Seeds the presentation RNG (tests only).
func seed_rng(value: int) -> void:
	_rng.seed = value


func process(delta: float) -> void:
	if world == null or module == null:
		return
	var serial := int(world.module_serial())
	if serial != _module_serial:
		_stop_all_rolling()
		_state.clear()
		_has_events.clear()
		_sound_cache.clear()
		_rolling_of.clear()
		_module_serial = serial
	var held := bool(world.clock_held())
	for i in int(world.entity_count()):
		_update_entity(i, delta, held)
		_update_rolling(i, delta, held)


func _update_entity(i: int, delta: float, held: bool) -> void:
	var player: AnimationPlayer = module.get_entity_body_player(i)
	if player == null or not is_instance_valid(player):
		_state.erase(i)
		return
	var player_id := player.get_instance_id()
	var has: Variant = _has_events.get(player_id)
	if has == null:
		has = _model_has_events(i)
		if has != null:
			_has_events[player_id] = has
	if not has is String or not world.entity_alive(i):
		_state.erase(i)
		return
	var model: String = has
	# `current_animation` is "" when nothing plays (the position is then not
	# available); a paused clip keeps its name and position.
	var clip := CLIP_SHARE.clip_name(player.current_animation)
	var position := float(player.current_animation_position) if clip != "" else 0.0
	var state: Dictionary = _state.get(i, {})
	# A new creature, player or clip only re-bases: nothing is delivered on a
	# clip change or a first look (the position jumps to the clip's own).
	var rebase := state.is_empty() or int(state.player) != player_id or String(state.clip) != clip
	var previous := float(state.get("position", 0.0))
	if state.is_empty():
		state = {"last_pick": -1, "surface": -1}
		_state[i] = state
	state["player"] = player_id
	state["clip"] = clip
	state["position"] = position
	if rebase:
		return
	if held or clip == "" or not player.is_playing():
		return
	var times: PackedFloat32Array = (_tables[model] as Dictionary).get(clip, _no_times)
	var ground_times: PackedFloat32Array = (_ground_tables.get(model, {}) as Dictionary).get(clip, _no_times)
	if times.is_empty() and ground_times.is_empty():
		return
	var animation: Animation = player.get_animation(player.current_animation)
	var length := float(player.current_animation_length)
	var looping := animation != null and animation.loop_mode != Animation.LOOP_NONE
	var speed := float(player.get_playing_speed())
	var slack := absf(delta * speed) * STEP_SPEED_TOLERANCE + JUMP_SLACK
	var wrapped := false
	if position < previous and looping and speed > 0.0 and length > 0.0:
		wrapped = (length - previous) + position <= slack
	if not wrapped and (position <= previous or position - previous > slack):
		return
	# A creature that is staged for a conversation plays stunt clips in area
	# space; its feet are not where its node is (open).
	if world.entity_is_staged(i):
		return
	for index in due_events(times, previous, position, length, wrapped):
		_fire(i, clip, float(times[index]))
	for index in due_events(ground_times, previous, position, length, wrapped):
		_fire_ground(i, clip, float(ground_times[index]))


## The footstep events (indices into `times`, stored order) delivered when a
## clip plays from `previous` to `now`. `wrapped` is a loop wrap: `now` is
## early in the next pass. Pure.
static func due_events(
	times: PackedFloat32Array, previous: float, now: float, length: float, wrapped: bool
) -> PackedInt32Array:
	var out := PackedInt32Array()
	if wrapped:
		for k in times.size():
			if times[k] > previous and times[k] <= length:
				out.append(k)
		for k in times.size():
			if times[k] > 0.0 and times[k] <= now:
				out.append(k)
		return out
	if now <= previous:
		return out
	for k in times.size():
		if times[k] > previous and times[k] <= now:
			out.append(k)
	return out


## The footstep event times of clip `clip` of entity `i`'s model, stored order
## (empty for a clip with none, and while the model's events are still being
## read: a converted creature's JSON is 0.2 to 2 MB, so it is read on a worker
## thread and the first steps of a model just heard are not delivered).
func _footstep_times(i: int, clip: String) -> PackedFloat32Array:
	var model := String(world.entity_model(i))
	if model == "":
		return PackedFloat32Array()
	prefetch(model)
	if not _poll(model):
		return PackedFloat32Array()
	var table: Dictionary = _tables[model]
	return table.get(clip, PackedFloat32Array())


## The `snd_hitground` event times of the clip, as `_footstep_times` (read in the same pass).
func _ground_times(i: int, clip: String) -> PackedFloat32Array:
	var model := String(world.entity_model(i))
	if model == "" or not _ground_tables.has(model):
		return PackedFloat32Array()
	var table: Dictionary = _ground_tables[model]
	return table.get(clip, PackedFloat32Array())


## The model (resref) of entity `i` if it has any footstep or ground event, false if it has none,
## null until its tables are read.
func _model_has_events(i: int) -> Variant:
	var model := String(world.entity_model(i))
	if model == "":
		return false
	prefetch(model)
	if not _poll(model):
		return null
	if (_tables[model] as Dictionary).is_empty() and (_ground_tables.get(model, {}) as Dictionary).is_empty():
		return false
	return model


## Starts reading the clip events of `model` (a resref) unless that was done.
func prefetch(model: String) -> void:
	if model == "" or _tables.has(model) or _pending.has(model):
		return
	var path := String(world.model_path(model))
	if path == "":
		_tables[model] = {}
		_ground_tables[model] = {}
		return
	var holder := {"table": {}, "ground": {}}
	var task := WorkerThreadPool.add_task(_read_into.bind(path, holder), false, "footstep events")
	_pending[model] = {"task": task, "holder": holder}


func _read_into(path: String, holder: Dictionary) -> void:
	var events := read_clip_events(path)
	holder["table"] = events.get(FOOTSTEP_EVENT, {})
	holder["ground"] = events.get(GROUND_EVENT, {})


## True when the events of `model` are known (a finished read is taken over).
func _poll(model: String) -> bool:
	if _tables.has(model):
		return true
	if not _pending.has(model):
		return false
	var pending: Dictionary = _pending[model]
	if not WorkerThreadPool.is_task_completed(int(pending.task)):
		return false
	WorkerThreadPool.wait_for_task_completion(int(pending.task))
	_take(model, pending)
	return true


func _take(model: String, pending: Dictionary) -> void:
	_tables[model] = pending.holder.table
	_ground_tables[model] = pending.holder.ground
	_pending.erase(model)


## Waits for every read in progress (tests; and before the node is freed).
func wait_for_tables() -> void:
	for model in _pending.keys():
		var pending: Dictionary = _pending[model]
		WorkerThreadPool.wait_for_task_completion(int(pending.task))
		_take(model, pending)


func _exit_tree() -> void:
	wait_for_tables()
	_stop_all_rolling()


## {clip name -> PackedFloat32Array of the times of its footstep events, in
## stored order} from the `extras.kotor.events` of a converted model's glTF
## (a .glb: the JSON chunk is read, the binary chunk is not; else the file is
## the JSON). Empty for an unreadable file or one without events (an older
## cache). Read the way module.gd reads the transitions.
static func read_footstep_events(path: String) -> Dictionary:
	return read_clip_events(path).get(FOOTSTEP_EVENT, {})


## {event name (lowercase: `snd_footstep`, `snd_hitground`) -> {clip name -> PackedFloat32Array of
## the times of those events, in stored order}} from the same `extras.kotor.events`; an event name
## with no clip is an empty table, and an unreadable file gives both empty.
static func read_clip_events(path: String) -> Dictionary:
	var out := {FOOTSTEP_EVENT: {}, GROUND_EVENT: {}}
	if not FileAccess.file_exists(path):
		return out
	var file := FileAccess.open(path, FileAccess.READ)
	if file == null:
		return out
	var text := ""
	if path.to_lower().ends_with(".glb"):
		if file.get_length() < 20 or file.get_32() != 0x46546C67:
			return out
		file.get_32() # version
		file.get_32() # total length
		var chunk_length := int(file.get_32())
		if file.get_32() != 0x4E4F534A or chunk_length <= 0 or chunk_length > file.get_length():
			return out
		text = file.get_buffer(chunk_length).get_string_from_utf8()
	else:
		text = file.get_as_text()
	file.close()
	var parser := JSON.new()
	if parser.parse(text) != OK or not parser.data is Dictionary:
		return out
	var json: Dictionary = parser.data
	var animations: Variant = json.get("animations", [])
	if not animations is Array:
		return out
	for a in animations:
		if not a is Dictionary or not a.has("name"):
			continue
		var extras: Variant = a.get("extras", {})
		var kotor: Variant = extras.get("kotor", {}) if extras is Dictionary else {}
		var events: Variant = kotor.get("events", []) if kotor is Dictionary else []
		if not events is Array:
			continue
		var found := {FOOTSTEP_EVENT: PackedFloat32Array(), GROUND_EVENT: PackedFloat32Array()}
		for e in events:
			if e is Array and e.size() >= 2:
				var event_name := String(e[1]).to_lower()
				if found.has(event_name):
					found[event_name].append(float(e[0]))
		for event_name in found:
			if not found[event_name].is_empty():
				out[event_name][String(a["name"])] = found[event_name]
	return out


func _fire(i: int, clip: String, event_time: float) -> void:
	fired += 1
	var state: Dictionary = _state[i]
	var surface := int(world.entity_footstep_surface(i))
	if surface < 0:
		surface = int(state.surface)
	else:
		state.surface = surface
	var resref := ""
	var pitch_offset := 0.0
	if surface >= 0:
		var appearance := int(world.entity_footstep_appearance(i))
		var sounds := _sounds_for(appearance, surface)
		var list: PackedStringArray = sounds.get("sounds", PackedStringArray())
		pitch_offset = float(sounds.get("pitch_offset", 0.0))
		if not list.is_empty():
			var pick := _pick(list.size(), int(state.last_pick))
			state.last_pick = pick
			resref = list[pick]
	if resref == "":
		silent += 1
		footstep.emit(i, clip, event_time, "")
		return
	var at := _position_of(i)
	if _too_far(at):
		far += 1
		footstep.emit(i, clip, event_time, resref)
		return
	var pitch_milli := int(round((1.0 + pitch_offset + _rng.randf_range(-PITCH_JITTER, PITCH_JITTER)) * 1000.0))
	var volume := _rng.randi_range(VOLUME_MIN_PERCENT, 100)
	if _play(resref, at, pitch_milli, volume):
		played += 1
	else:
		silent += 1
	footstep.emit(i, clip, event_time, resref)


## A body lands (`snd_hitground`, provisional): the surface's step sound, lower, at full volume.
## Silent where the creature has no step sound for the surface (the droid rows) or was never over one.
func _fire_ground(i: int, clip: String, event_time: float) -> void:
	ground_fired += 1
	var state: Dictionary = _state[i]
	var surface := int(world.entity_footstep_surface(i))
	if surface < 0:
		surface = int(state.surface)
	else:
		state.surface = surface
	var resref := ""
	var pitch_offset := 0.0
	if surface >= 0:
		var sounds := _sounds_for(int(world.entity_footstep_appearance(i)), surface)
		var list: PackedStringArray = sounds.get("sounds", PackedStringArray())
		pitch_offset = float(sounds.get("pitch_offset", 0.0))
		if not list.is_empty():
			resref = list[_rng.randi_range(0, list.size() - 1)]
	if resref == "":
		ground_silent += 1
		body_landed.emit(i, clip, event_time, "")
		return
	var at := _position_of(i)
	if _too_far(at):
		ground_far += 1
		body_landed.emit(i, clip, event_time, resref)
		return
	var pitch_milli := int(round((1.0 + pitch_offset + GROUND_PITCH_OFFSET + _rng.randf_range(-PITCH_JITTER, PITCH_JITTER)) * 1000.0))
	if _play(resref, at, pitch_milli, 100):
		ground_played += 1
	else:
		ground_silent += 1
	body_landed.emit(i, clip, event_time, resref)


## The rolling loop of entity `i` (provisional): heard while the droid moves, a short grace after
## it halts; stopped when it is gone, dead, staged or out of earshot. Needs no body player, the
## position alone says it moves. While the clock is held the loop stays as it is (the frontend pauses it).
func _update_rolling(i: int, delta: float, held: bool) -> void:
	if held:
		return
	# An entity known to have no rolling sound and none playing: nothing to do (most of them).
	if _rolling_of.get(i, null) == "" and not _rolling.has(i):
		return
	if not world.entity_alive(i) or world.entity_is_staged(i):
		_stop_rolling(i)
		_rolling_of.erase(i)
		return
	if not _rolling_of.has(i):
		var appearance := int(world.entity_footstep_appearance(i))
		var rolling := ""
		if appearance >= 0:
			rolling = String(_sounds_for(appearance, 0).get("rolling", ""))
		_rolling_of[i] = rolling
	var resref: String = _rolling_of[i]
	if resref == "":
		return
	var at: Vector3 = world.interpolated_position(i)
	var entry: Dictionary = _rolling.get(i, {})
	var previous: Variant = _rolling_last.get(i)
	_rolling_last[i] = at
	var speed := 0.0
	if previous is Vector3 and delta > 0.0:
		speed = Vector2(at.x - previous.x, at.z - previous.z).length() / delta
	if speed > ROLL_MIN_SPEED:
		if entry.is_empty():
			if _too_far(at):
				return
			var sounds := _sounds_for(int(world.entity_footstep_appearance(i)), 0)
			var pitch_milli := int(round((1.0 + float(sounds.get("pitch_offset", 0.0))) * 1000.0))
			var token := "roll:%d" % i
			if _play_loop(token, resref, at + Vector3(0.0, EAR_HEIGHT, 0.0), pitch_milli):
				_rolling[i] = {"token": token, "still": 0.0}
				rolling_started += 1
			return
		entry["still"] = 0.0
	elif not entry.is_empty():
		entry["still"] = float(entry.still) + delta
		if float(entry.still) >= ROLL_GRACE:
			_stop_rolling(i)
			return
	if not entry.is_empty():
		_rolling[i] = entry
		_move_loop(str(entry.token), at + Vector3(0.0, EAR_HEIGHT, 0.0))
		if _too_far(at):
			_stop_rolling(i)


func _stop_rolling(i: int) -> void:
	if not _rolling.has(i):
		return
	_stop_loop(str(_rolling[i].token))
	_rolling.erase(i)
	rolling_stopped += 1


func _stop_all_rolling() -> void:
	for i in _rolling.keys():
		_stop_rolling(int(i))
	_rolling_last.clear()


func _play_loop(token: String, resref: String, at: Vector3, pitch_milli: int) -> bool:
	if sink == null or not sink.has_method("play_loop_cue"):
		return false
	return bool(sink.play_loop_cue(resref, at, token, pitch_milli, 100, MIN_DISTANCE_MM, MAX_DISTANCE_MM))


func _move_loop(token: String, at: Vector3) -> void:
	if sink != null and sink.has_method("move_loop_cue"):
		sink.move_loop_cue(token, at)


func _stop_loop(token: String) -> void:
	if sink != null and sink.has_method("stop_loop_cue"):
		sink.stop_loop_cue(token)


## The cached `world.footstep_sounds(appearance, surface)`.
func _sounds_for(appearance: int, surface: int) -> Dictionary:
	var key := appearance * 4096 + surface
	if not _sound_cache.has(key):
		_sound_cache[key] = world.footstep_sounds(appearance, surface)
	return _sound_cache[key]


## A variant index in [0, count), not `last` unless there is no other.
func _pick(count: int, last: int) -> int:
	if count <= 1:
		return 0
	var pick := _rng.randi_range(0, count - 1)
	if pick == last:
		pick = (pick + 1 + _rng.randi_range(0, count - 2)) % count
	return pick


func _position_of(i: int) -> Vector3:
	var node: Node3D = module.get_entity_node(i)
	var feet: Vector3
	if node != null and node.is_inside_tree():
		feet = node.global_position
	else:
		feet = world.interpolated_position(i)
	return feet + Vector3(0.0, EAR_HEIGHT, 0.0)


func _too_far(at: Vector3) -> bool:
	if not is_inside_tree():
		return false
	var camera := get_viewport().get_camera_3d()
	if camera == null:
		return false
	return camera.global_position.distance_to(at) > float(MAX_DISTANCE_MM) / 1000.0


## Plays one step through the audio frontend (ADR-0032): the SFX bus, spatial
## at `at`. Prefers a public `play_footstep(resref, position, pitch_milli,
## volume_percent, max_distance_mm)` on the sink; else uses the frontend's own
## `_play`, as `play_combat_cue` does, so the held clock pauses the sound.
func _play(resref: String, at: Vector3, pitch_milli: int, volume: int) -> bool:
	if sink == null:
		return false
	if sink.has_method("play_footstep"):
		return bool(sink.play_footstep(resref, at, pitch_milli, volume, MAX_DISTANCE_MM))
	if sink.has_method("_play") and sink.get("world") != null and not bool(sink.is_muted("SFX")):
		_serial += 1
		return bool(sink._play(
			"SFX", resref, at, "footstep:%d" % _serial, pitch_milli, volume, false,
			{"min_distance_mm": MIN_DISTANCE_MM, "max_distance_mm": MAX_DISTANCE_MM}
		))
	return false
