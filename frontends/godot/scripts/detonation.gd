# SPDX-License-Identifier: GPL-3.0-or-later
#
# Detonations: an entity's clip that carries `detonate` events fires the model's `explosion`
# emitters (scripts/emitters.gd `detonate`, scripts/fx_burst.gd). A droid's or a placeable's `die`
# clip, a mine's states and an impact clip hold them. Like footsteps (scripts/footsteps.gd), whose
# interval rule it reuses: while a clip plays, the events whose time lies in (previous, new] of
# its playback position are delivered, in stored order; a clip change, a seek and a step larger
# than a frame explains only re-base. The core decides which clip plays and when (the entity
# animation cue); this reads the player, so nothing here reaches the core or a save, and nothing
# waits for the pose to be seen: every entity with a body AnimationPlayer is read each frame.
# While the core's clock is held nothing is delivered.
#
# The events come from the model: `EMITTERS.read_detonations` ran when the template was loaded
# and set `DETONATE_META` on the model root, which this finds above the player.
#
# Hook (scripts/module.gd): `setup(world, self)` once, then `process(delta)` every frame after the
# entity animations are driven, as footsteps.
extends RefCounted

const CLIP_SHARE := preload("res://scripts/clip_share.gd")
const EMITTERS := preload("res://scripts/emitters.gd")
const FOOTSTEPS := preload("res://scripts/footsteps.gd")
const BLAST := preload("res://scripts/fx_blast.gd")

## A frame explains a clip step of at most `1.5 * delta * speed + JUMP_SLACK` seconds.
const JUMP_SLACK := 0.05
const STEP_SPEED_TOLERANCE := 1.5

var world: Object
var module: Object

## Counters (the smokes read these): events delivered and bursts fired.
var delivered := 0
var fired := 0

var _state: Dictionary = {}
var _module_serial := -1
# By body player (instance id): whether its model has any detonate events. A model without
# (most creatures) can never fire, so it is skipped without asking the core or reading the player
# A new body is a new player.
var _has_events: Dictionary = {}


func setup(core_world: Object, module_node: Object) -> void:
	world = core_world
	module = module_node


## Forgets every entity's playback position (a new module, a loaded save).
func reset() -> void:
	_state.clear()
	_has_events.clear()
	_module_serial = -1


func process(delta: float) -> void:
	if world == null or module == null:
		return
	var serial := int(world.module_serial())
	if serial != _module_serial:
		_state.clear()
		_has_events.clear()
		_module_serial = serial
	var held := bool(world.clock_held())
	BLAST.clock_held = held
	for i in int(world.entity_count()):
		var player: AnimationPlayer = module.get_entity_body_player(i)
		if player == null:
			# Most entities have no clips at all (waypoints, triggers, sounds): nothing to ask the core.
			_state.erase(i)
			continue
		var player_id := player.get_instance_id()
		var events: Variant = _has_events.get(player_id)
		if events == null:
			events = _any_events(player)
			_has_events[player_id] = events
		if not events:
			_state.erase(i)
			continue
		# A cue (the core's clip, with its own elapsed time) is followed on that clock: the glTF clip can end
		# before the last of the MDL's events.
		var cue := int(world.entity_anim_serial(i))
		step_player(i, player, delta, held, float(world.entity_anim_elapsed(i)) if cue != 0 else -1.0, cue)


## One entity's player: delivers the detonations due since the last call. Public for the smoke,
## which drives a player by hand.
func step_player(key: Variant, player: AnimationPlayer, delta: float, held: bool, elapsed := -1.0, cue := 0) -> void:
	if player == null or not is_instance_valid(player):
		_state.erase(key)
		return
	var clip := CLIP_SHARE.clip_name(player.assigned_animation)
	var player_id := player.get_instance_id()
	var state: Dictionary = _state.get(key, {})
	# Only a playing clip has a position to read: `current_animation` is "" for a paused, finished or
	# stopped player, and reading the position of a stopped one is an engine error (printed every frame,
	# which cost 11 ms a frame in a conversation with a droid that held no clip). Such a player has not
	# moved, so it keeps the position it had.
	var position := 0.0
	if String(player.current_animation) != "":
		position = float(player.current_animation_position)
	elif not state.is_empty() and int(state.player) == player_id and String(state.clip) == clip:
		position = float(state.position)
	if elapsed >= 0.0:
		position = maxf(position, elapsed)
	_state[key] = {"player": player_id, "clip": clip, "position": position, "cue": cue}
	# A first look only re-bases: a corpse loaded in its last pose does not explode again.
	if state.is_empty() or held or clip == "":
		return
	var fresh := int(state.player) != player_id or String(state.clip) != clip or int(state.cue) != cue
	var root := _model_root(player)
	if root == null:
		return
	var table: Variant = root.get_meta(EMITTERS.DETONATE_META, {})
	var times: PackedFloat32Array = table.get(clip, PackedFloat32Array()) if table is Dictionary else PackedFloat32Array()
	if times.is_empty():
		return
	var animation: Animation = player.get_animation(player.assigned_animation)
	var length := float(player.current_animation_length)
	var looping := animation != null and animation.loop_mode != Animation.LOOP_NONE
	var speed := float(player.get_playing_speed()) if player.is_playing() else 1.0
	var slack := absf(delta * speed) * STEP_SPEED_TOLERANCE + JUMP_SLACK
	if fresh:
		# A clip that has just begun: the events at its very start (time 0) are due now.
		if position <= slack:
			for index in times.size():
				if times[index] <= position:
					delivered += 1
					fired += EMITTERS.detonate(root, index)
		return
	var previous := float(state.position)
	var wrapped := false
	if position < previous and looping and speed > 0.0 and length > 0.0:
		wrapped = (length - previous) + position <= slack
	if not wrapped and (position <= previous or position - previous > slack):
		return
	for index in FOOTSTEPS.due_events(times, previous, position, length, wrapped):
		delivered += 1
		fired += EMITTERS.detonate(root, int(index))


# Whether the model of `player` holds any detonate event.
func _any_events(player: AnimationPlayer) -> bool:
	var root := _model_root(player)
	if root == null:
		return false
	var table: Variant = root.get_meta(EMITTERS.DETONATE_META, {})
	if not table is Dictionary:
		return false
	for clip in table:
		if not (table[clip] as PackedFloat32Array).is_empty():
			return true
	return false


# The model root that carries the clips' detonate events: the player's root node, or the nearest
# ancestor that has them.
func _model_root(player: AnimationPlayer) -> Node:
	var node: Node = player.get_node_or_null(player.root_node)
	if node == null:
		node = player.get_parent()
	while node != null:
		if node.has_meta(EMITTERS.DETONATE_META):
			return node
		node = node.get_parent()
	return null
