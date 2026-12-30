# SPDX-License-Identifier: GPL-3.0-or-later

# Lip sync: moves a speaker's mouth through a LIP file (ADR-0034, amendments 3 and 4).
#
# One session per speaking creature. A session owns every recipient of the speaker (its attached
# head and its body, each with its own `talk` clip) and runs on its own clock:
#
# - Phase starts at 0 and advances by the frame's delta at rate 1.0, independent of the voice's
#   position or of the voice ending. No delta is admitted while the game holds its clock (the
#   pause menu, the tactical pause, a screen, a movie): the mouth freezes with the voice.
# - A conversation line whose voice starts waits for that voice to report playing, then starts
# a line with no voice, or whose voice fails to start, starts at once. A
#   one-line DLG bark and a voiced `BarkString` start at once.
# - At the LIP's length D the phase holds on the last shape and the mouth fades to the head's own
#   animation over about 0.5 s, weight falling by dt / 0.5. The voice ending changes nothing.
# - A line advance, a chosen reply, a skip or the end of the conversation is an explicit release:
#   the mouth keeps its current pose at FULL strength, still following the LIP, for the
#   recipient's `talk` transition time (0 s on the humanoid supermodels: one update, 0.25 s on
#   heads), then is cut to the head's own animation with no fade. If the phase passes D during
#   that countdown the natural fade starts from the countdown's remaining weight. A module change
#   cuts at once.
# - Shape s is pose `__cotoroid_lip_pose_%02d` baked by the converter at talk time L*(s+1)/16;
#   a shape byte above 15 samples past L and clamps to L, which is pose 15. Between two keys
#   the two poses blend linearly (rotations slerp); the sampler is the Rust one.
# - The poses replace only the nodes `talk` keys; the head's other animation keeps the rest.
#   A droid whose `talk` keys its self-illumination colour glows with the shapes: the
#   colour of shape s is the talk track at the same time, handed to mesh_fx.gd as a weighted glow.
#
# The above is the original's lip sync. With the setting "Lip sync" on Enhanced (ADR-0034 amendment 8,
# crates/cotoroid-frontend/src/speech) a line that starts from then on does not use its LIP: the jaw, the
# lips and the tongue follow the voice and its words, which a thread works out from the decoded sound and the
# subtitle, and the phase of a conversation line follows what is heard of its voice while that plays. Where
# that cannot be (alien speech, a model without the bones, a talk table that is not English) the LIP is
# played with three differences (lip_style.rs):
# - Shape s is the `talk` clip where the artist keyed it, L*s/15.
# - The phase follows the voice as above.
# - The mouth shuts in the pauses of the voice.
#
# Mouth timing (KotOR I evidence only, medium confidence; KotOR II keeps the same rule until
# its own evidence): natural end 0.5 s fade, explicit release hold then cut. A pause, a skip seen
# frame by frame and the physical audio/display alignment stay unverified.

class_name MouthSync
extends Node

# mesh_fx.gd keys (TRACKS_META, BOUND_META, MESH_GLOW, and the bound mesh's `lip_glow` that its `_drive_mesh` reads).
# Named here, not preloaded, so the controller loads on its own (the mouth deformation test copies it alone).
const MESH_TRACKS_META := "cotoroid_mesh_tracks"
const MESH_BOUND_META := "cotoroid_mesh_fx_bound"
const MESH_GLOW := "selfillumcolor"
const TRANSITION_META := "kotor_transition"   # creature_model.gd TRANSITION_META

const POSE_PREFIX := "__cotoroid_lip_pose_"
const SHAPES := 16
## The natural release after the LIP's length, seconds: weight falls by dt / 0.5.
const NATURAL_RELEASE := 0.5
## Frames a line waits for its voice to report playing before it starts without it (a stream
## that failed to start).
const VOICE_WAIT_FRAMES := 2
## Enhanced: how long the mouth takes to join in once it is known how a line is said, seconds.
const JOIN := 0.08
## Enhanced: how long a line of a conversation waits, with the world, until it is known how it is said, seconds.
const PATIENCE := 0.15

enum State { WAITING, RUNNING, NATURAL, RELEASE }


class LipMouthModifier extends SkeletonModifier3D:
	var target_positions := {}
	var target_rotations := {}

	func _process_modification_with_delta(_delta: float) -> void:
		var skel := get_skeleton()
		if skel == null:
			return
		for bone_idx in target_positions:
			skel.set_bone_pose_position(bone_idx, target_positions[bone_idx])
		for bone_idx in target_rotations:
			skel.set_bone_pose_rotation(bone_idx, target_rotations[bone_idx])


## One model the speaker's mouth moves: an AnimationPlayer with the 16 pose clips and/or a model
## whose `talk` keys a glow.
class Recipient extends RefCounted:
	var player: AnimationPlayer
	var skeleton: Skeleton3D
	var modifier: LipMouthModifier
	var bone_tracks: Array = []   # {"bone_idx", "type", "poses": [16]}
	var node_tracks: Array = []   # {"node", "type", "base_pos", "base_rot", "poses": [16]}
	var glow_tracks: Array = []   # {"m": mesh_fx bound mesh, "colours": [16 Vector3]}
	## Its place among the models the voice was heard for: 0 the head, 1 the body.
	var part := 0
	var manual := false
	## The `talk` clip's transition time, seconds.
	var transition := 0.0
	var weight := 1.0
	## The explicit release countdown, 1 falling to 0 over `transition`; the pose stays at
	## full weight meanwhile and is cut when it reaches 0.
	var countdown := 1.0


class Session extends RefCounted:
	var entity := -1
	var speaker_id := {"index": -1, "generation": -1}
	## The conversation it belongs to; -1 for a `BarkString`.
	var conversation := -1
	## A one-line DLG bark or a `BarkString`: its end does not release the mouth.
	var bark := false
	var resref := ""
	var length := 0.0
	var times := PackedFloat32Array()
	var shapes := PackedByteArray()
	var phase := 0.0
	var state := State.RUNNING
	var waited := 0
	var recipients: Array = []
	## The Enhanced style, as set when the line began.
	var enhanced := false
	## The conversation node whose voice it follows; -1 when it has none.
	var node := -1
	var voice := ""
	## What the world knows its voice by (`hear_voice`); "" when it is not listened to.
	var key := ""
	## The voice is still listened to: the mouth waits.
	var listening := false
	## The mouth follows what is said (`mouth_pose`), not the LIP.
	var said := false
	## How much it has joined in with that, 0 to 1.
	var joined := 0.0


## The sound of one voice, decoded on a worker.
class Decoding extends RefCounted:
	var stream: AudioStream
	var rate := 0
	var task := -1
	var frames := PackedVector2Array()
	var text := ""
	var files := PackedStringArray()

	func run() -> void:
		var playback := stream.instantiate_playback()
		if playback == null:
			return
		playback.start()
		frames = playback.mix_audio(1.0, int(stream.get_length() * rate))


var world: Object
var audio_frontend: Node
var module: Node
## Set by the module: `func() -> bool`, whether the setting "Lip sync" is on Enhanced.
var enhanced_setting: Callable

## Voice key -> Decoding under way; -> [voice, text, files] while the world listens; and -> what was found (`heard_voice`).
var _decoding := {}
var _hearing := {}
var _heard := {}
## How long the world still waits for the line that has just begun, seconds; 0 when it does not.
var _patience := 0.0

## The live sessions, at most one per entity.
var _sessions: Array = []
## Conversation id -> DialogueKind name, from DialogueStarted.
var _kinds := {}
## Counters for the checks and the HUD.
var counts := {"started": 0, "no_lip": 0, "no_recipient": 0, "natural": 0, "released": 0, "cut": 0, "barks": 0, "glow": 0, "said": 0, "ready": 0, "waited": 0, "prepared": 0, "known": 0, "listened": 0}


func setup(core_world: Object, audio: Node, mod: Node) -> void:
	world = core_world
	audio_frontend = audio
	module = mod
	if world != null and world.has_signal("step_events"):
		world.step_events.connect(_on_step_events, CONNECT_DEFERRED)
	reset()


func reset() -> void:
	cut()
	_forget_voices()


func _exit_tree() -> void:
	_forget_voices()


# Another module can have other voices of the same names.
func _forget_voices() -> void:
	for voice in _decoding:
		WorkerThreadPool.wait_for_task_completion(_decoding[voice].task)
	_decoding.clear()
	_hearing.clear()
	_heard.clear()
	_go_on()
	if world != null and is_instance_valid(world):
		world.forget_voices()


## Ends every session at once, putting every recipient back.
func cut() -> void:
	for session in _sessions:
		_end(session)
		counts.cut += 1
	_sessions.clear()


## Whether any mouth is moving.
func is_active() -> bool:
	return not _sessions.is_empty()


## The session of entity `entity`, or null.
func session_of(entity: int) -> Session:
	for session in _sessions:
		if session.entity == entity:
			return session
	return null


## After a load: the line being spoken starts its mouth again from zero.
func reset_from_world() -> void:
	cut()
	_kinds.clear()
	if world == null:
		return
	var state_json: String = world.audio_presentation_json()
	if state_json.is_empty():
		return
	var state: Variant = JSON.parse_string(state_json)
	if not state is Dictionary:
		return
	var dialogue: Variant = state.get("dialogue")
	if not dialogue is Dictionary:
		return
	if _enum_name(dialogue.get("phase")) != "Speaking":
		return
	var conversation := int(dialogue.get("conversation", -1))
	var kind := _enum_name(dialogue.get("kind"))
	if conversation >= 0 and kind != "":
		_kinds[conversation] = kind
	var voiced := _is_named(dialogue.get("voice_resref"))
	_start_line(dialogue.get("speaker"), dialogue.get("lip_resrefs"), conversation, kind == "Bark", voiced)
	_follow_voice(conversation, dialogue)


## A `BarkString` (bark_bubble.gd): entity slot `entity` speaks the talk-table sound `resref`. Runs
## whether or not its voice plays; a new bark of the same speaker replaces it. `strref` is its text.
func start_bark(entity: int, resref: String, strref := -1) -> bool:
	if resref.is_empty() or world == null:
		return false
	var lip: Dictionary = world.prepare_lip(PackedStringArray([resref]))
	if lip.is_empty() and not _is_enhanced():
		counts.no_lip += 1
		return false
	var session := _bind(entity, {"index": entity, "generation": -1}, lip)
	if session == null:
		return false
	session.bark = true
	session.voice = resref.to_lower()
	_listen(session, String(world.voice_text(strref, false)) if session.enhanced else "")
	counts.barks += 1
	return true


func _on_step_events(events_json: String) -> void:
	var parsed: Variant = JSON.parse_string(events_json)
	if not parsed is Array:
		return
	for event in parsed:
		if not event is Dictionary or event.is_empty():
			continue
		var kind: String = event.keys()[0]
		var payload: Variant = event[kind]
		if not payload is Dictionary:
			payload = {}
		var conversation := int(payload.get("conversation", -1))
		match kind:
			"DialogueStarted":
				_kinds[conversation] = _enum_name(payload.get("kind"))
			"DialogueNodeEntered":
				# The next line releases the last one's mouth. A node with no line of its own
				# (no LIP: a camera cut in a long speech) leaves it moving: the voice plays on under such
				# nodes (audio_frontend.gd `_voice_node`) and the mouth runs on its own clock, so it
				# goes on to the LIP's end and fades as usual (m12aa_c06: Bastila's 20-second speech is
				# three shots). A reply, a skip and the conversation's end still release it.
				var lips: Variant = payload.get("lip_resrefs")
				var own_line: bool = lips is Array and not (lips as Array).is_empty()
				if own_line:
					_release_conversation(conversation)
				var is_bark: bool = _kinds.get(conversation, "") == "Bark"
				_start_line(payload.get("speaker"), payload.get("lip_resrefs"), conversation, is_bark, _is_named(payload.get("voice_resref")))
				if own_line:
					_follow_voice(conversation, payload)
			"DialogueReplyChosen", "DialogueNodeSkipped":
				# An automatic reply (the only offered one had no text) leads to the next node, which
				# releases the mouth if it has a line of its own, or to the conversation's end; a
				# reply the player chose and a skip release it here.
				if not (kind == "DialogueReplyChosen" and payload.get("automatic", false) == true):
					_release_conversation(conversation)
			"DialogueEnded":
				# A one-line bark runs its mouth to the LIP's end; any other conversation
				# end releases it.
				var reason := _enum_name(payload.get("reason"))
				var bark_end: bool = _kinds.get(conversation, "") == "Bark" and reason == "Finished"
				if not bark_end:
					_release_conversation(conversation)
				_kinds.erase(conversation)
			"ModuleChanged":
				cut()
				_kinds.clear()


func _start_line(speaker_val: Variant, lip_val: Variant, conversation: int, is_bark: bool, voiced: bool) -> void:
	if not speaker_val is Dictionary:
		return
	var candidates := PackedStringArray()
	if lip_val is Array:
		for r in lip_val:
			candidates.append(str(r))
	if candidates.is_empty():
		return
	var index := int(world.entity_index_for_id(int(speaker_val.get("index", -1)), int(speaker_val.get("generation", -1))))
	if index < 0:
		return
	var lip: Dictionary = world.prepare_lip(candidates)
	if lip.is_empty() and not (voiced and _is_enhanced()):
		counts.no_lip += 1
		return
	var session := _bind(index, speaker_val, lip)
	if session == null:
		return
	session.conversation = conversation
	session.bark = is_bark
	# A conversation line with a voice starts on the voice's first playing report:
	# a one-line bark starts at once.
	if voiced and not is_bark:
		session.state = State.WAITING


# Gives the line that `line` (an entered node or the saved dialogue) has just begun its voice, for the
# Enhanced style.
func _follow_voice(conversation: int, line: Dictionary) -> void:
	if not _is_named(line.get("voice_resref")):
		return
	for session in _sessions:
		if session.conversation == conversation and session.state in [State.WAITING, State.RUNNING] and session.voice == "":
			session.node = int(line.get("node", -1))
			session.voice = str(line.get("voice_resref")).to_lower()
			var text := ""
			if session.enhanced and line.get("text") is Dictionary:
				var strref: Variant = line.text.get("strref")
				text = String(world.voice_text(int(strref) if strref != null else -1, line.text.get("embedded", false) == true))
			_listen(session, text)
			if session.listening and session.state == State.WAITING and (text != "" or _hearing.has(session.key)):
				_wait()


# Enhanced: finds out how the session's voice says `text`, or takes what is known already.
func _listen(session: Session, text: String) -> void:
	if not session.enhanced or session.voice == "":
		return
	session.key = _hear(session.entity, session.voice, text)
	if _heard.has(session.key):
		counts.ready += 1
		_learn(session)
	else:
		session.listening = _decoding.has(session.key) or _hearing.has(session.key)


# Finds out how entity slot `entity` says `text` with `voice`, unless that is known or under way. Returns its key.
# The mouth of most voices came with the program, and only another voice is listened to.
func _hear(entity: int, voice: String, text: String, is_ahead := false) -> String:
	var files := PackedStringArray()
	for model in [world.entity_head(entity), world.entity_model(entity)]:
		files.append("" if String(model) == "" else String(world.model_path(model)))
	var key := voice + "|" + "|".join(files)
	if _heard.has(key) or _decoding.has(key) or _hearing.has(key):
		return key
	if world.has_method("know_voice") and world.know_voice(key, voice, files):
		counts.known += 1
		_hearing[key] = [voice, text, files]
		_collect_heard(key)
	elif text != "" or not is_ahead:
		_decode(key, voice, text, files)
	return key


func _decode(key: String, voice: String, text: String, files: PackedStringArray) -> void:
	if audio_frontend == null or not audio_frontend.has_method("voice_stream"):
		return
	var stream: AudioStream = audio_frontend.voice_stream(voice)
	if stream == null:
		return
	var decoding := Decoding.new()
	decoding.stream = stream
	decoding.rate = maxi(1, int(AudioServer.get_mix_rate()))
	decoding.text = text
	decoding.files = files
	decoding.task = WorkerThreadPool.add_task(decoding.run)
	_decoding[key] = decoding
	counts.listened += 1


# Listens to one voice that may be heard soon, when no other is listened to.
func _prepare() -> void:
	if not _is_enhanced() or world == null or not world.has_method("voice_ahead"):
		return
	var line: Dictionary = world.voice_ahead()
	if line.is_empty():
		return
	var text := String(world.voice_text(int(line.strref), bool(line.embedded)))
	_hear(int(line.entity), String(line.voice), text, true)
	counts.prepared += 1


# The world waits, and the voice with it, until it is known how the line is said.
func _wait() -> void:
	if world.has_method("await_voice"):
		_patience = PATIENCE
		counts.waited += 1
		world.await_voice(true)
		if audio_frontend.has_method("sync_voice_hold"):
			audio_frontend.sync_voice_hold()


func _go_on() -> void:
	if _patience > 0.0 and world != null and is_instance_valid(world):
		world.await_voice(false)
		if audio_frontend != null and audio_frontend.has_method("sync_voice_hold"):
			audio_frontend.sync_voice_hold()
	_patience = 0.0


# Goes on once every waiting line is known, or when it took too long.
func _keep_waiting(delta: float) -> void:
	for session in _sessions:
		if session.listening and session.state == State.WAITING and _patience > delta:
			_patience -= delta
			return
	_go_on()


func _collect_voices() -> void:
	for key in _decoding.keys():
		var decoding: Decoding = _decoding[key]
		if not WorkerThreadPool.is_task_completed(decoding.task):
			continue
		WorkerThreadPool.wait_for_task_completion(decoding.task)
		_decoding.erase(key)
		world.hear_voice(key, decoding.frames, decoding.rate, decoding.text, decoding.files)
		_hearing[key] = []
	for key in _hearing.keys():
		_collect_heard(key)


func _collect_heard(key: String) -> void:
	var heard: Dictionary = world.heard_voice(key)
	if heard.is_empty():
		return
	var asked: Array = _hearing[key]
	_hearing.erase(key)
	if heard.get("unknown", false):
		_decode(key, asked[0], asked[1], asked[2])
		return
	_heard[key] = heard
	for session in _sessions:
		if session.key == key:
			_learn(session)


# The session's voice was heard: the mouth follows what it says, or its LIP with the pauses shut.
func _learn(session: Session) -> void:
	session.listening = false
	var heard: Dictionary = _heard[session.key]
	if heard.get("said", false):
		session.said = true
		session.length = float(heard.length)
		# Known before anything was heard, it needs not join in.
		session.joined = 1.0 if session.phase <= 0.0 else 0.0
		counts.said += 1
	elif not session.times.is_empty():
		_shut_in_pauses(session)


func _shut_in_pauses(session: Session) -> void:
	var pauses: PackedVector2Array = _heard[session.key].pauses
	var lip: Dictionary = world.shut_lip_in_pauses(session.times, session.shapes, pauses)
	session.times = lip.times
	session.shapes = lip.shapes


func _is_enhanced() -> bool:
	return enhanced_setting.is_valid() and bool(enhanced_setting.call())


# Where the session's phase is after `dt`: frame time, or for the Enhanced style the voice while it is heard.
func _advanced(session: Session, dt: float) -> float:
	if session.enhanced and session.node >= 0 and not session.bark and audio_frontend != null and audio_frontend.has_method("voice_line_node"):
		if int(audio_frontend.voice_line_node()) == session.node:
			return world.follow_voice(session.phase, dt, audio_frontend.get_voice_playback_time())
	return session.phase + dt


## Starts a session for entity `index` with the prepared LIP `lip` ({resref, length_seconds, times,
## shapes}); a session the entity already has ends first. Null when the speaker has nothing to move.
func _bind(index: int, speaker_id: Dictionary, lip: Dictionary) -> Session:
	if world == null or module == null or index < 0 or not world.entity_alive(index):
		return null
	var kind := str(world.entity_kind(index))
	if kind != "creature" and kind != "player":
		return null
	var times: PackedFloat32Array = lip.get("times", PackedFloat32Array())
	var shapes: PackedByteArray = lip.get("shapes", PackedByteArray())
	var length := float(lip.get("length_seconds", 0.0))
	# Without a LIP only an Enhanced line can move the mouth, once its voice is heard.
	if not lip.is_empty() and (times.is_empty() or times.size() != shapes.size() or not length > 0.0):
		return null
	var players: Array = []
	for getter in ["get_entity_head_player", "get_entity_body_player"]:
		if module.has_method(getter):
			var p: Variant = module.call(getter, index)
			if p is AnimationPlayer and is_instance_valid(p) and not players.has(p):
				players.append(p)
	var old := session_of(index)
	if old != null:
		_end(old)
		_sessions.erase(old)
	var session := Session.new()
	session.enhanced = _is_enhanced()
	for p in players:
		var r := _recipient(p, session.enhanced)
		if r != null:
			r.part = 0 if module.has_method("get_entity_head_player") and p == module.get_entity_head_player(index) else 1
			session.recipients.append(r)
	if session.recipients.is_empty():
		counts.no_recipient += 1
		return null
	session.entity = index
	session.speaker_id = speaker_id.duplicate()
	session.resref = str(lip.get("resref", ""))
	session.length = length
	session.times = times.duplicate()
	session.shapes = shapes.duplicate()
	_sessions.append(session)
	counts.started += 1
	return session


# The recipient `player` makes: its pose tracks (bones through a SkeletonModifier3D, other nodes by
# hand) and its talk glow. Null when it has neither.
func _recipient(player: AnimationPlayer, enhanced := false) -> Recipient:
	var r := Recipient.new()
	r.player = player
	if player.has_animation("talk"):
		r.transition = maxf(0.0, float(player.get_animation("talk").get_meta(TRANSITION_META, 0.0)))
	var ap_root: Node = player.get_node_or_null(player.root_node)
	if ap_root == null:
		ap_root = player.get_parent()
	if ap_root == null:
		return null
	var has_poses := true
	for s in SHAPES:
		if not player.has_animation(POSE_PREFIX + "%02d" % s):
			has_poses = false
			break
	if has_poses:
		_pose_tracks(r, ap_root, enhanced)
	_glow_tracks(r, player, enhanced)
	if r.bone_tracks.is_empty() and r.node_tracks.is_empty() and r.glow_tracks.is_empty():
		return null
	if not r.bone_tracks.is_empty() and r.skeleton != null:
		var found: Node = r.skeleton.get_node_or_null("LipMouthModifier")
		if found is LipMouthModifier:
			r.modifier = found
		else:
			r.modifier = LipMouthModifier.new()
			r.modifier.name = "LipMouthModifier"
			r.skeleton.add_child(r.modifier)
		r.skeleton.modifier_callback_mode_process = Skeleton3D.MODIFIER_CALLBACK_MODE_PROCESS_IDLE
		r.modifier.target_positions.clear()
		r.modifier.target_rotations.clear()
		r.modifier.active = true
		r.modifier.influence = 1.0
	if not r.node_tracks.is_empty():
		# The player is advanced by hand so the base animation can be read before the mouth goes on.
		player.callback_mode_process = AnimationMixer.ANIMATION_CALLBACK_MODE_PROCESS_MANUAL
		r.manual = true
		for track in r.node_tracks:
			var node: Node3D = track.node
			track.base_pos = node.position
			track.base_rot = node.quaternion
	return r


# Where in a `talk` clip of this length the pose of shape `s` is.
func _pose_time(s: int, length: float, enhanced: bool) -> float:
	if enhanced:
		return world.keyed_lip_time(s, length)
	return minf(length * float(s + 1) / float(SHAPES), length)


# Track `t` of the baked pose `anim`, read from `talk` where the artist keyed shape `s`; the baked value when
# `talk` has no such track.
func _keyed_value(talk: Animation, anim: Animation, t: int, s: int) -> Variant:
	var type := anim.track_get_type(t)
	var own := talk.find_track(anim.track_get_path(t), type)
	if own < 0 or talk.track_get_key_count(own) == 0:
		return anim.track_get_key_value(t, 0)
	var time := _pose_time(s, talk.length, true)
	if type == Animation.TYPE_POSITION_3D:
		return talk.position_track_interpolate(own, time)
	return talk.rotation_track_interpolate(own, time)


func _pose_tracks(r: Recipient, ap_root: Node, enhanced: bool) -> void:
	var talk: Animation = r.player.get_animation("talk") if enhanced and r.player.has_animation("talk") else null
	var bones := {}
	var nodes := {}
	for s in SHAPES:
		var anim: Animation = r.player.get_animation(POSE_PREFIX + "%02d" % s)
		for t in anim.get_track_count():
			var type := anim.track_get_type(t)
			if type != Animation.TYPE_POSITION_3D and type != Animation.TYPE_ROTATION_3D:
				continue
			if anim.track_get_key_count(t) == 0:
				continue
			var path := anim.track_get_path(t)
			var value: Variant = anim.track_get_key_value(t, 0) if talk == null else _keyed_value(talk, anim, t, s)
			if path.get_subname_count() > 0:
				var skel := ap_root.get_node_or_null(NodePath(str(path).split(":")[0])) as Skeleton3D
				if skel == null:
					continue
				var bone := skel.find_bone(path.get_subname(0))
				if bone < 0:
					continue
				var key := "%d:%d" % [bone, type]
				if s == 0:
					bones[key] = {"skel": skel, "bone_idx": bone, "type": type, "poses": []}
					r.skeleton = skel
				if bones.has(key):
					bones[key].poses.append(value)
			else:
				var node := ap_root.get_node_or_null(path) as Node3D
				if node == null:
					continue
				var key := "%s:%d" % [node.get_path(), type]
				if s == 0:
					nodes[key] = {"node": node, "type": type, "base_pos": node.position, "base_rot": node.quaternion, "poses": []}
				if nodes.has(key):
					nodes[key].poses.append(value)
	for k in bones:
		if bones[k].poses.size() == SHAPES:
			r.bone_tracks.append(bones[k])
	for k in nodes:
		if nodes[k].poses.size() == SHAPES:
			r.node_tracks.append(nodes[k])


# The meshes whose self-illumination colour `talk` keys, with the colour of each shape:
# the talk track at the shape's pose time.
func _glow_tracks(r: Recipient, player: AnimationPlayer, enhanced: bool) -> void:
	var root: Node = player.get_parent()
	while root != null and not root.has_meta(MESH_TRACKS_META):
		root = root.get_parent()
	if root == null or not root.has_meta(MESH_BOUND_META):
		return
	var clips: Dictionary = root.get_meta(MESH_TRACKS_META)
	var talk: Dictionary = clips.get("talk", {})
	var by_mesh: Dictionary = talk.get("meshes", {})
	if by_mesh.is_empty():
		return
	var length := float(talk.get("length", 0.0))
	if player.has_animation("talk"):
		length = player.get_animation("talk").length
	if not length > 0.0:
		return
	for m in root.get_meta(MESH_BOUND_META)["meshes"]:
		var tracks: Dictionary = by_mesh.get(m["name"], {})
		if not tracks.has(MESH_GLOW):
			continue
		var track: Dictionary = tracks[MESH_GLOW]
		var colours := []
		for s in SHAPES:
			var t := _pose_time(s, length, enhanced)
			colours.append(Vector3(_track_at(track, t, 0), _track_at(track, t, 1), _track_at(track, t, 2)))
		r.glow_tracks.append({"m": m, "colours": colours})
		counts.glow += 1


# Releases every session of `conversation` (all conversation sessions when it is -1) over its
# recipients' talk transition times.
func _release_conversation(conversation: int) -> void:
	for session in _sessions:
		if session.conversation < 0 and conversation >= 0:
			continue   # a BarkString is no conversation's
		if conversation >= 0 and session.conversation != conversation:
			continue
		# One already past D finishes its natural release.
		if session.state == State.RELEASE or session.state == State.NATURAL:
			continue
		session.state = State.RELEASE
		for r in session.recipients:
			r.countdown = 1.0
		counts.released += 1


func _process(delta: float) -> void:
	if not _decoding.is_empty() or not _hearing.is_empty():
		_collect_voices()
	else:
		_prepare()
	if _patience > 0.0:
		_keep_waiting(delta)
	if _sessions.is_empty():
		return
	var held: bool = audio_frontend != null and audio_frontend.has_method("is_voice_paused") and audio_frontend.is_voice_paused()
	var dt := 0.0 if held else delta
	for i in range(_sessions.size() - 1, -1, -1):
		var session: Session = _sessions[i]
		if not _step(session, dt):
			_end(session)
			_sessions.remove_at(i)


# Advances `session` by the admitted delta `dt` and applies it. False when it has finished.
func _step(session: Session, dt: float) -> bool:
	if session.entity < 0 or world == null or not world.entity_alive(session.entity):
		return false
	match session.state:
		State.WAITING:
			var playing: bool = audio_frontend != null and audio_frontend.has_method("is_voice_playing") and audio_frontend.is_voice_playing()
			if not playing:
				if dt > 0.0:
					session.waited += 1
				if session.waited < VOICE_WAIT_FRAMES:
					return true
			session.state = State.RUNNING
		State.RUNNING:
			# Binary32 accumulation from zero at rate 1.0; clamp at D, then release.
			session.phase = _advanced(session, dt)
			# Without a LIP nobody knows how long the line is until its voice was heard.
			var is_open := session.listening and session.times.is_empty()
			if session.phase >= session.length and not is_open:
				session.phase = session.length
				session.state = State.NATURAL
				counts.natural += 1
		State.NATURAL:
			var any := false
			for r in session.recipients:
				r.weight = maxf(0.0, r.weight - dt / NATURAL_RELEASE)
				any = any or r.weight > 0.0
			if not any:
				return false
		State.RELEASE:
			# Full strength, the pose still following the LIP, until the countdown ends.
			session.phase = _advanced(session, dt)
			if not session.times.is_empty() or session.said:
				session.phase = minf(session.phase, session.length)
			var any := false
			for r in session.recipients:
				if r.transition > 0.0:
					r.countdown = maxf(0.0, r.countdown - dt / r.transition)
				else:
					r.countdown = 0.0
				if r.countdown > 0.0:
					any = true
				else:
					r.weight = 0.0   # the cut
			if not any:
				return false
			if session.phase >= session.length and session.length > 0.0:
				# Overrun during the countdown: the natural fade, from the remaining weight.
				session.state = State.NATURAL
				counts.natural += 1
				for r in session.recipients:
					r.weight = r.countdown
	if session.state == State.WAITING:
		return true
	if session.listening:
		for r in session.recipients:
			_rest(r, dt)
		return true
	if session.said:
		session.joined = minf(1.0, session.joined + dt / JOIN)
		for r in session.recipients:
			_apply_said(r, world.mouth_pose(session.key, r.part, session.phase), session.joined, dt)
		return true
	if session.times.is_empty():
		return false   # no LIP, and the voice does not say its text
	var sample: Dictionary = world.sample_lip(session.times, session.shapes, session.phase)
	var left := mini(int(sample.get("left_shape", 0)), SHAPES - 1)
	var right := mini(int(sample.get("right_shape", 0)), SHAPES - 1)
	var blend := float(sample.get("blend", 0.0))
	for r in session.recipients:
		_apply(r, left, right, blend, dt)
	return true


func _apply(r: Recipient, left: int, right: int, blend: float, dt: float) -> void:
	if r.modifier != null and is_instance_valid(r.modifier):
		r.modifier.influence = r.weight
		for track in r.bone_tracks:
			var bone: int = track.bone_idx
			if track.type == Animation.TYPE_POSITION_3D:
				r.modifier.target_positions[bone] = (track.poses[left] as Vector3).lerp(track.poses[right] as Vector3, blend)
			else:
				r.modifier.target_rotations[bone] = (track.poses[left] as Quaternion).slerp(track.poses[right] as Quaternion, blend)
	if not r.node_tracks.is_empty():
		_advance_nodes(r, dt)
		for track in r.node_tracks:
			var target: Variant
			if track.type == Animation.TYPE_POSITION_3D:
				target = (track.poses[left] as Vector3).lerp(track.poses[right] as Vector3, blend)
			else:
				target = (track.poses[left] as Quaternion).slerp(track.poses[right] as Quaternion, blend)
			_move_node(track, target, r.weight)
	for g in r.glow_tracks:
		var colour: Vector3 = (g.colours[left] as Vector3).lerp(g.colours[right] as Vector3, blend)
		_set_lip_glow(g.m, colour, r.weight)


# Moves a recipient to `pose`, the bones of `mouth_pose` by name; one without them keeps its own animation.
func _apply_said(r: Recipient, pose: Dictionary, joined: float, dt: float) -> void:
	if pose.is_empty():
		_rest(r, dt)
		return
	if r.modifier != null and is_instance_valid(r.modifier):
		r.modifier.influence = r.weight * joined
		r.modifier.target_positions.clear()
		r.modifier.target_rotations.clear()
		for track in r.bone_tracks:
			var target: Variant = pose.get(r.skeleton.get_bone_name(track.bone_idx))
			if target is Vector3 and track.type == Animation.TYPE_POSITION_3D:
				r.modifier.target_positions[track.bone_idx] = target
			elif target is Quaternion and track.type == Animation.TYPE_ROTATION_3D:
				r.modifier.target_rotations[track.bone_idx] = target
	if not r.node_tracks.is_empty():
		_advance_nodes(r, dt)
		for track in r.node_tracks:
			if not is_instance_valid(track.node):
				continue
			var target: Variant = pose.get(String(track.node.name))
			if (target is Vector3) == (track.type == Animation.TYPE_POSITION_3D) and target != null:
				_move_node(track, target, r.weight * joined)
			else:
				_note_base(track)


# Leaves a recipient to its own animation for now.
func _rest(r: Recipient, dt: float) -> void:
	if r.modifier != null and is_instance_valid(r.modifier):
		r.modifier.influence = 0.0
	if not r.node_tracks.is_empty():
		_advance_nodes(r, dt)
		for track in r.node_tracks:
			_note_base(track)


# Puts the nodes a recipient drives by hand back where its animation had them, and moves that on.
func _advance_nodes(r: Recipient, dt: float) -> void:
	for track in r.node_tracks:
		var node: Variant = track.get("node")
		if not node is Node3D or not is_instance_valid(node):
			continue
		if track.type == Animation.TYPE_POSITION_3D:
			node.position = track.base_pos
		else:
			node.quaternion = track.base_rot
	if r.player != null and is_instance_valid(r.player):
		r.player.advance(dt)


# Remembers where the animation has a node; false when the node is gone.
func _note_base(track: Dictionary) -> bool:
	var node: Variant = track.get("node")
	if not node is Node3D or not is_instance_valid(node):
		return false
	if track.type == Animation.TYPE_POSITION_3D:
		track.base_pos = node.position
	else:
		track.base_rot = node.quaternion
	return true


# Moves a node from where its animation has it towards `target` by `weight`.
func _move_node(track: Dictionary, target: Variant, weight: float) -> void:
	if not _note_base(track):
		return
	if track.type == Animation.TYPE_POSITION_3D:
		track.node.position = track.base_pos.lerp(target, weight)
	else:
		track.node.quaternion = track.base_rot.slerp(target, weight)


# Puts `session`'s recipients back: the modifier off, hand-driven nodes at their base, the player
# back on the idle process, the glow back to the clip's.
func _end(session: Session) -> void:
	for r in session.recipients:
		if r.modifier != null and is_instance_valid(r.modifier):
			r.modifier.influence = 0.0
			r.modifier.active = false
			r.modifier.target_positions.clear()
			r.modifier.target_rotations.clear()
		for track in r.node_tracks:
			var node: Variant = track.get("node")
			if node is Node3D and is_instance_valid(node):
				if track.type == Animation.TYPE_POSITION_3D:
					node.position = track.base_pos
				else:
					node.quaternion = track.base_rot
		if r.manual and r.player != null and is_instance_valid(r.player):
			r.player.callback_mode_process = AnimationMixer.ANIMATION_CALLBACK_MODE_PROCESS_IDLE
		for g in r.glow_tracks:
			_set_lip_glow(g.m, Vector3.ZERO, 0.0)
		r.weight = 0.0
	session.recipients.clear()


static func _is_named(value: Variant) -> bool:
	return value is String and not (value as String).is_empty()


func _enum_name(value: Variant) -> String:
	if value is String:
		return value
	if value is Dictionary and not value.is_empty():
		return str(value.keys()[0])
	return ""


# What mesh_fx.gd `set_lip_glow` does: the weighted talk glow its `_drive_mesh` draws next.
static func _set_lip_glow(m: Dictionary, rgb: Vector3, weight: float) -> void:
	if weight <= 0.0:
		m.erase("lip_glow")
	else:
		m["lip_glow"] = Vector4(rgb.x, rgb.y, rgb.z, clampf(weight, 0.0, 1.0))


# A mesh_fx track ({"c", "t", "v"}) at `time`, column `column`: linear between keys, the ends held
# (emitters.gd `_track_at`).
static func _track_at(track: Dictionary, time: float, column: int) -> float:
	var times: PackedFloat32Array = track["t"]
	var cols: int = track["c"]
	var v: PackedFloat32Array = track["v"]
	var n := times.size()
	var col := mini(column, cols - 1)
	if time <= times[0]:
		return v[col]
	if time >= times[n - 1]:
		return v[(n - 1) * cols + col]
	var hi := times.bsearch(time)
	var lo := hi - 1
	var span := times[hi] - times[lo]
	var f := (time - times[lo]) / span if span > 0.0 else 1.0
	return lerpf(v[lo * cols + col], v[hi * cols + col], f)
