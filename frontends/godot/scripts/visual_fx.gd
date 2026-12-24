# SPDX-License-Identifier: GPL-3.0-or-later
#
# Script-driven visual effects (protocol v27): `ApplyEffectAtLocation` and
# `ApplyEffectToObject` with `EffectVisualEffect(VFX_*)` reach the frontend as
# Presentation events `VisualEffectAtLocation` and `VisualEffectOnObject`. The
# number is a visualeffects.2da row; the Rust adapter turns it into models by phase
# (`world.visual_effect_phases`: impact, duration, cessation, each model with the node of the
# target it hangs on and the size variant for the target's size), every model comes from the
# converted cache (`module.instance_model`) and emitter-only models are drawn through
# EMITTERS.fx_attach. Generic: nothing here names a module, tag or effect.
# Presentation only; the core decided nothing about the look or the length.
# Provisional until confirmed against the original game: which models a row shows when, which size
# picks which node, and what the cessation columns mean.
#
# Where a model hangs (C2): `impact` on the target's `impact` hook node, `head` on its
# `headconjure` (else `headhook`) node, `root` at the target's origin; the effect follows the node.
# A model the class builders below redraw keeps the old placement (the body's middle, 1 m above
# the feet, where the looks were designed); a hook that is missing gives that
# placement too, counted as `hook_missing`.
# The model's own clips (C5): a model with an `impact` clip plays it once (an instant effect lives
# as long as the clip plus CLIP_TAIL, not a fixed 2 s); a duration model plays `impact` then loops
# `duration`; at the end of a lasting effect a model with a `cessation` clip plays it, and the
# row's cessation models are drawn at that moment (C1). A model with no clip keeps DEFAULT_LIFE.
#
# Explosion-class models (scripts/explosion_fx.gd classifies them from the model
# alone: no meshes, an additive explosion emitter of grenade size, or a black
# burn-mark emitter) are not drawn from the content emitters, which show as flat
# quads (they are particle sprites the original engine animates): a Godot
# explosion (GPU particles, light, shockwave) takes their size, colour and length
# from the model. `--classic-fx` (or `classic = true`) keeps the content path.
# Modern tiers (scripts/modern_fx.gd, graphics programme group B). Smaller effect models with an
# additive emitter (impacts, heals, buffs, Force powers) are rebuilt by class from the model's
# data (`EXPLOSION.classify_small`, drawn by scripts/fx_combat_vfx.gd: burst, aura, spiral), up
# to MAX_CLASS_LIVE at once; the rest and the unknown types keep the content path. An explosion
# leaves a Decal scorch where it was (tier 2 and up, scripts/fx_combat.gd).
# The effects follow the game clock: while the core holds it (pause, dialogue
# screens) `world.audio_clock_held()` freezes them.
# A visual the core keeps as an effect (a temporary or permanent one on a creature, a placeable
# or a door)
# names that effect as `kept`; it ends at the effect's `EffectRemoved` (removed, expired, or
# its holder died), through the same stop path as an effect that ran its time. It has
# no length of its own. A script beam (`EffectBeam`) that lasts is kept
# the same way (C4, ADR-0026 amendment 19).
# A kept beam from one object to another is scenery (amendment 59): it takes none of the budget a
# fight's effects share, only MAX_STANDING_BEAMS.
# Procedural numbers (C3): a row's `progfx_*` of 1401 to 1499 draws the target's body again in an
# effect texture (scripts/prog_fx.gd); a number no reference explains is counted (`prog_unmapped`)
# and warned about once, never dropped silently, and nothing is invented for it.
# Caps (C6): MAX_LIVE effects, MAX_BEAMS beams and MAX_CLASS_LIVE class-built ones at once. What
# a cap turns away is counted (`dropped_live`, `dropped_beams`; `class_over_cap` for a class
# effect that took the content path instead) and warned about once, never dropped silently.
extends Node

const EMITTERS := preload("res://scripts/emitters.gd")
const CACHE_TEXTURES := preload("res://scripts/cache_textures.gd")
const EXPLOSION := preload("res://scripts/explosion_fx.gd")
const REGISTRY := preload("res://scripts/fx_redesign/fx_registry.gd")
const FX_COMBAT := preload("res://scripts/fx_combat.gd")
const FX_VFX := preload("res://scripts/fx_combat_vfx.gd")
const BEAM := preload("res://scripts/beam_fx.gd")
const PROG := preload("res://scripts/prog_fx.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const HEX_SHIELD := preload("res://scripts/fx_redesign/fx_hex_shield.gd")
const MAX_CLASS_LIVE := 16       # effects drawn by class (fx_combat_vfx.gd) at once; more keep the content path (was 10)
const SCORCH_OF_RADIUS := 1.8    # an explosion's leftover scorch, in radii across
const REVEAL_TICKS := 30.0        # the leftover scorch grows in over this many ticks (the fireball hides the start)
const TICK_HZ := 60.0
const DEFAULT_LIFE := 2.0      # seconds, an instant effect whose model has no clip
const CLIP_TAIL := 1.0         # seconds the emitters of a model get after its clip ends (provisional)
const MAX_LIFE := 30.0
const MAX_LIVE := 48           # was 24 (C6); frame time with this many is for the owner to check
const PERMANENT_LIFE := 600.0
const SHELL_IMPACT_LIFE := 1.5   # seconds, a once-only shell (provisional)
const BEAM_LIFE := 1.0          # seconds, an instant beam
const MAX_HEX_SHIELDS := 12     # redesigned energy shields live at once; more keep the content look (counted)
const DAMAGE_PHYSICAL := 7        # DAMAGE_TYPE_BLUDGEONING | PIERCING | SLASHING: a shield that soaks any of these soaks everything
const MAX_BEAMS := 16          # was 8 (C6)
const MAX_STANDING_BEAMS := 20 # kept beams from object to object; two bolts each (fx_lightning_bolt.gd MAX_STANDING)
## A persistent (kept or permanent) effect is not shown to an observer farther than this, metres (a
## behaviour description of the original's delivery path, provisional; instant effects are not limited).
const PERSISTENT_RANGE_M := 252.0
# The hook nodes of a creature model, by place (BEAM.hook finds them by name).
const HOOKS := {"impact": ["impact"], "head": ["headconjure", "headhook"]}
const BODY_MIDDLE := 1.0        # metres above the feet: the old placement of every body effect
const PHASE_CLIPS := {"impact": ["impact"], "duration": ["impact", "duration"], "cessation": ["cessation"]}

var world: Object
var module: Object
var _live: Array[Dictionary] = []
var _bad := {}
var _warned := {}
## Draw explosion-class models from their content emitters (the old look).
var classic := false
var counts := {"events": 0, "spawned": 0, "no_model": 0, "unusable": 0, "no_entity": 0, "explosions": 0, "scorches": 0, "classes": 0, "leftovers": 0, "beams": 0, "beam_no_entity": 0, "beam_model_fallback": 0,
	"dropped_live": 0, "dropped_beams": 0, "class_over_cap": 0, "size_fallback": 0, "hook_missing": 0, "clips": 0, "cessations": 0, "cessation_clips": 0, "unusable_skipped": 0,
	"prog_shells": 0, "prog_unmapped": 0, "prog_beam": 0, "prog_no_body": 0, "prog_no_texture": 0, "designed_replaced": 0,
	"hex_shields": 0, "hex_over_cap": 0, "hex_hits": 0, "hex_hits_unsoaked": 0}
var _textures := {}   # shell texture resref -> Texture2D or null
var _flipbooks := {}  # shell texture resref -> {texture, grid}, {} for a plain picture
var _names := {}      # VFX number -> VFX_* constant name ("" for none)
var _hooks := {}      # beam end and hook lookups (beam_fx.gd)
var _fxc: RefCounted
var _clock := 0.0     # ticks of the game clock since the start, for the leftover scorches
var _object_looks := {}   # [entity, effect] of an object -> the kept ids of that look; the first is drawn (_repeats)
var _shields := {}    # kept effect id -> {mask, permanent}: the ForceShield effects the events announced (fx-redesign 4.2)
var kept_ended := 0   # visuals ended by their kept effect's removal
## The redesigned power looks (scripts/fx_redesign/power_fx.gd), or null. Under MODERN_FX.redesign()
## a script visual or beam it claims (a designed look covers the same cast on the same creature) is
## skipped and counted as `designed_replaced`; at tier 0 nothing is asked or skipped.
## `ingest` hands it each batch of events first, so a cast is known before its visuals.
var designed: Node = null


func setup(core_world: Object, owner_module: Object) -> void:
	world = core_world
	module = owner_module
	classic = OS.get_cmdline_user_args().has("--classic-fx")
	_fxc = FX_COMBAT.new(self)
	if world != null and world.has_signal("step_events"):
		world.step_events.connect(_on_step_events, CONNECT_DEFERRED)


func _exit_tree() -> void:
	if _fxc != null:
		_fxc.clear()


func reset() -> void:
	_shields.clear()
	for e in _live:
		_free(e.get("node"))
	_live.clear()
	_object_looks.clear()
	if _fxc != null:
		_fxc.clear_decals()


## Clears what is drawn, then draws the lasting visuals the world's snapshot lists
## (ADR-0026 amendments 15 and 19), each with the time it has left: after a restore and after a
## module change, the looks whose effects are still on come back (an effect that has
## ended is not in the snapshot, so its look does not).
func resync() -> void:
	reset()
	if world == null or not world.has_method("kept_visuals"):
		return
	for v in world.kept_visuals():
		if not v is Dictionary:
			continue
		var i := int(v.get("index", -1))
		if i < 0 or not world.entity_alive(i):
			counts["no_entity"] += 1
			continue
		# A resumed designed look draws this power's visual (power_fx.gd `resync`, run first).
		if v.get("kept") != null and designed != null and is_instance_valid(designed) and designed.has_method("claims_kept") \
				and bool(designed.claims_kept(int(v.kept))):
			counts["designed_replaced"] += 1
			continue
		var p := {
			"effect": int(v.get("effect", -1)),
			"permanent": bool(v.get("permanent", false)),
			"ticks": int(v.get("ticks_left", 0)),
			"kept": int(v.get("kept", -1)),
		}
		if v.get("shield") is Dictionary:
			p["shield"] = v.shield
			_shields[int(p.kept)] = v.shield
		if v.has("source"):
			# A kept beam: `index` is its target, `source` where it starts.
			var s := int(v.source)
			if s < 0 or not world.entity_alive(s):
				counts["no_entity"] += 1
				continue
			p["body_part"] = int(v.get("body_part", 1))
			p["miss"] = bool(v.get("miss", false))
			_beam_between(s, i, p)
		else:
			_play(int(p.effect), world.interpolated_position(i), i, p)
		counts["resynced"] = int(counts.get("resynced", 0)) + 1


func stats() -> Dictionary:
	var out := counts.duplicate()
	out["live"] = _live.size()
	out["kept_ended"] = kept_ended
	return out


func _process(delta: float) -> void:
	var held: bool = world != null and world.has_method("audio_clock_held") and bool(world.audio_clock_held())
	if held:
		delta = 0.0
	step(delta, held)


## Whether a persistent effect at `at` is shown: within PERSISTENT_RANGE_M of the camera (shown when
## there is no camera to measure from).
func in_persistent_range(at: Vector3) -> bool:
	var camera := get_viewport().get_camera_3d() if is_inside_tree() else null
	return camera == null or camera.global_position.distance_to(at) <= PERSISTENT_RANGE_M


## One frame: `delta` seconds of the game clock (0 while it is held).
func step(delta: float, held := false) -> void:
	if held:
		delta = 0.0
	_clock += delta * TICK_HZ
	if _fxc != null and _fxc.decal_count() > 0:
		_fxc.update_decals(_clock)
	for n in range(_live.size() - 1, -1, -1):
		var e: Dictionary = _live[n]
		var node: Variant = e.node
		if not (is_instance_valid(node) and node is Node3D):
			_live.remove_at(n)
			continue
		if e.has("beam"):
			if not _step_beam(e):
				e["left"] = 0.0
		if e.has("follow"):
			var i := int(e.follow)
			if world != null and world.entity_alive(i):
				var hook: Variant = e.get("hook")
				if is_instance_valid(hook) and hook is Node3D and (hook as Node3D).is_inside_tree():
					(node as Node3D).global_position = (hook as Node3D).global_position
				else:
					(node as Node3D).global_position = world.interpolated_position(i) + (e.offset as Vector3)
				if e.has("group"):
					(e.group as Dictionary)["at"] = world.interpolated_position(i)
			elif world != null and e.has("kept"):
				# A kept visual's holder is gone (destroyed: the core drops its effects
				# without an EffectRemoved; death sends one): the look ends with it.
				e["left"] = 0.0
		if bool(e.get("persistent", false)):
			(node as Node3D).visible = in_persistent_range((node as Node3D).global_position)
		if node.has_method("set_held"):
			node.set_held(held)
		_tick_clips(e, held)
		# A kept look has no length of its own: its effect's end, or its holder's, sets `left` to 0.
		if not e.has("kept") or e.has("ending"):
			e["left"] = float(e.left) - delta
		var over: bool = float(e.left) <= 0.0
		if node.has_method("advance"):
			over = not node.advance(delta) or over
		if over:
			if not _retire(e):
				continue
			_free(node)
			_live.remove_at(n)


func _on_step_events(events_json: String) -> void:
	var parsed: Variant = JSON.parse_string(events_json)
	if parsed is Array:
		ingest(parsed)


func ingest(events: Array) -> void:
	if designed != null and is_instance_valid(designed):
		designed.ingest(events)
	if MODERN_FX.redesign():
		_note_shields(events)
	for event in events:
		if not event is Dictionary or event.is_empty():
			continue
		var kind: String = event.keys()[0]
		if kind == "Damaged":
			if MODERN_FX.redesign() and event[kind] is Dictionary:
				_hex_hit(event[kind])
			continue
		if kind == "ModuleChanged":
			resync()
			continue
		if kind == "EffectRemoved":
			if event[kind] is Dictionary:
				_end_kept(int(event[kind].get("effect", -1)))
				_shields.erase(int(event[kind].get("effect", -1)))
			continue
		if kind != "Presentation" or not event[kind] is Dictionary:
			continue
		var change: Variant = event[kind].get("change")
		if not change is Dictionary or change.is_empty():
			continue
		var name: String = change.keys()[0]
		var p: Variant = change[name]
		if not p is Dictionary:
			continue
		if p.get("kept") != null and _showing(int(p.kept)):
			# A resync in this batch (an arrival) drew it from the snapshot already.
			counts["already_shown"] = int(counts.get("already_shown", 0)) + 1
			continue
		if name == "VisualEffectAtLocation":
			var pos: Variant = p.get("position", {})
			if pos is Dictionary:
				var at: Vector3 = world.core_point_m(int(pos.get("x_mm", 0)), int(pos.get("y_mm", 0)), int(pos.get("z_mm", 0)))
				if _designed_claims(int(p.effect), -1, at, p):
					continue
				_play(int(p.effect), at, -1, p)
		elif name == "Beam":
			if _designed_claims_beam(p):
				continue
			_beam(p)
		elif name == "VisualEffectOnObject":
			var id: Variant = p.get("entity", {})
			var i := -1
			if id is Dictionary:
				i = int(world.entity_index_for_id(int(id.get("index", -1)), int(id.get("generation", -1))))
			if i < 0 or not world.entity_alive(i):
				counts["no_entity"] += 1
				continue
			if _designed_claims(int(p.effect), i, world.interpolated_position(i), p):
				continue
			_play(int(p.effect), world.interpolated_position(i), i, p)


# (fx-redesign 1.7) A designed look covers this script visual: skipped, counted. Only under the
# modern tiers; never at tier 0.
# (ADR-0062) The event's cause (`spell`, `creator`) decides which cast, if any, it belongs to.
func _designed_claims(effect: int, entity: int, at: Vector3, p: Dictionary) -> bool:
	if designed == null or not is_instance_valid(designed) or not MODERN_FX.redesign():
		return false
	if not bool(designed.claims_visual(effect, entity, at, int(p.get("spell", -1)), _entity_of(p.get("creator")))):
		return false
	counts["events"] += 1
	counts["designed_replaced"] += 1
	return true


func _designed_claims_beam(p: Dictionary) -> bool:
	if designed == null or not is_instance_valid(designed) or not MODERN_FX.redesign():
		return false
	if not bool(designed.claims_beam(int(p.get("effect", -1)), _entity_of(p.get("source")), _entity_of(p.get("target")),
			int(p.get("spell", -1)), _entity_of(p.get("creator")))):
		return false
	counts["events"] += 1
	counts["designed_replaced"] += 1
	return true


# The models of effect row `effect` by phase for the size of entity `entity` (-1: a place, no size).
func _phases(effect: int, entity: int) -> Dictionary:
	if world.has_method("visual_effect_phases"):
		# -1: a standalone ground or AoE effect (one model, fixed order).
		var size := -1
		if entity >= 0 and world.has_method("entity_size_category"):
			size = int(world.entity_size_category(entity))
		var found: Dictionary = world.visual_effect_phases(effect, size)
		if bool(found.get("size_fallback", false)):
			counts["size_fallback"] += 1
		return found
	# A world with no phases (a stub): the one model it names, shown at once.
	var resref := str(world.visual_effect_model(effect))
	if resref.is_empty():
		return {}
	return {"impact": [{"model": resref, "at": "impact"}], "duration": [], "cessation": [], "lasting": false}


func _play(effect: int, at: Vector3, entity: int, p: Dictionary) -> void:
	counts["events"] += 1
	if p.get("kept") != null and entity >= 0 and _is_object(entity) and _repeats(effect, entity, int(p.kept)):
		return
	if MODERN_FX.redesign() and entity >= 0 and _play_hex_shield(effect, entity, p):
		return
	var phases := _phases(effect, entity)
	var group := {"cess": phases.get("cessation", []), "entity": entity, "at": at, "effect": effect, "done": false}
	var named := 0
	for phase in ["impact", "duration"]:
		for ref in phases.get(phase, []):
			named += 1
			_spawn(ref, phase, effect, at, entity, p, group)
	for ref in phases.get("prog", []):
		named += 1
		if ref is Dictionary:
			_spawn_prog(ref, effect, entity, p, group)
	if named == 0:
		counts["no_model"] += 1


# One model of an effect: returns false when nothing was drawn (counted where it is not a plain miss).
func _spawn(ref: Dictionary, phase: String, effect: int, at: Vector3, entity: int, p: Dictionary, group: Dictionary) -> bool:
	var resref := str(ref.get("model", ""))
	if resref.is_empty() or module == null or not module.has_method("instance_model"):
		return false
	if _bad.has(resref):
		counts["unusable_skipped"] += 1
		return false
	if _busy() >= MAX_LIVE:
		_drop("live", "effects")
		return false
	var model: Node3D = module.instance_model(resref)
	if model == null:
		_bad[resref] = true
		_report_missing("model", resref, effect)
		return false
	var kept: Variant = p.get("kept")
	var timed: bool = int(p.get("ticks", 0)) > 0
	var lasting: bool = bool(p.get("permanent", false)) or kept != null
	var life := DEFAULT_LIFE
	if lasting:
		life = PERMANENT_LIFE
	elif timed:
		life = clampf(float(p.ticks) / TICK_HZ, 0.1, MAX_LIFE)
	var one_shot := not lasting and not timed
	var root: Node3D = null
	var centred := false      # a class or explosion rig is centred on the body: it keeps the old placement
	var player: AnimationPlayer = null
	var seq: Array = []
	var spec: Dictionary = {} if classic else EXPLOSION.classify(model)
	# (ADR-0026 am. 30) A grenade's family (frag, cryoban, ion, ...) comes from the effect's
	# VFX_* name: its explosion is built for that family, even when its model alone did not read
	# as an explosion.
	var family: String = "" if classic else EXPLOSION.family_of(_vfx_name(effect))
	if not family.is_empty():
		if spec.is_empty():
			spec = EXPLOSION.default_spec()
			counts["family_default_spec"] = int(counts.get("family_default_spec", 0)) + 1
		spec["family"] = family
		counts["families"] = int(counts.get("families", 0)) + 1
	if not spec.is_empty():
		model.free()
		root = EXPLOSION.new()
		root.build(spec)
		root.top_level = true
		centred = true
		if not bool(p.get("permanent", false)) and not timed:
			life = float(spec.life)
		counts["scorches" if str(spec.kind) == "scorch" else "explosions"] += 1
	elif not classic and FX_COMBAT.modern() and _class_spec(model, p).size() > 0 and _class_live() < MAX_CLASS_LIVE:
		# A small impact, heal, buff or Force effect: rebuilt by class from the model's data.
		var small := _class_spec(model, p)
		model.free()
		root = FX_VFX.new()
		root.build(small)
		root.top_level = true
		centred = true
		if bool(small.loops):
			root.set_life(life)
		else:
			life = float(small.life)
		counts["classes"] += 1
	else:
		if not classic and FX_COMBAT.modern() and _class_spec(model, p).size() > 0:
			counts["class_over_cap"] += 1
		root = Node3D.new()
		root.top_level = true
		root.add_child(model)
		var has_mesh := not model.find_children("*", "MeshInstance3D", true, false).is_empty()
		# C5: the model's own clips for this phase, and the length they give an instant effect.
		player = _player_of(model)
		seq = _clip_sequence(player, phase)
		if not seq.is_empty() and one_shot:
			life = minf(_clips_length(player, seq) + CLIP_TAIL, MAX_LIFE)
		if not has_mesh:
			EMITTERS.fx_attach(model, minf(life, DEFAULT_LIFE), 0.0, true)
	add_child(root)
	# C2: where it hangs. A creature or placeable origin is its feet.
	var offset := Vector3.ZERO
	var hook: Node3D = null
	var place := str(ref.get("at", "root"))
	if entity >= 0:
		if place != "root":
			hook = _hook(entity, place)
			if hook == null:
				counts["hook_missing"] += 1
				offset = Vector3(0.0, BODY_MIDDLE, 0.0)
		elif centred:
			offset = Vector3(0.0, BODY_MIDDLE, 0.0)
	var point := (hook.global_position if hook != null else at + offset)
	root.global_position = point
	# The looping class rigs lower themselves by this much back to the feet.
	root.set_meta("lift", point.y - at.y)
	var rec := {"node": root, "left": life, "offset": offset, "group": group, "phase": phase}
	if lasting:
		rec["persistent"] = true
	if entity >= 0:
		rec["follow"] = entity
	if hook != null:
		rec["hook"] = hook
	if kept != null:
		rec["kept"] = int(kept)
	if player != null and not seq.is_empty():
		rec["player"] = player
		rec["seq"] = seq
		rec["loop"] = not one_shot and phase != "cessation"
		player.play(str(seq[0]))
		counts["clips"] += 1
	# The burn is there from the moment of detonation, under the flash and the fireball.
	_leave_scorch(root, at)
	_live.append(rec)
	counts["spawned"] += 1
	return true


# One procedural number of a row (C3): a shell on the target's body, or a count. True when a shell
# was drawn.
func _spawn_prog(ref: Dictionary, effect: int, entity: int, p: Dictionary, group: Dictionary) -> bool:
	var kind := str(ref.get("kind", ""))
	var phase := str(ref.get("phase", "impact"))
	if kind == "beam":
		counts["prog_beam"] += 1     # drawn by EffectBeam, not on an object
		return false
	if kind != "shell":
		counts["prog_unmapped"] += 1
		if not _warned.has("prog_%d" % int(ref.get("number", 0))):
			_warned["prog_%d" % int(ref.get("number", 0))] = true
			push_warning("visual_fx: progfx number %d (VFX %d) has no known drawing; counted in stats() as prog_unmapped" % [int(ref.get("number", 0)), effect])
		return false
	if phase == "cessation":
		return false     # the shell ends with the effect; a cessation shell has no meaning here yet
	var body: Variant = module.get_entity_node(entity) if entity >= 0 and module != null and module.has_method("get_entity_node") else null
	if not (is_instance_valid(body) and body is Node3D and (body as Node3D).is_inside_tree()):
		counts["prog_no_body"] += 1
		return false
	var resref := str(ref.get("texture", ""))
	var book := _shell_flipbook(resref)
	var texture: Texture2D = book.texture if not book.is_empty() else _shell_texture(resref)
	if texture == null:
		counts["prog_no_texture"] += 1
		return false
	if _busy() >= MAX_LIVE:
		_drop("live", "effects")
		return false
	var shell: Node3D = PROG.new()
	add_child(shell)
	if int(shell.attach(body as Node3D, texture, book.get("grid", Vector3.ZERO))) == 0:
		_free(shell)
		counts["prog_no_body"] += 1
		return false
	var kept: Variant = p.get("kept")
	var timed: bool = int(p.get("ticks", 0)) > 0
	var lasting: bool = bool(p.get("permanent", false)) or kept != null
	var life := SHELL_IMPACT_LIFE
	if phase == "duration":
		if lasting:
			life = PERMANENT_LIFE
		elif timed:
			life = clampf(float(p.ticks) / TICK_HZ, 0.1, MAX_LIFE)
	var rec := {"node": shell, "left": life, "offset": Vector3.ZERO, "group": group, "phase": phase, "follow": entity}
	if lasting:
		rec["persistent"] = true
	if kept != null:
		rec["kept"] = int(kept)
	_live.append(rec)
	counts["prog_shells"] += 1
	counts["spawned"] += 1
	return true


# The shell texture `resref` as a flipbook, loaded once: {texture, grid} with grid (columns, rows, frames a
# second), or {} when it is a plain picture (or the world cannot say).
func _shell_flipbook(resref: String) -> Dictionary:
	if resref.is_empty() or world == null or not world.has_method("effect_texture_flipbook"):
		return {}
	if _flipbooks.has(resref):
		return _flipbooks[resref]
	var out := {}
	var found: Dictionary = world.effect_texture_flipbook(resref)
	if not found.is_empty():
		var tex: Texture2D = CACHE_TEXTURES.texture(str(found.get("path", "")), true, true)
		if tex != null:
			out = {"texture": tex, "grid": Vector3(float(found.numx), float(found.numy), float(found.fps))}
	_flipbooks[resref] = out
	return out


# The shell texture `resref` (an effect texture of the cache), loaded once; null when the cache has
# none.
func _shell_texture(resref: String) -> Texture2D:
	if resref.is_empty() or world == null or not world.has_method("effect_texture_path"):
		return null
	if _textures.has(resref):
		return _textures[resref]
	var tex: Texture2D = null
	var path := str(world.effect_texture_path(resref))
	tex = CACHE_TEXTURES.texture(path, true, true)
	_textures[resref] = tex
	if tex == null:
		push_warning("visual_fx: shell texture %s is not in the asset cache" % resref)
	return tex


# The hook node of entity `entity` for `place` (`impact`, `head`), or null.
# The weapons the entity holds (scene nodes on its hand hooks).
func _weapon_nodes(entity: int) -> Array:
	var out: Array = []
	if module != null and module.has_method("get_entity_weapon_node"):
		for left in [false, true]:
			var w: Variant = module.get_entity_weapon_node(entity, left)
			if is_instance_valid(w) and w is Node3D:
				out.append(w)
	return out


# The entity's body node in the scene, or null.
func _body_node(entity: int) -> Node3D:
	if module == null or not module.has_method("get_entity_node"):
		return null
	var node: Variant = module.get_entity_node(entity)
	if is_instance_valid(node) and node is Node3D and (node as Node3D).is_inside_tree():
		return node as Node3D
	return null


func _hook(entity: int, place: String) -> Node3D:
	if module == null or not module.has_method("get_entity_node") or not HOOKS.has(place):
		return null
	var node: Variant = module.get_entity_node(entity)
	if not (is_instance_valid(node) and node is Node3D and (node as Node3D).is_inside_tree()):
		return null
	for wanted in HOOKS[place]:
		var found: Node3D = BEAM.hook(node as Node3D, str(wanted), _hooks)
		if found != null:
			return found
	return null


func _player_of(model: Node) -> AnimationPlayer:
	var players := model.find_children("*", "AnimationPlayer", true, false)
	return players[0] as AnimationPlayer if not players.is_empty() else null


# The clips a phase plays, in order: an impact model its `impact` clip; a duration model `impact`
# then `duration`; a cessation model its `cessation` clip. Empty when the model has none.
func _clip_sequence(player: AnimationPlayer, phase: String) -> Array:
	if player == null:
		return []
	var out: Array = []
	for clip in PHASE_CLIPS.get(phase, []):
		if player.has_animation(str(clip)):
			out.append(str(clip))
	return out


func _clips_length(player: AnimationPlayer, seq: Array) -> float:
	var total := 0.0
	for clip in seq:
		total += player.get_animation(str(clip)).length
	return total


# Keeps a record's clips going: the sequence moves on when a clip ends, the last one loops while
# the effect lasts. The clock being held freezes the clip.
func _tick_clips(e: Dictionary, held: bool) -> void:
	var pl: Variant = e.get("player")
	if not (is_instance_valid(pl) and pl is AnimationPlayer):
		return
	var player := pl as AnimationPlayer
	player.speed_scale = 0.0 if held else 1.0
	if held or player.is_playing():
		return
	var seq: Array = e.get("seq", [])
	if seq.is_empty():
		return
	if seq.size() > 1:
		seq.remove_at(0)
	elif not bool(e.get("loop", false)):
		return
	player.play(str(seq[0]))


# The end of a record's time: the first record of an effect to end draws its cessation models,
# and a duration model with a `cessation` clip plays it before it goes. True when the record can
# be freed now.
func _retire(e: Dictionary) -> bool:
	if bool(e.get("ending", false)):
		return true
	e["ending"] = true
	_cessation(e.get("group"))
	var shield: Variant = e.get("node")
	if is_instance_valid(shield) and shield is Node and shield.has_method("begin_end"):
		# A redesigned energy shield: it collapses (cells dropping out, a pop) before it is freed.
		e["left"] = float(shield.begin_end())
		return false
	var pl: Variant = e.get("player")
	if str(e.get("phase", "")) == "duration" and is_instance_valid(pl) and pl is AnimationPlayer and (pl as AnimationPlayer).has_animation("cessation"):
		var player := pl as AnimationPlayer
		e.erase("kept")
		e["seq"] = ["cessation"]
		e["loop"] = false
		e["left"] = player.get_animation("cessation").length + CLIP_TAIL
		player.play("cessation")
		counts["cessation_clips"] += 1
		return false
	return true


# The cessation models of an effect (C1), drawn once where its holder stands when it ends.
func _cessation(group: Variant) -> void:
	if not group is Dictionary or bool(group.done):
		return
	group["done"] = true
	var models: Array = group.cess
	if models.is_empty():
		return
	counts["cessations"] += 1
	var entity := int(group.entity)
	if entity >= 0 and not world.entity_alive(entity):
		entity = -1
	var after := {"cess": [], "entity": entity, "at": group.at, "effect": group.effect, "done": true}
	for ref in models:
		_spawn(ref, "cessation", int(group.effect), group.at, entity, {"permanent": false, "ticks": 0}, after)


# ---- energy shields (fx-redesign 4.2, scripts/fx_redesign/fx_hex_shield.gd) ----

# The ForceShield effects a batch announces, by effect id (the kept id of the shield's visual):
# what they soak and whether they last for ever. Scanned before the batch is played, so the
# visual of a shield knows its row's data whichever event comes first.
func _note_shields(events: Array) -> void:
	for event in events:
		if not event is Dictionary or event.is_empty() or event.keys()[0] != "EffectApplied":
			continue
		var a: Variant = event["EffectApplied"]
		if not a is Dictionary or str(a.get("kind", "")) != "ForceShield":
			continue
		var values: Variant = a.get("values", [])
		var mask := 0
		if values is Array and values.size() >= 2:
			mask = int(values[1])
		_shields[int(a.get("effect", -1))] = {"mask": mask, "permanent": str(a.get("duration", "")) == "Permanent"}


# What an energy-shield visual is, or {}: it is one when the effect that keeps it was announced as a
# ForceShield (its mask and permanence come from that effect, the row's data), or when the payload
# says so (`shield`: {mask, permanent}, from `kept_visuals` after a restore and from the effects board).
# Never by the row or its name: scripts also put the VFX_DUR_SHIELD_* rows on things that hold no
# shield (a ghost, a frozen door), and those draw what the row says.
func _shield_of(p: Dictionary) -> Dictionary:
	var named: Variant = p.get("shield")
	if named is Dictionary:
		return named
	var kept: Variant = p.get("kept")
	if kept != null and _shields.has(int(kept)):
		return _shields[int(kept)]
	return {}


# Draws the hex shield for a shield visual in place of its content model. True when it did (the
# content path is then skipped and counted as replaced); false when this is not a shield or a cap
# turned it away (counted), which keeps the content look.
func _play_hex_shield(effect: int, entity: int, p: Dictionary) -> bool:
	var info := _shield_of(p)
	if info.is_empty() or world == null or not world.entity_alive(entity):
		return false
	var live := 0
	for e in _live:
		if is_instance_valid(e.node) and e.node.get_script() == HEX_SHIELD:
			live += 1
	if live >= MAX_HEX_SHIELDS:
		counts["hex_over_cap"] += 1
		return false
	if _busy() >= MAX_LIVE:
		_drop("live", "effects")
		return true
	var size := int(world.entity_size_category(entity)) if world.has_method("entity_size_category") else 3
	var big := size >= 4
	var radius := 1.2 if big else 0.85
	var centre := 1.2 if big else BODY_MIDDLE
	var mask := int(info.get("mask", 0))
	var feet: Vector3 = world.interpolated_position(entity)
	var emit := Vector3(0.0, -0.3 * radius, 0.45 * radius)
	var hook := _hook(entity, "impact")
	if hook != null:
		var local := hook.global_position - (feet + Vector3(0.0, centre, 0.0))
		if local.length() <= radius:
			emit = local
	var shield: Node3D = HEX_SHIELD.new()
	shield.top_level = true
	add_child(shield)
	shield.build({
		"radius": radius, "centre_y": centre, "mask": mask, "emitter": emit,
		# A shield that soaks the physical types soaks everything: the denser white-cyan one. So does one that never runs out.
		"dense": (mask & DAMAGE_PHYSICAL) != 0 or bool(info.get("permanent", false)),
		"lights": designed.get("lights") if designed != null and is_instance_valid(designed) else null,
		# The holder's body: the shield wraps it; none (a stub world) draws the sphere.
		"body": _body_node(entity),
		# The held weapons stay outside it.
		"exclude": _weapon_nodes(entity),
	})
	shield.global_position = feet + Vector3(0.0, centre, 0.0)
	var kept: Variant = p.get("kept")
	var timed: bool = int(p.get("ticks", 0)) > 0
	var lasting: bool = bool(p.get("permanent", false)) or kept != null
	var life := PERMANENT_LIFE
	if not lasting:
		life = clampf(float(p.get("ticks", 0)) / TICK_HZ, 0.1, MAX_LIFE) if timed else DEFAULT_LIFE
	var rec := {"node": shield, "left": life, "offset": Vector3(0.0, centre, 0.0), "phase": "duration", "follow": entity,
		"group": {"cess": [], "entity": entity, "at": feet, "effect": effect, "done": true}}
	if kept != null:
		rec["kept"] = int(kept)
	_live.append(rec)
	counts["spawned"] += 1
	counts["hex_shields"] += 1
	counts["designed_replaced"] += 1
	return true


# A Damaged event on a creature that holds a hex shield: a ripple where it was hit (towards the
# attacker when the event names one, else a fixed direction from the tick). A hit of a type the
# shield does not soak draws nothing and is counted.
func _hex_hit(d: Dictionary) -> void:
	var target := _entity_of(d.get("target"))
	if target < 0:
		return
	for e in _live:
		var node: Variant = e.get("node")
		if int(e.get("follow", -1)) != target or not (node is Node3D) or not is_instance_valid(node) or (node as Object).get_script() != HEX_SHIELD:
			continue
		if not node.soaks(int(d.get("damage_type", 0))):
			counts["hex_hits_unsoaked"] += 1
			continue
		var from := _entity_of(d.get("source"))
		var dir := Vector3(sin(float(int(d.get("tick", 0)) % 628) * 0.01 * 10.0), 0.15, cos(float(int(d.get("tick", 0)) % 628) * 0.01 * 10.0))
		if from >= 0 and world.entity_alive(from):
			dir = world.interpolated_position(from) - world.interpolated_position(target)
			dir.y = 0.2 * maxf(dir.length(), 0.5)
		if node.hit(dir):
			counts["hex_hits"] += 1


# The class of a small effect (EXPLOSION.classify_small), or {}. A one-off burst class is not
# used for a permanent effect (a fire that burns on would pop once and vanish): that keeps the
# content path. An effect played once (no duration, not kept, not permanent) is always a burst: an
# aura or a spiral is a lasting look, and Force Push drawn as one was a shell held round the body
# 
func _class_spec(model: Node, p: Dictionary) -> Dictionary:
	var once := not bool(p.get("permanent", false)) and p.get("kept") == null and int(p.get("ticks", 0)) <= 0
	var small: Dictionary = EXPLOSION.classify_small(model, once)
	if small.is_empty() or (bool(p.get("permanent", false)) and not bool(small.loops)):
		return {}
	return small


# The path a model of effect row `effect` takes in `_spawn` (the audit smoke asks it; it draws nothing and
# counts nothing). `p` is the event payload (permanent / ticks / kept make the effect lasting). Returns
# {path: "designed"|"shield"|"explosion"|"class"|"content", detail}; the order is that of `ingest` and `_spawn`.
func draw_path_of(effect: int, model: Node, entity: int, p: Dictionary) -> Dictionary:
	if MODERN_FX.redesign():     # the designed families claim a script visual by name, before `_play` (power_fx.gd `_claims`)
		var info: Dictionary = REGISTRY.visual_look_of(_vfx_name(effect))
		if not info.is_empty():
			return {"path": "designed", "detail": "%s/%s" % [info.family.id(), info.look]}
		var row: Dictionary = designed.row_info(effect) if designed != null and is_instance_valid(designed) else REGISTRY.row_look_of(_vfx_name(effect))   # (ADR-0062 V4)
		if not row.is_empty():
			var only: Array = row.get("causes", [])
			return {"path": "row" if only.is_empty() else "row_by_cause", "detail": "%s/%s%s" % [row.family.id(), row.look,
				"" if only.is_empty() else " causes=" + ",".join(only)]}
	if MODERN_FX.redesign() and entity >= 0 and not _shield_of(p).is_empty():
		return {"path": "shield", "detail": ""}
	var spec: Dictionary = {} if classic else EXPLOSION.classify(model)
	var family: String = "" if classic else EXPLOSION.family_of(_vfx_name(effect))
	if not family.is_empty():
		return {"path": "explosion", "detail": "family=%s" % family}
	if not spec.is_empty():
		return {"path": "explosion", "detail": "kind=%s" % str(spec.get("kind", ""))}
	if not classic and FX_COMBAT.modern():
		var small := _class_spec(model, p)
		if small.size() > 0:
			return {"path": "class", "detail": str(small.kind)}
	return {"path": "content", "detail": ""}


# (ADR-0062 V6) A model that would not load: either the game data names a model no install ships (counted
# `unshipped`: nothing can draw it, in the original either), or a file the asset cache should have and does
# not (counted `unusable`: a cache fault). Each is warned about once per model, as before.
func _report_missing(what: String, resref: String, effect: int) -> void:
	if world != null and world.has_method("visual_model_unshipped") and bool(world.visual_model_unshipped(resref)):
		counts["unshipped"] = int(counts.get("unshipped", 0)) + 1
		push_warning("visual_fx: VFX %d names %s %s, which the game does not ship; nothing is drawn for it" % [effect, what, resref])
		return
	counts["unusable"] += 1
	push_warning("visual_fx: %s %s (VFX %d) not in the asset cache" % [what, resref, effect])


func _class_live() -> int:
	var n := 0
	for e in _live:
		if is_instance_valid(e.node) and e.node.get_script() == FX_VFX:
			n += 1
	return n


# A cap turned something away: counted, and warned about once per kind.
func _drop(kind: String, what: String) -> void:
	counts["dropped_" + kind] += 1
	if not _warned.has(kind):
		_warned[kind] = true
		push_warning("visual_fx: the cap on live %s is reached; what it turns away is counted in stats() as dropped_%s" % [what, kind])


# An explosion leaves a scorch on the surface below it (tier 2 and up): a decal made at the
# moment of detonation, which the flash and fireball hide and the clearing smoke reveals (it
# grows in over REVEAL_TICKS), faded out over its last seconds, at most MAX_DECALS at once.
func _leave_scorch(node: Variant, at: Vector3) -> void:
	if _fxc == null or not (node is Node3D) or not is_instance_valid(node) or node.get_script() != EXPLOSION:
		return
	if str(node.spec.get("kind", "")) != "explosion":
		return
	if bool(node.spec.get("no_scorch", false)):
		# (ADR-0026 am. 30) A grenade family that burns nothing (cryo, ion, stun, sonic, gas,
		# adhesive) leaves no burn mark.
		counts["no_scorch"] = int(counts.get("no_scorch", 0)) + 1
		return
	if _fxc.scorch(at, Vector3.UP, float(node.spec.radius) * SCORCH_OF_RADIUS, _clock, FX_COMBAT.DECAL_LIFE, REVEAL_TICKS) != null:
		counts["leftovers"] += 1


# The kept effect `effect` left: its visual ends (the next step frees it, as at its time).
func _showing(effect: int) -> bool:
	for e in _live:
		if int(e.get("kept", -1)) == effect and float(e.left) > 0.0:
			return true
	return false


# Whether an object already shows this lasting look: a script may put the same one on it again and
# again, and every copy is an effect of its own. One is drawn, whichever of them are left.
func _repeats(effect: int, entity: int, kept: int) -> bool:
	var key := [entity, effect]
	var ids: Array = _object_looks.get(key, [])
	if ids.is_empty() or not _showing(int(ids[0])):
		_object_looks[key] = [kept]
		return false
	ids.append(kept)
	counts["repeated"] = int(counts.get("repeated", 0)) + 1
	return true


# The effect `kept` ended: true when a copy of its look is left on the object and takes the drawn one over.
func _hand_over(kept: int) -> bool:
	for key in _object_looks:
		var ids: Array = _object_looks[key]
		var at := ids.find(kept)
		if at < 0:
			continue
		ids.remove_at(at)
		if ids.is_empty():
			_object_looks.erase(key)
			return false
		if at == 0:
			for e in _live:
				if int(e.get("kept", -1)) == kept:
					e["kept"] = int(ids[0])
		return true
	return false


func _end_kept(effect: int) -> void:
	if effect < 0 or _hand_over(effect):
		return
	for e in _live:
		if int(e.get("kept", -1)) == effect and float(e.left) > 0.0:
			e["left"] = 0.0
			kept_ended += 1


func _free(node: Variant) -> void:
	if is_instance_valid(node) and node is Node:
		var n := node as Node
		if n.get_parent() != null:
			n.get_parent().remove_child(n)
		n.free()


# ---- beams (`EffectBeam`) ----

func _entity_of(id: Variant) -> int:
	if not id is Dictionary:
		return -1
	var i := int(world.entity_index_for_id(int(id.get("index", -1)), int(id.get("generation", -1))))
	return i if i >= 0 and world.entity_alive(i) else -1


# The VFX_* constant name of a visual effect number (world.visual_effect_name), cached; "" when
# the world has none.
func _vfx_name(effect: int) -> String:
	if _names.has(effect):
		return _names[effect]
	var n := ""
	if world != null and world.has_method("visual_effect_name"):
		n = str(world.visual_effect_name(effect))
	_names[effect] = n
	return n


# A beam from the source's body node to the target's, drawn by its kind (beam_fx.gd). Both
# ends follow their bodies while it lives; either gone ends it. A beam that names its kept effect
# (C4) lives until that effect's `EffectRemoved`.
func _beam(p: Dictionary) -> void:
	counts["events"] += 1
	_beam_between(_entity_of(p.get("source")), _entity_of(p.get("target")), p)


func _beam_between(src: int, dst: int, p: Dictionary) -> void:
	if src < 0 or dst < 0:
		counts["beam_no_entity"] += 1
		return
	var standing: bool = p.get("kept") != null and _is_object(src) and _is_object(dst)
	if _live_beams(standing) >= (MAX_STANDING_BEAMS if standing else MAX_BEAMS):
		_drop("beams", "beams")
		return
	var model: Node3D = null
	var resref := str(world.visual_effect_beam_model(int(p.effect))) if world.has_method("visual_effect_beam_model") else ""
	if not resref.is_empty() and not _bad.has(resref) and module != null and module.has_method("instance_model"):
		model = module.instance_model(resref)
		if model == null:
			_bad[resref] = true
			_report_missing("beam model", resref, int(p.effect))
	var node: Node3D = BEAM.new()
	# (ADR-0026 am. 30) The beam's kind (lightning, flame, cold, ion, stun, drain) from its VFX_*
	# name; lightning when the name says nothing.
	var style: String = BEAM.style_of(_vfx_name(int(p.effect)))
	node.build(model, int(p.effect) * 7919 + src * 31 + dst, style, standing)
	counts["beam_" + style] = int(counts.get("beam_" + style, 0)) + 1
	if model == null:
		counts["beam_model_fallback"] += 1
	var kept: Variant = p.get("kept")
	var life := BEAM_LIFE
	if bool(p.get("permanent", false)) or kept != null:
		life = PERMANENT_LIFE
	elif int(p.get("ticks", 0)) > 0:
		life = clampf(float(p.ticks) / TICK_HZ, 0.1, MAX_LIFE)
	add_child(node)
	var rec := {"node": node, "left": life, "offset": Vector3.ZERO,
		"beam": {"src": src, "dst": dst, "part": int(p.get("body_part", 1)), "miss": bool(p.get("miss", false)), "flip": ((src + dst) & 1) == 1}}
	if kept != null:
		rec["kept"] = int(kept)
	if standing:
		rec["standing"] = true
	_step_beam(rec)
	_live.append(rec)
	counts["beams"] += 1


# Moves a beam's ends to its bodies; false when a body is gone.
func _step_beam(e: Dictionary) -> bool:
	var b: Dictionary = e.beam
	var src := int(b.src)
	var dst := int(b.dst)
	if world == null or not world.entity_alive(src) or not world.entity_alive(dst):
		return false
	var a: Vector3 = BEAM.point(world, module, src, int(b.part), _hooks)
	var z: Vector3 = BEAM.point(world, module, dst, BEAM.BODY_CHEST, _hooks)
	if bool(b.miss):
		z = BEAM.miss_point(a, z, bool(b.flip))
	(e.node as Node3D).set_ends(a, z)
	return true


func _live_beams(standing: bool) -> int:
	var n := 0
	for e in _live:
		if e.has("beam") and e.has("standing") == standing:
			n += 1
	return n


# How many effects count against MAX_LIVE: all but the standing beams.
func _busy() -> int:
	return _live.size() - _live_beams(true)


func _is_object(i: int) -> bool:
	return world.has_method("entity_kind") and String(world.entity_kind(i)) in ["placeable", "door"]
