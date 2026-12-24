# SPDX-License-Identifier: GPL-3.0-or-later
#
# The power-look runner of the effects redesign.
# It reads the same core events as visual_fx.gd and, for a power whose FORCE_POWER_*
# name a family claims (fx_registry.gd), plays that family's look through its beats:
#
#   CastStarted      -> the look is made; on_gather(seconds to the core's impact tick). A fake cast
#                       (`fake`) makes none: its script's visuals draw as usual
#   CastCompleted    -> on_release() (the impact tick); the cast's target becomes a victim
#   CastFailed       -> on_cancel() when it had not released
#   EffectApplied    -> an effect of the cast's spell (by its caster) makes its target a victim;
#                       a Temporary or Permanent one is a hold: on_hold(entity, seconds)
#   EffectRemoved    -> on_hold_end(entity) when the last held effect of the cast on it leaves
#                       (a Temporary one also ends at its expiry tick if no removal comes)
#   Damaged          -> on_pulse(entity) on a held creature; a creature the caster damages in
#                       the cast's window is a victim
#   VisualEffect*    -> (ADR-0062) a creature a visual of the cast's own impact script lands on
#                       (the event's `spell` and `creator` are the cast's) is a victim; a VFX_*
#                       name a family claims with no cast (Force Jump) plays that family's
#                       visual look
#   ModuleChanged    -> everything is cleared
#
# Nothing runs unless MODERN_FX.redesign() (tiers 1-4); at tier 0 (the original's look) this node
# draws nothing and claims nothing, so every effect draws as before. The timing is the core's: the
# gather length is CastStarted's impact tick, the hold is the effect's own life.
#
# Suppression (1.7): visual_fx.gd forwards its events here first (`ingest`), then asks
# `claims_visual(effect, entity, at, spell, creator)` / `claims_beam(effect, src, dst, spell, creator)`
# for each script visual and beam; a true answer means a designed look covers it, and visual_fx skips
# and counts it (`designed_replaced`). (ADR-0062) A cast claims exactly the visuals and beams its own
# impact script plays, by the event's cause (`spell` the cast's power, `creator` its caster), for as
# long as the cast's record lives (its look plus GRACE_S); a visual with no power behind it is never
# a cast's. Nothing is claimed by distance or time.
#
# The kit (this node, passed to looks as `kit`) offers looks:
#   point(entity, place) -> Vector3   place: "rhand" "lhand" "chest" "head" "throat" "feet"; one-handed
#                                    casts come from "lhand", the hand the cast animation raises
#   feet(entity), alive(entity), facing(a, b) (flat unit vector a -> b), is_player(entity)
#   particles(look, {2: n, 3: n, 4: n}) -> int   the count this tier allows (tier 1: none unless
#                                    given), capped at MAX_PARTICLES per cast; refusals counted
#   grant_distortion(look) / return_distortion(look)   the cast's screen-read slots (2 per cast)
#   grant_screen_effect(look, at)    the cast's one screen effect (tier 4; the player's own cast or
#                                    within NEAR_CAMERA_M of the camera)
#   lights                           the M9 pool (fx_light_pool.gd)
#   camera(), tier(), count(key)     (count: bump a counter in stats(), for a family's own caps)
#   body(entity) -> Node3D           the creature's model node (its meshes), or null
#   envelops(entity, except_look)    whether something already surrounds the creature (brief 10 rule
#                                    2): a live designed look whose `envelops(entity)` says so (holds'
#                                    Stasis ice, barrier.gd), a status look whose style row has
#                                    `envelops` (status_looks.gd: stasis), or a node of ENVELOP_GROUP
#                                    whose `envelops_point(chest)` is true (fx_hex_shield.gd). The body
#                                    aura (fx_body_aura.gd) hides while it is true.
# Positions come from world.interpolated_position and the body's hook nodes (beam_fx.gd `point`).
# Everything freezes while world.audio_clock_held() is true.
extends Node

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const REGISTRY := preload("res://scripts/fx_redesign/fx_registry.gd")
const LIGHTS := preload("res://scripts/fx_redesign/fx_light_pool.gd")
const BEAM := preload("res://scripts/beam_fx.gd")

const TICK_HZ := 60.0
## Seconds a cast still claims its visuals after its look ended (1.7: "the end plus 1 s").
const GRACE_S := 1.0
## How long after its release a cast claims every script visual on its creatures. After it, a lasting
## look (a Valor of minutes) claims only repeats of the effect rows it already took over, on the
## creatures it still holds, so another power's visuals on a buffed creature draw as usual.
const CLAIM_WINDOW_S := 4.0
const GATHER_MIN := 0.05
const GATHER_MAX := 1.5
## The arm hold when the world cannot give a power's phases, and the longest one honoured (s).
const HOLD_FALLBACK_S := 0.8
## The throat: the first of these bones a model has, else this far above the head point (m; the head hook
## sits at the base of the neck).
const THROAT_BONES := ["neck_g", "necklwr_g"]
const THROAT_LIFT := 0.04
const HOLD_MAX_S := 4.0
## A cast whose CastCompleted never came is released this long after its impact tick.
const RELEASE_LATE := 0.25
const MAX_LOOKS := 32
const MAX_PARTICLES := 250
const MAX_SCREEN_READS := 2
const NEAR_CAMERA_M := 4.0
## Nodes that surround a creature without being a designed look (energy shields) join this group and
## answer `envelops_point(world point) -> bool` (brief 10 rule 2).
const ENVELOP_GROUP := &"fx_envelops"

var world: Object
var module: Object
## Who answers `spell_constant_name` and `visual_effect_name` (null: the world). The effects board
## sets its hidden cast world here.
var names: Object = null
## The status looks (status_looks.gd), or null: found by itself when left null (the module's
## `_status_looks`, or a sibling node with `look_node` and `envelops`).
var status_looks: Node = null
## The player's own creature, when the world cannot say (the board); -1: world.leader_index().
var player := -1
var lights: Node
var counts := {"casts": 0, "undesigned": 0, "released": 0, "release_by_time": 0, "cancelled": 0, "victims": 0,
	"holds": 0, "hold_ends": 0, "pulses": 0, "visual_looks": 0, "looks_over_cap": 0, "particles_refused": 0,
	"distortion_fallback": 0, "screen_refused": 0, "claimed": 0, "beams_claimed": 0, "no_name": 0, "fake": 0,
	"row_looks": 0, "row_beams": 0, "row_other_cause": 0}
var designed := {}       # look id -> casts drawn
var last_look := ""      # the look id of the latest designed cast or visual (the board's report)
## The arm hold (s) of the last designed cast (the board probe prints it).
var last_hold_s := 0.0
var _casts := {}         # action -> record
var _visuals: Array = [] # records of visual looks with no cast
var _hooks := {}
var _spell_names := {}
var _spell_sides := {}
var _spell_areas := {}
var _spell_phases := {}
var _vfx_names := {}
var _last_pos := {}
var _held := false
var _version := -1
## (ADR-0062 V4) Row looks: visuals and beams with no live cast behind them that a family draws with
## its power's look. Each is a cast record in `_casts` keyed "row:N", so holds, removal, pulses and
## grace work as for a cast. `_row_claimed` holds the keys of the events of the current `ingest` that
## made one, for `claims_visual` / `claims_beam` to answer.
var _row_serial := 0
var _row_claimed := {}
var _power_rows := {}
var _vfx_labels := {}


func _init() -> void:
	lights = LIGHTS.new()
	lights.name = "Lights"
	add_child(lights)


func setup(core_world: Object, owner_module: Object) -> void:
	world = core_world
	module = owner_module


func _exit_tree() -> void:
	reset()


func reset() -> void:
	for rec in _casts.values():
		_drop_look(rec)
	for rec in _visuals:
		_drop_look(rec)
	_casts.clear()
	_visuals.clear()
	_row_claimed.clear()
	_hooks.clear()
	if lights != null:
		lights.clear()


## Ends everything drawn, then draws again the lasting looks of the powers the world's creatures still
## hold (after an area change or a restore: a cast's events are gone, its effects are not). One record per
## power and caster, released long ago, holding each creature's effects for their time left; a look
## whose family cannot resume (`on_resume`) is not drawn.
func resync() -> void:
	reset()
	if not MODERN_FX.redesign() or world == null or not world.has_method("power_holds"):
		return
	var groups := {}    # "spell:creator" -> {spell, creator, holds: {effect: {entity, left}}}
	for v in world.power_holds():
		if not v is Dictionary:
			continue
		var e := int(v.get("index", -1))
		if e < 0 or not alive(e):
			continue
		var spell := int(v.get("spell", -1))
		var creator := int(v.get("creator", -1))
		if creator >= 0 and not alive(creator):
			creator = -1
		var key := "%d:%d" % [spell, creator]
		var g: Dictionary = groups.get(key, {"spell": spell, "creator": creator, "holds": {}})
		var left := -1.0 if bool(v.get("permanent", false)) else maxf(float(int(v.get("ticks_left", 0))) / TICK_HZ, 0.0)
		g.holds[int(v.get("effect", -1))] = {"entity": e, "left": left}
		groups[key] = g
	for key in groups:
		_resume(key, groups[key])


func _resume(key: String, g: Dictionary) -> void:
	var spell := int(g.spell)
	var name := spell_name(spell)
	if name.is_empty():
		return
	var info := REGISTRY.power_look_of(name)
	if info.is_empty():
		return
	if live_looks() >= MAX_LOOKS:
		_refuse("looks_over_cap", "looks")
		return
	var look_id := str(info.look)
	var look: Variant = info.family.make_cast_look(look_id, self)
	if look == null:
		return
	var holds: Dictionary = g.holds
	var first := int((holds.values()[0] as Dictionary).entity)
	var caster := int(g.creator) if int(g.creator) >= 0 else first
	look.look_id = look_id
	look.kit = self
	look.cast = {"spell": spell, "name": name, "caster": caster, "target": first, "location": null,
		"gather_s": 0.0, "player": is_player(caster), "side": spell_side(spell), "area": spell_area(spell),
		"hold_s": 0.0, "resumed": true}
	add_child(look)
	look.set_held(_held)
	var drawn := {}
	for h in holds.values():
		var e := int(h.entity)
		if drawn.has(e):
			continue
		# The longest time left of this creature's effects of the power.
		var left := float(h.left)
		for o in holds.values():
			if int(o.entity) == e and (float(o.left) < 0.0 or (left >= 0.0 and float(o.left) > left)):
				left = float(o.left)
		if not bool(look.on_resume(e, left)):
			_drop_look({"look": look})
			counts["resume_unsupported"] = int(counts.get("resume_unsupported", 0)) + 1
			return
		drawn[e] = true
	var rkey := "resume:%s" % key
	_casts[rkey] = {"key": rkey, "spell": spell, "family": info.family, "look_id": look_id, "look": look,
		"caster": caster, "target": first, "location": null, "released": true, "gather_left": 0.0,
		"victims": drawn.duplicate(), "holds": holds.duplicate(true), "grace": -1.0,
		"radius": maxf(float(info.family.claim_radius(look_id)), look.area_radius(0.0)),
		"since_release": CLAIM_WINDOW_S, "effects": {}, "resumed": true}
	counts["resumed"] = int(counts.get("resumed", 0)) + 1
	designed[look_id] = int(designed.get(look_id, 0)) + 1


## Whether a live designed look holds kept effect `kept` (a resumed power's own visual): the kept-visual
## layer (visual_fx.gd `resync`) then leaves the content model out, as it did when the power was cast.
func claims_kept(kept: int) -> bool:
	if not MODERN_FX.redesign():
		return false
	for rec in _casts.values():
		if float(rec.grace) < 0.0 and (rec.holds as Dictionary).has(kept):
			return true
	return false


func live_looks() -> int:
	var n := 0
	for rec in _casts.values():
		if _look_ok(rec):
			n += 1
	for rec in _visuals:
		if _look_ok(rec):
			n += 1
	return n


func stats() -> Dictionary:
	var out := counts.duplicate()
	out["live"] = live_looks()
	out["claiming"] = _casts.size() + _visuals.size()
	out["designed"] = designed.duplicate()
	out["lights"] = lights.stats()
	out["registry"] = REGISTRY.stats()
	return out


func _process(delta: float) -> void:
	var held: bool = world != null and world.has_method("audio_clock_held") and bool(world.audio_clock_held())
	step(0.0 if held else delta, held)


# ---------------------------------------------------------------- events

func ingest(events: Array) -> void:
	if not MODERN_FX.redesign():
		return
	_row_claimed.clear()
	for event in events:
		if not event is Dictionary or event.is_empty():
			continue
		var kind: String = event.keys()[0]
		var p: Variant = event[kind]
		if kind == "ModuleChanged":
			reset()
			continue
		if not p is Dictionary:
			continue
		match kind:
			"CastStarted":
				_cast_started(p)
			"CastCompleted":
				var rec: Variant = _casts.get(_action_key(p))
				if rec is Dictionary:
					_release(rec)
			"CastFailed":
				var rec2: Variant = _casts.get(_action_key(p))
				if rec2 is Dictionary and not bool(rec2.released) and _look_ok(rec2):
					rec2.look.on_cancel()
					counts["cancelled"] += 1
			"SavingThrowRolled":
				_save_rolled(p)
			"EffectApplied":
				_effect_applied(p)
			"EffectRemoved":
				_effect_removed(int(p.get("effect", -1)))
				if str(p.get("kind", "")) == "Poison":
					_poison_removed(_entity(p.get("target")))
			"AttackResolved":
				if not bool(p.get("hit", true)):
					_held_call(_entity(p.get("target")), "on_miss", [])
			"Damaged":
				_damaged(p)
			"Presentation":
				var change: Variant = p.get("change")
				if change is Dictionary and not change.is_empty():
					var name: String = change.keys()[0]
					if change[name] is Dictionary and (name == "VisualEffectOnObject" or name == "VisualEffectAtLocation"):
						_visual(name, change[name])
					elif change[name] is Dictionary and name == "Beam":
						_beam(change[name])


func _action_key(p: Dictionary) -> String:
	return str(int(p.get("action", -1)))


func _entity(id: Variant) -> int:
	if not id is Dictionary or world == null:
		return -1
	var i := int(world.entity_index_for_id(int(id.get("index", -1)), int(id.get("generation", -1))))
	return i if i >= 0 and world.entity_alive(i) else -1


func _cast_started(p: Dictionary) -> void:
	var key := _action_key(p)
	if _casts.has(key):
		return
	counts["casts"] += 1
	# A fake cast (ActionCastFakeSpellAt*) is the cast animation alone: the original draws no power for
	# it, and the content uses it as a gesture (K1CP heals Grrrwahrr with a fake Force Lightning). The
	# script's own visuals are the show, so no look claims them.
	if bool(p.get("fake", false)):
		counts["fake"] += 1
		return
	var spell := int(p.get("spell", -1))
	var name := spell_name(spell)
	if name.is_empty():
		counts["no_name"] += 1
		return
	var info := REGISTRY.power_look_of(name)
	if info.is_empty():
		counts["undesigned"] += 1
		return
	var caster := _entity(p.get("caster"))
	if caster < 0:
		return
	if live_looks() >= MAX_LOOKS:
		_refuse("looks_over_cap", "looks")
		return
	var look_id := str(info.look)
	var look: Variant = info.family.make_cast_look(look_id, self)
	if look == null:
		counts["undesigned"] += 1
		return
	var tick := int(p.get("tick", 0))
	var gather_s := clampf(float(int(p.get("impact_tick", tick)) - tick) / TICK_HZ, GATHER_MIN, GATHER_MAX)
	var hold_s := arm_hold_s(spell, tick, int(p.get("impact_tick", tick)), int(p.get("end_tick", -1)))
	var location: Variant = null
	var loc: Variant = p.get("location")
	if loc is Dictionary and world.has_method("core_point_m"):
		location = world.core_point_m(int(loc.get("x_mm", 0)), int(loc.get("y_mm", 0)), int(loc.get("z_mm", 0)))
	var target := _entity(p.get("target"))
	look.look_id = look_id
	look.kit = self
	look.cast = {"spell": spell, "name": name, "caster": caster, "target": target, "location": location,
		"gather_s": gather_s, "player": is_player(caster), "side": spell_side(spell), "area": spell_area(spell),
		"hold_s": hold_s}
	add_child(look)
	look.set_held(_held)
	var rec := {"key": key, "spell": spell, "family": info.family, "look_id": look_id, "look": look, "caster": caster,
		"target": target, "location": location, "released": false, "gather_left": gather_s + RELEASE_LATE,
		"victims": {}, "holds": {}, "grace": -1.0, "radius": maxf(float(info.family.claim_radius(look_id)), look.area_radius(0.0)),
		"since_release": 0.0, "effects": {}}
	_casts[key] = rec
	designed[look_id] = int(designed.get(look_id, 0)) + 1
	last_look = look_id
	last_hold_s = hold_s
	look.on_gather(gather_s)


func _release(rec: Dictionary) -> void:
	if bool(rec.released):
		return
	rec["released"] = true
	counts["released"] += 1
	if _look_ok(rec):
		rec.look.on_release()
		if int(rec.target) >= 0:
			_victim(rec, int(rec.target))


func _victim(rec: Dictionary, e: int) -> void:
	if e < 0 or (rec.victims as Dictionary).has(e):
		return
	rec.victims[e] = true
	counts["victims"] += 1
	if _look_ok(rec):
		rec.look.on_victim(e)


# The live cast of `spell` whose effects these are (the newest when several), or {}.
func _cast_of_spell(spell: int, creator: int) -> Dictionary:
	var found := {}
	for rec in _casts.values():
		if int(rec.spell) == spell and float(rec.grace) < 0.0 and (creator < 0 or creator == int(rec.caster)):
			found = rec
	return found


## (brief 9.0) A save a creature rolled goes to the newest cast still in its claim window that aimed at
## it or reaches an area: `look.on_save(entity, result)` with "Failed", "Succeeded" or "Immune". The
## event names no power, so this is a best match; a look that never hears of a save treats the cast
## as taken.
func _save_rolled(p: Dictionary) -> void:
	var e := _entity(p.get("creature"))
	if e < 0:
		return
	var result := str(p.get("result", "Failed"))
	# A lasting look on the saver hears its saves too (a barrier ripples on a save made).
	_held_call(e, "on_held_save", [result])
	var best: Variant = null
	for rec in _casts.values():
		if not _look_ok(rec) or not _in_window(rec) or int(rec.caster) == e:
			continue
		var aimed := int(rec.target) == e
		var area: Dictionary = rec.look.cast.get("area", {})
		if not aimed and area.is_empty():
			continue
		if best == null or (aimed and int(best.target) != e):
			best = rec
	if best == null:
		return
	counts["saves"] = int(counts.get("saves", 0)) + 1
	best.look.saves[e] = result
	best.look.on_save(e, result)


## Calls `method(entity, ...args)` on every live look that holds `entity` with a lasting effect and
## has that method (brief 9: barrier ripples on a miss or a save made).
func _held_call(e: int, method: String, args: Array) -> void:
	if e < 0:
		return
	for rec in _casts.values():
		if not _look_ok(rec) or not rec.look.has_method(method):
			continue
		for h in (rec.holds as Dictionary).values():
			if int(h.entity) == e:
				counts[method] = int(counts.get(method, 0)) + 1
				rec.look.callv(method, [e] + args)
				break


## The core took poison off `e`: a cast in its claim window that reached `e` and draws a cure
## (`on_cure_poison`, Heal; brief 9.10) shows it.
func _poison_removed(e: int) -> void:
	if e < 0:
		return
	for rec in _casts.values():
		if _look_ok(rec) and _in_window(rec) and (rec.victims as Dictionary).has(e) and rec.look.has_method("on_cure_poison"):
			counts["cures"] = int(counts.get("cures", 0)) + 1
			rec.look.on_cure_poison(e)


func _effect_applied(p: Dictionary) -> void:
	var spell := int(p.get("spell", -1))
	if spell < 0:
		return
	var rec := _cast_of_spell(spell, _entity(p.get("creator")))
	if rec.is_empty():
		return
	var e := _entity(p.get("target"))
	if e < 0:
		return
	if _look_ok(rec):
		var values: Variant = p.get("values", [])
		rec.look.on_effect(e, str(p.get("kind", "")), values if values is Array else [])
	_victim(rec, e)
	var duration := str(p.get("duration", "Instant"))
	if duration == "Instant":
		return
	var seconds := -1.0
	var expires: Variant = p.get("expires")
	if duration == "Temporary" and expires != null:
		seconds = maxf(float(int(expires) - int(p.get("tick", 0))) / TICK_HZ, 0.0)
	var first := true
	for h in (rec.holds as Dictionary).values():
		if int(h.entity) == e:
			first = false
	rec.holds[int(p.get("effect", -1))] = {"entity": e, "left": seconds}
	counts["holds"] += 1
	if first and _look_ok(rec):
		rec.look.on_hold(e, seconds)


func _effect_removed(effect: int) -> void:
	for rec in _casts.values():
		if (rec.holds as Dictionary).has(effect):
			_end_hold(rec, effect)


func _end_hold(rec: Dictionary, effect: int) -> void:
	var h: Dictionary = rec.holds[effect]
	rec.holds.erase(effect)
	var e := int(h.entity)
	for other in (rec.holds as Dictionary).values():
		if int(other.entity) == e:
			return
	counts["hold_ends"] += 1
	if _look_ok(rec):
		rec.look.on_hold_end(e)


func _damaged(p: Dictionary) -> void:
	var e := _entity(p.get("target"))
	if e < 0:
		return
	var src := _entity(p.get("source"))
	for rec in _casts.values():
		if float(rec.grace) >= 0.0:
			continue
		var holding := false
		for h in (rec.holds as Dictionary).values():
			if int(h.entity) == e:
				holding = true
		if holding:
			counts["pulses"] += 1
			if _look_ok(rec):
				rec.look.on_pulse(e)
		elif src >= 0 and src == int(rec.caster) and bool(rec.released) and e != src:
			_victim(rec, e)


func _visual(kind: String, p: Dictionary) -> void:
	var effect := int(p.get("effect", -1))
	var e := -1
	var at := Vector3.ZERO
	if kind == "VisualEffectOnObject":
		e = _entity(p.get("entity"))
		if e < 0:
			return
		at = feet(e)
	else:
		var pos: Variant = p.get("position", {})
		if not pos is Dictionary or world == null or not world.has_method("core_point_m"):
			return
		at = world.core_point_m(int(pos.get("x_mm", 0)), int(pos.get("y_mm", 0)), int(pos.get("z_mm", 0)))
	# (ADR-0062) A visual the cast's own impact script plays on a creature: a victim of the cast, and
	# the cast's look covers it.
	var owner: Variant = _cast_of_cause(int(p.get("spell", -1)), _entity(p.get("creator")))
	if owner is Dictionary:
		if e >= 0 and float(owner.grace) < 0.0 and e != int(owner.caster):
			_victim(owner, e)
		return
	# A script visual a family draws by itself (no cast).
	var info := REGISTRY.visual_look_of(vfx_name(effect))
	if info.is_empty():
		# (ADR-0062 V4) Else a power look the family draws for this row, target only.
		if _row_look(kind, p, effect, e, at, -1):
			_row_claimed["%d:%d" % [effect, e]] = true
		return
	if live_looks() >= MAX_LOOKS:
		_refuse("looks_over_cap", "looks")
		return
	var look_id := str(info.look)
	var look: Variant = info.family.make_visual_look(look_id, self)
	if look == null:
		return
	look.look_id = look_id
	look.kit = self
	look.cast = {"spell": -1, "name": vfx_name(effect), "caster": e, "target": -1, "location": at, "gather_s": 0.0,
		"player": is_player(e)}
	add_child(look)
	look.set_held(_held)
	_visuals.append({"look": look, "effect": effect, "entity": e, "at": at, "grace": -1.0})
	counts["visual_looks"] += 1
	designed[look_id] = int(designed.get(look_id, 0)) + 1
	last_look = look_id
	last_hold_s = 0.0
	look.on_visual(e, at)


# ---------------------------------------------------------------- row looks (ADR-0062 V4)

## A script beam: one of a live cast's (its look covers it, `claims_beam`), or a row look from its source
## to its target when a family draws that beam row.
func _beam(p: Dictionary) -> void:
	var src := _entity(p.get("source"))
	var dst := _entity(p.get("target"))
	if src < 0 or dst < 0:
		return
	if _cast_of_cause(int(p.get("spell", -1)), _entity(p.get("creator"))) != null:
		return
	var effect := int(p.get("effect", -1))
	if _row_look("Beam", p, effect, dst, feet(dst), src):
		_row_claimed["beam:%d:%d:%d" % [effect, src, dst]] = true


## Makes the row look of visual `effect` (on creature `e`, or at `at` when `e` is -1; a beam from `src`),
## when a family draws that row and the visual's cause passes the row's `causes`. True when it made one.
func _row_look(kind: String, p: Dictionary, effect: int, e: int, at: Vector3, src: int) -> bool:
	var info := row_info(effect)
	if info.is_empty():
		return false
	var cause := int(p.get("spell", -1))
	var causes: Array = info.get("causes", [])
	if not causes.is_empty() and not causes.has(spell_name(cause) if cause >= 0 else ""):
		counts["row_other_cause"] += 1
		return false
	if live_looks() >= MAX_LOOKS:
		_refuse("looks_over_cap", "looks")
		return false
	var look_id := str(info.look)
	var look: Variant = info.family.make_cast_look(look_id, self)
	if look == null:
		return false
	var beam := kind == "Beam"
	var spell := cause if cause >= 0 else power_row(str(info.power))
	var caster := src if beam else e
	var ticks := int(p.get("ticks", 0))
	var seconds := float(ticks) / TICK_HZ if ticks > 0 else -1.0
	look.look_id = look_id
	look.kit = self
	look.cast = {"spell": spell, "name": str(info.power), "caster": caster, "target": e,
		"location": null if e >= 0 else at, "gather_s": GATHER_MIN, "player": is_player(caster),
		"side": spell_side(spell), "area": {}, "hold_s": seconds if beam and seconds > 0.0 else HOLD_FALLBACK_S,
		"target_only": not beam, "from_beam": beam}
	add_child(look)
	look.set_held(_held)
	_row_serial += 1
	var key := "row:%d" % _row_serial
	var rec := {"key": key, "spell": -1, "family": info.family, "look_id": look_id, "look": look, "caster": caster,
		"target": e, "location": null if e >= 0 else at, "released": false, "gather_left": GATHER_MIN + RELEASE_LATE,
		"victims": {}, "holds": {}, "grace": -1.0, "radius": 0.0, "since_release": 0.0, "effects": {}, "row": true}
	_casts[key] = rec
	counts["row_beams" if beam else "row_looks"] += 1
	designed[look_id] = int(designed.get(look_id, 0)) + 1
	last_look = look_id
	if beam:
		look.on_gather(GATHER_MIN)
	_release(rec)
	# A lasting visual or beam holds its creature: until its kept effect's EffectRemoved, or its time.
	if e >= 0 and (p.get("kept") != null or seconds > 0.0):
		var hold_key: int = int(p.get("kept")) if p.get("kept") != null else -_row_serial - 1000000
		rec.holds[hold_key] = {"entity": e, "left": seconds}
		counts["holds"] += 1
		look.on_hold(e, seconds)
	return true


## The row look of visual `effect` ({} for none), by its `nwscript.nss` constant name or else its
## `visualeffects.2da` label: the two can differ for one row (the droid rows of K1CP).
func row_info(effect: int) -> Dictionary:
	var info := REGISTRY.row_look_of(vfx_name(effect))
	if info.is_empty():
		info = REGISTRY.row_look_of(vfx_label(effect))
	return info


## The `visualeffects.2da` label of a visual effect number ("" when the world cannot say).
func vfx_label(effect: int) -> String:
	if _vfx_labels.has(effect):
		return _vfx_labels[effect]
	var src: Object = names if names != null else world
	if src == null or not src.has_method("visual_effect_label"):
		return ""
	var n := str(src.visual_effect_label(effect))
	_vfx_labels[effect] = n
	return n


## The `spells.2da` row of a FORCE_POWER_* name (-1 when the world cannot say).
func power_row(name: String) -> int:
	if name.is_empty():
		return -1
	if _power_rows.has(name):
		return _power_rows[name]
	var src: Object = names if names != null else world
	var row := -1
	if src != null and src.has_method("spell_of_constant"):
		row = int(src.spell_of_constant(name))
	_power_rows[name] = row
	return row


# ---------------------------------------------------------------- claims (visual_fx.gd asks)

## Whether a designed look covers this script visual (visual_fx skips it and counts it).
## (ADR-0062) A cast claims the visuals its own impact script plays: the event's `spell` is the cast's
## power and its `creator` the caster (-1 for both: the visual has no power behind it, so no cast claims
## it). Where the visual stands and when it comes do not matter. A row a family draws by itself is
## always claimed.
func claims_visual(effect: int, entity: int, _at: Vector3, spell := -1, creator := -1) -> bool:
	if not MODERN_FX.redesign():
		return false
	var ok := not REGISTRY.visual_look_of(vfx_name(effect)).is_empty() or _cast_of_cause(spell, creator) != null \
		or _row_claimed.has("%d:%d" % [effect, entity])
	if ok:
		counts["claimed"] += 1
	return ok


## (ADR-0062) The newest live cast of power `spell` by `creator` (any caster when `creator` is -1), or null.
func _cast_of_cause(spell: int, creator: int) -> Variant:
	if spell < 0:
		return null
	var found: Variant = null
	for rec in _casts.values():
		if int(rec.spell) == spell and (creator < 0 or creator == int(rec.caster)):
			found = rec
	return found


# Within CLAIM_WINDOW_S of its release (or not released yet).
func _in_window(rec: Dictionary) -> bool:
	return not bool(rec.released) or float(rec.since_release) <= CLAIM_WINDOW_S


## Whether a designed look replaces this script beam (a family's `replaces_beams`): (ADR-0062) the beam
## comes from the impact script of a live cast whose look draws its own beams.
func claims_beam(effect: int, src: int, dst: int, spell := -1, creator := -1) -> bool:
	if not MODERN_FX.redesign():
		return false
	if _row_claimed.has("beam:%d:%d:%d" % [effect, src, dst]):
		counts["beams_claimed"] += 1
		return true
	var rec: Variant = _cast_of_cause(spell, creator)
	if rec is Dictionary and bool(rec.family.replaces_beams(str(rec.look_id))):
		counts["beams_claimed"] += 1
		return true
	return false


## The status looks (status_looks.gd ids) a designed look stands in for on `entity` now (1.5).
func replaced_looks(entity: int) -> PackedStringArray:
	var out := PackedStringArray()
	if not MODERN_FX.redesign():
		return out
	for rec in _casts.values():
		for h in (rec.holds as Dictionary).values():
			if int(h.entity) == entity:
				for l in rec.family.replaces_status_looks(str(rec.look_id)):
					if not out.has(l):
						out.append(l)
	return out


## The status looks designed looks add, by creature: {entity: PackedStringArray} for every creature a live
## cast holds whose family `adds_status_looks` (status_looks.gd draws them as its own).
func added_looks() -> Dictionary:
	var out := {}
	if not MODERN_FX.redesign():
		return out
	for rec in _casts.values():
		var looks: PackedStringArray = rec.family.adds_status_looks(str(rec.look_id))
		if looks.is_empty():
			continue
		for h in (rec.holds as Dictionary).values():
			var e := int(h.entity)
			var have: PackedStringArray = out.get(e, PackedStringArray())
			for l in looks:
				if not have.has(l):
					have.append(l)
			out[e] = have
	return out


# ---------------------------------------------------------------- frame

func step(delta: float, held := false) -> void:
	if not MODERN_FX.redesign():
		if not _casts.is_empty() or not _visuals.is_empty():
			reset()
		return
	if held:
		delta = 0.0
	if held != _held:
		_held = held
		lights.set_held(held)
		for rec in _casts.values():
			if _look_ok(rec):
				rec.look.set_held(held)
		for rec in _visuals:
			if _look_ok(rec):
				rec.look.set_held(held)
	for key in _casts.keys():
		var rec: Dictionary = _casts[key]
		if bool(rec.released):
			rec["since_release"] = float(rec.since_release) + delta
		if not bool(rec.released):
			rec["gather_left"] = float(rec.gather_left) - delta
			if float(rec.gather_left) <= 0.0:
				counts["release_by_time"] += 1
				_release(rec)
		for effect in (rec.holds as Dictionary).keys():
			var h: Dictionary = rec.holds[effect]
			if float(h.left) >= 0.0:
				h["left"] = float(h.left) - delta
				if float(h.left) <= 0.0:
					_end_hold(rec, effect)
		if not _tick_record(rec, delta):
			_casts.erase(key)
	for n in range(_visuals.size() - 1, -1, -1):
		if not _tick_record(_visuals[n], delta):
			_visuals.remove_at(n)
	lights.tick(delta)


# Ticks a record's look; false when its claim window is over.
func _tick_record(rec: Dictionary, delta: float) -> bool:
	if float(rec.grace) >= 0.0:
		rec["grace"] = float(rec.grace) - delta
		return float(rec.grace) > 0.0
	if not _look_ok(rec) or not rec.look.advance(delta):
		_drop_look(rec)
		rec["grace"] = GRACE_S
	return true


func _look_ok(rec: Dictionary) -> bool:
	var l: Variant = rec.get("look")
	return is_instance_valid(l) and l is Node3D


func _drop_look(rec: Dictionary) -> void:
	var l: Variant = rec.get("look")
	if is_instance_valid(l) and l is Node:
		var n := l as Node
		if n.has_method("kill"):
			n.kill()
		if n.get_parent() != null:
			n.get_parent().remove_child(n)
		n.queue_free()
	rec["look"] = null


# ---------------------------------------------------------------- names

## The FORCE_POWER_* name of a spells.2da row ("" when the world cannot say).
func spell_name(spell: int) -> String:
	if _spell_names.has(spell):
		return _spell_names[spell]
	var src: Object = names if names != null else world
	if src == null or not src.has_method("spell_constant_name"):
		return ""
	var n := str(src.spell_constant_name(spell))
	_spell_names[spell] = n
	return n


## The side of a spells.2da row from its goodevil cell ("light", "dark", "universal"; brief 1.2a).
func spell_side(spell: int) -> String:
	if _spell_sides.has(spell):
		return _spell_sides[spell]
	var src: Object = names if names != null else world
	if src == null or not src.has_method("spell_side"):
		return "universal"
	var s := str(src.spell_side(spell))
	_spell_sides[spell] = s
	return s


## Seconds from a cast's impact tick until the caster's arm comes down (brief 11 rule 1): the hold
## ends `conjure + cast` ticks after the start (powers/sequence.rs `release_tick`), never after the
## cast's last tick; a thrown saber is caught there. Without the row's phases, the cast's end.
func arm_hold_s(spell: int, start: int, impact: int, end_tick: int) -> float:
	var ph := spell_phases(spell)
	var down := end_tick
	if not ph.is_empty():
		down = start + int(ph.get("conjure", 0)) + int(ph.get("cast", 0))
		if end_tick >= 0:
			down = mini(down, end_tick)
	if down < 0:
		return HOLD_FALLBACK_S
	return clampf(float(down - impact) / TICK_HZ, 0.0, HOLD_MAX_S)


## A power's phase lengths in ticks ({conjure, cast, catch}; {} when the world cannot say).
func spell_phases(spell: int) -> Dictionary:
	if _spell_phases.has(spell):
		return _spell_phases[spell]
	var src: Object = names if names != null else world
	if src == null or not src.has_method("power_phase_ticks"):
		return {}
	var a: Variant = src.power_phase_ticks(spell)
	var out: Dictionary = a if a is Dictionary else {}
	_spell_phases[spell] = out
	return out


## The sphere a power reaches when the leader uses it ({radius (m), on_caster} or {} for a single-target
## power; brief 9.0). Asked once per power: the world runs a script copy to answer.
func spell_area(spell: int) -> Dictionary:
	if _spell_areas.has(spell):
		return _spell_areas[spell]
	var src: Object = names if names != null else world
	if src == null or not src.has_method("power_area"):
		return {}
	var a: Variant = src.power_area(spell)
	var out: Dictionary = a if a is Dictionary else {}
	_spell_areas[spell] = out
	return out


## The VFX_* name of a visual effect number ("" when the world cannot say).
func vfx_name(effect: int) -> String:
	if _vfx_names.has(effect):
		return _vfx_names[effect]
	var src: Object = names if names != null else world
	if src == null or not src.has_method("visual_effect_name"):
		return ""
	var n := str(src.visual_effect_name(effect))
	if n.is_empty() and names == null:
		return n    # the board's stand-in world names nothing; ask again once a names source is set
	_vfx_names[effect] = n
	return n


## A new names source (the board's cast world becoming ready): forget cached misses.
func set_names(source: Object) -> void:
	names = source
	_spell_names.clear()
	_vfx_names.clear()
	_vfx_labels.clear()
	_power_rows.clear()


# ---------------------------------------------------------------- the kit

## The entity in core slot `slot` (an entity as an effect's `values` name it), -1 for none.
func slot_entity(slot: int) -> int:
	if slot < 0 or world == null or not world.has_method("entity_index_for_slot"):
		return -1
	return int(world.entity_index_for_slot(slot))


func alive(entity: int) -> bool:
	return entity >= 0 and world != null and bool(world.entity_alive(entity))


func feet(entity: int) -> Vector3:
	if alive(entity):
		var p: Vector3 = world.interpolated_position(entity)
		_last_pos[entity] = p
		return p
	return _last_pos.get(entity, Vector3.ZERO)


func point(entity: int, place: String) -> Vector3:
	if not alive(entity):
		return feet(entity) + Vector3(0.0, 1.0, 0.0)
	match place:
		"feet", "root":
			return feet(entity)
		"rhand":
			return BEAM.point(world, module, entity, BEAM.BODY_RIGHT_HAND, _hooks)
		"lhand":
			return BEAM.point(world, module, entity, BEAM.BODY_LEFT_HAND, _hooks)
		"head":
			return BEAM.point(world, module, entity, BEAM.BODY_HEAD, _hooks)
		"throat":
			# The neck bone where the model has one. The head hook of the creature models sits at the base of the
			# neck, so 0.25 m under it was the chest (Choke round the chest).
			var root := body(entity)
			if root != null:
				for bone in THROAT_BONES:
					var n := BEAM.hook(root, bone, _hooks)
					if n != null:
						return n.global_position
			return BEAM.point(world, module, entity, BEAM.BODY_HEAD, _hooks) + Vector3(0.0, THROAT_LIFT, 0.0)
	return BEAM.point(world, module, entity, BEAM.BODY_CHEST, _hooks)


## The creature's model node (its meshes), or null when the module has none in the tree.
func body(entity: int) -> Node3D:
	if module == null or not is_instance_valid(module) or not module.has_method("get_entity_node") or not alive(entity):
		return null
	var n: Variant = module.get_entity_node(entity)
	if is_instance_valid(n) and n is Node3D and (n as Node3D).is_inside_tree():
		return n
	return null


## Whether something already surrounds `entity` (brief 10 rule 2: nothing doubles up round a target).
## `except_look` is the asking look, which never counts itself.
func envelops(entity: int, except_look: Node = null) -> bool:
	if entity < 0:
		return false
	for rec in _casts.values():
		if _look_ok(rec) and rec.look != except_look and rec.look.has_method("envelops") and bool(rec.look.envelops(entity)):
			return true
	for rec in _visuals:
		if _look_ok(rec) and rec.look != except_look and rec.look.has_method("envelops") and bool(rec.look.envelops(entity)):
			return true
	var st := _status_node()
	if st != null and bool(st.envelops(entity)):
		return true
	if is_inside_tree():
		var shields := get_tree().get_nodes_in_group(ENVELOP_GROUP)
		if not shields.is_empty():
			var at := point(entity, "chest")
			for n in shields:
				if is_instance_valid(n) and n.has_method("envelops_point") and bool(n.envelops_point(at)):
					return true
	return false


func _status_node() -> Node:
	if status_looks != null and is_instance_valid(status_looks):
		return status_looks
	var found: Variant = null
	if module != null and is_instance_valid(module):
		found = module.get("_status_looks")
	if not (is_instance_valid(found) and found is Node) and get_parent() != null:
		for c in get_parent().get_children():
			if c.has_method("look_node") and c.has_method("envelops"):
				found = c
				break
	if is_instance_valid(found) and found is Node and (found as Node).has_method("envelops"):
		status_looks = found
		return status_looks
	return null


## The flat unit direction from `a` to `b` (+x when they stand on one spot).
func facing(a: int, b: int) -> Vector3:
	var d := feet(b) - feet(a)
	d.y = 0.0
	return d.normalized() if d.length() > 0.001 else Vector3.RIGHT


func is_player(entity: int) -> bool:
	if entity < 0:
		return false
	if player >= 0:
		return entity == player
	return world != null and world.has_method("leader_index") and int(world.leader_index()) == entity


func camera() -> Camera3D:
	return get_viewport().get_camera_3d() if is_inside_tree() else null


func tier() -> int:
	return MODERN_FX.tier


func count(key: String, n := 1) -> void:
	counts[key] = int(counts.get(key, 0)) + n


## The particle count this tier allows for `look`, from the brief's counts per tier ({2: 15,
## 3: 30, 4: 30}; a tier missing takes the nearest lower one, tier 1 none unless given).
func particles(look: Node, by_tier: Dictionary) -> int:
	var t := MODERN_FX.tier
	var want := 0
	for k in range(t, 0, -1):
		if by_tier.has(k):
			want = int(by_tier[k])
			break
	if t <= MODERN_FX.LOW and not by_tier.has(1):
		want = 0
	var used := int(look.get_meta("fx_particles", 0)) if look != null else 0
	var give := clampi(want, 0, maxi(MAX_PARTICLES - used, 0))
	if give < want:
		_refuse("particles_refused", "particles", want - give)
	if look != null:
		look.set_meta("fx_particles", used + give)
	return give


func grant_distortion(look: Node) -> bool:
	if look == null or MODERN_FX.tier < MODERN_FX.FULL:
		return false
	var used := int(look.get_meta("fx_screen_reads", 0))
	if used >= MAX_SCREEN_READS:
		_refuse("distortion_fallback", "distortion meshes")
		return false
	look.set_meta("fx_screen_reads", used + 1)
	return true


func return_distortion(look: Node) -> void:
	if look != null and is_instance_valid(look):
		look.set_meta("fx_screen_reads", maxi(int(look.get_meta("fx_screen_reads", 0)) - 1, 0))


func grant_screen_effect(look: Node, at: Vector3) -> bool:
	if look == null or MODERN_FX.tier < MODERN_FX.ULTRA or bool(look.get_meta("fx_screen_effect", false)):
		counts["screen_refused"] += 1
		return false
	var mine := bool((look.get("cast") as Dictionary).get("player", false))
	var cam := camera()
	if not mine and (cam == null or cam.global_position.distance_to(at) > NEAR_CAMERA_M):
		counts["screen_refused"] += 1
		return false
	look.set_meta("fx_screen_effect", true)
	return true


var _warned := {}


func _refuse(key: String, what: String, n := 1) -> void:
	counts[key] = int(counts.get(key, 0)) + n
	if not _warned.has(key):
		_warned[key] = true
		push_warning("power_fx: a cap on %s refused something; counted in stats().%s" % [what, key])
