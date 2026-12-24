# SPDX-License-Identifier: GPL-3.0-or-later
#
# The effects board's casts ("a synthetic environment with a caster and target
# ... just choosing a power and seeing it being cast and the effect on the target"). The board's
# two bodies stay on its own stage; what they do comes from a real core world kept out of sight:
#
# - A second CotoroidWorld loads a real module (`end_m01ab`) with a Jedi Consular 12 (Wisdom and
#   Charisma 18, so a power's save DC is a Jedi's) as the player, is taught every Force power of
#   the profile, walks to 6 m of the nearest hostile and makes it inert (World::make_inert: no
#   script reactions, so it takes the power without fighting back), and marks the world.
# - Each cast puts the marked world back (`bench_reset`) and casts the power with the player's own
#   command. The hidden world's events (script visual effects, damage, effect changes) are passed
#   to the board's visual_fx, combat_fx and status_looks with the caster and the target renamed to
#   the board's two bodies and positions moved onto the stage; its status looks are the board's
#   looks; and each body plays the clip the core gives the matching creature (the module scene's
#   own rule: candidate list, cue serial, elapsed time).
#
# Nothing here decides an outcome: the cast, the save, the damage and the looks are the core's.
# One line per cast is printed (`effects_board_casts: cast ...`); --cast-trace adds the hidden
# world's events and, every 20 frames, the clips the two bodies play.
extends Node

const MODULE := "end_m01ab"
const PC_CLASS := "jediconsular:12"
const PC_ABILITIES := "12,14,12,12,18,18"
const FORCE_POINTS := 999
const STAND_OFF_M := 6.0
## Non-hostile powers a player casts at someone else (rows of the standard FORCE_POWER_*
## constants: Affect Mind, Dominate Mind); every other non-hostile power is cast on the caster.
const AT_OTHERS := [6, 14]
## Seconds between casts of the same power.
const LOOP_S := 7.0
const BLEND := 0.15

signal ready_changed(ok: bool, note: String)

var board: Node          # smoke/effects_board.gd
var sim: Object = null   # the hidden CotoroidWorld
var stage_ready := false
var note := "not started"
var caster := -1
var target := -1
var powers: Array = []

var _row := -1
var _t := 0.0
var _running := false
var _held := false
# sim -> stage: rotate by _turn about y, then add _shift (metres, frontend axes)
var _turn := 0.0
var _origin := Vector3.ZERO
var _shift := Vector3.ZERO
var _anim := {}   # board actor -> {clip, serial}
var _casts := 0
var _trace := "--cast-trace" in OS.get_cmdline_user_args()
var _trace_n := 0


## Starts the hidden world. Returns at once; `stage_ready` turns true (and `ready_changed` fires) when the
## stage is set up, which takes a few seconds of the hidden world's time.
func start(profile: String) -> void:
	if sim != null or not ClassDB.class_exists("CotoroidWorld"):
		return
	sim = ClassDB.instantiate("CotoroidWorld")
	sim.name = "CastWorld"
	# A Godot extension built before these calls existed would stop the setup with a script error
	# and cast nothing: say so on the board instead.
	for m in ["bench_teach_all_powers", "bench_make_inert", "bench_mark", "bench_reset"]:
		if not sim.has_method(m):
			sim.free()
			sim = null
			note = "The Godot extension is older than the board: rebuild it (cargo build -p cotoroid-godot), then restart the board."
			printerr("effects_board_casts: " + note)
			ready_changed.emit(false, note)
			return
	sim.pc_class = PackedStringArray([PC_CLASS])
	sim.pc_abilities = PC_ABILITIES
	sim.pc_force_points = str(FORCE_POINTS)
	add_child(sim)
	note = "preparing the caster and the target..."
	if not bool(sim.load_module(profile, MODULE)):
		note = "the cast stage did not load: %s" % sim.last_error()
		ready_changed.emit(false, note)
		return
	sim.step_events.connect(_on_events)
	_prepare.call_deferred()


func _frames(n: int) -> void:
	for i in n:
		await get_tree().physics_frame


func _creature_ok(i: int) -> bool:
	return i >= 0 and i < sim.entity_count() and sim.entity_kind(i) == "creature" and sim.entity_alive(i) and i != caster


func _prepare() -> void:
	var old_scale := Engine.time_scale
	Engine.time_scale = 8.0
	_running = false
	await _frames(4)
	sim.bench_teach_all_powers(FORCE_POINTS)
	# The saber throws need a lightsaber in hand (an extension older than the call has none to give).
	var saber := str(sim.bench_arm_lightsaber()) if sim.has_method("bench_arm_lightsaber") else ""
	if _trace:
		print("EFFECTS_BOARD_CASTS saber=%s" % (saber if saber != "" else "-"))
	powers = sim.leader_powers()
	caster = sim.leader_index()
	var lp: Vector3 = sim.interpolated_position(caster)
	var best_d := INF
	for row in sim.hp_bars():
		var i := int(row["index"])
		var d := lp.distance_to(sim.interpolated_position(i))
		if _creature_ok(i) and d < best_d:
			best_d = d
			target = i
	if target < 0:
		Engine.time_scale = old_scale
		note = "no target in %s" % MODULE
		ready_changed.emit(false, note)
		return
	sim.bench_make_inert(target)
	for attempt in 4:
		lp = sim.interpolated_position(caster)
		var tp: Vector3 = sim.interpolated_position(target)
		if lp.distance_to(tp) <= STAND_OFF_M + 1.0:
			break
		# A closed door beside the caster is opened first (the module starts in a room).
		for i in sim.entity_count():
			if sim.entity_kind(i) == "door" and not sim.entity_open(i) and lp.distance_to(sim.interpolated_position(i)) < 6.0:
				sim.interact(i)
				for f in 180:
					await _frames(1)
					if sim.entity_open(i):
						break
		sim.move_to(caster, tp + (lp - tp).normalized() * STAND_OFF_M)
		for f in 300:
			await _frames(1)
			if sim.interpolated_position(caster).distance_to(tp) <= STAND_OFF_M + 1.0:
				break
	# The target is made inert again: walking up may have woken it.
	sim.bench_make_inert(target)
	await _frames(60)
	sim.bench_mark()
	Engine.time_scale = old_scale
	_fit_stage()
	stage_ready = true
	note = "caster: a Jedi Consular 12 · target: %s" % sim.entity_name(target)
	print("effects_board_casts: ready caster=%d target=%d distance_m=%.1f powers=%d" % [caster, target, sim.interpolated_position(caster).distance_to(sim.interpolated_position(target)), powers.size()])
	ready_changed.emit(true, note)
	if _row >= 0:
		play(_row)


# The board's two bodies stand as far apart as the creatures, on its x axis, facing each other.
func _fit_stage() -> void:
	var c: Vector3 = sim.interpolated_position(caster)
	var t: Vector3 = sim.interpolated_position(target)
	var flat := Vector2(t.x - c.x, t.z - c.z)
	var d := flat.length()
	_turn = atan2(flat.y, flat.x)   # rotated(UP, a) takes (x, 0, z) to z = -x sin a + z cos a: 0 here
	_origin = c
	_shift = Vector3(-d * 0.5, 0.0, 0.0)
	board.set_stage_spacing(d)


func to_stage(p: Vector3) -> Vector3:
	var v := p - _origin
	return v.rotated(Vector3.UP, _turn) + _shift


func row_label(row: int) -> String:
	for p in powers:
		if int(p["spell"]) == row:
			return String(p["label"])
	return ""


func at_target(row: int) -> bool:
	for p in powers:
		if int(p["spell"]) == row:
			return bool(p["hostile"]) or row in AT_OTHERS
	return true


## Casts power `row` now and every LOOP_S seconds after.
func play(row: int) -> void:
	_row = row
	_running = true
	_t = 0.0
	if not stage_ready:
		return
	sim.bench_reset()
	_anim.clear()
	board.clear_for_cast()
	var at := target if at_target(row) else -1
	var id: int = sim.cast_power(row, at)
	if id > 0:
		_casts += 1
	print("effects_board_casts: cast row=%d at=%d id=%d tick=%d fp=%s" % [row, at, id, int(sim.tick()), sim.leader_force_points()])


func stop() -> void:
	_running = false
	_row = -1
	_anim.clear()


func set_held(held: bool) -> void:
	_held = held
	if sim != null:
		sim.set_physics_process(not held)


func cast_count() -> int:
	return _casts


## One board frame: the loop, the bodies' places and clips, the looks.
func frame(dt: float) -> void:
	if not stage_ready or not _running:
		return
	board.set_tick(int(sim.tick()))
	if not _held:
		_t += dt
		if _t >= LOOP_S:
			play(_row)
			return
	for pair in [[caster, board.cast_source()], [target, board.cast_target()]]:
		var si: int = pair[0]
		var bi: int = pair[1]
		board.place_actor(bi, to_stage(sim.interpolated_position(si)))
		_drive(si, bi)
	board.face_each_other()
	if _trace:
		_trace_n += 1
		if _trace_n % 20 == 0:
			var clips := []
			for bi in [board.cast_source(), board.cast_target()]:
				for p in board.actor_players(bi):
					if is_instance_valid(p):
						clips.append("%d:%s@%.2f" % [bi, (p as AnimationPlayer).current_animation, (p as AnimationPlayer).current_animation_position])
			print("cast_trace t=%.2f tick=%d caster_cands=%s target_cands=%s clips=%s looks=%s" % [_t, int(sim.tick()), sim.entity_anim_candidates(caster), sim.entity_anim_candidates(target), clips, sim.status_looks()])
	var looks: Array = []
	for row in sim.status_looks():
		var bi := _board_index(int(row["index"]))
		if bi >= 0:
			var copy: Dictionary = (row as Dictionary).duplicate()
			copy["index"] = bi
			looks.append(copy)
	board.set_cast_looks(looks)


func _board_index(slot: int) -> int:
	if slot == caster:
		return board.cast_source()
	if slot == target:
		return board.cast_target()
	return -1


# The hidden world's events, renamed onto the board's bodies and stage.
func _on_events(json: String) -> void:
	if not stage_ready or not _running:
		return
	var parsed: Variant = JSON.parse_string(json)
	if not parsed is Array:
		return
	if _trace:
		for ev in parsed:
			var k: String = (ev as Dictionary).keys()[0] if ev is Dictionary and not (ev as Dictionary).is_empty() else "?"
			var sub := ""
			if k == "Presentation":
				sub = str((ev[k] as Dictionary).get("change", {}).keys())
			print("cast_trace event ", k, " ", sub)
	var out: Array = []
	for ev in parsed:
		out.append(_remap(ev))
	board.ingest_cast_events(out)


func _remap(v: Variant) -> Variant:
	if v is Dictionary:
		var d: Dictionary = v
		if d.size() == 2 and d.has("index") and d.has("generation"):
			var slot: int = sim.entity_index_for_id(int(d["index"]), int(d["generation"]))
			var bi := _board_index(slot)
			return {"index": bi if bi >= 0 else 9999, "generation": 0}
		if d.has("x_mm") and d.has("y_mm") and d.has("z_mm"):
			var m := Vector3(float(d["x_mm"]), float(d["z_mm"]), -float(d["y_mm"])) / 1000.0
			var s := to_stage(m)
			var moved := d.duplicate()
			moved["x_mm"] = roundi(s.x * 1000.0)
			moved["y_mm"] = roundi(-s.z * 1000.0)
			moved["z_mm"] = roundi(s.y * 1000.0)
			return moved
		var out := {}
		for k in d:
			out[k] = _remap(d[k])
		return out
	if v is Array:
		var a: Array = []
		for x in v:
			a.append(_remap(x))
		return a
	return v


# The clip of hidden creature `si` on board body `bi`, as scripts/module.gd plays it: the first
# candidate the body has; a cue (serial != 0) is sought to the core's elapsed time every frame.
func _drive(si: int, bi: int) -> void:
	var players: Array = board.actor_players(bi)
	if players.is_empty():
		return
	var serial: int = sim.entity_anim_serial(si)
	var looping: bool = sim.entity_anim_looping(si)
	var elapsed: float = sim.entity_anim_elapsed(si)
	var speed: float = sim.entity_anim_speed(si)
	var body: PackedStringArray = sim.entity_anim_candidates(si)
	var head: PackedStringArray = sim.entity_head_anim_candidates(si)
	var state: Dictionary = _anim.get(bi, {})
	var cue := serial != 0
	for p in players:
		var player := p as AnimationPlayer
		if player == null or not is_instance_valid(player):
			continue
		var clip := ""
		for list in [body, head]:
			for c in list:
				if player.has_animation(c):
					clip = c
					break
			if clip != "":
				break
		if clip == "":
			continue
		var key := str(player.get_instance_id())
		var was: String = state.get(key, "")
		var restart := clip != was or (cue and serial != int(state.get("serial", -1)))
		var anim: Animation = player.get_animation(clip)
		if restart:
			if anim != null:
				anim.loop_mode = Animation.LOOP_LINEAR if looping else Animation.LOOP_NONE
			player.play(clip, BLEND, speed if cue else 1.0)
			state[key] = clip
		if cue and anim != null:
			if not looping and anim.length > 0.0 and elapsed >= anim.length:
				player.seek(anim.length, true)
				player.pause()
			else:
				player.seek(elapsed, true)
				if _held:
					player.pause()
				elif not player.is_playing():
					player.play(clip, 0.0, speed)
	state["serial"] = serial
	_anim[bi] = state
