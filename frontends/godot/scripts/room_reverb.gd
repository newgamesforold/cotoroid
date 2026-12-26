# SPDX-License-Identifier: GPL-3.0-or-later
#
# Room reverb. Every room of an area names an acoustic
# environment (`EnvAudio`, one of the 26 EAX environments); the Rust adapter
# (`crates/cotoroid-frontend/src/room_reverb.rs`) maps it to the parameters of a Godot
# `AudioEffectReverb`. This node keeps one such effect on the SFX bus and one on the Voice bus,
# asks `world.entity_room_reverb(leader)` a few times a second, and glides the effects' parameters
# to the room the party leader stands in over GLIDE_SECONDS, so a room change is a cross-fade and
# never a click. The effects are adds-on: the dry signal stays at full level.
#
# Provisional (not yet checked against the original game): the whole mapping from the EAX figures to
# Godot's reverb, the wet levels, the half share of the Voice bus (dialogue and creature lines),
# and the glide time. Presentation only: nothing here reaches the core, a snapshot or a save.
#
# No silent failures: a poll that cannot name an environment is counted (`counts`), and an
# `EnvAudio` outside the 26 EAX environments is warned about once per value; the listener then
# keeps the environment it had.
extends RefCounted

const BUSES := ["SFX", "Voice"]
## The Voice bus carries conversation voice-over too, which the original plays dry; it gets half.
const VOICE_SHARE := 0.5
## Parameters interpolate linearly over 1.0 s, each frame's dt clamped to 0.1 s.
const GLIDE_SECONDS := 1.0
const MAX_DT := 0.1
const POLL_SECONDS := 0.2
const META := "room_reverb_effect"

## 0..1 scale on the wet level, for a future setting. 0 mutes the reverb without removing it.
var strength := 1.0
## The environment the effects glide to (-1 before any room is known).
var current_env := -1
## The `AmbientScale` of the room the leader stands in (1.0 until a room is known).
var ambient_scale_target := 1.0
var counts := {"changes": 0, "no_world": 0, "no_entity": 0, "off_mesh": 0, "no_room": 0, "unknown_env": 0}

var _world: Object
var _effects := {}
var _from := {}
var _target := {}
var _shown := {}
var _glide := 1.0
var _since_poll := 0.0
var _warned := {}


func setup(core_world: Object) -> void:
	_world = core_world
	for bus in BUSES:
		var effect := _effect_for(bus)
		if effect != null:
			_effects[bus] = effect
	_shown = {"room_size": 0.5, "damping": 0.5, "predelay_msec": 20.0, "spread": 1.0, "wet": 0.0}
	_from = _shown.duplicate()
	_target = _shown.duplicate()
	_apply(_shown)


## A new module or a loaded save: forget the room (the next poll names the new one) and fade out
## until it does. The effects stay on their buses.
func reset() -> void:
	current_env = -1
	ambient_scale_target = 1.0
	_since_poll = POLL_SECONDS
	_from = _shown.duplicate()
	_target = _shown.duplicate()
	_target["wet"] = 0.0
	_glide = 0.0


func update(delta: float) -> void:
	if _world == null:
		return
	_since_poll += delta
	if _since_poll >= POLL_SECONDS:
		_since_poll = 0.0
		_poll()
	if _glide < 1.0:
		_glide = minf(_glide + minf(delta, MAX_DT) / GLIDE_SECONDS, 1.0)
		var eased := _glide
		for key in _target:
			_shown[key] = lerpf(float(_from[key]), float(_target[key]), eased)
		_apply(_shown)


## The wet level now on `bus` (tests).
func wet_on(bus: String) -> float:
	var effect: AudioEffectReverb = _effects.get(bus)
	return effect.wet if effect != null else -1.0


## The effect of `bus` (tests); null without the bus.
func effect_of(bus: String) -> AudioEffectReverb:
	return _effects.get(bus)


## Runs one poll now (tests).
func poll_now() -> void:
	_poll()


## Jumps the glide to its end (tests).
func finish_glide() -> void:
	_glide = 1.0
	for key in _target:
		_shown[key] = _target[key]
	_apply(_shown)


func _poll() -> void:
	var leader := int(_world.leader_index())
	if leader < 0:
		counts["no_entity"] += 1
		return
	var room: Dictionary = _world.entity_room_reverb(leader)
	# The room's AmbientScale, read whether or not its environment is known.
	if room.has("ambient_scale"):
		ambient_scale_target = float(room.ambient_scale)
	if not bool(room.get("ok", false)):
		var reason := str(room.get("reason", "no_world"))
		if counts.has(reason):
			counts[reason] += 1
		if reason == "unknown_env":
			var value := int(room.get("env", -1))
			if not _warned.has(value):
				_warned[value] = true
				push_warning("room reverb: EnvAudio %d is not an EAX environment (0 to 25); the reverb stays as it was" % value)
		return
	var env := int(room.get("env", -1))
	if env == current_env:
		return
	current_env = env
	counts["changes"] += 1
	_from = _shown.duplicate()
	_target = {
		"room_size": float(room.get("room_size", 0.5)),
		"damping": float(room.get("damping", 0.5)),
		"predelay_msec": float(room.get("predelay_msec", 20.0)),
		"spread": float(room.get("spread", 1.0)),
		"wet": float(room.get("wet", 0.0)),
	}
	_glide = 0.0


func _apply(params: Dictionary) -> void:
	for bus in _effects:
		var effect: AudioEffectReverb = _effects[bus]
		effect.room_size = float(params.room_size)
		effect.damping = float(params.damping)
		effect.predelay_msec = float(params.predelay_msec)
		effect.spread = float(params.spread)
		effect.dry = 1.0
		var share := VOICE_SHARE if bus == "Voice" else 1.0
		effect.wet = clampf(float(params.wet) * strength * share, 0.0, 1.0)


## The reverb this node put on `bus` earlier (setup twice must not stack two), else a new one.
func _effect_for(bus: String) -> AudioEffectReverb:
	var index := AudioServer.get_bus_index(bus)
	if index < 0:
		push_warning("room reverb: bus %s is missing; no reverb there" % bus)
		return null
	for i in AudioServer.get_bus_effect_count(index):
		var existing := AudioServer.get_bus_effect(index, i)
		if existing is AudioEffectReverb and existing.has_meta(META):
			return existing
	var effect := AudioEffectReverb.new()
	effect.set_meta(META, true)
	effect.dry = 1.0
	effect.wet = 0.0
	AudioServer.add_bus_effect(index, effect)
	return effect
