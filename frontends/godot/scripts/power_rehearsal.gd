# SPDX-License-Identifier: GPL-3.0-or-later
#
# Casts the Force powers that can come up in an area once behind its loading screen, so that the
# first one in play costs no more than the next (effect_rehearsal.gd does the same for the effects of
# every fight). A designed power look is a dozen materials, particle programs, ribbons and shells, made
# when the power is first cast: a frame of a tenth of a second or more on built-in graphics.
#
# Which powers: those the area's creatures and the party know (`CotoroidWorld.powers_present`), each
# look once a session. So an area with no Force user costs nothing, and a power learned or
# met later is rehearsed with the next loading screen. With the first of them come the status looks
# (what powers do to a body) and, once a lightsaber is in the area or the party's pack, its lit blade and trail.
#
# How: the real runner (fx_redesign/power_fx.gd) and the real status looks play on a stage in front of
# the camera, fed the events of a cast. The stage is a stand-in for the world and the module: each
# power has a caster and a target of its own there, all drawn with the same two bodies, so no
# look hides another's. Everything is freed again and its materials are kept (effect_rehearsal.gd
# `keep`). Presentation only: the core's world is asked for names and tables and never told anything;
# no sound. Nothing happens headless or at the original's effects tier, which has no designed looks.
extends RefCounted

const LOAD_PROFILE := preload("res://scripts/load_profile.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const REHEARSAL := preload("res://scripts/effect_rehearsal.gd")
const REGISTRY := preload("res://scripts/fx_redesign/fx_registry.gd")
const POWER_FX := preload("res://scripts/fx_redesign/power_fx.gd")
const STATUS_LOOKS := preload("res://scripts/status_looks.gd")
const SABER := preload("res://scripts/fx_combat_saber.gd")
const TWINS := preload("res://scripts/body_twins.gd")

## Game seconds a drawn frame stands for, and the beats of a cast in them: the power leaves the hand,
## its lasting effects end, and the last parts are gone.
const DT := 0.12
const RELEASE_AT := 0.2
const HOLD_ENDS_AT := 1.0
const OVER_AT := 2.6
const TICK_HZ := 60.0
## Looks on the stage at once (power_fx.gd refuses more than its MAX_LOOKS).
const AT_ONCE := 24
## Looks begun in one frame: one, or this many after a frame that was no longer than QUICK_USEC (nothing
## to compile: a later session, whose shaders are on the disk).
const TOGETHER := 3
const QUICK_USEC := 25000
## Where caster and target stand from the middle of the stage, metres, and the stage's floor under it.
const APART := 1.5
const FLOOR := -1.0
## The status looks' creatures are numbered from here, a creature for each.
const STATUS_FROM := 1000

## "tier:family:look" of the looks rehearsed in this session, and "tier" of the status looks and the blade.
static var _done := {}


## Lets the next loading screen rehearse again (fx_caches.gd).
static func release() -> void:
	_done.clear()


## The powers to rehearse now: one `spells.2da` row for each look not rehearsed yet that someone in
## `world` can cast.
static func wanted(world: Object) -> Array:
	if DisplayServer.get_name() == "headless":
		return []
	return new_powers(world)


## `wanted` whatever draws the picture (the smoke test).
static func new_powers(world: Object) -> Array:
	var out: Array = []
	if not MODERN_FX.redesign() or world == null or not world.has_method("powers_present"):
		return out
	var seen := {}
	for spell in world.powers_present():
		var key := _look_key(str(world.spell_constant_name(spell)))
		if key != "" and not _done.has(key) and not seen.has(key):
			seen[key] = true
			out.append(int(spell))
	return out


## Whether a lit blade is still to be rehearsed.
static func wants_saber() -> bool:
	return DisplayServer.get_name() != "headless" and MODERN_FX.at_least(MODERN_FX.LOW) and not _done.has("%d:saber" % MODERN_FX.tier)


static func _look_key(power_name: String) -> String:
	if power_name == "":
		return ""
	var info := REGISTRY.power_look_of(power_name)
	return "" if info.is_empty() else "%d:%s:%s" % [MODERN_FX.tier, info.family.id(), info.look]


## Rehearses `powers` (from `wanted`) under `scene` on two `bodies` (models of their own, freed here),
## and the blade of `saber` (a weapon model of its own, freed here, or null). `told` is called with the share done, 0 to 1.
static func run(scene: Node, world: Object, powers: Array, bodies: Array, saber: Node3D, told := Callable()) -> void:
	var camera := scene.get_viewport().get_camera_3d()
	if camera == null or bodies.size() < 2 or (powers.is_empty() and saber == null):
		for node in bodies + [saber]:
			if node != null:
				node.free()
		return
	var started := LOAD_PROFILE.begin()
	var at := camera.global_position - camera.global_basis.z * REHEARSAL.DISTANCE + camera.global_basis.y * FLOOR
	var stage := open_stage(scene, world, powers, bodies, saber, Transform3D(Basis(Vector3.UP, camera.global_rotation.y), at))
	var tree := scene.get_tree()
	while is_instance_valid(stage) and stage.step():
		if told.is_valid():
			told.call(stage.share())
		await tree.process_frame
	if is_instance_valid(stage):
		stage.clear()
		stage.queue_free()
	LOAD_PROFILE.end("power_rehearsal", started)


## The stage of `run`, at `place` under `scene`. What it shows counts as rehearsed from here on.
static func open_stage(scene: Node, world: Object, powers: Array, bodies: Array, saber: Node3D, place: Transform3D) -> Stage:
	for spell in powers:
		_done[_look_key(str(world.spell_constant_name(spell)))] = true
	var status_key := "%d:status" % MODERN_FX.tier
	var with_status: bool = not powers.is_empty() and not _done.has(status_key)
	if with_status:
		_done[status_key] = true
	if saber != null:
		_done["%d:saber" % MODERN_FX.tier] = true
	var stage := Stage.new()
	scene.add_child(stage)
	stage.build(world, powers, bodies, saber, with_status, place)
	return stage


## The stage: a stand-in module, a stand-in world and the two real runners between them.
class Stage extends Node3D:
	var world: StageWorld
	var actors: StageModule
	var power: Node
	var status: Node
	var _saber: Node3D
	var _blade := {}
	var _queue: Array = []
	var _playing: Array = []     # {spell, action, age, released, ended}
	var _total := 0
	var _started := 0
	var _clock := 0.0
	var _last_usec := 0
	var _status_ends := -1.0

	func build(core_world: Object, powers: Array, bodies: Array, saber: Node3D, with_status: bool, place: Transform3D) -> void:
		name = "PowerRehearsal"
		# The tree is paused under the loading screen; the particles must run to be compiled.
		process_mode = Node.PROCESS_MODE_ALWAYS
		top_level = true
		global_transform = place
		world = StageWorld.new()
		world.real = core_world
		add_child(world)
		actors = StageModule.new()
		add_child(actors)
		for i in 2:
			var body: Node3D = bodies[i]
			actors.add_child(body)
			body.position = Vector3(APART * (-1.0 if i == 0 else 1.0), 0.0, 0.0)
			actors.bodies.append(body)
			world.places.append(body.global_position)
		power = POWER_FX.new()
		add_child(power)
		power.set_process(false)
		power.setup(world, actors)
		# Many casts at once are over the caps of the lights and the bent air; that is no news here.
		power._warned = {"distortion_fallback": true, "particles_refused": true}
		power.lights._warned = true
		status = STATUS_LOOKS.new()
		add_child(status)
		status.set_process(false)
		status.setup(world, actors)
		status.power = power
		_queue = powers.duplicate()
		_total = maxi(_queue.size(), 1)
		if with_status:
			var n := STATUS_FROM
			for look in STATUS_LOOKS.STYLES:
				world.looks.append({"index": n, "look": look, "permanent": true, "ticks_left": 0})
				n += 1
			_status_ends = HOLD_ENDS_AT
		_saber = saber
		if saber != null:
			add_child(saber)
			saber.position = Vector3(0.0, 1.0, 0.0)
			_blade = SABER.attach(saber)

	func share() -> float:
		return float(_started) / float(_total)

	## One frame of the show; false when it is over.
	func step() -> bool:
		_clock += DT
		var now := Time.get_ticks_usec()
		var together := TOGETHER if _last_usec > 0 and now - _last_usec <= QUICK_USEC else 1
		_last_usec = now
		while together > 0 and not _queue.is_empty() and _playing.size() < AT_ONCE:
			together -= 1
			_start(int(_queue.pop_front()))
		for n in range(_playing.size() - 1, -1, -1):
			var cast: Dictionary = _playing[n]
			cast["age"] = float(cast.age) + DT
			if not bool(cast.released) and float(cast.age) >= RELEASE_AT:
				cast["released"] = true
				_land(cast)
			elif not bool(cast.ended) and float(cast.age) >= HOLD_ENDS_AT:
				cast["ended"] = true
				_end(cast)
			elif float(cast.age) >= OVER_AT:
				_playing.remove_at(n)
		power.step(DT)
		if _status_ends >= 0.0 and _clock >= _status_ends:
			_status_ends = -1.0
			world.looks = []
			status.ingest([{"EffectRemoved": {}}])
		status.step(DT)
		if not _blade.is_empty():
			# It sweeps, so that its trail shows.
			_saber.rotation.z = _clock * 8.0
			SABER.update(_blade, true, DT, false)
		_keep()
		return not (_queue.is_empty() and _playing.is_empty() and _clock >= OVER_AT)

	# Keeps what is drawn now: the runners' own nodes, the blade, and the shells the looks hang beside the bodies' meshes.
	func _keep() -> void:
		REHEARSAL.keep(power)
		REHEARSAL.keep(status)
		if _saber != null:
			REHEARSAL.keep(_saber)
		for node in actors.find_children("*", "MeshInstance3D", true, false):
			if TWINS.is_twin(node):
				REHEARSAL.keep_node(node)

	func _start(spell: int) -> void:
		var action := _started
		_started += 1
		_playing.append({"spell": spell, "action": action, "age": 0.0, "released": false, "ended": false})
		power.ingest([{"CastStarted": {"tick": 0, "action": action, "caster": _id(action * 2), "target": _id(action * 2 + 1),
			"spell": spell, "impact_tick": int(RELEASE_AT * TICK_HZ), "end_tick": int(HOLD_ENDS_AT * TICK_HZ)}}])

	# The power lands: on its target and, for the powers a caster uses on the party, on the caster.
	func _land(cast: Dictionary) -> void:
		var action := int(cast.action)
		var events: Array = [{"CastCompleted": {"action": action}}]
		for i in 2:
			events.append({"EffectApplied": {"tick": 0, "effect": action * 2 + i, "spell": cast.spell, "creator": _id(action * 2),
				"target": _id(action * 2 + i), "kind": "Visual", "values": [], "duration": "Permanent"}})
		events.append({"Damaged": {"target": _id(action * 2 + 1), "source": _id(action * 2), "cause": "Effect"}})
		power.ingest(events)

	func _end(cast: Dictionary) -> void:
		var action := int(cast.action)
		power.ingest([{"EffectRemoved": {"effect": action * 2}}, {"EffectRemoved": {"effect": action * 2 + 1}}])

	func _id(entity: int) -> Dictionary:
		return {"index": entity, "generation": 0}

	func clear() -> void:
		power.reset()
		status.reset()
		SABER.detach(_blade)
		_blade = {}


## What the runners ask of a world: every creature lives, casters stand on one mark and targets on the
## other; names and tables come from the real one.
class StageWorld extends Node:
	var real: Object
	var places: Array = []
	var looks: Array = []

	func entity_alive(i: int) -> bool:
		return i >= 0

	func entity_index_for_id(index: int, _generation: int) -> int:
		return index

	func entity_index_for_slot(slot: int) -> int:
		return slot

	func interpolated_position(i: int) -> Vector3:
		return places[posmod(i, 2)]

	func audio_clock_held() -> bool:
		return false

	func status_looks() -> Array:
		return looks

	func core_point_m(x: int, y: int, z: int) -> Vector3:
		return real.core_point_m(x, y, z) if real.has_method("core_point_m") else Vector3(x, z, -y) / 1000.0

	func spell_constant_name(spell: int) -> String:
		return str(real.spell_constant_name(spell))

	func spell_side(spell: int) -> String:
		return str(real.spell_side(spell)) if real.has_method("spell_side") else "universal"

	func power_phase_ticks(spell: int) -> Dictionary:
		return real.power_phase_ticks(spell) if real.has_method("power_phase_ticks") else {}

	func power_area(spell: int) -> Dictionary:
		return real.power_area(spell) if real.has_method("power_area") else {}

	func visual_effect_name(effect: int) -> String:
		return str(real.visual_effect_name(effect)) if real.has_method("visual_effect_name") else ""

	func visual_effects_named(effect_name: String) -> PackedInt64Array:
		return real.visual_effects_named(effect_name) if real.has_method("visual_effects_named") else PackedInt64Array()

	func visual_effect_phases(effect: int, size: int) -> Dictionary:
		return real.visual_effect_phases(effect, size) if real.has_method("visual_effect_phases") else {}

	func effect_texture_path(resref: String) -> String:
		return str(real.effect_texture_path(resref)) if real.has_method("effect_texture_path") else ""


class StageModule extends Node3D:
	var bodies: Array = []

	func get_entity_node(i: int) -> Node3D:
		return bodies[posmod(i, 2)]

	func get_entity_weapon_node(_i: int, _left: bool) -> Node3D:
		return null
