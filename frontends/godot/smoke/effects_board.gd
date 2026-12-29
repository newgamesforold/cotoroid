# SPDX-License-Identifier: GPL-3.0-or-later
#
# The effects preview board: a developer scene where one picks a hero and an enemy and steps
# through every new effect one by one (status looks, beams, typed hits, grenades, Force and feats), judging each.
# Not a test of outcomes; the verdicts go to review.json in the output folder (--out, default effects-board in user://).
#
#   godot --path frontends/godot res://smoke/effects_board.tscn -- --profile=k1-patched
#
# Options (after `--`): --profile=<p> (use that profile's asset cache for real bodies; none: synthetic
# capsules), --tier=<0-4>, --entry=<id>, --out=<dir> (output folder), --smoke (headless self-check, prints
# EFFECTS_BOARD_OK entries=<n>). --probe (with --profile: builds the real hero and enemy,
# steps the first entry of each group, then every Force and feats entry, and prints counts only:
# EFFECTS_BOARD_PROBE ...; fails when an effect entry draws nothing).
# Keys: Left/Right previous/next entry, Space replay, T swap the target (status looks and hits go on
# the hero, beams reverse), 0-4 effects tier, P pause the game clock, F flip the bodies' facing,
# Y looks right, N needs work, mouse drag orbits, wheel zooms, R resets the camera, H hides the
# panels, F12 saves a picture to the output folder. Click an entry in the left list
# to jump to it; the right lists pick the hero and the enemy (type to filter). B flips the
# v0.4.0 switch of fx_particles.gd (before/after) and starts the entry again; each
# verdict records its state ("billboard_v04": on, off, or absent while the switch is not built).
# The last choices are kept in user://effects_board.cfg.
#
# How each group is driven:
#  * Status looks: the real scripts/status_looks.gd on a board world (effects_board_world.gd) that
#    lists the entry's looks on the target; "Damaged" effect events every 2 s flare the poison look;
#    held looks also play the body's pose clip (paralyzed, sleep, horror) when it has one.
#  * Beams: a real beam_fx.gd from the attacker's hand to the target's chest, built again every
#    2.5 s (a beam lasts about 1 s in play; here it is kept alive between rebuilds).
#  * Typed hits: "Damaged" events through the real combat_fx.gd every 1.5 s.
#  * Grenades: a real explosion_fx.gd of the family at the target's feet, thrown again 1 s after
#    it ends. The scorch decal is visual_fx's job and is not drawn here.
#  * Force and feats: script visual effects (a VFX_* row) through the real visual_fx.gd, as the
#    core's Presentation event brings them, on the target, on the caster or at the caster's feet; the
#    row's models come from the profile (the adapter answers with no module loaded). Played again
#    every 2.5 s, a timed one 1 s after it ends. On synthetic bodies every row is a stand-in fountain.
#  * Emitters (v0.4.0, kind "model"): a content model from the profile's cache by resref,
#    through the real path (creature_model instance, EMITTERS.bind, then EMITTERS.drive each frame as
#    scripts/module.gd does), one per rule: gravity from mass (positive, negative), drag on point-to-point
#    emitters (an insect swarm, the wave_* foam in the sea models m26aa_se2 and m26ae_se2: whole
#    sea models, recentred, since a model is the unit the cache holds), particlerot spin, motion_blur bolts
#    (shot along the stage like a bolt, with the emitters' quads from EMITTERS.fx_attach as combat_fx.gd
#    does), linked ribbons (the model circles so the ribbon has a path) and aligned_to_world_z (the
#    hologram pedestals and the star map: must not change). The two bodies are hidden except for
#    bolts. Explosion emitters are detonated at each replay. With no profile (--smoke) the entry shows a
#    placeholder and counts as skipped; with --probe each must draw at least one emitter
#    (EFFECTS_BOARD_EMITTERS line, counts only).
extends Node3D

const UI := preload("res://scripts/ui_kit.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const AREA_LIGHTING := preload("res://scripts/area_lighting.gd")
const CREATURE_MODEL := preload("res://scripts/creature_model.gd")
const STATUS_LOOKS := preload("res://scripts/status_looks.gd")
const COMBAT_FX := preload("res://scripts/combat_fx.gd")
const BEAM := preload("res://scripts/beam_fx.gd")
const EXPLOSION := preload("res://scripts/explosion_fx.gd")
const VISUAL_FX := preload("res://scripts/visual_fx.gd")
const EMITTERS := preload("res://scripts/emitters.gd")
const MESH_FX := preload("res://scripts/mesh_fx.gd")
const EX_SMOKE := preload("res://smoke/explosion_fx.gd")
const PICK := preload("res://smoke/effects_gallery_pick.gd")
const BOARD_WORLD := preload("res://smoke/effects_board_world.gd")
const CATALOGUE := preload("res://smoke/effects_board_catalogue.gd")
const DROPDOWN := preload("res://smoke/effects_board_dropdown.gd")
const CASTS := preload("res://smoke/effects_board_casts.gd")
const POWER_FX := preload("res://scripts/fx_redesign/power_fx.gd")
const FX_REGISTRY := preload("res://scripts/fx_redesign/fx_registry.gd")
const FX_PARTICLES := preload("res://scripts/fx_particles.gd")
## The before/after switch of the v0.4.0 rules: a static var of fx_particles.gd (true: v0.4.0).
## Read and set by name, so the board still runs while the var is not there ("absent").
const V04_SWITCH := "research_v04"
## Seconds the bolt of a "fly" entry is hidden between shots, and the gap between the bodies for it.
const FLY_PAUSE := 1.2
const FLY_GAP := 8.0

const LEVELS := ["off", "low", "fast", "full", "ultra"]
const CFG_PATH := "user://effects_board.cfg"
const CFG_VERSION := 2
const DT := 1.0 / 60.0
const POISON_EVERY := 2.0
## Label hints for the default hero and enemy (`_first_row`), lowercase.
const HERO_HINTS := ["bastila", "carth"]
const ENEMY_HINTS := ["sith_soldier", "sithsoldier", "sith soldier", "sith_trooper", "sithtrooper"]
const HIT_EVERY := 1.5
const BEAM_EVERY := 2.5
const GRENADE_PAUSE := 1.0
## A script visual effect played once is played again this often (seconds); a timed one again 1 s
## after it ends.
const VISUAL_EVERY := 2.5
## Pose clips played under a held look (the first the body has).
const POSES := {"stasis": ["paralyzed"], "stun": ["paralyzed", "spasm"], "sleep": ["sleep"], "fear": ["horror"]}
const IDLES := ["pause1", "pause", "cpause1"]
const ACTOR_X := 2.0

var _profile := ""
var _out := ""
var _smoke := false
var _probe := false   # with a profile: build the real bodies, step a few entries, print counts only, quit
var _tier := 3
var _start_entry := ""
var _synthetic := true
var _synthetic_note := "synthetic bodies (no profile)"

var _entries: Array = []
var _index := 0
var _swap := false
var _held := false
var _flip := false
var _rows: Array = []
var _hero_row := -1
var _enemy_row := -1
var _reviews := {}
var _review_path := ""

var _real: Object = null
var _builder: Object = null
var _bworld: Node
var _bmod: Node3D
var _lighting: Node
var _env: Environment
var _camera: Camera3D
var _looks: Node
var _cfx: Node
var _beam: Node3D = null
var _explosion: Node3D = null
var _vfx: Node
var _power: Node          # the redesigned power looks (scripts/fx_redesign/power_fx.gd), fed by _vfx
var _vis_t := 0.0
var _emitter_clock := 0.0
var _actors := {}
var _hooks := {}
var _orbit := {}
var _dragging := false
var _stage: Node3D
var _casts: Node = null          # the real casts (smoke/effects_board_casts.gd), with a profile only
var _cast_spacing := 4.0
var _was_cast := false
var _wide_pair := false          # the bodies stand FLY_GAP apart (a bolt entry)
var _model: Node3D = null        # the "model" entry's content model, inside _model_pivot
var _model_pivot: Node3D = null
var _model_label: Label3D = null # the placeholder of a model that could not be drawn
var _model_note := ""
var _model_t := 0.0              # seconds since the model was spawned
var _model_span := 0.0           # metres across its emitters (the sea models are wide)
var _model_skipped := 0          # smoke: model entries with no profile

var _tick_acc := 0.0
var _poison_t := 0.0
var _hit_t := 0.0
var _beam_t := 0.0
var _gren_wait := 0.0
var _beam_serial := 0
var _baseline := {}
var _photos := 0

var _ui: Control
var _tree: Tree
var _title: Label
var _checks: Label
var _look: Label
var _info: Label
var _verdict_label: Label
var _note: LineEdit
var _ok_button: Button
var _bad_button: Button
const NOTE_HINT := "Note (kept with the verdict)"
## When this run of the board started (UTC, the verdicts' own format): a verdict recorded before it
## belongs to an earlier review round.
var _run_started := Time.get_datetime_string_from_system(true) + "Z"
var _hero_pick: Button     # searchable drop-downs (smoke/effects_board_dropdown.gd)
var _enemy_pick: Button
var _syncing := false
var _tree_items: Array = []


func _ready() -> void:
	_parse_args()
	_entries = CATALOGUE.entries()
	_review_path = "user://effects_board_smoke_review_%d.json" % OS.get_process_id() if _smoke else _lab_dir().path_join("review.json")
	if _smoke:
		DirAccess.remove_absolute(ProjectSettings.globalize_path(_review_path))
	_load_reviews()
	_build_rig()
	_open_world()
	if not _synthetic:
		_casts = CASTS.new()
		_casts.name = "Casts"
		_casts.board = self
		add_child(_casts)
		_casts.ready_changed.connect(func(_ok: bool, _note: String) -> void:
			if _ok:
				_power.set_names(_casts.sim)
				_set_power_tooltips()
			_refresh_labels()
			if _is_cast():
				_camera_for_entry())
		_casts.start(_profile)
	_build_ui()
	if not _smoke:
		_load_config()
	_fill_lists()
	_set_tier(_tier)
	if _smoke:
		_run_smoke.call_deferred()
	elif _probe:
		_run_probe.call_deferred()


func _exit_tree() -> void:
	if _builder != null:
		_builder.free_templates()


func _parse_args() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--profile="):
			_profile = arg.substr(10)
		elif arg.begins_with("--out="):
			_out = arg.substr(6)
		elif arg.begins_with("--tier="):
			_tier = clampi(arg.substr(7).to_int(), 0, 4)
		elif arg.begins_with("--entry="):
			_start_entry = arg.substr(8)
		elif arg == "--smoke":
			_smoke = true
			_profile = ""
		elif arg == "--probe":
			_probe = true


func _lab_dir() -> String:
	if _out != "":
		return _out
	return OS.get_user_data_dir().path_join("effects-board")


# ---------------------------------------------------------------- rig, world, bodies

func _build_rig() -> void:
	_env = Environment.new()
	var world_env := WorldEnvironment.new()
	world_env.environment = _env
	add_child(world_env)
	_camera = Camera3D.new()
	_camera.current = true
	_camera.fov = 55.0
	_camera.far = 300.0
	add_child(_camera)
	var key := DirectionalLight3D.new()
	key.rotation_degrees = Vector3(-48.0, 35.0, 0.0)
	key.light_energy = 0.55
	add_child(key)
	_lighting = AREA_LIGHTING.new()
	add_child(_lighting)
	_lighting.setup(null, _camera, world_env)
	_lighting.set_area({"ambient": Color(0.6, 0.6, 0.62)})
	var floor_mesh := MeshInstance3D.new()
	var plane := PlaneMesh.new()
	plane.size = Vector2(40, 40)
	floor_mesh.mesh = plane
	var floor_mat := StandardMaterial3D.new()
	floor_mat.albedo_color = Color(0.34, 0.34, 0.36)
	floor_mat.roughness = 0.95
	floor_mesh.material_override = floor_mat
	add_child(floor_mesh)
	var wall := MeshInstance3D.new()
	var quad := QuadMesh.new()
	quad.size = Vector2(40, 14)
	wall.mesh = quad
	wall.position = Vector3(0, 7, -9)
	var wall_mat := StandardMaterial3D.new()
	wall_mat.albedo_color = Color(0.5, 0.5, 0.53)
	wall.material_override = wall_mat
	add_child(wall)
	_stage = Node3D.new()
	_stage.name = "Stage"
	add_child(_stage)
	_bworld = BOARD_WORLD.new()
	_bworld.name = "BoardWorld"
	add_child(_bworld)
	_bmod = BOARD_WORLD.BoardModule.new()
	_bmod.name = "BoardModule"
	add_child(_bmod)
	_looks = STATUS_LOOKS.new()
	add_child(_looks)
	_looks.world = _bworld
	_looks.module = _bmod
	_looks.set_enabled(true)
	_cfx = COMBAT_FX.new()
	add_child(_cfx)
	_cfx.set_process(false)
	_cfx.setup(_bworld, _bmod)
	_bmod.loader = _load_model
	_vfx = VISUAL_FX.new()
	add_child(_vfx)
	_vfx.set_process(false)
	_vfx.setup(_bworld, _bmod)
	_power = POWER_FX.new()
	add_child(_power)
	_power.set_process(false)
	_power.setup(_bworld, _bmod)
	_vfx.designed = _power
	_reset_camera()


func _open_world() -> void:
	_rows = []
	_synthetic = true
	# No --profile opens the configured default profile, as the title screen does ("").
	if not _smoke and ClassDB.class_exists("CotoroidWorld"):
		_real = ClassDB.instantiate("CotoroidWorld")
		if _real != null:
			_real.set_physics_process(false)
			add_child(_real)
			if bool(_real.open_profile(_profile)):
				_bworld.real = _real
				for r in _real.appearance_rows():
					if r is Dictionary and bool(r.get("cached", false)):
						_rows.append(r)
				if not _rows.is_empty():
					_synthetic = false
					_builder = CREATURE_MODEL.new()
					_builder.setup(_real)
				else:
					_synthetic_note = "synthetic bodies (profile %s has no cached bodies)" % _profile_name()
			else:
				_synthetic_note = "synthetic bodies (profile %s did not open)" % _profile_name()
	elif not _smoke:
		_synthetic_note = "synthetic bodies (the extension is not loaded)"
	if _synthetic:
		_rows = [
			{"row": 0, "label": "Synthetic hero A", "player": true, "split": false},
			{"row": 1, "label": "Synthetic hero B", "player": true, "split": false},
			{"row": 2, "label": "Synthetic enemy A", "player": false, "split": false},
			{"row": 3, "label": "Synthetic enemy B", "player": false, "split": false},
		]
		if not _smoke:
			printerr("effects_board: " + _synthetic_note)
	if _synthetic:
		_bworld.real = null
	_hero_row = _first_row(true)
	_enemy_row = _first_row(false)


func _profile_name() -> String:
	return _profile if _profile != "" else "(the default)"


## The default hero and enemy: the first row whose label holds one of the hints, in hint order (a
## companion for the hero, a Sith soldier for the enemy); else the first player row, and the first
## whole creature that is not a player row. Only the defaults: any row can be picked, and the last
## pick is kept.
func _first_row(player: bool) -> int:
	for hint in (HERO_HINTS if player else ENEMY_HINTS):
		for r in _rows:
			if str(r.label).to_lower().contains(hint):
				return int(r.row)
	for r in _rows:
		if bool(r.player) == player and (player or not bool(r.split)):
			return int(r.row)
	return int(_rows[0].row) if not _rows.is_empty() else -1


func _row_label(row: int) -> String:
	for r in _rows:
		if int(r.row) == row:
			return "%s (%d)" % [r.label, row]
	return str(row)


func _make_body(row: int, hero: bool) -> Node3D:
	if not _synthetic and _real != null:
		var info: Dictionary = _real.appearance_body(row)
		if bool(info.get("ok", false)):
			var body: Node3D = _builder.build_body(str(info.model), str(info.texture), str(info.head), str(info.fallback_model))
			if body != null:
				return body
	return _synthetic_body(row, hero)


func _synthetic_body(row: int, hero: bool) -> Node3D:
	var body := Node3D.new()
	var alt := row % 2 == 1
	var tint := Color(0.3, 0.45, 0.8) if hero else Color(0.8, 0.35, 0.3)
	if alt:
		tint = tint.lightened(0.25)
	var height := 1.5 if not alt else 1.8
	var torso := MeshInstance3D.new()
	var capsule := CapsuleMesh.new()
	capsule.radius = 0.28
	capsule.height = height
	torso.mesh = _array_mesh(capsule, tint)
	torso.position = Vector3(0.0, height * 0.5, 0.0)
	body.add_child(torso)
	var head := MeshInstance3D.new()
	var ball := SphereMesh.new()
	ball.radius = 0.16
	ball.height = 0.32
	head.mesh = _array_mesh(ball, Color(0.75, 0.6, 0.5))
	head.position = Vector3(0.0, height + 0.15, 0.0)
	body.add_child(head)
	return body


# The looks' twins copy ArrayMesh surfaces only, so a primitive is baked into one.
static func _array_mesh(prim: PrimitiveMesh, tint: Color) -> ArrayMesh:
	var am := ArrayMesh.new()
	am.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, prim.get_mesh_arrays())
	var mat := StandardMaterial3D.new()
	mat.albedo_color = tint
	mat.roughness = 0.8
	am.surface_set_material(0, mat)
	return am


func _build_actor(i: int) -> void:
	if _actors.has(i):
		var old: Node = _actors[i].holder
		_bmod.holders.erase(i)
		_stage.remove_child(old)
		old.free()
		_actors.erase(i)
	var row := _hero_row if i == 0 else _enemy_row
	var holder := Node3D.new()
	holder.name = "Hero" if i == 0 else "Enemy"
	var body := _make_body(row, i == 0)
	holder.add_child(body)
	holder.position = _bworld.positions[i]
	_stage.add_child(holder)
	_bmod.holders[i] = holder
	_actors[i] = {"holder": holder, "body": body, "players": body.find_children("*", "AnimationPlayer", true, false), "pose": ""}
	_face_actors()
	_hooks.clear()
	_idle(i)


func _face_actors() -> void:
	var turn := PI if _flip else 0.0
	if _actors.has(0):
		_actors[0].holder.rotation.y = -PI * 0.5 + turn
	if _actors.has(1):
		_actors[1].holder.rotation.y = PI * 0.5 + turn


# ---------------------------------------------------------------- clips

static func _find_clip(player: AnimationPlayer, want: String) -> String:
	if player.has_animation(want):
		return want
	for n in player.get_animation_list():
		var low := String(n).to_lower()
		if low == want or low.ends_with("/" + want):
			return String(n)
	return ""


# Plays the first of `names` any player of the actor has, looped; false when none. `fuzzy` also
# takes any clip whose name holds the word (the idle fallback).
func _play(i: int, names: Array, fuzzy := false) -> bool:
	if not _actors.has(i):
		return false
	var played := false
	for p in _actors[i].players:
		var player := p as AnimationPlayer
		if player == null or not is_instance_valid(player):
			continue
		var clip := ""
		for n in names:
			clip = _find_clip(player, str(n))
			if clip != "":
				break
		if clip == "" and fuzzy:
			for n in player.get_animation_list():
				if String(n).to_lower().contains("pause"):
					clip = String(n)
					break
		if clip == "":
			continue
		var anim: Animation = player.get_animation(clip)
		if anim != null:
			anim.loop_mode = Animation.LOOP_LINEAR
		player.play(clip)
		player.speed_scale = 0.0 if _held else 1.0
		played = true
	return played


func _idle(i: int) -> void:
	_actors[i]["pose"] = ""
	_play(i, IDLES, true)


func _apply_hold() -> void:
	if _casts != null:
		_casts.set_held(_held)
	for i in _actors:
		for p in _actors[i].players:
			if is_instance_valid(p):
				(p as AnimationPlayer).speed_scale = 0.0 if _held else 1.0
	if _model != null and is_instance_valid(_model):
		for p in _model.find_children("*", "AnimationPlayer", true, false):
			(p as AnimationPlayer).speed_scale = 0.0 if _held else 1.0


# ---------------------------------------------------------------- tier, entries

func _set_tier(t: int) -> void:
	_tier = clampi(t, 0, 4)
	_lighting.set_fx(LEVELS[_tier])
	_env.background_mode = Environment.BG_COLOR
	_env.background_color = Color(0.09, 0.1, 0.12)
	if MODERN_FX.tier != _tier:
		MODERN_FX.tier = _tier
		MODERN_FX.version += 1
	_start_entry_now()
	_save_config()


func _target() -> int:
	return 0 if _swap else 1


func _source() -> int:
	return 1 if _swap else 0


func _select(i: int, jump := true) -> void:
	_index = clampi(i, 0, _entries.size() - 1)
	# A note belongs to its entry: moving on drops what was typed and not recorded, and shows the
	# new entry's own note from this run (if any).
	if _note != null:
		_note.release_focus()
		var r: Variant = _reviews.get(str(_entries[_index].id))
		_note.text = str(r.get("note", "")) if _this_run(r) else ""
	if jump:
		_sync_tree()
	_start_entry_now()
	_refresh_labels()
	_save_config()
	_camera_for_entry()


# Clears whatever the last entry drew and starts the current one.
func _start_entry_now() -> void:
	if not _actors.has(0):
		_build_actor(0)
		_build_actor(1)
	_clear_effects()
	var e: Dictionary = _entries[_index]
	var t := _target()
	if _was_cast and str(e.kind) != "cast":
		_leave_cast()
	_was_cast = str(e.kind) == "cast"
	if _wide_pair and str(e.kind) != "model":
		_place_pair(ACTOR_X * 2.0)
		_wide_pair = false
	for i in _actors:
		(_actors[i].holder as Node3D).visible = true
	match str(e.kind):
		"cast":
			_place_pair(_cast_spacing)
			if _casts != null:
				_casts.play(int(e.arg))
		"status":
			var list: Array = []
			for l in e.arg:
				list.append({"index": t, "look": l, "permanent": true, "ticks_left": 0})
			_bworld.looks = list
			_looks.ingest([{"EffectApplied": {"tick": _bworld.tick, "target": {"index": t, "generation": 0}}}])
			_poison_t = 0.4
			for l in e.arg:
				if POSES.has(l):
					if _play(t, POSES[l]):
						_actors[t]["pose"] = str(l)
					break
		"beam":
			_make_beam()
			_beam_t = BEAM_EVERY
		"hit":
			_baseline = _cfx.stats()
			_hit_t = 0.05
		"grenade":
			_gren_wait = 0.0
		"visual":
			_vis_t = 0.0
		"model":
			_start_model(e)
	_refresh_labels()


func _clear_effects() -> void:
	_bworld.looks = []
	_looks.ingest([{"EffectRemoved": {"tick": _bworld.tick}}])
	_looks.refresh()
	for i in _actors:
		if str(_actors[i].pose) != "":
			_idle(i)
	_cfx.reset()
	_vfx.reset()
	_power.reset()
	_bmod.emitter_roots.clear()
	_free_model()
	if _beam != null and is_instance_valid(_beam):
		_beam.free()
	_beam = null
	if _explosion != null and is_instance_valid(_explosion):
		_explosion.free()
	_explosion = null
	_baseline = _cfx.stats()


func _replay() -> void:
	_start_entry_now()


# ---------------------------------------------------------------- the real casts (effects_board_casts.gd)

func _is_cast() -> bool:
	return not _entries.is_empty() and str(_entries[_index].kind) == "cast"


# The two bodies `d` metres apart on the stage's x axis, facing each other.
func _place_pair(d: float) -> void:
	_bworld.positions[0] = Vector3(-d * 0.5, 0.0, 0.0)
	_bworld.positions[1] = Vector3(d * 0.5, 0.0, 0.0)
	for i in _actors:
		_actors[i].holder.position = _bworld.positions[i]
	_face_actors()


# Out of a cast: the bodies back where the other entries put them, idle.
func _leave_cast() -> void:
	if _casts != null:
		_casts.stop()
	_place_pair(ACTOR_X * 2.0)
	for i in _actors:
		_idle(i)


## The caster and target as far apart as the hidden world's (called once it is set up).
func set_stage_spacing(d: float) -> void:
	_cast_spacing = d
	if _is_cast():
		_place_pair(d)


func cast_source() -> int:
	return _source()


func cast_target() -> int:
	return _target()


func place_actor(i: int, at: Vector3) -> void:
	if _actors.has(i):
		_actors[i].holder.position = at
		_bworld.positions[i] = at


## The two bodies turned to face each other where they stand (the cast moves them; T swaps them).
func face_each_other() -> void:
	if not (_actors.has(0) and _actors.has(1)):
		return
	var turn := PI if _flip else 0.0
	for i in [0, 1]:
		var d: Vector3 = _actors[1 - i].holder.position - _actors[i].holder.position
		if Vector2(d.x, d.z).length() > 0.01:
			_actors[i].holder.rotation.y = atan2(-d.z, d.x) - PI * 0.5 + turn


func actor_players(i: int) -> Array:
	return _actors[i].players if _actors.has(i) else []


func set_cast_looks(list: Array) -> void:
	if list != _bworld.looks:
		_bworld.looks = list
		_looks.refresh()


func ingest_cast_events(events: Array) -> void:
	_vfx.ingest(events)
	_cfx.ingest(events)
	_looks.ingest(events)


## The hidden world's clock: combat_fx and the looks schedule by the core tick of the events.
func set_tick(tick: int) -> void:
	_bworld.tick = tick


func clear_for_cast() -> void:
	_clear_effects()


# ---------------------------------------------------------------- driving the effects

func _frame(dt: float) -> void:
	_bworld.held = _held
	if not _held:
		_tick_acc += dt * 60.0
		while _tick_acc >= 1.0:
			_tick_acc -= 1.0
			_bworld.tick += 1
	var e: Dictionary = _entries[_index]
	var t := _target()
	_looks.step(dt, _held)
	match str(e.kind):
		"status":
			if (e.arg as Array).has("poison") and not _held:
				_poison_t -= dt
				if _poison_t <= 0.0:
					_poison_t = POISON_EVERY
					_looks.ingest([_damaged(t, "Effect", 8)])
		"beam":
			if not _held:
				_beam_t -= dt
				if _beam_t <= 0.0:
					_beam_t = BEAM_EVERY
					_make_beam()
			_move_beam(dt)
		"hit":
			if not _held:
				_hit_t -= dt
				if _hit_t <= 0.0:
					_hit_t = HIT_EVERY
					_fire_hit(str(e.arg))
		"grenade":
			_step_grenade(dt, str(e.arg))
		"visual":
			_step_visual(dt, e.arg)
		"model":
			_step_model(dt, e.arg)
		"cast":
			if _casts != null:
				_casts.frame(dt)
	_cfx.tick_frame(_bworld.tick, 0.0, _held)
	_vfx.step(dt, _held)
	_power.player = _source()
	_power.step(dt, _held)
	_drive_emitters(dt)


func _damaged(target: int, cause: Variant, bits: int) -> Dictionary:
	return {"Damaged": {
		"tick": _bworld.tick, "target": {"index": target, "generation": 0}, "source": null, "cause": cause,
		"amount": 8, "damage_type": bits, "applied": 8, "prevented": 0, "hit_points": 20,
	}}


func _fire_hit(kind: String) -> void:
	var bits := 8 if kind == "poison_tick" else int(CATALOGUE.HIT_BITS[kind])
	_cfx.ingest([_damaged(_target(), "Effect", bits)])


func _make_beam() -> void:
	if _beam != null and is_instance_valid(_beam):
		_beam.free()
	_beam_serial += 1
	var node: Node3D = BEAM.new()
	node.build(null, 1234 + _beam_serial * 7919, str(_entries[_index].arg))
	add_child(node)
	_beam = node
	_move_beam(0.0)


func _move_beam(dt: float) -> void:
	if _beam == null or not is_instance_valid(_beam):
		return
	var a: Vector3 = BEAM.point(_bworld, _bmod, _source(), BEAM.BODY_HAND, _hooks)
	var z: Vector3 = BEAM.point(_bworld, _bmod, _target(), BEAM.BODY_CHEST, _hooks)
	_beam.set_ends(a, z)
	_beam.set_held(_held)
	_beam.advance(dt)


func _step_grenade(dt: float, family: String) -> void:
	if _explosion == null or not is_instance_valid(_explosion):
		_gren_wait -= dt
		if _gren_wait > 0.0:
			return
		var spec: Dictionary = EXPLOSION.default_spec()
		spec["family"] = family
		var n: Node3D = EXPLOSION.new()
		n.build(spec)
		n.top_level = true
		add_child(n)
		n.global_position = _bworld.positions[_target()]
		_explosion = n
		return
	_explosion.set_held(_held)
	if not _explosion.advance(dt) or float(_explosion.age) >= float(_explosion.life):
		_explosion.free()
		_explosion = null
		_gren_wait = GRENADE_PAUSE


# A script visual effect (`arg` {effect, ticks, on}) through the real visual_fx.gd, as the core's
# Presentation event would bring it: on the target or the caster, or at the caster's feet. Played
# again VISUAL_EVERY seconds after it starts, or 1 s after a timed one ends.
func _step_visual(dt: float, arg: Dictionary) -> void:
	if _held:
		return
	if arg.has("shield") and has_meta("shield_hits"):
		_shield_hits(dt, arg)
	_vis_t -= dt
	if _vis_t > 0.0:
		return
	var ticks := int(arg.get("ticks", 0))
	_vis_t = maxf(VISUAL_EVERY, float(ticks) / 60.0 + 1.0)
	var on := str(arg.get("on", "target"))
	var who := _source() if on != "target" else _target()
	var p := {"effect": int(arg.effect), "ticks": ticks, "permanent": false}
	if arg.has("shield"):
		p["shield"] = arg.shield
		# (fx-redesign 4.2) The other body hits the shield now and then; the hits go to scripts/visual_fx.gd.
		set_meta("shield_hits", [0.9, 2.1, 3.3, 4.5, 4.6])
	if on == "place":
		var at: Vector3 = _bworld.positions[who]
		p["position"] = {"x_mm": roundi(at.x * 1000.0), "y_mm": roundi(-at.z * 1000.0), "z_mm": roundi(at.y * 1000.0)}
		_vfx.ingest([{"Presentation": {"change": {"VisualEffectAtLocation": p}}}])
	else:
		p["entity"] = {"index": who, "generation": 0}
		_vfx.ingest([{"Presentation": {"change": {"VisualEffectOnObject": p}}}])


# A shield entry: the other body strikes the holder at the times left in the `shield_hits` meta.
func _shield_hits(dt: float, arg: Dictionary) -> void:
	var left: Array = get_meta("shield_hits")
	var holder := _source() if str(arg.get("on", "target")) != "target" else _target()
	var other := _target() if holder == _source() else _source()
	for i in range(left.size() - 1, -1, -1):
		left[i] = float(left[i]) - dt
		if float(left[i]) <= 0.0:
			left.remove_at(i)
			var ev := _damaged(holder, "Effect", 4096)
			ev["Damaged"]["source"] = {"index": other, "generation": 0}
			_vfx.ingest([ev])
	set_meta("shield_hits", left)


# The effect models' keyed emitters, as scripts/module.gd `_update_emitters` drives them.
func _drive_emitters(dt: float) -> void:
	if not _held:
		_emitter_clock += dt
	for i in range(_bmod.emitter_roots.size() - 1, -1, -1):
		var r: Dictionary = _bmod.emitter_roots[i]
		if not is_instance_valid(r.root):
			_bmod.emitter_roots.remove_at(i)
			continue
		var player: AnimationPlayer = r.player if is_instance_valid(r.player) else null
		EMITTERS.drive(r.root, player, _emitter_clock)
		MESH_FX.drive(r.root, player, _emitter_clock)


# The model loader of the board module: the profile's converted model, or, on synthetic bodies, a
# stand-in: a slow additive fountain (the shape of an impact such as Force Push's stars).
func _load_model(resref: String) -> Node3D:
	if not _synthetic and _builder != null:
		return _builder.instance(resref)
	if resref != BOARD_WORLD.SYNTHETIC_MODEL:
		return null
	var m := Node3D.new()
	var c: Dictionary = EX_SMOKE.controllers(0.4, [0.85, 0.0, 0.87], 1.0)
	c["velocity"] = [0.0]
	c["spread"] = [0.0]
	c["birthrate"] = [20.0]
	EX_SMOKE.emitter(m, "stars", "fountain", "lighten", "normal", c)
	return m


func _process(delta: float) -> void:
	if _smoke:
		return
	_frame(delta)
	if not _orbit.is_empty():
		_apply_orbit()


# ---------------------------------------------------------------- emitter models (v0.4.0)

## fx_particles.gd as a plain Variant: its static vars are read and set by name (the parser refuses `get` on the class).
static func _fx_script() -> Variant:
	return FX_PARTICLES


## The v0.4.0 switch: "on", "off", or "absent" while fx_particles.gd has no such static var.
func v04_state() -> String:
	var v: Variant = _fx_script().get(V04_SWITCH)
	if v == null:
		return "absent"
	return "on" if bool(v) else "off"


## The B key: flips the switch (when it exists), drops the converted models the builder keeps (a switch read
## when a model is built takes effect on the next copy) and starts the entry again.
func toggle_v04() -> void:
	var v: Variant = _fx_script().get(V04_SWITCH)
	if v == null:
		if _verdict_label != null:
			_verdict_label.text = "No %s switch in fx_particles.gd yet" % V04_SWITCH
		return
	_fx_script().set(V04_SWITCH, not bool(v))
	if _builder != null:
		_builder.free_templates()
	_start_entry_now()
	_camera_for_entry()
	_refresh_labels()


func _free_model() -> void:
	if _model_pivot != null and is_instance_valid(_model_pivot):
		_model_pivot.free()
	_model_pivot = null
	_model = null
	if _model_label != null and is_instance_valid(_model_label):
		_model_label.free()
	_model_label = null


# Starts a "model" entry: the bodies hidden (bolts keep them, further apart), the model spawned.
func _start_model(e: Dictionary) -> void:
	var a: Dictionary = e.arg
	var fly := str(a.get("mode", "still")) == "fly"
	if fly:
		_place_pair(FLY_GAP)
		_wide_pair = true
	var bodies := bool(a.get("bodies", false))
	for i in _actors:
		(_actors[i].holder as Node3D).visible = bodies
	_spawn_model(a)


# A fresh copy of the model, as module.gd's `_instance` gives one (the board module binds its emitters and
# lists them for `_drive_emitters`), started on its clip. With no profile or no such model: a placeholder.
func _spawn_model(a: Dictionary) -> void:
	_free_model()
	_bmod.emitter_roots.clear()
	_model_t = 0.0
	_model_span = 0.0
	var resref := str(a.model)
	var inst: Node3D = _bmod.instance_model(resref)
	_model_pivot = Node3D.new()
	_model_pivot.name = "ModelPivot"
	_stage.add_child(_model_pivot)
	if inst == null:
		_model_note = ("This entry needs a profile (the model %s comes from its asset cache): run with --profile=<p>." % resref) if _synthetic \
			else "The model %s is not in the profile's asset cache." % resref
		_model_label = Label3D.new()
		_model_label.text = "%s\nneeds a profile" % resref if _synthetic else "%s\nnot in the cache" % resref
		_model_label.billboard = BaseMaterial3D.BILLBOARD_ENABLED
		_model_label.position = Vector3(0, 1.2, 0)
		_model_label.pixel_size = 0.005
		_model_label.modulate = Color(1.0, 0.8, 0.3)
		_stage.add_child(_model_label)
		return
	_model_note = ""
	_model = inst
	_model_pivot.add_child(inst)
	var mode := str(a.get("mode", "still"))
	if mode == "fly":
		var from: Vector3 = BEAM.point(_bworld, _bmod, _source(), BEAM.BODY_HAND, _hooks)
		var to: Vector3 = BEAM.point(_bworld, _bmod, _target(), BEAM.BODY_CHEST, _hooks)
		_model_pivot.look_at_from_position(from, to)
		# The quads of the bolt's single and explosion emitters, as combat_fx.gd draws a meshless bolt.
		var flight := from.distance_to(to) / float(a.get("speed", 42.0))
		EMITTERS.fx_attach(inst, flight, float(a.get("speed", 42.0)), true, 1.5)
	else:
		_centre_model(inst)
	var clip := str(a.get("clip", ""))
	for p in inst.find_children("*", "AnimationPlayer", true, false):
		var player := p as AnimationPlayer
		var clip_name := _find_clip(player, clip) if clip != "" else ""
		if clip_name != "":
			var anim: Animation = player.get_animation(clip_name)
			if anim != null:
				anim.loop_mode = Animation.LOOP_LINEAR
			player.play(clip_name)
		player.speed_scale = 0.0 if _held else 1.0
		break
	EMITTERS.detonate(inst)


# A model whose emitters spread over more than 8 m (a sea model) is moved so the middle of them stands at the
# origin, on the floor; `_model_span` widens the camera.
func _centre_model(inst: Node3D) -> void:
	var box := AABB()
	var first := true
	for n in EMITTERS._emitter_nodes(inst):
		var at: Vector3 = (n as Node3D).global_position
		box = AABB(at, Vector3.ZERO) if first else box.expand(at)
		first = false
	if first:
		return
	_model_span = maxf(box.size.x, box.size.z)
	if _model_span > 8.0:
		var c := box.get_center()
		inst.position -= Vector3(c.x, box.position.y, c.z)


func _step_model(dt: float, a: Dictionary) -> void:
	if _model == null or not is_instance_valid(_model) or _held:
		return
	_model_t += dt
	var mode := str(a.get("mode", "still"))
	var every := float(a.get("every", 0.0))
	if mode == "fly":
		var from: Vector3 = BEAM.point(_bworld, _bmod, _source(), BEAM.BODY_HAND, _hooks)
		var to: Vector3 = BEAM.point(_bworld, _bmod, _target(), BEAM.BODY_CHEST, _hooks)
		var flight := from.distance_to(to) / float(a.get("speed", 42.0))
		if _model_t >= flight + FLY_PAUSE:
			_spawn_model(a)
			return
		_model_pivot.visible = _model_t < flight
		_model_pivot.global_position = from.lerp(to, clampf(_model_t / flight, 0.0, 1.0))
		return
	if mode == "sweep":
		var w := TAU * _model_t / 4.0
		_model_pivot.position = Vector3(cos(w) * 1.3, 1.2 + 0.3 * sin(w * 2.0), sin(w) * 1.3)
	if every > 0.0 and _model_t >= every:
		_spawn_model(a)


# The emitter nodes of the current model that drew something (a particle, sprite, quad or burst node under
# them), and how many there are.
func model_emitters() -> Vector2i:
	if _model == null or not is_instance_valid(_model):
		return Vector2i.ZERO
	var drawn := 0
	var all: Array = EMITTERS._emitter_nodes(_model)
	for n in all:
		for c in (n as Node).find_children("*", "", true, false):
			if (c as Node).get_class() != "Node3D":
				drawn += 1
				break
	return Vector2i(drawn, all.size())


# ---------------------------------------------------------------- camera

func _reset_camera() -> void:
	_orbit = {"target": Vector3(0, 1.0, 0), "distance": 8.5, "yaw": 0.0, "pitch": 10.0}
	_apply_orbit()


func _camera_for_entry() -> void:
	_reset_camera()
	if _entries.is_empty():
		return
	var kind := str(_entries[_index].kind)
	if kind == "status" or kind == "hit" or kind == "visual":
		var on := str((_entries[_index].arg as Dictionary).get("on", "target")) if kind == "visual" else "target"
		var p: Vector3 = _bworld.positions[_target() if on == "target" else _source()]
		_orbit = {"target": p + Vector3(0, 1.0, 0), "distance": 4.5, "yaw": 0.0, "pitch": 8.0}
	elif kind == "cast":
		_orbit = {"target": Vector3(0, 1.0, 0), "distance": maxf(7.0, _cast_spacing + 3.5), "yaw": 0.0, "pitch": 10.0}
	elif kind == "model" and str((_entries[_index].arg as Dictionary).get("mode", "still")) != "fly":
		var ma: Dictionary = _entries[_index].arg
		_orbit = {"target": Vector3(0, float(ma.get("look_y", 1.0)), 0), "distance": maxf(float(ma.get("dist", 6.0)), _model_span * 0.8),
			"yaw": 15.0, "pitch": 14.0}
	elif kind == "grenade":
		var p2: Vector3 = _bworld.positions[_target()]
		_orbit = {"target": p2 + Vector3(-1.0, 1.0, 0), "distance": 8.0, "yaw": 0.0, "pitch": 12.0}
	_apply_orbit()


func _apply_orbit() -> void:
	var yaw := deg_to_rad(float(_orbit.yaw))
	var pitch := deg_to_rad(float(_orbit.pitch))
	var offset := Vector3(sin(yaw) * cos(pitch), sin(pitch), cos(yaw) * cos(pitch)) * float(_orbit.distance)
	_camera.position = (_orbit.target as Vector3) + offset
	_camera.look_at(_orbit.target)


# ---------------------------------------------------------------- reviews

func _load_reviews() -> void:
	_reviews = {}
	if not FileAccess.file_exists(_review_path):
		return
	var f := FileAccess.open(_review_path, FileAccess.READ)
	if f == null:
		return
	var parsed: Variant = JSON.parse_string(f.get_as_text())
	if parsed is Dictionary:
		_reviews = parsed


func _save_reviews() -> bool:
	if not _review_path.begins_with("user://"):
		DirAccess.make_dir_recursive_absolute(_review_path.get_base_dir())
	var f := FileAccess.open(_review_path, FileAccess.WRITE)
	if f == null:
		printerr("effects_board: cannot write %s" % _review_path)
		return false
	f.store_string(JSON.stringify(_reviews, "\t"))
	return true


## Whether `r` was recorded in this run of the board. A verdict from an earlier round is shown as
## history: its note is not put back in the note box, so a new verdict never carries an old note.
func _this_run(r: Variant) -> bool:
	return r is Dictionary and str(r.get("at", "")) >= _run_started


func _record(verdict: String) -> void:
	var e: Dictionary = _entries[_index]
	var id := str(e.id)
	var history: Array = []
	var old: Variant = _reviews.get(id)
	if old is Dictionary:
		history = (old.get("history", []) as Array).duplicate()
		if not _this_run(old):
			history.append({"verdict": old.get("verdict"), "note": old.get("note", ""), "at": old.get("at", "")})
	var entry := {
		"verdict": verdict, "note": _note.text if _note != null else "", "tier": _tier,
		"hero_row": _hero_row, "enemy_row": _enemy_row, "checks": e.checks, "billboard_v04": v04_state(),
		"at": Time.get_datetime_string_from_system(true) + "Z",
	}
	if not history.is_empty():
		entry["history"] = history
	_reviews[id] = entry
	_save_reviews()
	_refresh_tree_marks()
	_refresh_labels()


## Asks before clearing every verdict and note (the file is backed up first, see `_clear_reviews`).
func _ask_clear_reviews() -> void:
	if _reviews.is_empty():
		_verdict_label.text = "No feedback to clear"
		return
	var d := ConfirmationDialog.new()
	d.title = "Clear All"
	d.dialog_text = "Clear all %d verdicts and notes? A copy of the current file is kept beside it." % _reviews.size()
	d.ok_button_text = "Clear All"
	d.confirmed.connect(func() -> void:
		_clear_reviews()
		d.queue_free())
	d.canceled.connect(d.queue_free)
	add_child(d)
	d.popup_centered()


## Clears every verdict and note. The old file is first copied to `review-<UTC time>.json` beside it,
## so a clear can be undone by hand. It is named after the file, which each smoke run has of its own. Returns the backup's path ("" when there was no file).
func _clear_reviews() -> String:
	var backup := ""
	var abs_path := ProjectSettings.globalize_path(_review_path)
	if FileAccess.file_exists(_review_path):
		var stamp := Time.get_datetime_string_from_system(true).replace(":", "").replace("-", "")
		backup = abs_path.get_base_dir().path_join("%s-%s.json" % [abs_path.get_file().get_basename(), stamp])
		if DirAccess.copy_absolute(abs_path, backup) != OK:
			printerr("effects_board: could not back up %s; nothing cleared" % _review_path)
			_verdict_label.text = "Could not back up the feedback; nothing cleared"
			return ""
	_reviews = {}
	_save_reviews()
	if _note != null:
		_note.text = ""
		_note.placeholder_text = NOTE_HINT
	_refresh_tree_marks()
	_refresh_labels()
	_verdict_label.text = "All feedback cleared"
	return backup


func _note_changed(text: String) -> void:
	var id := str(_entries[_index].id)
	if _this_run(_reviews.get(id)):
		_reviews[id]["note"] = text
		_save_reviews()


func _mark(id: String) -> String:
	var r: Variant = _reviews.get(id)
	if r is Dictionary:
		return "+" if str(r.get("verdict")) == "ok" else "!"
	return "-"


# ---------------------------------------------------------------- config

func _load_config() -> void:
	var cfg := ConfigFile.new()
	if cfg.load(CFG_PATH) != OK:
		if _start_entry != "":
			_index = _entry_index(_start_entry)
		return
	# The picks are kept only from a run with real bodies (CFG_VERSION 2 on): synthetic rows 0 to 3
	# would name real rows by accident.
	if int(cfg.get_value("board", "version", 1)) >= CFG_VERSION and bool(cfg.get_value("board", "real", false)) and not _synthetic:
		var hero := int(cfg.get_value("board", "hero", _hero_row))
		var enemy := int(cfg.get_value("board", "enemy", _enemy_row))
		if _has_row(hero):
			_hero_row = hero
		if _has_row(enemy):
			_enemy_row = enemy
	_index = _entry_index(str(cfg.get_value("board", "entry", "")))
	var tier_given := false
	for a in OS.get_cmdline_user_args():
		tier_given = tier_given or a.begins_with("--tier=")
	if not tier_given:
		_tier = clampi(int(cfg.get_value("board", "tier", _tier)), 0, 4)
	if _start_entry != "":
		_index = _entry_index(_start_entry)
	_build_actor(0)
	_build_actor(1)


func _save_config() -> void:
	if _smoke:
		return
	var cfg := ConfigFile.new()
	cfg.set_value("board", "version", CFG_VERSION)
	cfg.set_value("board", "real", not _synthetic)
	cfg.set_value("board", "hero", _hero_row)
	cfg.set_value("board", "enemy", _enemy_row)
	cfg.set_value("board", "entry", str(_entries[_index].id))
	cfg.set_value("board", "tier", _tier)
	cfg.save(CFG_PATH)


func _has_row(row: int) -> bool:
	for r in _rows:
		if int(r.row) == row:
			return true
	return false


func _entry_index(id: String) -> int:
	for i in _entries.size():
		if str(_entries[i].id) == id:
			return i
	return 0


# ---------------------------------------------------------------- interface

func _panel(width: float) -> PanelContainer:
	var p := PanelContainer.new()
	UI.frame(p)
	UI.min_size(p, width)
	p.mouse_filter = Control.MOUSE_FILTER_STOP
	return p


func _ignore(c: Control) -> Control:
	c.mouse_filter = Control.MOUSE_FILTER_IGNORE
	return c


func _build_ui() -> void:
	var layer := CanvasLayer.new()
	add_child(layer)
	_ui = _ignore(Control.new())
	_ui.set_anchors_preset(Control.PRESET_FULL_RECT)
	layer.add_child(_ui)
	var pad := UI.margin(0.8)
	_ignore(pad)
	pad.set_anchors_preset(Control.PRESET_FULL_RECT)
	_ui.add_child(pad)
	var col := VBoxContainer.new()
	_ignore(col)
	pad.add_child(col)
	var top := HBoxContainer.new()
	_ignore(top)
	top.size_flags_vertical = Control.SIZE_EXPAND_FILL
	col.add_child(top)
	# Left: the entries.
	var left := _panel(23.0)
	top.add_child(left)
	var lbox := VBoxContainer.new()
	UI.gap(lbox, 0.4)
	left.add_child(lbox)
	lbox.add_child(UI.section("Effects"))
	_tree = Tree.new()
	_tree.hide_root = true
	_tree.focus_mode = Control.FOCUS_NONE
	_tree.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_tree.item_selected.connect(_on_tree_selected)
	lbox.add_child(_tree)
	_build_tree()
	var spacer := _ignore(Control.new())
	spacer.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	top.add_child(spacer)
	# Right: hero and enemy.
	var right := _panel(23.0)
	top.add_child(right)
	var rbox := VBoxContainer.new()
	UI.gap(rbox, 0.4)
	right.add_child(rbox)
	rbox.add_child(UI.section("Hero"))
	_hero_pick = _picker(true)
	rbox.add_child(_hero_pick)
	rbox.add_child(UI.section("Enemy"))
	_enemy_pick = _picker(false)
	rbox.add_child(_enemy_pick)
	# Bottom: the entry and the review.
	var bottom := _panel(10.0)
	col.add_child(bottom)
	var bbox := VBoxContainer.new()
	UI.gap(bbox, 0.35)
	bottom.add_child(bbox)
	var head := HBoxContainer.new()
	UI.gap(head, 1.0)
	bbox.add_child(head)
	_title = UI.text("", "name")
	head.add_child(_title)
	_checks = UI.text("", "small")
	_checks.size_flags_vertical = Control.SIZE_SHRINK_END
	head.add_child(_checks)
	_look = UI.text("", "body", Color(0, 0, 0, 0), true)
	_look.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	bbox.add_child(_look)
	_info = UI.text("", "small", Color(0, 0, 0, 0), true)
	bbox.add_child(_info)
	var review := HBoxContainer.new()
	UI.gap(review, 0.6)
	bbox.add_child(review)
	# Toggles that show this entry's verdict from this run: neither is lit until one is chosen.
	_ok_button = UI.tab("Looks right (Y)", func() -> void: _record("ok"))
	_ok_button.focus_mode = Control.FOCUS_NONE
	review.add_child(_ok_button)
	_bad_button = UI.tab("Needs work (N)", func() -> void: _record("needs_work"))
	_bad_button.focus_mode = Control.FOCUS_NONE
	review.add_child(_bad_button)
	_note = LineEdit.new()
	_note.placeholder_text = NOTE_HINT
	_note.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_note.text_changed.connect(_note_changed)
	_note.text_submitted.connect(func(_t: String) -> void: _note.release_focus())
	review.add_child(_note)
	_verdict_label = UI.text("", "body", UI.GOLD)
	review.add_child(_verdict_label)
	var reset_button := UI.button("Clear All", _ask_clear_reviews)
	reset_button.focus_mode = Control.FOCUS_NONE
	review.add_child(reset_button)
	var hints := HBoxContainer.new()
	bbox.add_child(hints)
	UI.key_hints(hints, [["<>", "entry"], ["Space", "replay"], ["T", "swap"], ["B", "v0.4.0 on/off"], ["0-4", "tier"], ["P", "pause"],
		["F", "flip"], ["R", "camera"], ["H", "hide"], ["F12", "picture"]])
	UI.adopt(_ui)
	_refresh_labels()


func _picker(hero: bool) -> Button:
	var p: Button = DROPDOWN.new()
	p.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	p.picked.connect(func(row: int) -> void: set_actor_row(hero, row))
	return p


func _build_tree() -> void:
	_tree.clear()
	_tree_items = []
	var root := _tree.create_item()
	var group_items := {}
	for g in CATALOGUE.GROUPS:
		var gi := _tree.create_item(root)
		gi.set_text(0, str(g))
		gi.set_selectable(0, false)
		gi.set_custom_color(0, UI.CYAN)
		group_items[g] = gi
	for i in _entries.size():
		var e: Dictionary = _entries[i]
		var it := _tree.create_item(group_items[e.group])
		it.set_metadata(0, i)
		_tree_items.append(it)
	_refresh_tree_marks()


## Hovering a power in the "Force powers, cast" group shows the game's own description of it (the
## level-up text, read from the profile's talk table at run time through `power_description`).
func _set_power_tooltips() -> int:
	if _casts == null or _casts.sim == null or not _casts.sim.has_method("power_description"):
		return 0
	var n := 0
	for i in mini(_tree_items.size(), _entries.size()):
		var e: Dictionary = _entries[i]
		if str(e.kind) != "cast":
			continue
		var text := str(_casts.sim.power_description(int(e.arg))).strip_edges()
		if text.is_empty():
			continue
		(_tree_items[i] as TreeItem).set_tooltip_text(0, "%s

%s" % [e.title, _wrap(text, 72)])
		n += 1
	return n


## `text` with line breaks so no line is longer than `width` characters (tooltips do not wrap).
static func _wrap(text: String, width: int) -> String:
	var out := PackedStringArray()
	for para in text.split("
"):
		var line := ""
		for word in para.split(" ", false):
			if line != "" and line.length() + 1 + word.length() > width:
				out.append(line)
				line = word
			else:
				line = word if line == "" else line + " " + word
		out.append(line)
	return "
".join(out)


func _refresh_tree_marks() -> void:
	for i in _tree_items.size():
		var e: Dictionary = _entries[i]
		var it: TreeItem = _tree_items[i]
		var m := _mark(str(e.id))
		it.set_text(0, "%s  %s" % [m, e.title])
		it.set_custom_color(0, UI.OK if m == "+" else (UI.WARN if m == "!" else UI.TEXT))


func _sync_tree() -> void:
	if _tree_items.is_empty():
		return
	_syncing = true
	(_tree_items[_index] as TreeItem).select(0)
	_tree.scroll_to_item(_tree_items[_index])
	_syncing = false


func _on_tree_selected() -> void:
	if _syncing:
		return
	var it := _tree.get_selected()
	if it != null and it.get_metadata(0) != null:
		_select(int(it.get_metadata(0)), false)


func _fill_lists() -> void:
	_fill_list(true)
	_fill_list(false)
	_select(_index)


func _fill_list(hero: bool) -> void:
	var items: Array = []
	for r in _rows:
		items.append(["%s (%d)%s" % [r.label, int(r.row), "  [player]" if bool(r.player) else ""], int(r.row)])
	var p: Button = _hero_pick if hero else _enemy_pick
	p.set_items(items)
	p.select_id(_hero_row if hero else _enemy_row)


## Changes the hero or the enemy to `row` and starts the entry again.
func set_actor_row(hero: bool, row: int) -> void:
	if hero:
		_hero_row = row
	else:
		_enemy_row = row
	_build_actor(0 if hero else 1)
	var p: Button = _hero_pick if hero else _enemy_pick
	if p != null:
		p.select_id(row)
	_looks.resync()
	_start_entry_now()
	_save_config()
	_refresh_labels()


func _refresh_labels() -> void:
	if _title == null or _entries.is_empty():
		return
	var e: Dictionary = _entries[_index]
	_title.text = "[%d/%d] %s: %s" % [_index + 1, _entries.size(), e.group, e.title]
	_checks.text = "checks " + ", ".join(PackedStringArray(e.checks))
	_look.text = "Look for: " + str(e.look)
	if str(e.kind) == "cast":
		_look.text += "
" + (_casts.note if _casts != null else "Casts need a profile: run without --smoke.")
	elif str(e.kind) == "model" and _model_note != "":
		_look.text += "
" + _model_note
	var tgt := "hero" if _swap else "enemy"
	_info.text = "Hero: %s   Enemy: %s   target: %s   tier %d (%s)   facing %s%s%s" % [
		_row_label(_hero_row), _row_label(_enemy_row), tgt, _tier, LEVELS[_tier], "flipped" if _flip else "normal",
		"   PAUSED" if _held else "", ("   " + _synthetic_note.to_upper()) if _synthetic else ""]
	_info.text += "   BILLBOARD v0.4.0 (B): " + v04_state().to_upper()
	var r: Variant = _reviews.get(str(e.id))
	var said := "looks right" if r is Dictionary and str(r.get("verdict")) == "ok" else "needs work"
	var now := str(r.get("verdict", "")) if _this_run(r) else ""
	if _ok_button != null:
		_ok_button.set_pressed_no_signal(now == "ok")
		_bad_button.set_pressed_no_signal(now == "needs_work")
	if _this_run(r):
		_verdict_label.text = "Marked: " + said
		_note.placeholder_text = NOTE_HINT
		if _note.text != str(r.get("note", "")) and not _note.has_focus():
			_note.text = str(r.get("note", ""))
	elif r is Dictionary:
		var old_note := str(r.get("note", ""))
		_verdict_label.text = "Last round: " + said
		_note.placeholder_text = ("Last round: " + old_note) if old_note != "" else NOTE_HINT
		if not _note.has_focus():
			_note.text = ""
	else:
		_verdict_label.text = "Not judged"
		_note.placeholder_text = NOTE_HINT
		if not _note.has_focus():
			_note.text = ""


# ---------------------------------------------------------------- input

func _unhandled_input(event: InputEvent) -> void:
	if event is InputEventMouseButton:
		var mb := event as InputEventMouseButton
		if mb.pressed:
			get_viewport().gui_release_focus()
		if mb.button_index == MOUSE_BUTTON_LEFT:
			_dragging = mb.pressed
		elif mb.pressed and mb.button_index == MOUSE_BUTTON_WHEEL_UP:
			_orbit.distance = maxf(float(_orbit.distance) * 0.9, 0.8)
		elif mb.pressed and mb.button_index == MOUSE_BUTTON_WHEEL_DOWN:
			_orbit.distance = minf(float(_orbit.distance) * 1.1, 60.0)
	elif event is InputEventMouseMotion and _dragging:
		var mm := event as InputEventMouseMotion
		_orbit.yaw = float(_orbit.yaw) - mm.relative.x * 0.3
		_orbit.pitch = clampf(float(_orbit.pitch) + mm.relative.y * 0.3, -10.0, 85.0)
	elif event is InputEventKey and (event as InputEventKey).pressed and not (event as InputEventKey).echo:
		_key((event as InputEventKey).keycode)


func _key(code: int) -> void:
	match code:
		KEY_RIGHT:
			_select((_index + 1) % _entries.size())
		KEY_LEFT:
			_select((_index - 1 + _entries.size()) % _entries.size())
		KEY_SPACE:
			_replay()
		KEY_T:
			swap_target()
		KEY_B:
			toggle_v04()
		KEY_P:
			_held = not _held
			_apply_hold()
			_refresh_labels()
		KEY_F:
			_flip = not _flip
			_face_actors()
			_refresh_labels()
		KEY_R:
			_camera_for_entry()
		KEY_H:
			_ui.visible = not _ui.visible
		KEY_Y:
			_record("ok")
		KEY_N:
			_record("needs_work")
		KEY_F12:
			_picture()
		KEY_0, KEY_1, KEY_2, KEY_3, KEY_4:
			_set_tier(code - KEY_0)


## Swaps the target between the enemy and the hero and starts the entry again.
func swap_target() -> void:
	_swap = not _swap
	_start_entry_now()
	_camera_for_entry()


func _picture() -> void:
	var dir := _lab_dir()
	DirAccess.make_dir_recursive_absolute(dir)
	_photos += 1
	var img := get_viewport().get_texture().get_image()
	var path := dir.path_join("%s_t%d_%d.png" % [_entries[_index].id, _tier, _photos])
	var err := img.save_png(path)
	print("effects_board: picture %s (%s)" % [path, "saved" if err == OK else "FAILED %d" % err])


# ---------------------------------------------------------------- headless smoke

var _fails: Array = []


func _check(ok: bool, what: String) -> void:
	if not ok:
		_fails.append(what)
		printerr("effects_board FAIL: " + what)


func _run_frames(n: int) -> void:
	for f in n:
		_frame(DT)
		if f % 10 == 9:
			await get_tree().process_frame


func _verify(e: Dictionary, tag: String) -> void:
	var s: Dictionary = _cfx.stats()
	match str(e.kind):
		"cast":
			# Synthetic bodies have no core to cast with: the entry says so and draws nothing.
			_check(_casts == null and _look.text.contains("need a profile"), "%s: a cast without a profile says so" % tag)
		"model":
			if _synthetic:
				# No profile: the entry says so, draws a placeholder and is skipped, not failed.
				_check(_model == null and _model_label != null and _look.text.contains("needs a profile"), "%s: a model entry without a profile shows a placeholder" % tag)
				_model_skipped += 1
			else:
				_check(_model != null, "%s: the model is drawn" % tag)
		"status":
			var st: Dictionary = _looks.stats()
			_check(int(st.live) > 0, "%s: live status looks > 0 (%s)" % [tag, st])
			if str(e.id) == "status_combo":
				_check(int(st.live) == 2 and int(st.per_creature_cap) > 0, "%s: combo shows two of three (%s)" % [tag, st])
			if str(e.id) == "status_poison":
				_check(int(st.flares) >= 1, "%s: poison tick flared (%s)" % [tag, st])
		"beam":
			_check(_beam != null and is_instance_valid(_beam) and _beam.is_inside_tree(), "%s: beam node exists" % tag)
			if _beam != null and is_instance_valid(_beam):
				_check((_beam.ends()[0] as Vector3).distance_to(_beam.ends()[1]) > 1.0, "%s: beam ends apart" % tag)
		"grenade":
			_check(_explosion != null and is_instance_valid(_explosion) and _explosion.is_inside_tree(), "%s: explosion node exists" % tag)
		"visual":
			var v: Dictionary = _vfx.stats()
			_check(int(v.spawned) > 0 and int(v.live) > 0, "%s: the effect was drawn (%s)" % [tag, v])
			if _synthetic:
				# The stand-in is a slow fountain; played once it is a burst, timed it lasts.
				var want := "aura" if int(e.arg.get("ticks", 0)) > 0 else "burst"
				var got := ""
				for r in _vfx._live:
					if is_instance_valid(r.node) and r.node.get("kind") != null:
						got = str(r.node.kind)
				_check(got == want, "%s: drawn as %s, not %s" % [tag, want, got])
		"hit":
			var d_typed := int(s.typed_hits) - int(_baseline.typed_hits)
			var d_neutral := int(s.neutral_impacts) - int(_baseline.neutral_impacts)
			var kind := str(e.arg)
			if kind == "poison_tick":
				_check(d_typed == 0 and d_neutral == 0, "%s: poison tick draws no impact (%d typed, %d neutral)" % [tag, d_typed, d_neutral])
			elif kind == "neutral":
				_check(d_neutral > 0 and d_typed == 0, "%s: neutral hit counted (%d neutral, %d typed)" % [tag, d_neutral, d_typed])
			else:
				_check(d_typed > 0, "%s: %s hit counted in typed_counts (%d)" % [tag, kind, d_typed])


func _run_smoke() -> void:
	for t in [1, 3]:
		_set_tier(t)
		var seen_groups := {}
		for i in _entries.size():
			var e: Dictionary = _entries[i]
			_select(i)
			await _run_frames(30)
			_verify(e, "t%d %s" % [t, e.id])
			if not seen_groups.has(e.group):
				seen_groups[e.group] = true
				swap_target()
				await _run_frames(30)
				_verify(e, "t%d %s swapped" % [t, e.id])
				swap_target()
		if t == 1:
			_select(0)
			set_actor_row(true, 1)
			set_actor_row(false, 3)
			await _run_frames(30)
			_check(int(_looks.stats().live) > 0, "looks live after changing hero and enemy")
			_check(_row_label(_hero_row).contains("hero B") and _row_label(_enemy_row).contains("enemy B"), "alternates chosen")
			# The drop-downs: typing filters, Enter picks the first match.
			_check(_hero_pick.item_count() == _rows.size() and _hero_pick.chosen_id() == 1, "hero drop-down lists every row and shows the pick")
			_check(_enemy_pick.pick_first("enemy a") and _enemy_row == 2, "enemy drop-down search picks a row")
			_check(not _enemy_pick.is_open(), "the drop-down closes on a pick")
			_check(not _hero_pick.pick_first("no such body"), "a search with no match picks nothing")
			set_actor_row(true, 0)
			set_actor_row(false, 2)
	_select(2)
	_record("ok")
	_note.text = "smoke"
	_note_changed("smoke")
	_load_reviews()
	var r: Variant = _reviews.get(str(_entries[2].id))
	_check(r is Dictionary and str(r.get("verdict")) == "ok" and str(r.get("note")) == "smoke" and int(r.get("tier")) == 3, "verdict saved and read back")
	_check(r is Dictionary and r.has("at") and r.has("checks") and r.has("hero_row") and r.has("enemy_row") and r.has("billboard_v04"), "verdict fields")
	# B: with the switch built it flips and flips back (the entry starts again); without it nothing changes.
	var before := v04_state()
	_key(KEY_B)
	if before == "absent":
		_check(v04_state() == "absent", "B with no switch changes nothing")
	else:
		_check(v04_state() != before, "B flips the v0.4.0 switch")
		_key(KEY_B)
		_check(v04_state() == before, "B flips it back")
	# An earlier round's verdict: its note is not offered again, and a new verdict keeps it as history.
	var old_id := str(_entries[3].id)
	_reviews[old_id] = {"verdict": "needs_work", "note": "old note", "at": "2000-01-01T00:00:00Z"}
	_select(3)
	_refresh_labels()
	_check(_note.text == "" and _note.placeholder_text.contains("old note"), "an earlier round's note is a hint, not the box's text")
	_note_changed("ignored")
	_check(str(_reviews[old_id].get("note")) == "old note", "typing does not rewrite an earlier round's verdict")
	_record("ok")
	var h: Variant = _reviews[old_id].get("history")
	_check(str(_reviews[old_id].get("note")) == "" and h is Array and (h as Array).size() == 1
		and str((h as Array)[0].get("note")) == "old note", "the earlier verdict moves to history")
	# Each entry shows only its own verdict and note (the note carried over, and
	# "Looks right" looked chosen on every entry).
	_select(2)
	_check(_ok_button.button_pressed and not _bad_button.button_pressed, "a judged entry lights its own verdict")
	_select(4)
	_check(not _ok_button.button_pressed and not _bad_button.button_pressed, "an unjudged entry lights neither verdict")
	_check(_note.text == "" and _note.placeholder_text == NOTE_HINT, "an unjudged entry has an empty note")
	_note.grab_focus()
	_note.text = "typed, not recorded"
	_select(5)
	_check(_note.text == "", "a note typed and not recorded does not follow to the next entry")
	_select(2)
	_check(_note.text == "smoke", "an entry's own note comes back with it")
	var backup := _clear_reviews()
	_load_reviews()
	_check(_reviews.is_empty() and _mark(old_id) == "-", "clearing removes every verdict")
	var kept := FileAccess.get_file_as_string(backup) if backup != "" else ""
	_check(kept.contains("old note"), "clearing keeps a backup of the old feedback")
	if backup != "":
		DirAccess.remove_absolute(backup)
	DirAccess.remove_absolute(ProjectSettings.globalize_path(_review_path))
	if _fails.is_empty():
		print("EFFECTS_BOARD_OK entries=%d model_skipped=%d v04=%s" % [_entries.size(), _model_skipped, v04_state()])
		get_tree().quit(0)
	else:
		printerr("EFFECTS_BOARD_FAILED %d: %s" % [_fails.size(), "; ".join(PackedStringArray(_fails))])
		get_tree().quit(1)


# Script visuals visual_fx could not draw for a known reason, all counted by it: no model named, a model the
# game does not ship (ADR-0062 V6), or one the asset cache lacks.
func _missing_models() -> int:
	var st: Dictionary = _vfx.stats()
	return int(st.get("unusable", 0)) + int(st.get("unusable_skipped", 0)) + int(st.get("no_model", 0)) + int(st.get("unshipped", 0))


# --probe: the real-profile path without a window. Counts only (no names: AGENTS.md rule 3).
func _run_probe() -> void:
	var meshes := func(i: int) -> int:
		if not _actors.has(i):
			return -1
		return (_actors[i].holder as Node).find_children("*", "MeshInstance3D", true, false).size()
	var seen := {}
	var live_max := 0
	for i in _entries.size():
		var g := str(_entries[i].group)
		if seen.has(g):
			continue
		seen[g] = true
		_select(i)
		for n in 40:
			_frame(DT)
		live_max = maxi(live_max, int(_looks.stats().get("live", 0)))
	# Every script visual effect entry: how many drew a model, and how (counts only).
	var vfx_entries := 0
	var vfx_blank := 0
	# An entry whose row names no model, or whose model is not in the converted cache, draws no content and
	# visual_fx counts it (`no_model`, `unusable`, with a warning): a known gap (ADR-0062 V6), counted
	# apart, not a silent blank. In the game such a row draws its designed row look (ADR-0062 V4).
	var vfx_missing := 0
	var blank_ids := PackedStringArray()
	var vfx_kinds := {}
	for i in _entries.size():
		if str(_entries[i].kind) != "visual":
			continue
		vfx_entries += 1
		_select(i)
		var before := int(_vfx.stats().get("spawned", 0))
		var unusable0 := _missing_models()
		for n in 20:
			_frame(DT)
		if int(_vfx.stats().get("spawned", 0)) == before:
			if _missing_models() > unusable0:
				vfx_missing += 1
			else:
				vfx_blank += 1
				blank_ids.append(str(_entries[i].id))
		for r in _vfx._live:
			var k := str(r.node.get("kind")) if is_instance_valid(r.node) and r.node.get("kind") != null else "content"
			vfx_kinds[k] = int(vfx_kinds.get(k, 0)) + 1
	print("EFFECTS_BOARD_PROBE synthetic=%s rows=%d hero_hint=%s enemy_hint=%s hero_meshes=%d enemy_meshes=%d groups=%d status_live=%d vfx_entries=%d vfx_blank=%d vfx_missing=%d vfx_drawn=%s" % [
		_synthetic, _rows.size(), _hinted(_hero_row, HERO_HINTS), _hinted(_enemy_row, ENEMY_HINTS), meshes.call(0), meshes.call(1), seen.size(), live_max, vfx_entries, vfx_blank, vfx_missing, vfx_kinds])
	if not blank_ids.is_empty():
		print("EFFECTS_BOARD_PROBE blank=%s" % ",".join(blank_ids))
	var models_ok := _probe_models()
	var casts_ok := await _probe_casts()
	get_tree().quit(0 if not _synthetic and meshes.call(0) > 0 and meshes.call(1) > 0 and vfx_blank == 0 and casts_ok and models_ok else 1)


# Every emitter-model entry: the model is built from the profile's cache and at least one of its emitters draws
# something (counts only, no names). A blank or missing entry fails the probe; its id is listed.
func _probe_models() -> bool:
	var on := _probe_model_pass()
	var line := "EFFECTS_BOARD_EMITTERS entries=%d drawn=%d missing=%d blank=%d v04=%s" % [on.entries, on.drawn, on.missing, on.entries - on.drawn - on.missing, v04_state()]
	var ok: bool = on.entries > 0 and on.drawn == on.entries
	# B: the same entries with the switch the other way (the board re-spawns them, as the key does), then back.
	if v04_state() != "absent":
		toggle_v04()
		var other := _probe_model_pass()
		line += " | v04=%s drawn=%d missing=%d" % [v04_state(), other.drawn, other.missing]
		ok = ok and other.entries > 0 and other.drawn == other.entries
		toggle_v04()
	print(line)
	if not on.blank.is_empty():
		print("EFFECTS_BOARD_EMITTERS blank=%s" % ",".join(on.blank))
	return ok


# One pass over the emitter-model entries: {entries, drawn, missing, blank (ids)}.
func _probe_model_pass() -> Dictionary:
	var out := {"entries": 0, "drawn": 0, "missing": 0, "blank": PackedStringArray()}
	for i in _entries.size():
		if str(_entries[i].kind) != "model":
			continue
		out.entries += 1
		_select(i)
		for n in 30:
			_frame(DT)
		if _model == null:
			out.missing += 1
			out.blank.append(str(_entries[i].id))
		elif model_emitters().x > 0:
			out.drawn += 1
		else:
			out.blank.append(str(_entries[i].id))
	return out


# The real casts: once the hidden world is set up, a few powers are cast for 4 s each (real frames,
# the hidden world steps with them). One line per power: what was drawn on the board's bodies, which
# designed look ran (`designed=`, "-" for none) and how many
# script visuals it replaced (`replaced=`). A power the registry designs must show its look.
# --probe-all casts every power of the cast group instead.
const PROBE_CASTS := [23, 26, 27, 9, 29, 17, 35, 16]


func _probe_casts() -> bool:
	if _casts == null:
		print("EFFECTS_BOARD_CASTS ready=false note=no_profile")
		return false
	for f in 3600:
		if _casts.stage_ready or _casts.note.begins_with("the cast stage did not") or _casts.note.begins_with("no target"):
			break
		await get_tree().process_frame
	if not _casts.stage_ready:
		print("EFFECTS_BOARD_CASTS ready=false")
		return false
	if "--hooks" in OS.get_cmdline_user_args():
		await _probe_hooks()
	var all_ok := true
	var rows: Array = PROBE_CASTS
	if "--probe-all" in OS.get_cmdline_user_args():
		rows = []
		for e in _entries:
			if str(e.kind) == "cast":
				rows.append(int(e.arg))
	for row in rows:
		var i := _entry_index("cast_%d" % row)
		if i < 0:
			continue
		_select(i)
		var before := int(_vfx.stats().get("spawned", 0))
		var designed0: Dictionary = _power.stats().designed
		var replaced0 := int(_vfx.stats().get("designed_replaced", 0))
		var hits0 :=int(_cfx.stats().typed_hits) + int(_cfx.stats().neutral_impacts)
		var looks := {}
		var clips := {}
		var moved := 0.0
		var start: Vector3 = _actors[_target()].holder.position
		for f in 240:
			await get_tree().process_frame
			for l in _bworld.looks:
				looks["%s@%d" % [l.look, int(l.index)]] = true
			for a in [_source(), _target()]:
				for p in _actors[a].players:
					if is_instance_valid(p) and (p as AnimationPlayer).current_animation != "":
						clips["%d:%s" % [a, (p as AnimationPlayer).current_animation]] = true
			moved = maxf(moved, (_actors[_target()].holder.position as Vector3).distance_to(start))
		var drawn := int(_vfx.stats().get("spawned", 0)) - before
		var ran := _designed_since(designed0)
		var replaced := int(_vfx.stats().get("designed_replaced", 0)) - replaced0
		var power_name: String = _power.spell_name(row)
		var expect_design := MODERN_FX.redesign() and not FX_REGISTRY.power_look_of(power_name).is_empty()
		print("EFFECTS_BOARD_CAST row=%d name=%s casts=%d vfx_spawned=%d hits=%d looks=%s clips=%d target_moved_m=%.1f designed=%s replaced=%d side=%s hold_s=%.2f area_m=%.1f" % [
			row, power_name, _casts.cast_count(), drawn, int(_cfx.stats().typed_hits) + int(_cfx.stats().neutral_impacts) - hits0,
			",".join(PackedStringArray(looks.keys())), clips.size(), moved, ran if ran != "" else "-", replaced, _power.spell_side(row), _power.last_hold_s, float(_power.spell_area(row).get("radius", 0.0))])
		if (drawn <= 0 and ran == "") or clips.is_empty() or (expect_design and ran == ""):
			all_ok = false
	# Force Jump has no cast: its script visual entry, now that the cast world names visual effects.
	var j := _entry_index("vfx_jump")
	if j >= 0:
		var d0: Dictionary = _power.stats().designed
		var r0 := int(_vfx.stats().get("designed_replaced", 0))
		_select(j)
		for f in 30:
			await get_tree().process_frame
		var jran := _designed_since(d0)
		print("EFFECTS_BOARD_JUMP designed=%s replaced=%d" % [jran if jran != "" else "-", int(_vfx.stats().get("designed_replaced", 0)) - r0])
	# (ADR-0062 V4) Script visuals with no cast behind them, now that the cast world names them: each power row
	# draws its family's look, target only; a shared row with no Force power behind it keeps its own drawing.
	var rows_seen := PackedStringArray()
	for pair in [["vfx_heal", "heal"], ["vfx_lightning_l", "lightning"], ["vfx_hold", "stasis"], ["vfx_drain", "drain_life"],
			["vfx_droid_disable", "droid_disable"], ["vfx_fear", "fear"], ["vfx_cure", ""], ["vfx_droid_kill", ""]]:
		var k := _entry_index(str(pair[0]))
		if k < 0:
			all_ok = false
			rows_seen.append("%s=absent" % pair[0])
			continue
		var d1: Dictionary = _power.stats().designed
		_select(k)
		for f in 30:
			await get_tree().process_frame
		var got := _designed_since(d1)
		rows_seen.append("%s=%s" % [pair[0], got if got != "" else "-"])
		if MODERN_FX.redesign() and got != str(pair[1]):
			all_ok = false
	print("EFFECTS_BOARD_ROWS %s" % " ".join(rows_seen))
	print("EFFECTS_BOARD_CASTS ready=true spacing_m=%.1f ok=%s tooltips=%d aura_twins=%d aura_no_body=%d auras_refused=%d" % [
		_cast_spacing, all_ok, _set_power_tooltips(), int(_power.stats().get("aura_twins", 0)), int(_power.stats().get("aura_no_body", 0)),
		int(_power.stats().get("auras_refused", 0))])
	return all_ok


# The designed look ids whose count rose since `before` (power_fx.gd stats().designed), joined.
func _designed_since(before: Dictionary) -> String:
	var now: Dictionary = _power.stats().designed
	var out := PackedStringArray()
	for k in now:
		if int(now[k]) > int(before.get(k, 0)):
			out.append(str(k))
	return "+".join(out)


# --hooks: where the body hooks of the real hero sit (metres above the feet; side: + is the body's
# right, toward its facing x up), and, through one cast, which hand is raised (structure only).
const HOOK_NAMES := ["rhand", "lhand", "headhook", "head", "neck", "impact", "chest", "torso_g"]


func _probe_hooks() -> void:
	for a in [_source(), _target()]:
		var holder: Node3D = _actors[a].holder
		var feet := holder.global_position
		var b := holder.global_basis
		var found := {}
		for n in holder.find_children("*", "Node3D", true, false):
			var nm := String(n.name).to_lower()
			if nm in HOOK_NAMES or nm.contains("neck") or nm.contains("head"):
				var d: Vector3 = (n as Node3D).global_position - feet
				found[nm] = "y=%.2f side=%.2f fwd=%.2f" % [d.y, d.dot(b.x), d.dot(-b.z)]
		for k in found:
			print("EFFECTS_BOARD_HOOK actor=%d %s %s" % [a, k, found[k]])
		for place in ["throat", "head", "chest", "rhand", "lhand"]:
			var p: Vector3 = _power.point(a, place) - feet
			print("EFFECTS_BOARD_POINT actor=%d %s y=%.2f side=%.2f" % [a, place, p.y, p.dot(b.x)])
	var i := _entry_index("cast_46")
	if i < 0:
		return
	_select(i)
	var src: int = _source()
	for f in 150:
		await get_tree().process_frame
		if f % 10 == 0:
			var feet: Vector3 = _actors[src].holder.global_position
			print("EFFECTS_BOARD_HANDS f=%d rhand_y=%.2f lhand_y=%.2f" % [f, (_power.point(src, "rhand") - feet).y, (_power.point(src, "lhand") - feet).y])


# Whether `row`'s label holds one of `hints` (the probe reports it, not the label).
func _hinted(row: int, hints: Array) -> bool:
	for r in _rows:
		if int(r.row) == row:
			for h in hints:
				if str(r.label).to_lower().contains(h):
					return true
	return false
