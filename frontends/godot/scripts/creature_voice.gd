# SPDX-License-Identifier: GPL-3.0-or-later
extends RefCounted

## Creature voices: battle cries, attack grunts, pain, death, the answer
## to a click and lock results, from the creature's sound set (UTC SoundSetFile ->
## soundset.2da -> SSF -> StrRef -> the voice-over WAV of dialog.tlk). Presentation
## only: it reads events the core already sends, picks a variation with its own
## random generator (never the core's), and nothing in the core waits on it.
##
## EVERY TRIGGER RULE BELOW IS PROVISIONAL until they are
## confirmed against the original game. Where each
## came from:
##   attack grunt      KotOR.js actions/ActionPhysicalAttacks.ts (a random one of three per attack)
##   pain              KotOR.js module/ModuleCreature.ts (a random one of two per damage)
##   dead              KotOR.js ModuleCreature.ts and reone Creature::die
##   select            KotOR.js game/kotor/menu/InGameOverlay.ts and reone Party::onLeaderChanged
##                     (a random one of three when a member is made leader)
##   unlock result     KotOR.js ModuleDoor.ts and ModulePlaceable.ts (success and fail)
##   priority groups   KotOR.js audio/AudioEmitter.ts and module/ModuleCreature.ts: the party
##                     speaks in PLAYER_CHAT, everyone else in NON_PLAYER_CHAT, and prioritygroups.2da
##                     caps how many play at once
##   battle cry, critical hit, stealth, mines, poisoned: NEITHER reference plays
##                     these; they are the slot names and this author's memory of the original
##   channels: the controlled creature speaks on row 8 (one line, interrupts, 5..20 m),
##                     the rest of the party on row 9, others on 16 or 17 by soundapptype (30..50 m, 15..25 m);
##                     linear fade between the full and cutoff radii, culled beyond. Every trigger,
##                     the low-health rule and the gaps below stay.
##   gaps and chances  invented here to keep a big fight from becoming a wall of grunts
##
## Nothing is dropped silently: every drop adds to a counter (`counters()`), and
## `summary()` is logged when a module resets.

# Slot names (SSF order, cotoroid-formats SLOT_NAMES) per cue.
const BATTLE_CRY := ["battle_cry_1", "battle_cry_2", "battle_cry_3", "battle_cry_4", "battle_cry_5", "battle_cry_6"]
const SELECT := ["select_1", "select_2", "select_3"]
const ATTACK := ["attack_grunt_1", "attack_grunt_2", "attack_grunt_3"]
const PAIN := ["pain_grunt_1", "pain_grunt_2"]
const LOW_HEALTH := ["low_health"]
# A creature whose hit points fall from at least this share of the maximum to below it
# says its low-health line, in place of the pain grunt of that blow. PROVISIONAL
# (Unconfirmed) neither reference plays the slot; a quarter and "once per crossing,
# and no more than every 10 s" are this author's. Crossing is read from the event alone
# (hit points left plus hit points lost), so a heal re-arms it with no state kept here.
const LOW_HEALTH_NUM := 1
const LOW_HEALTH_DEN := 4

# Per-speaker minimum gap between two lines of one cue, in milliseconds (invented).
# An attack lasts a combat round, so a fighter grunts at most once a round anyway; the gap
# is what keeps damage over time, a flurry of hits or a repeated click from chaining lines.
const GAP_MS := {
	"battle_cry": 10000, "attack": 1500, "critical": 1500, "pain": 1500,
	"low_health": 10000, "select": 600, "unlock": 1000, "stealth": 3000, "mine": 1000, "poisoned": 4000, "dead": 0,
}
# Cues that may be dropped when their group is full; the others (death, the answer to a
# click, lock results) always play.
const DROPPABLE := ["battle_cry", "attack", "critical", "pain", "low_health", "poisoned", "stealth"]
# Used when prioritygroups.2da is missing or names no cap for a group (invented).
const FALLBACK_MAX_PLAYING := 3
# Where a voice is heard, above the feet (reone: 1.7 m).
const MOUTH_HEIGHT := 1.7

var _audio: Node
var _world: CotoroidWorld
var _rng := RandomNumberGenerator.new()
var _voices: Dictionary = {}
var _groups: Dictionary = {}
var _last_ms: Dictionary = {}
var _live: Array[Dictionary] = []
var _serial := 0
var _party_cache_tick := -1
var _party_entities: Dictionary = {}
var _leader_entity := -1
var _fight_started: Dictionary = {}
var _counters: Dictionary = {}
var _no_voice: Dictionary = {}
var clock_ms: Callable = Callable()


func setup(audio: Node, world: CotoroidWorld) -> void:
	_audio = audio
	_world = world
	_rng.seed = 0x0C070
	reset()


## Forgets everything tied to the module that was loaded (new area, load, new game).
func reset() -> void:
	if _counters.get("played", 0) > 0 or _total_dropped() > 0:
		print(summary())
	_voices.clear()
	_last_ms.clear()
	_live.clear()
	_fight_started.clear()
	_no_voice.clear()
	_party_entities.clear()
	_party_cache_tick = -1
	_counters = {}
	_groups = _world.voice_priority_groups() if _world != null else {}


func counters() -> Dictionary:
	return _counters.duplicate()


## One line for the log: what played and what was dropped, and why.
func summary() -> String:
	var parts: Array[String] = []
	for key in _counters.keys():
		parts.append("%s=%d" % [key, int(_counters[key])])
	parts.sort()
	return "creature_voice: %s; creatures_without_voice=%d" % [", ".join(parts), _no_voice.size()]


func on_events(events: Array) -> void:
	if _world == null:
		return
	# A creature that dies this tick does not also cry out in pain.
	var dying: Dictionary = {}
	for event in events:
		if event is Dictionary and event.has("Died"):
			dying[_key(event["Died"].get("entity", {}))] = true
	for event in events:
		if not event is Dictionary or event.is_empty():
			continue
		var kind: String = event.keys()[0]
		var p: Variant = event[kind]
		if not p is Dictionary:
			continue
		match kind:
			"AttackResolved":
				_attack(p)
			"Damaged":
				_damaged(p, dying)
			"Died":
				_say(p.get("entity", {}), "dead", ["dead"], true)
			"LeaderChanged":
				if _name(p.get("cause")) == "Command":
					_say(p.get("to", {}), "select", SELECT, false)
			"UnlockAttempted":
				if _name(p.get("method")) == "Security":
					var slot := "unlock_success" if bool(p.get("success", false)) else "unlock_failed"
					_say(p.get("actor", {}), "unlock", [slot], true)
			"StealthChanged":
				if bool(p.get("active", false)):
					_say(p.get("entity", {}), "stealth", ["begin_stealth"], true)
			"SkillUsed":
				var effect := _name(p.get("effect"))
				if effect == "MineLaid" or effect == "MineAttached":
					_say(p.get("actor", {}), "mine", ["lay_mine"], true)
				elif effect == "TrapDisarmed" or effect == "TrapRecovered":
					_say(p.get("actor", {}), "mine", ["disarm_mine"], true)
			"EffectApplied":
				if _name(p.get("kind")) == "Poison":
					_say(p.get("target", {}), "poisoned", ["poisoned"], true)
			"AttackEnded":
				_fight_started.erase(_key(p.get("actor", {})))


func _attack(p: Dictionary) -> void:
	var who: Dictionary = p.get("attacker", {})
	var key := _key(who)
	var first := not _fight_started.has(key)
	_fight_started[key] = true
	if bool(p.get("critical", false)):
		_say(who, "critical", ["critical_hit"], true)
	elif first and _has_any(who, BATTLE_CRY):
		# The first attack of an attack action is a battle cry; later ones grunt.
		_say(who, "battle_cry", BATTLE_CRY, true)
	else:
		_say(who, "attack", ATTACK, true)


## The creature has at least one of `slots` in its sound set (no counting: a probe).
func _has_any(identity: Dictionary, slots: Array) -> bool:
	var index := _world.entity_index_for_id(int(identity.get("index", -1)), int(identity.get("generation", -1)))
	if index < 0:
		return false
	var voice := _voice_of(identity, index, false)
	for slot in slots:
		if (voice.get("lines", {}) as Dictionary).has(slot):
			return true
	return false


func _damaged(p: Dictionary, dying: Dictionary) -> void:
	var target: Dictionary = p.get("target", {})
	if int(p.get("applied", 0)) <= 0 or dying.has(_key(target)):
		return
	if _crossed_low_health(target, p):
		if _has_any(target, LOW_HEALTH):
			_say(target, "low_health", LOW_HEALTH, true)
			return
		_bump("low_health_no_slot")
	_say(target, "pain", PAIN, true)


## Plays one line of `cue` for the creature `identity`: a random slot among the ones its
## sound set has. `positional` is false for a click answer, which is heard in the party's ears.
## Returns true when a sound started. Every refusal is counted.
func _say(identity: Variant, cue: String, slots: Array, positional: bool) -> bool:
	if not identity is Dictionary or identity.is_empty() or _audio == null:
		return false
	var index := _world.entity_index_for_id(int(identity.get("index", -1)), int(identity.get("generation", -1)))
	if index < 0 or (cue != "dead" and not _world.entity_alive(index)):
		_bump("dropped_gone")
		return false
	var voice := _voice_of(identity, index)
	if voice.is_empty():
		return false
	var lines: Dictionary = voice.lines
	var choices: Array[String] = []
	for slot in slots:
		if lines.has(slot):
			choices.append(str(lines[slot]))
	if choices.is_empty():
		_bump("slot_missing_%s" % cue)
		return false
	var now := _now_ms()
	var gap_key := "%s|%s" % [_key(identity), cue]
	var gap := int(GAP_MS.get(cue, 0))
	if gap > 0 and _last_ms.has(gap_key) and now - int(_last_ms[gap_key]) < gap:
		_bump("dropped_gap_%s" % cue)
		return false
	var group := _channel(index, voice)
	var info: Variant = _groups.get(group)
	var full_m := 0.0
	var cutoff_m := 0.0
	if positional and info is Dictionary:
		full_m = float(info.get("full_radius_m", 0.0))
		cutoff_m = float(info.get("cutoff_radius_m", 0.0))
		# A line from at or beyond the channel's cutoff radius is culled.
		if cutoff_m > 0.0 and _listener_distance(index) >= cutoff_m:
			_bump("dropped_cutoff_%s" % cue)
			return false
	if DROPPABLE.has(cue):
		if _group_full(group):
			# A channel marked `interrupt` (the controlled creature's) cuts its oldest line short.
			if info is Dictionary and bool(info.get("interrupt", false)) and _interrupt_oldest(group):
				_bump("interrupted_%s" % group)
			else:
				_bump("dropped_cap_%s" % cue)
				return false
	var resref: String = choices[_rng.randi_range(0, choices.size() - 1)]
	var at: Variant = null
	if positional:
		at = _world.interpolated_position(index) + Vector3(0.0, MOUTH_HEIGHT, 0.0)
	_serial += 1
	var token := "voice:%d" % _serial
	if not _audio.play_voice_cue(resref, at, token, int(_group_volume(group)), _group_pitch_milli(group), full_m, cutoff_m):
		_bump("failed_to_play")
		return false
	_last_ms[gap_key] = now
	_live.append({"token": token, "group": group})
	_bump("played")
	_bump("played_%s" % cue)
	return true


func _voice_of(identity: Dictionary, index: int, count := true) -> Dictionary:
	var key := _key(identity)
	if not _voices.has(key):
		_voices[key] = _world.creature_voice(index)
	var voice: Dictionary = _voices[key]
	if not bool(voice.get("is_creature", false)):
		return {}
	if (voice.lines as Dictionary).is_empty():
		if not count:
			return {}
		# Anything the core made without a template has no sound set to ask; the player takes
		# the set of their gender, and lands here only if the profile lacks it.
		if not _no_voice.has(key):
			_no_voice[key] = true
			_bump("creatures_without_voice_cues" if bool(voice.get("has_template", false)) else "creatures_without_template")
		_bump("dropped_no_voice")
		return {}
	return voice


## Row 8 for the controlled creature, row 9 for the rest of the party, rows 16 and 17 for everyone else by `soundapptype` (above 3 is large).
func _channel(index: int, voice: Dictionary) -> String:
	return "player_chat" if _is_controlled(index) else ("non_player_chat" if _is_party(index) else ("large_creature" if int(voice.get("soundapptype", -1)) > 3 else "small_creature"))


func _is_controlled(index: int) -> bool:
	_is_party(index)
	return _leader_entity == index


## Distance in metres from the party leader (the listener) to creature `index`.
func _listener_distance(index: int) -> float:
	_is_party(index)
	if _leader_entity < 0:
		return 0.0
	return _world.interpolated_position(index).distance_to(_world.interpolated_position(_leader_entity))


## Stops the oldest live line of `group`; false when none is left to stop.
func _interrupt_oldest(group: String) -> bool:
	for i in range(_live.size()):
		var entry: Dictionary = _live[i]
		if entry.group == group and _audio.is_voice_cue_active(str(entry.token)):
			_audio.stop_voice_cue(str(entry.token))
			_live.remove_at(i)
			return true
	return false


func _group_full(group: String) -> bool:
	var live := 0
	for i in range(_live.size() - 1, -1, -1):
		var entry: Dictionary = _live[i]
		if not _audio.is_voice_cue_active(str(entry.token)):
			_live.remove_at(i)
		elif entry.group == group:
			live += 1
	var info: Variant = _groups.get(group)
	var cap := FALLBACK_MAX_PLAYING
	if info is Dictionary and int(info.get("max_playing", 0)) > 0:
		cap = int(info.max_playing)
	else:
		_bump("group_cap_fallback_used")
	return live >= cap


func _group_volume(group: String) -> float:
	var info: Variant = _groups.get(group)
	if info is Dictionary:
		return clampf(float(info.get("volume", 127)) / 127.0 * 100.0, 0.0, 100.0)
	return 100.0


## A random pitch within the group's `playbackvariance` (octaves), from the presentation generator.
func _group_pitch_milli(group: String) -> int:
	var info: Variant = _groups.get(group)
	if not info is Dictionary or int(info.get("variance_permille", 0)) <= 0:
		return 1000
	var octaves := _rng.randf_range(-1.0, 1.0) * float(info.variance_permille) / 1000.0
	return int(round(1000.0 * pow(2.0, octaves)))


func _is_party(index: int) -> bool:
	var tick := _world.audio_tick()
	if tick != _party_cache_tick:
		_party_cache_tick = tick
		_leader_entity = -1
		_party_entities.clear()
		for member in _world.party_members():
			_party_entities[int(member.get("entity", -1))] = true
			if bool(member.get("leader", false)):
				_leader_entity = int(member.get("entity", -1))
	return _party_entities.has(index)


func _now_ms() -> int:
	return int(clock_ms.call()) if clock_ms.is_valid() else Time.get_ticks_msec()


func _total_dropped() -> int:
	var total := 0
	for key in _counters.keys():
		if str(key).begins_with("dropped_"):
			total += int(_counters[key])
	return total


func _bump(name: String) -> void:
	_counters[name] = int(_counters.get(name, 0)) + 1


func _key(identity: Variant) -> String:
	if identity is Dictionary:
		return "%d:%d" % [int(identity.get("index", -1)), int(identity.get("generation", -1))]
	return "?"


func _name(value: Variant) -> String:
	if value is String:
		return value
	if value is Dictionary and not value.is_empty():
		return str(value.keys()[0])
	return ""


## Whether this blow took a creature from at least a quarter of its maximum hit points
## to below it. The maximum comes from the core's character status (the event carries only
## what is left); a creature with no sheet counts `low_health_no_max`.
func _crossed_low_health(target: Dictionary, p: Dictionary) -> bool:
	var index := _world.entity_index_for_id(int(target.get("index", -1)), int(target.get("generation", -1)))
	if index < 0:
		return false
	var max_hp := _world.creature_max_hp(index)
	if max_hp <= 0:
		_bump("low_health_no_max")
		return false
	var after := int(p.get("hit_points", 0))
	var before := after + int(p.get("applied", 0))
	return after * LOW_HEALTH_DEN < max_hp * LOW_HEALTH_NUM and before * LOW_HEALTH_DEN >= max_hp * LOW_HEALTH_NUM
