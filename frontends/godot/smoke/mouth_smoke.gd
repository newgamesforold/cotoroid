# SPDX-License-Identifier: GPL-3.0-or-later

# Smoke and regression test of lip sync (ADR-0034, amendment 3: v0.2.0). Drives the
# live MouthSync controller through its events and frames against synthetic speakers and reads the
# real SkeletonModifier3D, Node3D and glow outputs:
#
# - binding: creatures and the player bind; placeables, doors, the dead and the absent do not; a
#   model with neither the 16 poses nor a talk glow does not; head and body are both recipients
# - the phase runs on frame time from zero, whatever the voice does; a held clock freezes it
# - (v0.3.0) at the LIP's length the last shape holds and the mouth fades over 0.5 s (dt / 0.5; v0.4.1)
# - a voiced conversation line waits for its voice to play; without one it starts after the wait
# - advance, reply, skip and end release over the talk transition time (0: one update)
# - a one-line DLG bark starts at once and its natural end does not release it
# - a BarkString moves the mouth; a second bark of the same speaker replaces it
# - a shape byte above 15 shows pose 15, through the native sampler
# - a droid's talk glow reaches mesh_fx as a weighted colour
# - Enhanced: the poses are read at the artists' keys, the phase follows the voice that is heard, and the
#   mouth shuts in the pauses of a real decoded sound
# - restoring a save restarts a speaking line's mouth from zero; a module change cuts everything

extends Node

const MOUTH_SYNC := preload("res://scripts/mouth_sync.gd")
const MESH_FX := preload("res://scripts/mesh_fx.gd")

class MockAudioFrontend extends Node:
	var playing := true
	var paused := false
	var node := -1
	var heard := -1.0
	var stream: AudioStream = null

	func voice_line_node() -> int:
		return node if playing else -1

	func get_voice_playback_time() -> float:
		return heard

	func voice_stream(_resref: String) -> AudioStream:
		return stream

	func is_voice_playing() -> bool:
		return playing

	func is_voice_paused() -> bool:
		return paused


class MockModule extends Node:
	var head_player: AnimationPlayer = null
	var body_player: AnimationPlayer = null

	func get_entity_head_player(_i: int) -> AnimationPlayer:
		return head_player

	func get_entity_body_player(_i: int) -> AnimationPlayer:
		return body_player


class MockWorld extends Node:
	var _native: CotoroidWorld
	var entity_kind_override := "creature"
	var entity_alive_override := true
	var dialogue_state := {}
	## What the voice says, and what is found in it instead of what the native world finds.
	var text := ""
	var said := {}
	var is_heard := true
	## Whether the mouth of a voice came with the program.
	var knows := false
	## resref -> prepared LIP; anything else is the default two-key LIP.
	var lips := {}

	func _init(native: CotoroidWorld) -> void:
		_native = native

	func entity_alive(_idx: int) -> bool:
		return entity_alive_override

	func entity_kind(_idx: int) -> String:
		return entity_kind_override

	func entity_index_for_id(idx: int, _gen: int) -> int:
		return idx

	func prepare_lip(candidates: PackedStringArray) -> Dictionary:
		if candidates.is_empty() or candidates[0] == "missing":
			return {}
		if lips.has(candidates[0]):
			return lips[candidates[0]]
		return {
			"resref": candidates[0],
			"length_seconds": 1.0,
			"times": PackedFloat32Array([0.0, 1.0]),
			"shapes": PackedByteArray([4, 8]),
		}

	func sample_lip(times: PackedFloat32Array, shapes: PackedByteArray, time: float) -> Dictionary:
		return _native.sample_lip(times, shapes, time)

	func keyed_lip_time(shape: int, length: float) -> float:
		return _native.keyed_lip_time(shape, length)

	func follow_voice(phase: float, delta: float, heard: float) -> float:
		return _native.follow_voice(phase, delta, heard)

	func entity_head(_idx: int) -> String:
		return ""

	func entity_model(_idx: int) -> String:
		return ""

	func model_path(_model: String) -> String:
		return ""

	func voice_text(_strref: int, _embedded: bool) -> String:
		return text

	func hear_voice(key: String, frames: PackedVector2Array, rate: int, own: String, files: PackedStringArray) -> void:
		_native.hear_voice(key, frames, rate, own, files)

	func know_voice(_key: String, _voice: String, _files: PackedStringArray) -> bool:
		return knows

	func heard_voice(key: String) -> Dictionary:
		if not is_heard:
			return {}
		return said if not said.is_empty() else _native.heard_voice(key)

	## A line that may be spoken soon, named once, and whether the world stands still for one.
	var ahead := {}
	var is_awaited := false

	func voice_ahead() -> Dictionary:
		var line := ahead
		ahead = {}
		return line

	func await_voice(awaits: bool) -> void:
		is_awaited = awaits

	func forget_voices() -> void:
		if is_instance_valid(_native):   # freed before the scene at the end
			_native.forget_voices()

	## A mouth for the head only.
	func mouth_pose(_key: String, part: int, seconds: float) -> Dictionary:
		return {"jaw": Vector3(0.0, 10.0 + seconds, 0.0)} if part == 0 and not said.is_empty() else {}

	func shut_lip_in_pauses(times: PackedFloat32Array, shapes: PackedByteArray, pauses: PackedVector2Array) -> Dictionary:
		return _native.shut_lip_in_pauses(times, shapes, pauses)

	func audio_presentation_json() -> String:
		return JSON.stringify(dialogue_state)


var _native_world: CotoroidWorld
var _world: MockWorld
var _audio: MockAudioFrontend
var _mod: MockModule
var _mouth: MouthSync
var _frames := 0


func _ready() -> void:
	_native_world = CotoroidWorld.new()
	_world = MockWorld.new(_native_world)
	add_child(_world)
	_audio = MockAudioFrontend.new()
	add_child(_audio)
	_mod = MockModule.new()
	add_child(_mod)
	_mouth = MOUTH_SYNC.new()
	add_child(_mouth)
	_mouth.setup(_world, _audio, _mod)
	# Driven by hand below, one frame at a time.
	_mouth.set_process(false)


func _process(_delta: float) -> void:
	_frames += 1
	if _frames == 1:
		_test_sample_lip()
		_test_binding()
		_test_frame_clock_and_backends()
		_test_natural_release()
		_test_explicit_release()
		_test_silent_node_keeps_the_mouth_while_the_voice_runs()
		_test_release_overrun()
		_test_voice_wait()
		_test_dlg_bark()
		_test_barkstring()
		_test_shape_clamp()
		_test_head_and_body()
		_test_droid_glow()
		_test_enhanced_poses()
		_test_enhanced_clock()
		_test_enhanced_pauses()
		_test_enhanced_said()
		_test_enhanced_ahead()
		_test_enhanced_known()
		_test_restore_and_module_change()
		_mouth.cut()
	elif _frames == 2:
		print("MOUTH_SMOKE_OK")
		_native_world.free()
		get_tree().quit(0)


# ---------------------------------------------------------------- fixtures

func _pose_animation(bone_pos: Vector3, node_pos: Vector3, node_rot: Quaternion) -> Animation:
	var anim := Animation.new()
	anim.length = 1.0 / 60.0
	var t_bone := anim.add_track(Animation.TYPE_POSITION_3D)
	anim.track_set_path(t_bone, NodePath("Skeleton3D:jaw"))
	anim.position_track_insert_key(t_bone, 0.0, bone_pos)
	var t_node := anim.add_track(Animation.TYPE_POSITION_3D)
	anim.track_set_path(t_node, NodePath("Part"))
	anim.position_track_insert_key(t_node, 0.0, node_pos)
	var t_rot := anim.add_track(Animation.TYPE_ROTATION_3D)
	anim.track_set_path(t_rot, NodePath("Part"))
	anim.rotation_track_insert_key(t_rot, 0.0, node_rot)
	return anim


## A speaker: a skeleton with a `jaw` bone and a `Part` node, the 16 poses (jaw y = -0.01 s, Part
## z = -0.02 s), a base clip moving Part, and optionally a `talk` clip with a transition time.
func _speaker(transition := -1.0) -> Dictionary:
	var root := Node3D.new()
	root.name = "SpeakerRoot"
	add_child(root)
	var skel := Skeleton3D.new()
	skel.name = "Skeleton3D"
	root.add_child(skel)
	skel.add_bone("jaw")
	skel.set_bone_rest(0, Transform3D.IDENTITY)
	var part := Node3D.new()
	part.name = "Part"
	part.position = Vector3(1, 2, 3)
	root.add_child(part)
	var player := AnimationPlayer.new()
	player.name = "AnimationPlayer"
	root.add_child(player)
	var lib := AnimationLibrary.new()
	for s in 16:
		lib.add_animation("__cotoroid_lip_pose_%02d" % s, _pose_animation(Vector3(0.0, -0.01 * s, 0.0), Vector3(0.0, 0.0, -0.02 * s), Quaternion(Vector3.UP, 0.05 * s)))
	var base := Animation.new()
	base.length = 1.0
	base.loop_mode = Animation.LOOP_LINEAR
	var t := base.add_track(Animation.TYPE_POSITION_3D)
	base.track_set_path(t, NodePath("Part"))
	base.position_track_insert_key(t, 0.0, Vector3(1, 2, 3))
	base.position_track_insert_key(t, 1.0, Vector3(2, 2, 3))
	lib.add_animation("base", base)
	if transition >= 0.0:
		var talk := Animation.new()
		talk.length = 0.5
		talk.set_meta("kotor_transition", transition)
		lib.add_animation("talk", talk)
	player.add_animation_library("", lib)
	player.play("base")
	return {"root": root, "skel": skel, "part": part, "player": player}


func _jaw_y(fixture: Dictionary, session: Object) -> float:
	var r: Object = session.recipients[0]
	r.modifier._process_modification_with_delta(0.016)
	return (fixture.skel as Skeleton3D).get_bone_pose_position(0).y


func _step(dt: float) -> void:
	_mouth._process(dt)


func _entered(conversation: int, voice: String, lip := "synth_lip") -> String:
	return JSON.stringify([{"DialogueNodeEntered": {
		"conversation": conversation,
		"speaker": {"index": 0, "generation": 1},
		"voice_resref": voice,
		"lip_resrefs": [lip],
		"text": {"strref": 1, "embedded": false},
	}}])


func _started(conversation: int, kind: String) -> String:
	return JSON.stringify([{"DialogueStarted": {"conversation": conversation, "kind": kind}}])


func _reset_mocks() -> void:
	_mouth.cut()
	_audio.playing = true
	_audio.paused = false
	_audio.node = -1
	_audio.heard = -1.0
	_audio.stream = null
	_world.said = {}
	_world.is_heard = true
	_world.knows = false
	_mouth.enhanced_setting = Callable()
	_world.entity_kind_override = "creature"
	_world.entity_alive_override = true
	_world.lips = {}
	_mod.head_player = null
	_mod.body_player = null


# ---------------------------------------------------------------- tests

## Gives a speaker's `talk` clip a jaw keyed as the heads are: shape s at s / 30 s, here y = s.
func _key_talk(fixture: Dictionary) -> void:
	var talk: Animation = (fixture.player as AnimationPlayer).get_animation("talk")
	var t := talk.add_track(Animation.TYPE_POSITION_3D)
	talk.track_set_path(t, NodePath("Skeleton3D:jaw"))
	for s in 16:
		talk.position_track_insert_key(t, s / 30.0, Vector3(0.0, float(s), 0.0))


func _enhance() -> void:
	_mouth.enhanced_setting = func() -> bool: return true


func _test_enhanced_poses() -> void:
	_reset_mocks()
	var f := _speaker(0.0)
	_key_talk(f)
	_mod.head_player = f.player
	_mouth._on_step_events(_entered(1, ""))
	_step(0.0)
	assert(is_equal_approx(_jaw_y(f, _mouth.session_of(0)), -0.04))   # Original: the baked pose
	_mouth.cut()
	_enhance()
	_mouth._on_step_events(_entered(1, ""))
	_step(0.0)
	assert(absf(_jaw_y(f, _mouth.session_of(0)) - 4.0) < 0.001)
	# Part is no track of this `talk`: its baked pose stays.
	assert(is_equal_approx((f.part as Node3D).position.z, -0.08))
	_mouth.cut()
	f.root.queue_free()


func _test_enhanced_clock() -> void:
	_reset_mocks()
	_enhance()
	var f := _speaker(0.0)
	_mod.head_player = f.player
	var line: Array = JSON.parse_string(_entered(1, "synth_voice"))
	line[0].DialogueNodeEntered.node = 7
	_audio.node = 7
	_audio.heard = 0.0
	_mouth._on_step_events(JSON.stringify(line))
	_step(0.1)
	_step(0.1)
	assert(is_zero_approx(_mouth.session_of(0).phase))   # playing, but nothing heard yet
	_audio.heard = 0.5
	_step(0.1)
	assert(is_equal_approx(_mouth.session_of(0).phase, 0.5))
	# Another line's voice, or none, is not followed.
	_audio.node = 8
	_step(0.1)
	assert(is_equal_approx(_mouth.session_of(0).phase, 0.6))
	_mouth.cut()
	f.root.queue_free()


func _test_enhanced_pauses() -> void:
	_reset_mocks()
	_enhance()
	var f := _speaker(0.0)
	_mod.head_player = f.player
	# A second of tone, a second of silence, a second of tone.
	var data := PackedByteArray()
	data.resize(3 * 22050 * 2)
	for i in 3 * 22050:
		var on := i < 22050 or i >= 2 * 22050
		data.encode_s16(i * 2, int(12000.0 * sin(i * 0.2)) if on else 0)
	var wav := AudioStreamWAV.new()
	wav.format = AudioStreamWAV.FORMAT_16_BITS
	wav.mix_rate = 22050
	wav.data = data
	_audio.stream = wav
	_world.lips["long_lip"] = {
		"resref": "long_lip", "length_seconds": 3.0,
		"times": PackedFloat32Array([0.0, 1.5, 3.0]), "shapes": PackedByteArray([4, 2, 8]),
	}
	_mouth._on_step_events(_entered(1, "synth_voice", "long_lip"))
	var session: Object = _mouth.session_of(0)
	for i in 200:
		if _mouth._decoding.is_empty() and _mouth._hearing.is_empty():
			break
		OS.delay_msec(10)
		_mouth._collect_voices()
	assert(session.shapes == PackedByteArray([4, 11, 11, 8]))
	assert(absf(session.times[1] - 1.04) < 0.03 and absf(session.times[2] - 1.86) < 0.03)
	# Known by now: the next line with that voice has them at once.
	_mouth._on_step_events(_entered(1, "synth_voice", "long_lip"))
	assert(_mouth.session_of(0).shapes.size() == 4 and _mouth._decoding.is_empty())
	_mouth.cut()
	f.root.queue_free()

# A line whose words were found in its voice does not use its LIP, and needs none.
func _test_enhanced_said() -> void:
	for lip in ["synth_lip", "missing"]:
		_reset_mocks()
		_enhance()
		_world.said = {"said": true, "length": 2.0, "pauses": PackedVector2Array()}
		var wav := AudioStreamWAV.new()
		wav.format = AudioStreamWAV.FORMAT_16_BITS
		wav.mix_rate = 22050
		wav.data = PackedByteArray()
		wav.data.resize(2000)
		_audio.stream = wav
		var f := _speaker(0.0)
		_mod.head_player = f.player
		_world.is_heard = false
		_mouth._on_step_events(_entered(1, "said_voice", lip))
		var session: Object = _mouth.session_of(0)
		assert(session != null and session.listening)
		_step(0.1)
		_step(0.5)
		_step(2.0 if lip == "missing" else 0.1)
		assert(_mouth.session_of(0) == session)   # it waits for the voice, however long
		session.phase = 0.5
		_world.is_heard = true
		for i in 200:
			if not session.listening:
				break
			OS.delay_msec(10)
			_mouth._collect_voices()
		assert(session.said and is_equal_approx(session.length, 2.0))
		_step(0.5)
		assert(absf(_jaw_y(f, session) - 11.0) < 0.001)
		_step(1.5)
		assert(session.state == MouthSync.State.NATURAL)
		_step(0.6)
		assert(_mouth.session_of(0) == null)
		_mouth.reset()
		f.root.queue_free()


# A line that was listened to before it is heard moves the mouth from its first moment, and for another the world waits
# until it is known, but not for long.
func _test_enhanced_ahead() -> void:
	for how in ["ahead", "late", "never"]:
		_reset_mocks()
		_enhance()
		_world.text = "Hello there."
		_world.said = {"said": true, "length": 2.0, "pauses": PackedVector2Array()}
		var wav := AudioStreamWAV.new()
		wav.format = AudioStreamWAV.FORMAT_16_BITS
		wav.mix_rate = 22050
		wav.data = PackedByteArray()
		wav.data.resize(2000)
		_audio.stream = wav
		var f := _speaker(0.0)
		_mod.head_player = f.player
		var ready: int = _mouth.counts.ready
		if how == "ahead":
			_world.ahead = {"voice": "said_voice", "entity": 0, "strref": 1, "embedded": false}
			_mouth._process(0.01)
			assert(not _mouth._decoding.is_empty())
			for i in 200:
				if not _mouth._heard.is_empty():
					break
				OS.delay_msec(10)
				_mouth._process(0.01)
		_world.is_heard = how != "never"
		_mouth._on_step_events(_entered(1, "said_voice", "synth_lip"))
		var session: Object = _mouth.session_of(0)
		if how == "ahead":
			assert(session.said and session.joined == 1.0 and not _world.is_awaited)
			assert(_mouth.counts.ready == ready + 1)
		else:
			assert(session.listening and _world.is_awaited)
			_mouth._process(0.1)
			if how == "never":
				assert(_world.is_awaited)
				_mouth._process(0.1)
				assert(session.listening)
			else:
				for i in 200:
					if session.said:
						break
					OS.delay_msec(10)
					_mouth._process(0.0)
				assert(session.said and session.joined > 0.0)
			assert(not _world.is_awaited)
		_world.is_heard = true
		_mouth.reset()
		f.root.queue_free()


# The mouth of a voice that came with the program is there at once, and the voice is not even decoded. One that is known
# but cannot be shown by these heads is listened to after all.
func _test_enhanced_known() -> void:
	for is_ahead in [true, false]:
		_reset_mocks()
		_enhance()
		_world.knows = true
		_world.text = ""
		_world.said = {"said": true, "length": 2.0, "pauses": PackedVector2Array()}
		var f := _speaker(0.0)
		_mod.head_player = f.player
		if is_ahead:
			_world.ahead = {"voice": "said_voice", "entity": 0, "strref": 1, "embedded": false}
			_mouth._process(0.01)
			assert(_mouth._decoding.is_empty() and _mouth._heard.size() == 1)
		_mouth._on_step_events(_entered(1, "said_voice", "synth_lip"))
		var session: Object = _mouth.session_of(0)
		assert(session.said and session.joined == 1.0 and not _world.is_awaited)
		_mouth.reset()
		f.root.queue_free()
	_reset_mocks()
	_enhance()
	_world.knows = true
	_world.said = {"unknown": true}
	var wav := AudioStreamWAV.new()
	wav.format = AudioStreamWAV.FORMAT_16_BITS
	wav.mix_rate = 22050
	wav.data = PackedByteArray()
	wav.data.resize(2000)
	_audio.stream = wav
	var f := _speaker(0.0)
	_mod.head_player = f.player
	_mouth._on_step_events(_entered(1, "said_voice", "synth_lip"))
	assert(_mouth._decoding.size() == 1 and _mouth.session_of(0).listening)
	_mouth.reset()
	f.root.queue_free()


func _test_sample_lip() -> void:
	var times := PackedFloat32Array([0.0, 0.5, 1.0])
	var shapes := PackedByteArray([0, 4, 8])
	var s0: Dictionary = _native_world.sample_lip(times, shapes, 0.0)
	assert(s0.left_shape == 0 and s0.right_shape == 0 and is_zero_approx(s0.blend))
	var mid: Dictionary = _native_world.sample_lip(times, shapes, 0.25)
	assert(mid.left_shape == 0 and mid.right_shape == 4 and is_equal_approx(mid.blend, 0.5))
	var past: Dictionary = _native_world.sample_lip(times, shapes, 1.5)
	assert(past.left_shape == 8 and past.right_shape == 8 and is_zero_approx(past.blend))
	# The research example: keys 0, 0.5, 0.5, 1 with shapes 0, 4, 12, 15.
	var dup_t := PackedFloat32Array([0.0, 0.5, 0.5, 1.0])
	var dup_s := PackedByteArray([0, 4, 12, 15])
	var at: Dictionary = _native_world.sample_lip(dup_t, dup_s, 0.5)
	assert(at.left_shape == 4 and at.right_shape == 4 and is_zero_approx(at.blend))
	var after: Dictionary = _native_world.sample_lip(dup_t, dup_s, 0.75)
	assert(after.left_shape == 12 and after.right_shape == 15 and is_equal_approx(after.blend, 0.5))


func _test_binding() -> void:
	_reset_mocks()
	var f := _speaker()
	_mod.head_player = f.player
	var lip: Dictionary = _world.prepare_lip(PackedStringArray(["synth_lip"]))
	var id := {"index": 0, "generation": 1}
	assert(_mouth._bind(0, id, lip) != null)
	_world.entity_kind_override = "player"
	assert(_mouth._bind(0, id, lip) != null)
	assert(_mouth._sessions.size() == 1)   # the same speaker's second line replaces the first
	_mouth.cut()
	for kind in ["placeable", "door"]:
		_world.entity_kind_override = kind
		assert(_mouth._bind(0, id, lip) == null)
	_world.entity_kind_override = "creature"
	_world.entity_alive_override = false
	assert(_mouth._bind(0, id, lip) == null)
	_world.entity_alive_override = true
	assert(_mouth._bind(-1, id, lip) == null)
	# Poses missing and no talk glow: nothing to move.
	var broken := AnimationPlayer.new()
	add_child(broken)
	var lib := AnimationLibrary.new()
	for s in 15:
		lib.add_animation("__cotoroid_lip_pose_%02d" % s, Animation.new())
	broken.add_animation_library("", lib)
	_mod.head_player = broken
	assert(_mouth._bind(0, id, lip) == null)
	# A LIP the adapter refused moves nothing.
	_mod.head_player = f.player
	_mouth._on_step_events(_entered(1, "", "missing"))
	assert(not _mouth.is_active())
	broken.queue_free()
	f.root.queue_free()


func _test_frame_clock_and_backends() -> void:
	_reset_mocks()
	var f := _speaker()
	_mod.head_player = f.player
	_mouth._on_step_events(_entered(1, ""))   # no voice: starts at once
	var session: Object = _mouth.session_of(0)
	assert(session != null and session.state == MOUTH_SYNC.State.RUNNING)
	assert((f.player as AnimationPlayer).callback_mode_process == AnimationMixer.ANIMATION_CALLBACK_MODE_PROCESS_MANUAL)
	# Phase 0 -> shape 4.
	_step(0.0)
	assert(is_equal_approx(_jaw_y(f, session), -0.04))
	# The phase is frame time; the voice is not consulted.
	_audio.playing = false
	_step(0.5)
	assert(is_equal_approx(session.phase, 0.5))
	assert(is_equal_approx(_jaw_y(f, session), -0.06))
	assert(is_equal_approx((f.part as Node3D).position.z, -0.12))
	# A held clock admits no delta.
	_audio.paused = true
	_step(0.3)
	assert(is_equal_approx(session.phase, 0.5))
	assert(is_equal_approx(_jaw_y(f, session), -0.06))
	_audio.paused = false
	_step(0.3)
	assert(is_equal_approx(session.phase, 0.8))
	assert(is_equal_approx(_jaw_y(f, session), -0.072))
	_mouth.cut()
	assert(not _mouth.is_active())
	assert((f.player as AnimationPlayer).callback_mode_process == AnimationMixer.ANIMATION_CALLBACK_MODE_PROCESS_IDLE)
	var mod: SkeletonModifier3D = (f.skel as Skeleton3D).get_node("LipMouthModifier")
	assert(not mod.active)
	f.root.queue_free()


func _test_natural_release() -> void:
	_reset_mocks()
	var f := _speaker(0.25)
	_mod.head_player = f.player
	_mouth._on_step_events(_entered(1, ""))
	var session: Object = _mouth.session_of(0)
	_step(0.6)
	_step(0.6)   # past D = 1.0: the last shape holds
	assert(session.state == MOUTH_SYNC.State.NATURAL)
	assert(is_equal_approx(session.phase, 1.0))
	assert(is_equal_approx(_jaw_y(f, session), -0.08))
	# (v0.4.1) weight falls by dt / 0.5, whatever the talk transition is.
	_step(0.25)
	assert(is_equal_approx(session.recipients[0].weight, 0.5))
	assert(is_equal_approx(session.recipients[0].modifier.influence, 0.5))
	# A line advance during the natural release does not cut it short.
	_mouth._on_step_events(JSON.stringify([{"DialogueReplyChosen": {"conversation": 1}}]))
	assert(session.state == MOUTH_SYNC.State.NATURAL)
	_step(0.3)
	assert(not _mouth.is_active())
	f.root.queue_free()


func _silent_node(conversation: int) -> String:
	return JSON.stringify([{"DialogueNodeEntered": {
		"conversation": conversation,
		"speaker": {"index": 0, "generation": 1},
		"voice_resref": null,
		"lip_resrefs": [],
	}}])


# A node with no line of its own leaves the mouth moving (a long speech cut into camera shots); a
# node with a line of its own, a skip, a reply and the end release it.
func _test_silent_node_keeps_the_mouth_while_the_voice_runs() -> void:
	_reset_mocks()
	var f := _speaker(0.0)
	_mod.head_player = f.player
	_mouth._on_step_events(_entered(1, "voice_a"))
	_step(0.1)
	var session: Object = _mouth.session_of(0)
	_audio.playing = true
	_mouth._on_step_events(_silent_node(1))
	assert(session.state != MOUTH_SYNC.State.RELEASE)
	assert(_mouth.session_of(0) == session)
	var before: float = session.phase
	_step(0.2)
	assert(session.phase > before, "the phase runs on through the silent node")
	# The mouth runs on its own clock: a voice that is gone changes nothing.
	_audio.playing = false
	_mouth._on_step_events(_silent_node(1))
	assert(session.state != MOUTH_SYNC.State.RELEASE)
	# An automatic reply changes nothing; the next silent node keeps going.
	_mouth._on_step_events(JSON.stringify([{"DialogueReplyChosen": {"conversation": 1, "automatic": true}}]))
	assert(session.state != MOUTH_SYNC.State.RELEASE)
	# A reply the player chose, a skip and the end still release it.
	_mouth._on_step_events(JSON.stringify([{"DialogueNodeSkipped": {"conversation": 1}}]))
	assert(session.state == MOUTH_SYNC.State.RELEASE)
	f.root.queue_free()
	# A node with a line of its own releases the last one's mouth and starts its own.
	_reset_mocks()
	var g := _speaker(0.0)
	_mod.head_player = g.player
	_mouth._on_step_events(_entered(1, "voice_a"))
	var first: Object = _mouth.session_of(0)
	_mouth._on_step_events(_entered(1, "voice_b"))
	assert(first.state == MOUTH_SYNC.State.RELEASE or _mouth.session_of(0) != first)
	g.root.queue_free()


func _test_explicit_release() -> void:
	# Transition 0 (the humanoid supermodels): one update and gone.
	_reset_mocks()
	var f0 := _speaker(0.0)
	_mod.head_player = f0.player
	_mouth._on_step_events(_entered(1, ""))
	_step(0.1)
	_mouth._on_step_events(JSON.stringify([{"DialogueNodeSkipped": {"conversation": 1}}]))
	assert(_mouth.session_of(0).state == MOUTH_SYNC.State.RELEASE)
	_step(0.016)
	assert(not _mouth.is_active())
	f0.root.queue_free()
	# Transition 0.25 (heads): full strength while the shapes keep moving, then a cut.
	var f := _speaker(0.25)
	_mod.head_player = f.player
	for ev in [
		JSON.stringify([{"DialogueReplyChosen": {"conversation": 1}}]),
		JSON.stringify([{"DialogueEnded": {"conversation": 1, "reason": "Finished"}}]),
		JSON.stringify([{"DialogueEnded": {"conversation": 1, "reason": "PlayerAbort"}}]),
		_entered(1, ""),
	]:
		_mouth._on_step_events(_started(1, "Cinematic"))
		_mouth._on_step_events(_entered(1, ""))
		_step(0.1)
		var session: Object = _mouth.session_of(0)
		_mouth._on_step_events(ev)
		if _mouth.session_of(0) == session:
			assert(session.state == MOUTH_SYNC.State.RELEASE)
			_step(0.125)
			assert(is_equal_approx(session.recipients[0].weight, 1.0))
			assert(is_equal_approx(session.recipients[0].modifier.influence, 1.0))
			assert(is_equal_approx(session.phase, 0.225))
			_step(0.2)
			assert(_mouth.session_of(0) == null)
		else:
			# The next line of the same speaker replaced it.
			assert(_mouth.session_of(0).state == MOUTH_SYNC.State.RUNNING)
		_mouth.cut()
	# Another conversation's events leave the session alone.
	_mouth._on_step_events(_entered(1, ""))
	_mouth._on_step_events(JSON.stringify([{"DialogueNodeSkipped": {"conversation": 2}}]))
	assert(_mouth.session_of(0).state == MOUTH_SYNC.State.RUNNING)
	_mouth.cut()
	f.root.queue_free()


func _test_release_overrun() -> void:
	# The phase passes D during the countdown: the natural fade, from the remaining weight.
	_reset_mocks()
	var f := _speaker(0.25)
	_mod.head_player = f.player
	_mouth._on_step_events(_entered(1, ""))
	var session: Object = _mouth.session_of(0)
	_step(0.9)
	_mouth._on_step_events(JSON.stringify([{"DialogueNodeSkipped": {"conversation": 1}}]))
	_step(0.1)   # countdown 0.6 left, phase 1.0 = D
	assert(session.state == MOUTH_SYNC.State.NATURAL)
	assert(is_equal_approx(session.recipients[0].weight, 0.6))
	_step(0.1)   # weight falls by dt / 0.5
	assert(is_equal_approx(session.recipients[0].weight, 0.4))
	f.root.queue_free()
	_mouth.cut()


func _test_voice_wait() -> void:
	_reset_mocks()
	var f := _speaker()
	_mod.head_player = f.player
	_mouth._on_step_events(_started(1, "Cinematic"))
	# A voiced line waits for the voice to report playing.
	_audio.playing = false
	_mouth._on_step_events(_entered(1, "synth_vo"))
	var session: Object = _mouth.session_of(0)
	assert(session.state == MOUTH_SYNC.State.WAITING)
	_step(0.016)
	assert(session.state == MOUTH_SYNC.State.WAITING and is_zero_approx(session.phase))
	_audio.playing = true
	_step(0.016)
	assert(session.state == MOUTH_SYNC.State.RUNNING and is_zero_approx(session.phase))
	_step(0.1)
	assert(is_equal_approx(session.phase, 0.1))
	# A voice that never starts: the mouth starts without it after the wait.
	_audio.playing = false
	_mouth._on_step_events(_entered(1, "synth_vo"))
	session = _mouth.session_of(0)
	for i in MOUTH_SYNC.VOICE_WAIT_FRAMES:
		_step(0.016)
	assert(session.state == MOUTH_SYNC.State.RUNNING)
	_mouth.cut()
	f.root.queue_free()


func _test_dlg_bark() -> void:
	_reset_mocks()
	var f := _speaker(0.25)
	_mod.head_player = f.player
	_audio.playing = false
	_mouth._on_step_events(_started(7, "Bark"))
	_mouth._on_step_events(_entered(7, "synth_vo"))
	var session: Object = _mouth.session_of(0)
	assert(session.bark and session.state == MOUTH_SYNC.State.RUNNING)   # no wait
	_step(0.3)
	_mouth._on_step_events(JSON.stringify([{"DialogueEnded": {"conversation": 7, "reason": "Finished"}}]))
	assert(session.state == MOUTH_SYNC.State.RUNNING)   # runs on to D
	_step(0.8)
	assert(session.state == MOUTH_SYNC.State.NATURAL)
	_mouth.cut()
	f.root.queue_free()


func _test_barkstring() -> void:
	_reset_mocks()
	var f := _speaker()
	_mod.head_player = f.player
	_audio.playing = false   # sound off changes nothing
	assert(_mouth.start_bark(0, "bark_a"))
	var first: Object = _mouth.session_of(0)
	assert(first.bark and first.conversation == -1 and first.state == MOUTH_SYNC.State.RUNNING)
	_step(0.2)
	assert(is_equal_approx(first.phase, 0.2))
	# A conversation's events do not touch a BarkString.
	_mouth._on_step_events(JSON.stringify([{"DialogueNodeSkipped": {"conversation": 3}}]))
	assert(first.state == MOUTH_SYNC.State.RUNNING)
	assert(_mouth.start_bark(0, "bark_b"))
	assert(_mouth._sessions.size() == 1 and _mouth.session_of(0) != first)
	assert(not _mouth.start_bark(0, "missing"))
	assert(not _mouth.start_bark(0, ""))
	_mouth.cut()
	f.root.queue_free()


func _test_shape_clamp() -> void:
	_reset_mocks()
	var f := _speaker()
	_mod.head_player = f.player
	_world.lips = {"wide": {"resref": "wide", "length_seconds": 1.0, "times": PackedFloat32Array([0.0, 1.0]), "shapes": PackedByteArray([20, 20])}}
	_mouth._on_step_events(_entered(1, "", "wide"))
	var session: Object = _mouth.session_of(0)
	_step(0.5)
	assert(is_equal_approx(_jaw_y(f, session), -0.15))   # pose 15
	_mouth.cut()
	f.root.queue_free()


func _test_head_and_body() -> void:
	_reset_mocks()
	var head := _speaker(0.25)
	var body := _speaker(0.0)
	_mod.head_player = head.player
	_mod.body_player = body.player
	_mouth._on_step_events(_entered(1, ""))
	var session: Object = _mouth.session_of(0)
	assert(session.recipients.size() == 2)
	_step(0.5)
	assert(is_equal_approx(_jaw_y(head, session), -0.06))
	(session.recipients[1].modifier as SkeletonModifier3D)._process_modification_with_delta(0.016)
	assert(is_equal_approx((body.skel as Skeleton3D).get_bone_pose_position(0).y, -0.06))
	# Each recipient is held for its own transition time, then cut.
	_mouth._on_step_events(JSON.stringify([{"DialogueNodeSkipped": {"conversation": 1}}]))
	_step(0.125)
	assert(is_equal_approx(session.recipients[0].weight, 1.0))
	assert(is_zero_approx(session.recipients[1].weight))
	_mouth.cut()
	head.root.queue_free()
	body.root.queue_free()


func _test_droid_glow() -> void:
	_reset_mocks()
	# The controller names mesh_fx's keys rather than preloading it: they must agree.
	assert(MOUTH_SYNC.MESH_TRACKS_META == MESH_FX.TRACKS_META)
	assert(MOUTH_SYNC.MESH_BOUND_META == MESH_FX.BOUND_META)
	assert(MOUTH_SYNC.MESH_GLOW == MESH_FX.MESH_GLOW)
	# A droid: no poses, a talk clip (0.5 s) keying the self-illumination of mesh `eye` from 0.2 to 0.8.
	var root := Node3D.new()
	add_child(root)
	var eye := MeshInstance3D.new()
	eye.name = "eye"
	root.add_child(eye)
	var player := AnimationPlayer.new()
	root.add_child(player)
	var lib := AnimationLibrary.new()
	var talk := Animation.new()
	talk.length = 0.5
	talk.set_meta("kotor_transition", 0.25)
	lib.add_animation("talk", talk)
	player.add_animation_library("", lib)
	var track := {"c": 3, "t": PackedFloat32Array([0.0, 0.5]), "v": PackedFloat32Array([0.2, 0.2, 0.2, 0.8, 0.8, 0.8])}
	root.set_meta(MESH_FX.TRACKS_META, {"talk": {"length": 0.5, "meshes": {"eye": {MESH_FX.MESH_GLOW: track}}, "lights": {}}})
	var m := {"mi": eye, "name": "eye", "blended": false, "rest": [], "alpha": 1.0, "glow": Vector4(-1.0, 0.0, 0.0, 0.0), "rest_alpha": 1.0}
	root.set_meta(MESH_FX.BOUND_META, {"meshes": [m], "lights": []})
	_mod.head_player = player
	_world.lips = {"seven": {"resref": "seven", "length_seconds": 1.0, "times": PackedFloat32Array([0.0, 1.0]), "shapes": PackedByteArray([7, 7])}}
	_mouth._on_step_events(_entered(1, "", "seven"))
	var session: Object = _mouth.session_of(0)
	assert(session != null and session.recipients[0].glow_tracks.size() == 1)
	_step(0.1)
	# Shape 7 samples the talk clip at 0.25 s: [0.5, 0.5, 0.5] (the research's example).
	var lip: Vector4 = m["lip_glow"]
	assert(is_equal_approx(lip.x, 0.5) and is_equal_approx(lip.y, 0.5) and is_equal_approx(lip.z, 0.5) and is_equal_approx(lip.w, 1.0))
	# mesh_fx draws it over the mesh's own (none here).
	MESH_FX._drive_mesh(m, {}, 0.0)
	var glow: Vector4 = m["glow"]
	assert(is_equal_approx(glow.x, 0.5) and is_equal_approx(glow.w, 1.0))
	_mouth.cut()
	assert(not m.has("lip_glow"))
	MESH_FX._drive_mesh(m, {}, 0.0)
	assert(is_zero_approx((m["glow"] as Vector4).w))
	root.queue_free()


func _test_restore_and_module_change() -> void:
	_reset_mocks()
	var f := _speaker()
	_mod.head_player = f.player
	_world.dialogue_state = {"dialogue": {
		"conversation": 4, "kind": "Cinematic",
		"phase": {"Speaking": {"ticks_left": 60}},
		"speaker": {"index": 0, "generation": 1},
		"voice_resref": "", "lip_resrefs": ["synth_lip"],
	}}
	_mouth.reset_from_world()
	var session: Object = _mouth.session_of(0)
	assert(session != null and is_zero_approx(session.phase) and session.conversation == 4)
	_world.dialogue_state = {"dialogue": {"phase": "AwaitingReply", "speaker": {"index": 0, "generation": 1}, "lip_resrefs": ["synth_lip"]}}
	_mouth.reset_from_world()
	assert(not _mouth.is_active())
	_world.dialogue_state = {}
	_mouth.reset_from_world()
	assert(not _mouth.is_active())
	_mouth._on_step_events(_entered(1, ""))
	assert(_mouth.start_bark(0, "bark_a"))
	_mouth._on_step_events(JSON.stringify([{"ModuleChanged": {"module": "m01ab"}}]))
	assert(not _mouth.is_active())
	f.root.queue_free()
