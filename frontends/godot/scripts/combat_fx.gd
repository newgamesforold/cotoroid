# SPDX-License-Identifier: GPL-3.0-or-later
#
# Combat feedback: hit, critical,
# miss and deflection effects, floating damage numbers and a cosmetic blaster
# bolt, all driven by the core's step events. Presentation only: nothing here
# decides an outcome, and the core's timing is unchanged. Hits, misses and
# numbers are procedural (unshaded, additive quads) and generic; a bolt is always one
# streak quad (content emitters or the default), blended under an additive glow so
# it reads on a bright wall (additive alone washed out).
#
# Events used (crates/cotoroid-protocol): AttackResolved (hit, critical, weapon,
# hit_tick), CombatRoundVisual (attacker wield, attack clip, reaction kind),
# CutsceneAttack (result, hit_tick) and Damaged (applied). They arrive when the
# core steps; hit_tick is usually still in the future. Everything is therefore
# scheduled against a presentation clock `_now`, in fractional core ticks:
#
#   _now = tick - 1 + alpha          (the renderer shows the snapshot one tick
#                                     behind the latest, interpolated by alpha)
#
# alpha is Godot's physics interpolation fraction (the tick rate is the
# physics rate, 60 Hz; the stepper's own sub-tick remainder is not exposed to
# GDScript, so the clock can be up to one tick, 16 ms, off). `_now` never goes
# back, and it does not move while the core's clock is held (party screen,
# inventory), so a pending effect waits and a live one freezes in place.
#
# Ranged versus melee. With the content resolver (`world.combat_fx(base_item,
# target_id)`) `ranged` comes from baseitems.2da. Without it the
# fallback is the attacker's combat wield code in CombatRoundVisual (the core's
# 5, 6, 7 and 9 are the blaster and heavy-weapon wields; 1..4 melee, 0 and 8
# natural/unarmed) or an attack clip name that starts with `b` (the core's
# ranged families `b<wield>a<n>`). The bolt is red unless the resolver gives
# `projectile_color`. One bolt mechanism: an `AttackResolved` or a `CutsceneAttack`
# whose attacker holds a ranged weapon schedules a bolt (a scripted attack's event
# carries no weapon, so the resolver is asked for the attacker's own, base item -1).
#
# Content wiring. `world.combat_fx_ex(base_item, attacker, target)`
# is preferred (a creature's natural weapon, base_item -1, then resolves), then
# `combat_fx`, then the wield/clip fallback. A bolt uses the resolver's
# `projectile_model` and a launch flash its `muzzle_flash_model`, loaded from the
# converted asset cache through `module.instance_model` (never res://); when a
# model is missing or looks wrong (no meshes, no drawn particles and no emitter
# of its own to draw, or a long side outside MODEL_MIN_LENGTH..MODEL_MAX_LENGTH
# metres) a default streak (the same quad and shaders as a content bolt, `EMITTERS.fx_default_streak`) is drawn and the failure is counted once per resref
# (`stats().model_failures`). The game's bolts and flashes are emitter models
# without meshes: their `single` and `explosion` emitters are drawn
# by scripts/emitters.gd `fx_attach` (texture, colour, size and streak length from
# the model's data, the streak along the flight); the bolt's own look then
# is the bolt, the model centred on it with its tip at the head. A model
# with only `fountain` particles rides on the default streak. `stats().fx_models` counts the bolts and flashes drawn from their own
# data, `fx_clamped` the emitters whose size or length was clamped. Orientation of
# a mesh model: the
# model's longest bounding-box side is turned to the flight direction and its
# centre placed so that the tip arrives at the target at hit_tick; a side along
# Z needs no turn (the converter maps the game's forward +Y to glTF -Z, which is
# Godot's forward), a side along X or Y is turned onto -Z. Which end is the tip
# is not detected (the bolts are symmetric streaks).
#
# Size. A bolt is drawn at BOLT_SIZE_SCALE (1.5) of the model's size,
# width and length, on both paths (the emitter quads and the default streak; a
# node's scale would be discarded by the quad shader, so the scale goes into the
# quad). The muzzle flash stays at 1.
#
# Count and timing: the discharge profile (ADR-0022 amendment 11,
# protocol v26). The core schedules a ranged attack as a list of shots and puts
# it on `AttackResolved` and `CutsceneAttack` as `shots` (absolute ticks at which
# each shot leaves the barrel, in order; absent when empty) and `roll_shot` (the
# index of the shot that carries the attack's roll; absent when none). With a
# non-empty `shots`:
#   - every shot draws its own bolt, launched at its own shot tick (never before the
#     round start), with its own muzzle flash and its own "shot" cue (the original
#     leaves the sound moment unknown: one cue per discharge is our choice);
#   - the roll's shot follows the attack's result path (hit, critical, miss or the
#     parry deflection) and arrives at `hit_tick` (the core computed it as the shot
#     tick plus the flight at 42 m/s); the impact, the damage number and the
#     hit/miss/parry cue stay at `hit_tick`, scheduled apart from the bolts;
#   - every other shot is a decorative miss: it flies at BOLT_SPEED toward an aim
#     point displaced beside the target (the miss spread), arrives at its launch plus
#     its own flight, flies on MISS_EXTRA_M past it, and has no impact effect and no
#     impact cue (counted in `bolt_counts.decorative`).
# Hands (added within v39 with no bump): `shot_hands`, parallel to `shots`, says
# which hand fires each shot (true the off / left hand; absent when the profile has no mask).
# Each bolt keeps its shot's hand and `_muzzle_point` takes the muzzle from the left weapon
# node's `bullethook` for the off hand and the right weapon node's for the main hand. A weapon
# without a `bullethook`, or no weapon node at all, takes the creature model's own emitter:
# `lbullet` for the off hand, `rbullet` for the main hand (the droids and turrets carry these
# and no `rhand`; checked in the converted models), then the weapon grip, `rhand`,
# the chest. Without `shot_hands` the earlier guess stays: an even round index fires from the
# left weapon when one exists.
# Without `shots` (melee never has them; an old-shape event) the earlier fallback
# stays: an ordinary ranged exchange throws two bolts, the second
# SECOND_BOLT_TICKS behind the first on the same hit or miss path, a deflection
# stays one bolt, and the second bolt plays no shot cue of its own.
#
# Modern tiers (scripts/fx_combat.gd, modern_fx.gd; tier 0 is everything above, unchanged): a bolt is
# one real mesh with a white-hot core under a coloured glow, a short trail and one moving unshadowed
# light (at most four at once); a muzzle flash is a star flash at a random angle with wisps of smoke
# (tier 2 and up); hits, crits, misses and glances are a flash and pooled GPU sparks (tier 1 keeps
# the cheap quads), a glance throws its sparks the way the bolt leaves; a missed bolt that ends in a
# wall (the rooms' collision) stops there and leaves a scorch Decal, capped and fading.
#
# Hook nodes (searched by name, case-insensitive, in the entity's node tree):
#   launch       `bullethook` of the weapon model, else the weapon grip
#                then the model's `lbullet` (off hand) / `rbullet`, then `rhand`
#   ranged hit   `impact_bolt`, then `impact`, then the chest height
#   melee hit    `impact`, then the chest height
#   deflection   `deflecthook`, then `lightsaberhook`, then the weapon node
#
# Sound hook: `cue(kind, position, info)` is emitted at the moments sounds
# belong: "swing" SWING_LEAD_TICKS before hit_tick (never before the round
# starts; the original drives swings from clip events that GDScript does not
# see), "shot" at the bolt's launch, then "hit", "critical", "miss" or "parry"
# at hit_tick. `info.fx` is the resolver dictionary (empty without it), `info`
# also carries action, round and hit_tick for a deterministic variant choice.
# scripts/combat_sound.gd plays them through the audio frontend.
extends Node

const EMITTERS := preload("res://scripts/emitters.gd")
const FX_COMBAT := preload("res://scripts/fx_combat.gd")
const FIELD_RIPPLE := preload("res://scripts/fx_field_ripple.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const RINGS := preload("res://scripts/fx_redesign/fx_rings.gd")
const DUST := preload("res://scripts/fx_redesign/fx_dust.gd")
const DISTORT := preload("res://scripts/fx_redesign/fx_distortion.gd")
const RIBBON := preload("res://scripts/fx_redesign/fx_ribbon.gd")
const LIGHTNING_FX := preload("res://scripts/fx_lightning.gd")
const SMALL := preload("res://scripts/fx_small.gd")

signal cue(kind: String, position: Vector3, info: Dictionary)

const TICK_HZ := 60.0
const BOLT_SPEED := 42.0        # m/s, cosmetic
const DEFAULT_BOLT_LENGTH := 0.6   # the streak of a bolt whose model draws nothing
const DEFAULT_BOLT_WIDTH := 0.12
const BOLT_SIZE_SCALE := 1.5       # bolts read bigger; width and length, both paths (not the muzzle flash)
const SECOND_BOLT_TICKS := 5.0     # the second bolt of an exchange follows the first by this many ticks
const BOLT_MIN_TICKS := 2.0
const BOLT_MAX_TICKS := 60.0
# A projectile is cleaned up 3000 ms (180 ticks) after it was launched, whatever else holds it (a
# behaviour description of the original, provisional; no flight of ours reaches it).
const PROJECTILE_CLEANUP_TICKS := 180.0
const MISS_EXTRA_M := 7.0       # how far a missed bolt flies on past the target
const DEFLECT_TICKS := 16.0
const DEFLECT_SPEED := 22.0
const MAX_LIVE := 80
const DEFAULT_CHEST := 1.0
const DEFAULT_TOP := 1.9
const HIT_LIFE := 18.0          # ticks
const CRIT_LIFE := 30.0
const MISS_LIFE := 14.0
const MUZZLE_LIFE := 10.0
const MODEL_FLASH_LIFE := 6.0     # ticks, 0.1 s
const FLASH_MIN_TICKS := 3.0      # a flash from its particles shows at least this long
const SWING_LEAD_TICKS := 12.0    # 0.2 s before hit_tick
const MODEL_MIN_LENGTH := 0.05
const MODEL_MAX_LENGTH := 4.0
const NUMBER_LIFE := 60.0       # one second
const NUMBER_RISE := 0.9
const RANGED_WIELDS := [5, 6, 7, 9]
const DEFAULT_BOLT_COLOR := Color(1.0, 0.18, 0.1)
# The modern tiers (scripts/fx_combat.gd) draw a bolt as one real mesh with a trail, a hit as a
# flash quad with GPU sparks, and leave a scorch decal where a bolt ends in a wall.
const WALL_MASK := (1 << 19) | (1 << 20)   # module.gd CAMERA_LAYER_ROOM | CAMERA_LAYER_DOOR
const FLASH_TICKS := 8.0          # a hit flash's own clock
const WISP_LIFE := 36.0           # ticks the muzzle smoke lives (the flash itself keeps MUZZLE_LIFE)
const WALL_DECAL_M := 0.5
# Damage-type palette: the elemental types (names from world.damage_type_names) that tint a
# damage number and get a typed impact burst. Physical, universal and blaster damage are absent
# on purpose: they keep the amber hit flash and white numbers.
const TYPE_COLORS := {
	"fire": Color(1.0, 0.42, 0.1),
	"cold": Color(0.55, 0.82, 1.0),
	"electrical": Color(0.7, 0.85, 1.0),
	"ion": Color(0.2, 0.95, 0.95),
	"sonic": Color(0.75, 0.6, 1.0),
	"acid": Color(0.6, 0.9, 0.2),
	"dark_side": Color(0.6, 0.04, 0.07),   # deep crimson (a number lightens it to read on its outline); the burst is crimson with a small black core
	"light_side": Color(1.0, 0.88, 0.5),
}

var world: Object
var module: Object
## Floating damage numbers (default on; `--no-damage-numbers`, Ctrl+7).
var damage_numbers := true

var _now := 0.0
# Birth time given to what spawns now: the scheduled tick of the item being run
# (a stalled frame must not extend an effect past its moment).
var _born := 0.0
var _has_clock := false
var _held := false
var _last_tick := -1
var _install_serial := -1
var _module_serial := -1
var _root: Node3D
var _pending: Array[Dictionary] = []
var _bolts: Array[Dictionary] = []
# Why each ranged attack did or did not draw a bolt (the smoke test and a playtest read it).
var _bolt_counts := {"attacks": 0, "scripted": 0, "ranged": 0, "no_gap": 0, "unresolved": 0, "scheduled": 0, "spawned": 0, "deflected": 0, "no_entity": 0, "too_short": 0, "skipped_flight": 0, "spawn_refused": 0, "decorative": 0}
var _typed_counts := {"typed_hits": 0, "neutral_impacts": 0}
var _live: Array[Dictionary] = []
var _crit: Dictionary = {}
var _models: Dictionary = {}
var _model_failures := 0
var _fx_models := 0
var _heights: Dictionary = {}
var _hooks: Dictionary = {}
var _materials: Dictionary = {}
var _glow: Texture2D
var _quad: QuadMesh
var _box: BoxMesh
var _rng := RandomNumberGenerator.new()
var _fxc: RefCounted
var _flash_looks := {}
# The redesign's small looks (typed hits; scripts/fx_small.gd), made when the first one is asked for.
var _small: Node = null
var _small_usec := 0
var _diamond: ArrayMesh = null


func _exit_tree() -> void:
	if _fxc != null:
		_fxc.clear()


func setup(core_world: Object, owner_module: Object) -> void:
	world = core_world
	module = owner_module
	_rng.seed = 40
	_root = Node3D.new()
	_root.name = "Effects"
	_root.top_level = true
	add_child(_root)
	_fxc = FX_COMBAT.new(_root)
	_glow = _make_glow()
	_quad = QuadMesh.new()
	_quad.size = Vector2.ONE
	_box = BoxMesh.new()
	_box.size = Vector3.ONE
	if world != null and world.has_signal("step_events"):
		world.step_events.connect(_on_step_events, CONNECT_DEFERRED)
	_sync_serials()


func _process(_delta: float) -> void:
	if world == null:
		return
	_sync_serials()
	tick_frame(
		int(world.audio_tick()),
		Engine.get_physics_interpolation_fraction(),
		bool(world.audio_clock_held())
	)


# ---- public ----

func set_damage_numbers(on: bool) -> void:
	damage_numbers = on


## Frees every effect and forgets everything scheduled (module change, load).
func reset() -> void:
	for e in _live:
		_free_node(e.get("node"))
	for b in _bolts:
		_free_node(b.get("node"))
	_live.clear()
	_bolts.clear()
	_pending.clear()
	if _small != null:
		_small.clear()
	_crit.clear()
	if _fxc != null:
		_fxc.clear_decals()
	_models.clear()
	_heights.clear()
	_hooks.clear()
	_has_clock = false
	_last_tick = -1


func reset_from_world() -> void:
	reset()
	_sync_serials()


## What exists right now (the smoke test reads it).
func stats() -> Dictionary:
	var numbers := 0
	for e in _live:
		if e.kind == "number":
			numbers += 1
	return {
		"pending": _pending.size(),
		"live": _live.size(),
		"numbers": numbers,
		"bolts": _bolts.size(),
		"bolt_counts": _bolt_counts.duplicate(),
		"typed_hits": int(_typed_counts["typed_hits"]),
		"neutral_impacts": int(_typed_counts["neutral_impacts"]),
		"typed_counts": _typed_counts.duplicate(),
		"bolt_nodes": _bolts.filter(func(b: Dictionary) -> bool: return b.get("node") != null).size(),
		"nodes": _root.get_child_count() if _root != null else 0,
		"model_failures": _model_failures,
		"fx_models": _fx_models,
		"fx_clamped": EMITTERS.fx_clamped,
		"now": _now,
	}


## One presentation frame: the clock, then spawning and updating.
func tick_frame(tick: int, alpha: float, held: bool) -> void:
	_held = held
	if _last_tick >= 0 and tick < _last_tick - 1:
		# Time went backwards (a load): nothing scheduled belongs here.
		reset()
	_last_tick = tick
	var target := float(tick) - 1.0 + clampf(alpha, 0.0, 1.0)
	if not _has_clock:
		_now = target
		_has_clock = true
	elif not held:
		_now = maxf(_now, target)
	_run_pending()
	_update_bolts()
	_update_live()
	_tick_small(held)
	if _fxc != null and _fxc.decal_count() > 0:
		_fxc.update_decals(_now)


## Reads one ordered batch of core events (the `step_events` payload, parsed).
func ingest(events: Array) -> void:
	var visuals := {}
	for event in events:
		if event is Dictionary and not event.is_empty() and str(event.keys()[0]) == "CombatRoundVisual":
			var v: Variant = event["CombatRoundVisual"]
			if v is Dictionary:
				visuals[_round_key(v)] = v
	for event in events:
		if not event is Dictionary or event.is_empty():
			continue
		var kind: String = event.keys()[0]
		var payload: Variant = event[kind]
		if not payload is Dictionary:
			continue
		match kind:
			"ModuleChanged":
				reset()
			"AttackResolved":
				_on_attack(payload, visuals.get(_round_key(payload), {}))
			"CutsceneAttack":
				_on_cutscene_attack(payload)
			"AttackEnded":
				_on_attack_ended(payload)
			"Damaged":
				_on_damaged(payload)
			"FeedbackText":
				_on_feedback_text(payload)


# ---- events ----

func _on_step_events(events_json: String) -> void:
	var parsed: Variant = JSON.parse_string(events_json)
	if parsed is Array:
		ingest(parsed)


func _round_key(p: Dictionary) -> String:
	return "%d:%d" % [int(p.get("action", -1)), int(p.get("round", 0))]


func _on_attack(a: Dictionary, v: Dictionary) -> void:
	var start := float(a.get("tick", 0))
	var hit_at := float(a.get("hit_tick", start))
	var attacker: Dictionary = a.get("attacker", {})
	var target: Dictionary = a.get("target", {})
	var hit := bool(a.get("hit", false))
	var critical := hit and bool(a.get("critical", false))
	var fx := _combat_fx(_base_item(a.get("weapon")), int(attacker.get("index", -1)), int(target.get("index", -1)))
	var reaction: Variant = v.get("reaction")
	var reaction_kind := ""
	if reaction is Dictionary:
		reaction_kind = _enum_name(reaction.get("kind"))
	var ranged := bool(fx.get("ranged", false)) or _visual_is_ranged(v)
	_bolt_counts["attacks"] += 1
	var result := "miss"
	if hit:
		result = "crit" if critical else "hit"
		_crit[_hit_key(target, hit_at)] = critical
	elif reaction_kind == "Parry" or bool(a.get("bolt_returns", false)):
		result = "parry"
	var ctx := {
		"attacker": attacker, "target": target, "fx": fx, "ranged": ranged,
		"round": int(a.get("round", 1)), "action": int(a.get("action", 0)), "hit_tick": int(hit_at),
		"cuttable": true,
	}
	# When the blow lands or the shot of the roll leaves the barrel: an attack that ends before
	# that has no impact (_on_attack_ended).
	var leaves := hit_at
	if not ranged:
		_schedule(maxf(start, hit_at - SWING_LEAD_TICKS), "cue", ctx.merged({"cue": "swing"}))
	elif hit_at > start:
		_bolt_counts["ranged"] += 1
		leaves = _schedule_bolt(start, hit_at, result, ctx, _shots_of(a), _roll_shot_of(a), _shot_hands_of(a))
	else:
		_bolt_counts["ranged"] += 1
		_bolt_counts["no_gap"] += 1
	_schedule(hit_at, "impact", ctx.merged({"result": result, "returns": bool(a.get("bolt_returns", false)), "leaves": leaves}))


# An attack is over, as when the attacker dies. What has not left the barrel never will, and a blow
# that has not landed does not: the core drops their damage too. Bolts on their way fly on. Whoever
# has killed the target still fires the rest of the burst.
func _on_attack_ended(e: Dictionary) -> void:
	if _enum_name(e.get("reason")) == "TargetDead":
		return
	var action := int(e.get("action", -1))
	var at := float(e.get("tick", 0))
	_bolts = _bolts.filter(func(b: Dictionary) -> bool:
		return b.node != null or float(b.launch) <= at or not _is_of_attack(b.get("ctx", {}), action))
	_pending = _pending.filter(func(item: Dictionary) -> bool:
		return float(item.get("leaves", item.at)) <= at or not _is_of_attack(item, action))


# Scripted attacks of scenes are of no action and are never cut.
func _is_of_attack(ctx: Dictionary, action: int) -> bool:
	return bool(ctx.get("cuttable", false)) and int(ctx.get("action", -1)) == action


func _on_cutscene_attack(c: Dictionary) -> void:
	var start := float(c.get("tick", 0))
	var hit_at := float(c.get("hit_tick", start))
	var attacker: Dictionary = c.get("attacker", {})
	var target: Dictionary = c.get("target", {})
	var result_code := int(c.get("result", 0))
	var result := "miss"
	if result_code == 2:
		result = "crit"
	elif result_code == 1 or result_code == 3:
		result = "hit"
	if result != "miss":
		_crit[_hit_key(target, hit_at)] = result == "crit"
	# The event carries no weapon: the resolver is asked for the attacker's own (base
	# item -1), so a scripted shot draws its bolt as an ordinary one does.
	var fx := _combat_fx(-1, int(attacker.get("index", -1)), int(target.get("index", -1)))
	var ranged := bool(fx.get("ranged", false))
	var ctx := {
		"attacker": attacker, "target": target, "fx": fx if ranged else {}, "ranged": ranged, "result": result,
		"round": 1, "action": 0, "hit_tick": int(hit_at),
	}
	_bolt_counts["scripted"] += 1
	if ranged and hit_at > start:
		_bolt_counts["ranged"] += 1
		_schedule_bolt(start, hit_at, result, ctx, _shots_of(c), _roll_shot_of(c), _shot_hands_of(c))
	_schedule(hit_at, "impact", ctx)


func _on_damaged(d: Dictionary) -> void:
	var applied := int(d.get("applied", 0))
	if applied <= 0:
		return
	var target: Dictionary = d.get("target", {})
	var at := float(d.get("tick", 0))
	var key := _hit_key(target, at)
	var critical := bool(_crit.get(key, false))
	_crit.erase(key)
	if _crit.size() > 64:
		_crit.clear()
	# Damage type (the world names the bits; without names every hit looks as it always did).
	var names := _type_names(int(d.get("damage_type", 0)))
	var primary := _primary_type(names)
	if damage_numbers:
		var item := {"target": target, "text": str(applied), "critical": critical}
		if primary != "":
			item["tint"] = _number_tint(primary)
		_schedule(at, "number", item)
	# Typed impact (see TYPE_COLORS). An elemental hit of any cause gets its burst; power, grenade
	# and script damage with no element gets a modest neutral one, except universal-only damage
	# (poison ticks and the like, which already flare their status look).
	var cause: Variant = d.get("cause")
	var from_effect := cause is String
	if primary != "":
		_schedule(at, "typed", {"target": target, "dtype": primary})
	elif from_effect and not names.is_empty() and not _only_universal(names):
		_schedule(at, "typed", {"target": target, "dtype": ""})


# Lowercase damage-type names of `bits` from the world, empty when it cannot say.
func _type_names(bits: int) -> Array:
	var out: Array = []
	if world == null or bits == 0 or not world.has_method("damage_type_names"):
		return out
	for n in world.damage_type_names(bits):
		out.append(str(n).to_lower())
	return out


# The first elemental type present (TYPE_COLORS order of the names the world gave), else "".
func _primary_type(names: Array) -> String:
	for n in names:
		if TYPE_COLORS.has(n):
			return n
	return ""


func _only_universal(names: Array) -> bool:
	for n in names:
		if n != "universal":
			return false
	return true


## The "Resisted" / "Immune" / "Saved" text over a creature after a power was
## blocked. The text is the talk table's (the event carries the string reference); it floats for
## the event's own duration (5 s) and is not a damage number, so the damage-numbers switch does not
## hide it.
func _on_feedback_text(f: Dictionary) -> void:
	var strref := int(f.get("strref", 0))
	if strref <= 0 or world == null or not world.has_method("strref_text"):
		return
	var text := str(world.strref_text(strref))
	if text == "":
		return
	_schedule(float(f.get("tick", 0)), "number", {
		"target": f.get("target", {}), "text": text, "critical": false,
		"feedback": true, "life": float(f.get("duration_ticks", 300)),
	})


func _hit_key(target: Dictionary, tick: float) -> String:
	return "%d:%d:%d" % [int(target.get("index", -1)), int(target.get("generation", -1)), int(tick)]


func _base_item(weapon: Variant) -> int:
	if weapon is Dictionary and weapon.has("Item"):
		var item: Variant = weapon["Item"]
		if item is Dictionary:
			return int(item.get("base_item", -1))
	return -1


func _visual_is_ranged(v: Dictionary) -> bool:
	if v.is_empty():
		return false
	if RANGED_WIELDS.has(int(v.get("attacker_wield", -1))):
		return true
	var clip := str(v.get("attack_clip", ""))
	return clip.length() > 1 and clip[0] == "b" and clip[1].is_valid_int()


# The resolver's answer: combat_fx_ex, else combat_fx, else {}. Not cached: the
# answer depends on equipment that can change between attacks.
func _combat_fx(base_item: int, attacker_index: int, target_index: int) -> Dictionary:
	if world == null:
		return {}
	var got: Variant = null
	if world.has_method("combat_fx_ex"):
		got = world.combat_fx_ex(base_item, attacker_index, target_index)
	elif world.has_method("combat_fx"):
		got = world.combat_fx(base_item, target_index)
	return got if got is Dictionary else {}


func _enum_name(value: Variant) -> String:
	if value is String:
		return value
	if value is Dictionary and not value.is_empty():
		return str(value.keys()[0])
	return ""


# ---- scheduling ----

func _schedule(at: float, type: String, data: Dictionary) -> void:
	var item := data.duplicate()
	item["at"] = at
	item["type"] = type
	_pending.append(item)


# The `shots` array of an AttackResolved / CutsceneAttack (absolute ticks, protocol v26);
# empty when absent (melee, an old-shape event).
func _shots_of(e: Dictionary) -> Array:
	var out: Array = []
	var raw: Variant = e.get("shots")
	if raw is Array:
		for s in raw:
			out.append(float(s))
	return out


# The index in `shots` of the shot that carries the roll; -1 when absent.
func _roll_shot_of(e: Dictionary) -> int:
	var raw: Variant = e.get("roll_shot")
	return int(raw) if raw != null else -1


# The hand of each shot, parallel to `shots` (added within v39): true is the
# off (left) hand. Empty when absent (no mask, melee, an old-shape event).
func _shot_hands_of(e: Dictionary) -> Array:
	var out: Array = []
	var raw: Variant = e.get("shot_hands")
	if raw is Array:
		for h in raw:
			out.append(bool(h))
	return out


# Returns when the shot that carries the roll leaves the barrel (`hit_at` when no bolt is drawn).
func _schedule_bolt(start: float, hit_at: float, result: String, ctx: Dictionary, shots: Array = [], roll_shot: int = -1, shot_hands: Array = []) -> float:
	var from_i := _resolve(ctx.attacker)
	var to_i := _resolve(ctx.target)
	if from_i < 0 or to_i < 0:
		_bolt_counts["no_entity"] += 1
		return hit_at
	var dist := _entity_base(from_i).distance_to(_entity_base(to_i))
	var flight := clampf(dist / BOLT_SPEED * TICK_HZ, BOLT_MIN_TICKS, BOLT_MAX_TICKS)
	var fx: Dictionary = ctx.fx
	var color: Color = fx.get("projectile_color", DEFAULT_BOLT_COLOR)
	var arrive_extra := MISS_EXTRA_M / BOLT_SPEED * TICK_HZ if result == "miss" else 0.0
	if not shots.is_empty():
		_schedule_discharge(start, hit_at, result, ctx, shots, roll_shot, flight, color, arrive_extra, shot_hands)
		return float(shots[roll_shot]) if roll_shot >= 0 and roll_shot < shots.size() else hit_at
	# No discharge profile. Launch so that the bolt arrives at hit_tick, but never before the
	# round. For a ranged clip without a hit event the core sets hit_tick to the shot plus this
	# flight at the same 42 m/s (ADR-0022 amendment 9).
	var launch := maxf(hit_at - flight, start)
	if hit_at - launch < 1.0:
		_bolt_counts["too_short"] += 1
		return hit_at
	# An ordinary ranged exchange emits two bolts, the second a few ticks
	# behind the first, on the same hit or miss path (a miss gets its own spread). A
	# deflection stays one bolt. The impact, the sound and the damage number
	# stay at the hit tick of the first.
	var count := 1 if result == "parry" else 2
	for n in count:
		var side := 1.0 if _rng.randf() < 0.5 else -1.0
		var offset := Vector3.ZERO
		if result == "miss":
			offset = Vector3(side, 0.0, 0.0) * _rng.randf_range(0.4, 0.8)
			offset.y = _rng.randf_range(-0.2, 0.3)
		var delay := SECOND_BOLT_TICKS * float(n)
		_bolt_counts["scheduled"] += 1
		_bolts.append({
			"mode": "aimed", "launch": launch + delay, "arrive": hit_at + delay, "end": hit_at + delay + arrive_extra,
			"attacker": ctx.attacker, "target": ctx.target, "result": result,
			"offset": offset, "color": color, "ctx": ctx, "node": null,
			"hand": result == "parry", "round": int(ctx.get("round", 1)), "second": n > 0,
		})
	return launch


# The discharge profile (ADR-0022 amendment 11): one bolt per shot, each launched
# at its own tick (never before the round starts) with its own flash and shot cue. The roll's
# shot takes the attack's result path and arrives at hit_tick; every other shot is a decorative
# miss that flies at BOLT_SPEED to a point beside the target, `flight` ticks after its launch,
# and on past it. The impact and its cues are scheduled apart, at hit_tick, by the caller.
func _schedule_discharge(start: float, hit_at: float, result: String, ctx: Dictionary, shots: Array, roll_shot: int, flight: float, color: Color, arrive_extra: float, shot_hands: Array = []) -> void:
	for n in shots.size():
		var launch := maxf(float(shots[n]), start)
		var is_roll := n == roll_shot
		var bolt_result := result if is_roll else "miss"
		var side := 1.0 if _rng.randf() < 0.5 else -1.0
		var offset := Vector3.ZERO
		if bolt_result == "miss":
			offset = Vector3(side, 0.0, 0.0) * _rng.randf_range(0.4, 0.8)
			offset.y = _rng.randf_range(-0.2, 0.3)
		var arrive: float
		var end: float
		if is_roll:
			if hit_at - launch < 1.0:
				_bolt_counts["too_short"] += 1
				continue
			arrive = hit_at
			end = hit_at + arrive_extra
		else:
			arrive = launch + flight
			end = arrive + MISS_EXTRA_M / BOLT_SPEED * TICK_HZ
			_bolt_counts["decorative"] += 1
		_bolt_counts["scheduled"] += 1
		_bolts.append({
			"mode": "aimed", "launch": launch, "arrive": arrive, "end": end,
			"attacker": ctx.attacker, "target": ctx.target, "result": bolt_result,
			"offset": offset, "color": color, "ctx": ctx, "node": null,
			"hand": is_roll and result == "parry", "round": int(ctx.get("round", 1)), "second": false,
			"decorative": not is_roll, "shot": n,
			"off_hand": (1 if bool(shot_hands[n]) else 0) if n < shot_hands.size() and shot_hands.size() == shots.size() else -1,
		})


# ---- running ----

func _run_pending() -> void:
	if _pending.is_empty():
		return
	var keep: Array[Dictionary] = []
	var due: Array[Dictionary] = []
	for item in _pending:
		if float(item.at) <= _now:
			due.append(item)
		else:
			keep.append(item)
	_pending = keep
	for item in due:
		_born = float(item.at)
		match str(item.type):
			"impact":
				_spawn_impact(item)
			"number":
				_spawn_number(item)
			"typed":
				_spawn_typed(item)
			"cue":
				_spawn_cue(item)
	_born = _now


func _spawn_cue(item: Dictionary) -> void:
	var i := _resolve(item.get("attacker", {}))
	if i < 0:
		return
	_emit_cue(str(item.cue), _entity_base(i) + Vector3(0.0, _heights_for(i).x, 0.0), item)


func _emit_cue(kind: String, position: Vector3, ctx: Dictionary) -> void:
	cue.emit(kind, position, {
		"fx": ctx.get("fx", {}), "attacker": ctx.get("attacker", {}),
		"target": ctx.get("target", {}), "ranged": bool(ctx.get("ranged", false)),
		"action": int(ctx.get("action", -1)), "round": int(ctx.get("round", 0)),
		"hit_tick": int(ctx.get("hit_tick", 0)),
	})


func _spawn_impact(item: Dictionary) -> void:
	var t := _resolve(item.get("target", {}))
	if t < 0:
		return
	var result := str(item.result)
	var point := _impact_point(t, bool(item.get("ranged", false)))
	var from_dir := Vector3.ZERO
	var a := _resolve(item.get("attacker", {}))
	if a >= 0:
		from_dir = _entity_base(a) - _entity_base(t)
		from_dir.y = 0.0
		from_dir = from_dir.normalized() if from_dir.length() > 0.001 else Vector3.ZERO
	match result:
		"hit":
			_burst(point, from_dir, Color(1.0, 0.8, 0.35), 0.8, 10, 2.6, HIT_LIFE, "hit")
			_emit_cue("hit", point, item)
		"crit":
			_burst(point, from_dir, Color(1.0, 0.35, 0.12), 1.4, 18, 4.2, CRIT_LIFE, "crit")
			_burst(point, from_dir, Color(1.0, 0.95, 0.8), 0.9, 6, 3.0, CRIT_LIFE * 0.6, "")
			_emit_cue("critical", point, item)
		"parry":
			var hand := _deflect_point(t)
			var ranged_parry := bool(item.get("ranged", false))
			var away := Vector3.ZERO
			if FX_COMBAT.modern():
				# Sparks fly the way the bolt glances off (blade on blade, back toward the attacker).
				away = _deflect_dir(from_dir) if ranged_parry else (from_dir + Vector3.UP * 0.4).normalized()
				_burst(hand, from_dir, Color(0.6, 0.95, 1.0), 0.9, 12, 3.4, HIT_LIFE, "deflect", away)
			else:
				_burst(hand, from_dir, Color(0.6, 0.95, 1.0), 0.9, 12, 3.4, HIT_LIFE)
			if ranged_parry:
				if not FX_COMBAT.modern():
					away = _deflect_dir(from_dir)
				if not (bool(item.get("returns", false)) and _spawn_return(hand, item)):
					_spawn_deflection(hand, away, item)
			_emit_cue("parry", hand, item)
		_:
			var side := Vector3(from_dir.z, 0.0, -from_dir.x) * 0.35
			_burst(point + side, from_dir, Color(0.7, 0.85, 1.0), 0.4, 5, 1.4, MISS_LIFE, "miss")
			_emit_cue("miss", point, item)
	if result == "miss" and damage_numbers:
		_make_number(t, "Miss", false, true)


# The way a bolt glances off a blade: away from the defender, to one side and up.
func _deflect_dir(back: Vector3) -> Vector3:
	var lateral := Vector3(back.z, 0.0, -back.x)
	if lateral == Vector3.ZERO:
		lateral = Vector3.RIGHT
	var flip := 1.0 if _rng.randf() < 0.5 else -1.0
	return (back * 0.5 + lateral * flip * _rng.randf_range(0.6, 1.0) + Vector3.UP * _rng.randf_range(0.4, 0.9)).normalized()


func _spawn_deflection(at: Vector3, dir: Vector3, item: Dictionary) -> void:
	var fx: Dictionary = item.get("fx", {})
	_bolts.append({
		"mode": "free", "launch": _born, "arrive": _born + DEFLECT_TICKS, "end": _born + DEFLECT_TICKS,
		"from": at, "dir": dir, "color": fx.get("projectile_color", DEFAULT_BOLT_COLOR), "node": null,
		"fx": fx,
	})


# A bolt the defender sends back (`bolt_returns`): it flies from the blade to its shooter at the
# bolt speed, so it arrives as the core's damage does. False without a shooter to fly to.
func _spawn_return(at: Vector3, item: Dictionary) -> bool:
	var shooter := _resolve(item.get("attacker", {}))
	if shooter < 0:
		return false
	var fx: Dictionary = item.get("fx", {})
	var arrive := _born + maxf(at.distance_to(_impact_point(shooter, true)) / BOLT_SPEED * TICK_HZ, 1.0)
	_bolts.append({
		"mode": "aimed", "launch": _born, "arrive": arrive, "end": arrive,
		"attacker": item.get("target", {}), "target": item.get("attacker", {}), "result": "hit",
		"offset": Vector3.ZERO, "color": fx.get("projectile_color", DEFAULT_BOLT_COLOR), "ctx": item, "node": null,
		"hand": false, "round": int(item.get("round", 1)), "second": true, "blade": at,
	})
	return true


func _spawn_number(item: Dictionary) -> void:
	var feedback := bool(item.get("feedback", false))
	if not damage_numbers and not feedback:
		return
	var t := _resolve(item.get("target", {}))
	if t >= 0:
		_make_number(t, str(item.text), bool(item.get("critical", false)), feedback, float(item.get("life", 0.0)), item.get("tint", Color(0.0, 0.0, 0.0, 0.0)))


# The typed impact of a Damaged event: `type` is a TYPE_COLORS key, or "" for the neutral one.
func _spawn_typed(item: Dictionary) -> void:
	var t := _resolve(item.get("target", {}))
	if t < 0:
		return
	var point := _impact_point(t)
	var type := str(item.get("dtype", ""))
	if type == "":
		_typed_counts["neutral_impacts"] += 1
		if FX_COMBAT.modern():
			_neutral_redesign(point)
			return
		_burst(point, Vector3.ZERO, Color(0.85, 0.9, 1.0), 0.7, 6, 2.0, HIT_LIFE, "hit")
		return
	_typed_counts["typed_hits"] += 1
	_typed_counts[type] = int(_typed_counts.get(type, 0)) + 1
	var color: Color = TYPE_COLORS[type]
	if not FX_COMBAT.modern():
		# Classic: one tinted flash with its sparks.
		_burst(point, Vector3.ZERO, color, 0.8, 8, 2.2, HIT_LIFE)
		return
	# Modern tiers (FX_COMBAT.modern() is tier 1 and up): the redesigned typed hit (section 6).
	_typed_redesign(type, point)


# The dark side hit: the standard typed burst (the flash and spark spray every typed hit has, same
# size, count and life as fire and electrical) in deep crimson, plus a small black core: one short
# normal-blended (not additive) particle system of three dark puffs that is gone in about a third of
# a second, so the hit is black-red and no smoke lingers. Without GPU particles (tier 1) it is the
# plain tinted burst alone.
func _dark_side_burst(point: Vector3, color: Color) -> void:
	_burst(point, Vector3.ZERO, color, 1.0, 10, 2.4, HIT_LIFE, "hit")
	if not FX_COMBAT.gpu() or _fxc == null:
		return
	var at := point + _toward_camera(point) * 0.3
	var e := _new_effect("burst", at, maxf(HIT_LIFE * 2.0, 40.0))
	if e.is_empty():
		return
	e["size"] = 0.5
	e["gpu"] = true
	var node: Node3D = e.node
	var puff = load("res://scripts/explosion_fx.gd")
	var p := GPUParticles3D.new()
	p.name = "DarkSideCore"
	p.amount = 3
	p.lifetime = 0.35
	p.one_shot = true
	p.explosiveness = 0.95
	p.randomness = 0.4
	p.local_coords = false
	p.fixed_fps = 0
	p.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	p.visibility_aabb = AABB(Vector3(-2, -2, -2), Vector3(4, 4, 4))
	var m := ParticleProcessMaterial.new()
	m.emission_shape = ParticleProcessMaterial.EMISSION_SHAPE_SPHERE
	m.emission_sphere_radius = 0.06
	m.direction = Vector3.UP
	m.spread = 90.0
	m.initial_velocity_min = 0.4
	m.initial_velocity_max = 1.2
	m.damping_min = 2.0
	m.damping_max = 3.0
	m.angle_min = -180.0
	m.angle_max = 180.0
	m.scale_min = 0.18
	m.scale_max = 0.32
	var g := Gradient.new()
	g.offsets = PackedFloat32Array([0.0, 0.25, 1.0])
	g.colors = PackedColorArray([Color(0.01, 0.0, 0.01, 0.0), Color(0.015, 0.0, 0.015, 0.8), Color(0.0, 0.0, 0.0, 0.0)])
	var tex := GradientTexture1D.new()
	tex.gradient = g
	tex.use_hdr = true
	tex.width = 32
	m.color_ramp = tex
	p.process_material = m
	var quad := QuadMesh.new()
	quad.size = Vector2.ONE
	quad.material = puff._puff_material(false, 0.9, 0.8)     # normal blending: it can be black
	p.draw_pass_1 = quad
	node.add_child(p)
	p.global_position = at
	p.emitting = true


# A cloud of small quads thrown in random directions (`bias` added, `spread` of the throw), falling
# under the burst's gravity.
func _typed_parts(at: Vector3, color: Color, count: int, size: float, bias: Vector3, spread: float, life: float, mesh: Mesh = null) -> void:
	var e := _new_effect("burst", at + _toward_camera(at) * 0.3, life)
	if e.is_empty():
		return
	for n in count:
		var d := Vector3(_rng.randf_range(-1.0, 1.0), _rng.randf_range(-0.3, 1.0), _rng.randf_range(-1.0, 1.0)) * spread
		_add_part(e, size, color, d + bias, mesh)


func _resolve(id: Variant) -> int:
	# An entity with a live node; -1 otherwise (effects skip it).
	if world == null or not id is Dictionary:
		return -1
	var i := int(world.entity_index_for_id(int(id.get("index", -1)), int(id.get("generation", -1))))
	if i < 0 or not world.entity_alive(i) or _node_for(i) == null:
		return -1
	return i


func _node_for(i: int) -> Node3D:
	if module == null or not module.has_method("get_entity_node"):
		return null
	var n: Variant = module.get_entity_node(i)
	if is_instance_valid(n) and n is Node3D and (n as Node3D).is_inside_tree():
		return n
	return null


func _entity_base(i: int) -> Vector3:
	return world.interpolated_position(i)


# ---- points on a body ----

func _hook(i: int, wanted: String) -> Node3D:
	return _hook_in(_node_for(i), wanted)


# The first node named `wanted` (lowercase) in the tree under `node`, cached.
func _hook_in(node: Node3D, wanted: String) -> Node3D:
	if node == null or not is_instance_valid(node):
		return null
	var key := "%d:%s" % [node.get_instance_id(), wanted]
	# A miss is cached as `false`; a hit whose node was freed since (a model swap) is looked up again.
	if _hooks.has(key):
		var cached: Variant = _hooks[key]
		if typeof(cached) == TYPE_BOOL:
			return null
		if is_instance_valid(cached):
			return cached
		_hooks.erase(key)
	var found: Node3D = null
	var stack: Array[Node] = [node]
	while not stack.is_empty() and found == null:
		var n: Node = stack.pop_back()
		if n is Node3D and String(n.name).to_lower() == wanted:
			found = n
		stack.append_array(n.get_children())
	_hooks[key] = found if found != null else false
	return found


# Vector2(chest height, top height) above the entity's feet, from the meshes'
# bounds (weapon models left out), cached per node.
func _heights_for(i: int) -> Vector2:
	var node := _node_for(i)
	if node == null:
		return Vector2(DEFAULT_CHEST, DEFAULT_TOP)
	var key := node.get_instance_id()
	if _heights.has(key):
		return _heights[key]
	var skip: Array[Node] = []
	if module.has_method("get_entity_weapon_node"):
		for left in [false, true]:
			var w: Variant = module.get_entity_weapon_node(i, left)
			if is_instance_valid(w) and w is Node:
				skip.append(w)
	var low := INF
	var high := -INF
	for m in node.find_children("*", "MeshInstance3D", true, false):
		var mesh := m as MeshInstance3D
		if mesh.mesh == null:
			continue
		var excluded := false
		for w in skip:
			if w.is_ancestor_of(mesh):
				excluded = true
		if excluded:
			continue
		var box: AABB = mesh.global_transform * mesh.get_aabb()
		low = minf(low, box.position.y)
		high = maxf(high, box.end.y)
	var result := Vector2(DEFAULT_CHEST, DEFAULT_TOP)
	if low < INF:
		var feet := node.global_position.y
		var bottom := low - feet
		var top := high - feet
		if top - bottom > 0.3:
			result = Vector2(clampf(bottom + (top - bottom) * 0.65, 0.3, 3.0), clampf(top, 0.6, 5.0))
	_heights[key] = result
	return result


func _chest_point(i: int) -> Vector3:
	return _entity_base(i) + Vector3(0.0, _heights_for(i).x, 0.0)


# Where a hit lands: a ranged hit prefers `impact_bolt`, then `impact`; a melee
# hit `impact`; else the chest height.
func _impact_point(i: int, ranged: bool = false) -> Vector3:
	if ranged:
		var bolt_hook := _hook(i, "impact_bolt")
		if bolt_hook != null:
			return bolt_hook.global_position
	var hook := _hook(i, "impact")
	return hook.global_position if hook != null else _chest_point(i)


# Where a blade meets a bolt or a blade: `deflecthook`, `lightsaberhook`, the
# weapon node, the hand.
func _deflect_point(i: int) -> Vector3:
	for wanted in ["deflecthook", "lightsaberhook"]:
		var hook := _hook(i, wanted)
		if hook != null:
			return hook.global_position
	return _hand_point(i)


func _hand_point(i: int) -> Vector3:
	if module != null and module.has_method("get_entity_weapon_node"):
		var w: Variant = module.get_entity_weapon_node(i, false)
		if is_instance_valid(w) and w is Node3D and (w as Node3D).is_inside_tree():
			return (w as Node3D).global_position
	var hook := _hook(i, "rhand")
	if hook != null:
		return hook.global_position
	return _chest_point(i) + Vector3(0.25, 0.0, 0.0)


# `off_hand` is the shot's hand from `shot_hands`: 1 the off (left) hand, 0 the
# main (right) hand, -1 when the event named none (the alternating guess below).
func _muzzle_point(i: int, round_index: int, toward: Vector3, off_hand: int = -1) -> Vector3:
	var node: Variant = null
	if module != null and module.has_method("get_entity_weapon_node"):
		node = module.get_entity_weapon_node(i, false)
		var left: Variant = module.get_entity_weapon_node(i, true)
		if off_hand >= 0:
			if off_hand == 1:
				node = left if is_instance_valid(left) and left is Node3D else null
		elif is_instance_valid(left) and left is Node3D and round_index % 2 == 0:
			node = left
	var has_node: bool = is_instance_valid(node) and node is Node3D and (node as Node3D).is_inside_tree()
	if has_node:
		var bullet := _hook_in(node as Node3D, "bullethook")
		if bullet != null:
			return bullet.global_position
	# The creature's own emitter (droids, turrets): `lbullet` for the off hand, `rbullet`
	# for the main hand; an off-hand shot on a model with only `rbullet` uses that.
	var emitter: Node3D = null
	if off_hand == 1:
		emitter = _hook(i, "lbullet")
	if emitter == null:
		emitter = _hook(i, "rbullet")
	if emitter != null:
		return emitter.global_position
	var grip: Vector3
	if has_node:
		grip = (node as Node3D).global_position
	else:
		var hook := _hook(i, "rhand")
		grip = hook.global_position if hook != null else _chest_point(i)
	var dir := toward - grip
	dir.y = 0.0
	dir = dir.normalized() if dir.length() > 0.001 else Vector3.ZERO
	return grip + dir * 0.45 + Vector3(0.0, 0.05, 0.0)


# ---- bolts ----

func _update_bolts() -> void:
	for n in range(_bolts.size() - 1, -1, -1):
		var b: Dictionary = _bolts[n]
		if _now >= float(b.launch) + PROJECTILE_CLEANUP_TICKS:
			_free_node(b.node)
			_bolts.remove_at(n)
			continue
		if b.node == null:
			if _now < float(b.launch):
				continue
			if _now >= float(b.end):
				_skip_bolt(b)
				_bolts.remove_at(n)
				continue
			if not _spawn_bolt(b):
				_bolts.remove_at(n)
				continue
		if _now >= float(b.end):
			if b.has("wall"):
				_wall_impact(b)
			_free_node(b.node)
			_bolts.remove_at(n)
			continue
		_place_bolt(b)


# Whether a missed bolt ends in a wall or a closed door on its way (the rooms' camera collision,
# the same shapes the camera and the picking use). If so the bolt stops there, and a flash,
# sparks and a scorch decal mark the spot. Presentation only: the bolt never was a hit.
func _find_wall(b: Dictionary) -> void:
	if _root == null or not _root.is_inside_tree():
		return
	var space := _root.get_world_3d().direct_space_state
	if space == null:
		return
	var from: Vector3 = b.from
	var to: Vector3 = Vector3(b.chest) + Vector3(b.offset)
	var span := to - from
	var dist := span.length()
	if dist < 0.01:
		return
	var reach := dist + MISS_EXTRA_M
	var dir := span / dist
	var hit := space.intersect_ray(PhysicsRayQueryParameters3D.create(from, from + dir * reach, WALL_MASK))
	if hit.is_empty():
		return
	var along := (Vector3(hit["position"]) - from).length()
	var flight := maxf(float(b.arrive) - float(b.launch), 0.001)
	var when := float(b.launch) + flight * along / dist
	b["wall"] = {"point": hit["position"], "normal": hit["normal"], "at": when}
	b["end"] = minf(float(b.end), when)


func _wall_impact(b: Dictionary) -> void:
	var w: Dictionary = b.wall
	var normal: Vector3 = w.normal
	var point: Vector3 = w.point
	var colour: Color = b.color
	_born = float(w.at)
	var e := _new_effect("burst", point + normal * 0.06, 30.0)
	_born = _now
	if e.is_empty():
		return
	var flash: MeshInstance3D = _fxc.flash_quad(colour.lerp(Color(1, 1, 1), 0.3), 0.45)
	if flash != null:
		e.node.add_child(flash)
		e["flash"] = flash
	var sparks: GPUParticles3D = _fxc.sparks("wall", e.node, e.node.global_position, normal, colour.lerp(Color(1.0, 0.8, 0.4), 0.5))
	if sparks != null:
		e["gpu"] = true
	_fxc.scorch(point, normal, WALL_DECAL_M, _now)
	# A force field that the shot struck ripples where it was hit (tier 1 and up).
	if _root != null and _root.is_inside_tree():
		FIELD_RIPPLE.hit(_root.get_tree(), point)


# A frame that jumped past a whole flight (a short shot under a slow frame)
# draws no bolt, but the shot is still heard.
func _skip_bolt(b: Dictionary) -> void:
	if b.mode != "aimed":
		return
	_bolt_counts["skipped_flight"] += 1
	var a := _resolve(b.attacker)
	var t := _resolve(b.target)
	if a < 0 or t < 0:
		return
	if bool(b.get("second", false)):
		return
	_emit_cue("shot", _muzzle_point(a, int(b.round), _bolt_end(t, bool(b.hand)), int(b.get("off_hand", -1))), b.ctx)


func _spawn_bolt(b: Dictionary) -> bool:
	if _live.size() + _bolts.size() >= MAX_LIVE * 2:
		_bolt_counts["spawn_refused"] += 1
		return false
	if b.mode == "aimed":
		var a := _resolve(b.attacker)
		var t := _resolve(b.target)
		if a < 0 or t < 0:
			_bolt_counts["unresolved"] += 1
			return false
		var aim := _bolt_end(t, bool(b.hand))
		var back := b.has("blade")
		b["from"] = b.blade if back else _muzzle_point(a, int(b.round), aim, int(b.get("off_hand", -1)))
		b["chest"] = aim
		if str(b.result) == "miss" and FX_COMBAT.gpu():
			_find_wall(b)
		_born = float(b.launch)
		var fx0: Dictionary = b.ctx.get("fx", {})
		if not back:
			_muzzle_flash(b.from, b.color, str(fx0.get("muzzle_flash_model", "")), (aim - b.from).normalized())
		if not bool(b.get("second", false)):
			_emit_cue("shot", b.from, b.ctx)
	var fx: Dictionary = b.get("fx", b.get("ctx", {}).get("fx", {}))
	var flight := maxf(float(b.end) - float(b.launch), 1.0) / TICK_HZ
	var made := _bolt_node(str(fx.get("projectile_model", "")), flight, b.color)
	var node: Node3D = made.node
	b["model_length"] = float(made.length)
	_root.add_child(node)
	b["node"] = node
	_bolt_counts["spawned" if b.mode == "aimed" and not b.has("blade") else "deflected"] += 1
	_born = _now
	return true


# The node of a bolt that flies for `flight` seconds, drawn from its weapon's `projectile_model` or, with none,
# as the default streak in `color`: {"node": Node3D, "length": float (metres)}.
func _bolt_node(projectile_model: String, flight: float, color: Color) -> Dictionary:
	var node := Node3D.new()
	var length := 0.0
	var model := _model_instance(projectile_model, true, flight, BOLT_SPEED, BOLT_SIZE_SCALE)
	var own_look := false
	if not model.is_empty():
		node.add_child(model.node)
		if bool(model.mesh):
			length = float(model.length)
		elif int(model.fx_drawn) > 0:
			# Drawn from the model's own emitters, along the flight: centred, the
			# tip at the head, as a mesh model is.
			length = maxf(float(model.fx_length), MODEL_MIN_LENGTH)
			own_look = true
			_fx_models += 1
		else:
			# Particles only: they ride on the default streak and are not
			# stretched with it.
			model.node.set_meta("keep_scale", true)
	if FX_COMBAT.modern() and _fxc != null and (model.is_empty() or not bool(model.mesh)):
		# One real mesh with a core, a glow and a trail, and a moving light. Its colour, width and
		# length come from the model's emitters (or the weapon's colour and the default streak).
		var look := {"colour": null, "width": 0.0, "length": 0.0, "profile": {}}
		if not model.is_empty():
			look = FX_COMBAT.model_look(model.node, BOLT_SPEED)
			# The quads fx_attach drew are replaced by the mesh.
			for q in (model.node as Node).find_children("ProjectileFx*", "MeshInstance3D", true, false):
				q.get_parent().remove_child(q)
				q.free()
			# A tinted fountain emitter of the model (the bowcaster bolt's green "gas") is a trail of
			# particles left in the world behind the bolt: the bolt is the bar, so it goes. White
			# fountains (a flare at the nose) stay.
			for pn in (model.node as Node).find_children("*", "CPUParticles3D", true, false):
				var ramp := (pn as CPUParticles3D).color_ramp
				if ramp != null and ramp.colors.size() > 1:
					var tc: Color = ramp.colors[1]
					if maxf(tc.r, maxf(tc.g, tc.b)) - minf(tc.r, minf(tc.g, tc.b)) > 0.2:
						pn.get_parent().remove_child(pn)
						pn.free()
		var colour: Color = look.colour if look.colour != null else color
		# The original's own size: the emitter's quad, no BOLT_SIZE_SCALE; a
		# model that gives none takes the blaster model's (FX_COMBAT.BOLT_DEFAULT_*).
		var quad_w := float(look.width) if float(look.width) > 0.0 else FX_COMBAT.BOLT_DEFAULT_SIZE
		var quad_l := float(look.length) if float(look.length) > 0.0 else FX_COMBAT.quad_length(quad_w, FX_COMBAT.BOLT_DEFAULT_BLUR, BOLT_SPEED, true)
		var bolt_node: Node3D = _fxc.bolt(colour, quad_w, quad_l, true, look.profile)
		node.add_child(bolt_node)
		length = float((bolt_node.get_meta("bolt_dims") as Dictionary).length)
		own_look = true
	if not own_look and (model.is_empty() or not bool(model.mesh)):
		node.add_child(EMITTERS.fx_default_streak(color, DEFAULT_BOLT_WIDTH * BOLT_SIZE_SCALE, DEFAULT_BOLT_LENGTH * BOLT_SIZE_SCALE))
		length = DEFAULT_BOLT_LENGTH * BOLT_SIZE_SCALE
	return {"node": node, "length": length}


# Where an aimed bolt ends: the defender's deflection point (a parry), else the
# hit node of a ranged attack.
func _bolt_end(t: int, hand: bool) -> Vector3:
	return _deflect_point(t) if hand else _impact_point(t, true)


func _bolt_target(b: Dictionary) -> Vector3:
	var t := _resolve(b.target)
	if t < 0:
		return b.chest
	var point := _bolt_end(t, bool(b.hand))
	b["chest"] = point
	return point


func _place_bolt(b: Dictionary) -> void:
	var node: Node3D = b.node
	var from: Vector3 = b.from
	var head: Vector3
	var dir: Vector3
	if b.mode == "aimed":
		var to: Vector3 = _bolt_target(b) + b.offset
		var span := maxf(float(b.arrive) - float(b.launch), 0.001)
		var p := (_now - float(b.launch)) / span
		dir = to - from
		if dir.length() < 0.001:
			dir = Vector3.FORWARD
		head = from + (to - from) * p
		dir = dir.normalized()
	else:
		dir = b.dir
		head = from + dir * DEFLECT_SPEED * (_now - float(b.launch)) / TICK_HZ
	var up := Vector3.UP if absf(dir.y) < 0.99 else Vector3.RIGHT
	if b.has("model_length"):
		# A content model keeps its size; its tip is at the head.
		var model_length := float(b.model_length)
		node.global_transform = Transform3D(Basis.looking_at(dir, up), head - dir * model_length * 0.5)
		return


func _muzzle_flash(at: Vector3, color: Color, flash_model: String, dir: Vector3) -> void:
	# A short real-time light on what is near (the area lighting; none in a scene without it).
	var lighting: Variant = module.get("lighting") if module != null else null
	if lighting != null:
		lighting.flash(at, Color(color.r, color.g, color.b).lerp(Color(1.0, 0.85, 0.6), 0.35), 3.0, 6.0, 0.12)
	if FX_COMBAT.modern() and _fxc != null:
		_muzzle_modern(at, color, flash_model, dir)
		return
	# The content model (about 0.1 s) when it loads, else the procedural flash.
	var model := _model_instance(flash_model, false, MODEL_FLASH_LIFE / TICK_HZ, 0.0)
	if not model.is_empty():
		var m := _new_effect("model", at, MODEL_FLASH_LIFE)
		if m.is_empty():
			(model.node as Node).free()
			return
		if int(model.fx_drawn) > 0:
			_fx_models += 1
			# The flash lasts as long as its particles (the game's: 0.02 s), but
			# not less than FLASH_MIN_TICKS, so a frame catches it.
			m["life"] = clampf(float(model.fx_life) * TICK_HZ, FLASH_MIN_TICKS, MODEL_FLASH_LIFE)
		var up := Vector3.UP if absf(dir.y) < 0.99 else Vector3.RIGHT
		if dir.length() > 0.001:
			(m.node as Node3D).global_transform = Transform3D(Basis.looking_at(dir, up), at)
		(m.node as Node3D).add_child(model.node)
		return
	var e := _new_effect("muzzle", at, MUZZLE_LIFE)
	if e.is_empty():
		return
	_add_part(e, 0.5, Color(1.0, 0.9, 0.7), Vector3.ZERO)
	_add_part(e, 0.9, Color(color.r, color.g, color.b, 0.8), Vector3.ZERO)


# The modern muzzle flash: a star flash at a random angle (as short as the flash always was,
# MUZZLE_LIFE) and, from tier 2, wisps of smoke that stay a little longer. Its size and colour
# come from the flash model's emitters when there are any; the light is the caller's.
func _muzzle_modern(at: Vector3, color: Color, flash_model: String, dir: Vector3) -> void:
	var look := _flash_look(flash_model)
	var size := clampf(float(look.get("width", 0.0)), 0.25, 0.7) if float(look.get("width", 0.0)) > 0.0 else 0.45
	var tint: Color = look.colour if look.get("colour") != null else color.lerp(Color(1.0, 0.85, 0.6), 0.35)
	var e := _new_effect("burst", at, MUZZLE_LIFE)
	if not e.is_empty():
		var flash: MeshInstance3D = _fxc.flash_quad(tint, size * 2.0, 3.0)
		if flash != null:
			(e.node as Node3D).add_child(flash)
			e["flash"] = flash
			e["flash_ticks"] = MUZZLE_LIFE
	if FX_COMBAT.gpu():
		var w := _new_effect("burst", at, WISP_LIFE)
		if not w.is_empty():
			if _fxc.wisps(w.node, at, dir) != null:
				w["gpu"] = true


# The size and colour a flash model's emitters give, measured once per resref ({} when there is
# no model): the model is built, read and freed.
func _flash_look(resref: String) -> Dictionary:
	if resref.is_empty() or module == null or not module.has_method("instance_model"):
		return {}
	if _flash_looks.has(resref):
		return _flash_looks[resref]
	var look := {}
	var model: Node3D = module.instance_model(resref)
	if model != null:
		look = FX_COMBAT.model_look(model)
		model.free()
	_flash_looks[resref] = look
	return look


# ---- rehearsal (effect_rehearsal.gd) ----

## Puts one of each kind of flash, spark, smoke, quad and number under `holder`, from the pools and
## materials the fights use.
func rehearse(holder: Node3D) -> void:
	var at := holder.global_position
	if FX_COMBAT.modern() and _fxc != null:
		var flash: MeshInstance3D = _fxc.flash_quad(Color.WHITE, 0.5)
		if flash != null:
			holder.add_child(flash)
		for kind in FX_COMBAT.SPARK_KINDS:
			_fxc.sparks(kind, holder, at, Vector3.UP, Color.WHITE)
		_fxc.wisps(holder, at, Vector3.UP)
	var quad := MeshInstance3D.new()
	quad.mesh = _quad
	quad.material_override = _material(Color.WHITE, true)
	holder.add_child(quad)
	for look in [[false, false], [true, false], [false, true]]:
		holder.add_child(_number_label("0123456789", look[0], look[1]))


## Puts a bolt of `projectile_model` under `holder` and measures `flash_model`.
func rehearse_bolt(holder: Node3D, projectile_model: String, flash_model: String) -> void:
	var drawn := _fx_models
	_flash_look(flash_model)
	var node: Node3D = _bolt_node(projectile_model, 0.5, Color.WHITE).node
	node.set_meta("rehearsed_bolt", true)
	holder.add_child(node)
	_fx_models = drawn


## Takes back what `rehearse` and `rehearse_bolt` put under `holder`, before it is freed.
func rehearsed(holder: Node3D) -> void:
	for child in holder.get_children():
		if child.has_meta("rehearsed_bolt"):
			_free_node(child)
	if _fxc != null:
		_fxc.give_back_under(holder)


# ---- content models (bolt, muzzle flash) ----

# A fresh instance of a converted model wrapped in a pivot node, as
# {"node": Node3D, "length": float, "mesh": bool, "fx_drawn": int, "fx_length":
# float, "fx_life": float}; {} when the model cannot be used. With `align` the
# pivot turns the longest bounding-box side onto -Z (the flight direction after
# looking_at) and centres the model; without it the model keeps its orientation
# and is centred. A model without meshes gets quads for its own `single` and
# `explosion` emitters (EMITTERS.fx_attach) for an effect that lives
# `life_seconds` and flies at `speed` m/s: `fx_drawn` emitters, the longest quad
# `fx_length` metres, the longest particle life shown `fx_life` seconds. The
# measure is made once per resref; a model that is missing or looks wrong is
# remembered and counted once.
func _model_instance(resref: String, align: bool, life_seconds: float = 0.1, speed: float = 0.0, size_scale: float = 1.0) -> Dictionary:
	if resref.is_empty() or module == null or not module.has_method("instance_model"):
		return {}
	var key := "%s:%s" % [resref, align]
	if _models.has(key) and bool(_models[key].get("bad", false)):
		return {}
	var model: Node3D = module.instance_model(resref)
	if model == null:
		_bad_model(key, resref, "not in the asset cache")
		return {}
	if not _models.has(key):
		var measured := _measure_model(model, align, life_seconds, speed, size_scale)
		if measured.has("bad"):
			model.free()
			_bad_model(key, resref, str(measured.bad))
			return {}
		_models[key] = measured
	var meta: Dictionary = _models[key]
	var pivot := Node3D.new()
	var is_mesh := bool(meta.get("mesh", false))
	var length := float(meta.length)
	pivot.transform = meta.pivot
	if is_mesh and not is_equal_approx(size_scale, 1.0):
		# A mesh model is scaled about its own centre; an emitter model carries its size in its quads.
		pivot.transform = Transform3D(Basis.IDENTITY.scaled(Vector3.ONE * size_scale), Vector3.ZERO) * (meta.pivot as Transform3D)
		length *= size_scale
	pivot.add_child(model)
	var drawn := {}
	if not is_mesh:
		drawn = EMITTERS.fx_attach(model, life_seconds, speed, speed > 0.0, size_scale)
	return {
		"node": pivot, "length": length, "mesh": is_mesh,
		"fx_drawn": int(drawn.get("drawn", 0)), "fx_length": float(drawn.get("length", 0.0)),
		"fx_life": float(drawn.get("life", 0.0)),
	}


func _bad_model(key: String, resref: String, why: String) -> void:
	if _models.has(key):
		return
	_models[key] = {"bad": true}
	_model_failures += 1
	push_warning("combat_fx: model %s unusable (%s); default visual kept" % [resref, why])


func _measure_model(model: Node3D, align: bool, life_seconds: float, speed: float, size_scale: float = 1.0) -> Dictionary:
	var bounds := _model_bounds(model)
	if not bool(bounds.found):
		# The game's bolts and flashes are often emitter-only models. Particles
		# that were built (fountain emitters) and `single` and `explosion`
		# emitters fx_attach draws are visible content; a model with none of them
		# would show nothing.
		if model.find_children("*", "CPUParticles3D", true, false).is_empty() \
				and not EMITTERS.fx_drawable(model, life_seconds, speed, speed > 0.0, size_scale):
			return {"bad": "no meshes or drawn particles"}
		return {"pivot": Transform3D.IDENTITY, "length": 0.0, "axis": -1, "mesh": false}
	var box: AABB = bounds.box
	var size := box.size
	var axis := 0
	if size.y > size[axis]:
		axis = 1
	if size.z > size[axis]:
		axis = 2
	var length: float = size[axis]
	if not is_finite(length) or length < MODEL_MIN_LENGTH or length > MODEL_MAX_LENGTH:
		return {"bad": "long side %.3f m" % length if is_finite(length) else "not finite"}
	var basis := Basis.IDENTITY
	if align:
		if axis == 0:
			basis = Basis(Vector3.UP, PI * 0.5)
		elif axis == 1:
			basis = Basis(Vector3.RIGHT, -PI * 0.5)
	var centre := box.get_center()
	return {"pivot": Transform3D(basis, -(basis * centre)), "length": length if align else maxf(size.z, 0.0), "axis": axis, "mesh": true}


# The merged bounds of the meshes under `root`, in root space ({found, box}).
func _model_bounds(root: Node3D) -> Dictionary:
	var box := AABB()
	var found := false
	var stack: Array = [[root, Transform3D.IDENTITY]]
	while not stack.is_empty():
		var item: Array = stack.pop_back()
		var n: Node3D = item[0]
		var xf: Transform3D = item[1]
		if n is MeshInstance3D and (n as MeshInstance3D).mesh != null:
			var b: AABB = xf * (n as MeshInstance3D).get_aabb()
			box = b if not found else box.merge(b)
			found = true
		for c in n.get_children():
			if c is Node3D:
				stack.append([c, xf * (c as Node3D).transform])
	return {"found": found, "box": box}


# ---- one-shot bursts ----

func _toward_camera(from: Vector3) -> Vector3:
	var camera := get_viewport().get_camera_3d() if is_inside_tree() else null
	if camera == null:
		return Vector3.ZERO
	var d := camera.global_position - from
	return d.normalized() if d.length() > 0.01 else Vector3.ZERO




# ---- the redesigned typed hits ----
# Drawn at the modern tiers; each type keeps the burst's flash and adds one material
# signature. Rings, dust and distortion come from fx_redesign/ through a small look (fx_small.gd).

# The number's tint of a typed hit: the table's, except sonic, which loses its violet.
func _number_tint(type: String) -> Color:
	if type == "sonic" and MODERN_FX.redesign():
		return PALETTE.SONIC
	return TYPE_COLORS[type]


func _small_kit() -> Node:
	if _small == null:
		_small = SMALL.new()
		_small.name = "SmallLooks"
		add_child(_small)
	return _small


func _small_look() -> Node3D:
	return _small_kit().look()


func _tick_small(held: bool) -> void:
	if _small == null:
		return
	var now := Time.get_ticks_usec()
	var dt := clampf(float(now - _small_usec) * 0.000001, 0.0, 0.1) if _small_usec > 0 else 0.0
	_small_usec = now
	_small.tick(dt, held)


## The count of small looks and what they refused (the smoke reads it).
func small_stats() -> Dictionary:
	if _small == null:
		return {"made": 0, "refused": 0, "distortion_fallback": 0, "live": 0}
	var s: Dictionary = (_small.counts as Dictionary).duplicate()
	s["live"] = _small.looks.size()
	return s


# A flash and nothing else, in exactly `color` (the modern burst warms it).
func _flash_effect(point: Vector3, color: Color, size: float, life: float, energy := 2.6) -> Dictionary:
	var at := point + _toward_camera(point) * 0.3
	var e := _new_effect("burst", at, life)
	if e.is_empty():
		return e
	e["size"] = size
	var flash: MeshInstance3D = _fxc.flash_quad(color, size * 2.2, energy) if _fxc != null else null
	if flash != null:
		(e.node as Node3D).add_child(flash)
		e["flash"] = flash
	return e


func _neutral_redesign(point: Vector3) -> void:
	_burst(point, Vector3.ZERO, Color("#DDE4FF"), 0.7, 6, 2.0, HIT_LIFE, "hit")
	if MODERN_FX.tier < MODERN_FX.FULL:
		return
	var look := _small_look()
	if look == null:
		return
	_refraction_pop(look, point + _toward_camera(point) * 0.3, 0.12, 0.3, 0.15, 0.02)


# A small sphere that bends the screen for `life_s` while it swells (tier 3 and up only; with no
# screen slot it is dropped, not drawn as a rim).
func _refraction_pop(look: Node3D, at: Vector3, from_r: float, to_r: float, life_s: float, strength: float) -> void:
	var d: MeshInstance3D = DISTORT.make(look, "sphere", {"radius": 1.0, "strength": strength, "edge_alpha": 0.0, "body_glow": 0.0, "life": life_s, "tau": life_s * 0.4})
	if not d.screen:
		d.done()
		return
	d.global_position = at
	look.drive(func(age: float, _dt: float) -> bool:
		if not is_instance_valid(d):
			return false
		d.scale = Vector3.ONE * lerpf(from_r, to_r, 1.0 - pow(1.0 - clampf(age / life_s, 0.0, 1.0), 2.0))
		return age < life_s)


func _ring_at(look: Node3D, at: Vector3, color: Color, to_r: float, life_s: float, alpha: float, width := 0.03) -> void:
	RINGS.ring(look, at, {"radius_to": to_r, "grow_s": life_s * 0.6, "life_s": life_s, "width": width,
		"color": color, "alpha": alpha, "tau": life_s * 0.4, "blend": "add", "billboard": true, "lift": 0.0})


# Short forked arcs from `at` (a lightning drawer each, the ion ray's crawl kit), living `life_ticks`.
func _arcs(at: Vector3, color: Color, count: int, life_ticks: float, white: float, branches: int) -> void:
	var e := _new_effect("burst", at, life_ticks)
	if e.is_empty():
		return
	for n in count:
		var c := {"sizemid": [0.03], "alphamid": [0.95], "lightningzigzag": [7.0], "lightningsubdiv": [2.0],
			"lightningradius": [0.3], "colormid": [color.r, color.g, color.b]}
		var bolt: MeshInstance3D = LIGHTNING_FX.make({"branch_count": branches}, c, _rng.randi() & 0xFFFF)
		if bolt == null:
			continue
		bolt.set_instance_shader_parameter("whiteness", white)
		bolt.remove_from_group("fx_particle_extras")
		(e.node as Node3D).add_child(bolt)
		bolt.set_on(true)
		var v := Vector3(_rng.randf_range(-1.0, 1.0), _rng.randf_range(-0.7, 1.0), _rng.randf_range(-1.0, 1.0))
		bolt.set_target(v.normalized() * _rng.randf_range(0.35, 0.6))


func _diamond_mesh() -> ArrayMesh:
	if _diamond == null:
		var st := SurfaceTool.new()
		st.begin(Mesh.PRIMITIVE_TRIANGLES)
		var pts := [Vector3(0.0, 0.7, 0.0), Vector3(0.4, 0.0, 0.0), Vector3(0.0, -0.7, 0.0), Vector3(-0.4, 0.0, 0.0)]
		for tri in [[0, 1, 2], [0, 2, 3]]:
			for i in tri:
				st.set_normal(Vector3(0.0, 0.0, 1.0))
				st.add_vertex(pts[i])
		_diamond = st.commit()
	return _diamond


func _typed_redesign(type: String, point: Vector3) -> void:
	var look := _small_look()
	var at := point + _toward_camera(point) * 0.3
	var gpu := FX_COMBAT.gpu()
	match type:
		"fire":
			_flash_effect(point, PALETTE.FIRE, 1.0, HIT_LIFE)
			if gpu and look != null:
				# Embers that rise, and a 0.15 s puff of heat haze (tier 3 and up).
				DUST.burst(look, at, 8, {"dir": Vector3.UP, "cone_deg": 60.0, "speed": Vector2(0.5, 1.3), "gravity": 1.5,
					"life_s": 0.55, "size": Vector2(0.025, 0.05), "color": PALETTE.FIRE.lightened(0.3), "blend": "add", "damping": 1.0})
				if MODERN_FX.tier >= MODERN_FX.FULL:
					_refraction_pop(look, at + Vector3(0.0, 0.2, 0.0), 0.15, 0.4, 0.15, 0.015)
			else:
				_typed_parts(point, PALETTE.FIRE.lightened(0.3), 6, 0.07, Vector3(0.0, 2.2, 0.0), 0.8, HIT_LIFE * 1.5)
		"cold":
			_flash_effect(point, PALETTE.COLD, 0.8, HIT_LIFE)
			_typed_parts(point, Color(0.85, 0.95, 1.0, 0.45), 4, 0.35, Vector3(0.0, 0.5, 0.0), 0.4, HIT_LIFE * 1.6)
			if gpu:
				# Six small faceted crystals that burst out and fall.
				_typed_parts(point, PALETTE.COLD.lightened(0.5), 6, 0.08, Vector3(0.0, 0.8, 0.0), 1.5, HIT_LIFE * 1.8, _diamond_mesh())
		"electrical":
			if gpu:
				_flash_effect(point, PALETTE.ELEC, 1.0, HIT_LIFE * 0.7)
				_arcs(at, PALETTE.ELEC, 3, 0.12 * TICK_HZ, 1.0, 2)
			else:
				_burst(point, Vector3.ZERO, PALETTE.ELEC, 1.0, 14, 4.5, HIT_LIFE * 0.7, "hit")
		"ion":
			_flash_effect(point, PALETTE.ION, 0.8, HIT_LIFE * 0.7)
			if look != null:
				_ring_at(look, at, PALETTE.ION, 0.4, 0.4, 0.9)
			if gpu:
				_arcs(at, PALETTE.ION, 2, 0.4 * TICK_HZ, 0.1, 0)
		"sonic":
			_flash_effect(point, PALETTE.SONIC, 0.5, HIT_LIFE * 0.7, 1.2)
			if look != null:
				# The 0.5 m ring (a screen bend from tier 3, its rim before) and two faint pressure rings.
				_ring_at(look, at, PALETTE.SONIC, 0.5, 0.2, 0.7, 0.04)
				_ring_at(look, at, PALETTE.SONIC, 0.62, 0.3, 0.3, 0.03)
				look.after(0.05, func() -> void: _ring_at(look, at, PALETTE.SONIC, 0.8, 0.3, 0.25, 0.03))
				if MODERN_FX.tier >= MODERN_FX.FULL:
					_refraction_pop(look, at, 0.1, 0.5, 0.2, 0.03)
				DUST.burst(look, point, 6, {"dir": Vector3.UP, "cone_deg": 160.0, "speed": Vector2(0.3, 0.9), "gravity": -1.0,
					"life_s": 0.5, "size": Vector2(0.06, 0.12), "color": PALETTE.DUST, "blend": "mix"})
		"acid":
			_flash_effect(point, PALETTE.ACID, 0.7, HIT_LIFE)
			_typed_parts(point, PALETTE.ACID, 7, 0.09, Vector3(0.0, 1.0, 0.0), 1.2, HIT_LIFE * 1.4)
			if look != null:
				# A hiss of pale fumes rising about 0.3 m.
				DUST.burst(look, at, 4, {"dir": Vector3.UP, "cone_deg": 40.0, "speed": Vector2(0.4, 0.6), "gravity": 0.0,
					"life_s": 0.6, "size": Vector2(0.1, 0.18), "color": PALETTE.ACID.lerp(Color.WHITE, 0.6), "blend": "mix"})
		"dark_side":
			_dark_side_burst(point, PALETTE.hdr(PALETTE.DARK_CRIMSON, 1.2))
			if look != null and gpu:
				_ink_tendrils(look, at)
		"light_side":
			_flash_effect(point, PALETTE.LIGHT_HEART, 1.0, HIT_LIFE)
			if look != null:
				_ring_at(look, at, PALETTE.LIGHT_HEART, 0.5, 0.4, 0.5, 0.08)
				DUST.burst(look, at, 5, {"dir": Vector3.UP, "cone_deg": 120.0, "speed": Vector2(0.2, 0.6), "gravity": 0.8,
					"life_s": 0.6, "size": Vector2(0.03, 0.05), "color": PALETTE.LIGHT_HEART, "blend": "add"})
		_:
			_burst(point, Vector3.ZERO, TYPE_COLORS[type], 1.0, 10, 2.4, HIT_LIFE, "hit")


# Three short ink tendrils thrown outward from `at`; each curls and falls (a mix-blended ribbon of
# dark_ink, 0.4 s). Its head follows a throw, its tail lags 0.18 s behind.
func _ink_tendrils(look: Node3D, at: Vector3) -> void:
	for n in 3:
		var yaw := _rng.randf() * TAU
		var dir := Vector3(cos(yaw), _rng.randf_range(0.0, 0.5), sin(yaw)).normalized()
		var side := dir.cross(Vector3.UP).normalized()
		var speed := _rng.randf_range(1.2, 1.9)
		var curl := _rng.randf_range(-1.0, 1.0)
		var r: MeshInstance3D = RIBBON.make(look, {"width": 0.035, "color": PALETTE.DARK_INK, "alpha": 0.9, "blend": "mix", "taper": "both", "life_s": 0.4})
		look.drive(func(age: float, _dt: float) -> bool:
			if not is_instance_valid(r):
				return false
			var pts := PackedVector3Array()
			var t0 := maxf(age - 0.18, 0.0)
			for i in 10:
				var t := lerpf(t0, maxf(age, t0 + 0.02), float(i) / 9.0)
				pts.append(at + dir * speed * t * (1.0 - 0.5 * t) + side * curl * 0.5 * t * t + Vector3(0.0, -2.6 * t * t, 0.0))
			r.set_points(pts)
			r.set_alpha(clampf(1.0 - age / 0.4, 0.0, 1.0))
			return age < 0.4)


func _burst(at: Vector3, back: Vector3, color: Color, size: float, sparks: int, speed: float, life: float, spark_kind := "", spray := Vector3.ZERO) -> void:
	# A little toward the camera, so the flash is not buried in the body.
	var camera_dir := _toward_camera(at)
	at += camera_dir * 0.3
	if FX_COMBAT.modern() and _fxc != null:
		_burst_modern(at, back, camera_dir, color, size, sparks, speed, life, spark_kind, spray)
		return
	var e := _new_effect("burst", at, life)
	if e.is_empty():
		return
	e["size"] = size
	_add_part(e, size, Color(1.0, 0.97, 0.88), Vector3.ZERO)
	_add_part(e, size * 1.8, Color(color.r, color.g, color.b, 0.7), Vector3.ZERO)
	for n in sparks:
		var d := Vector3(_rng.randf_range(-1.0, 1.0), _rng.randf_range(-0.4, 1.0), _rng.randf_range(-1.0, 1.0))
		d = (d.normalized() + back * 0.8).normalized()
		_add_part(e, size * 0.2, color.lightened(0.25), d * speed * _rng.randf_range(0.5, 1.0))


# The modern hit, critical, miss or glance: a star flash at a random angle and a spray of
# sparks. Tier 2 and up throw the sparks from a pooled GPU particle system; tier 1 keeps the
# cheap quads of the original. `spark_kind` "" is a flash only (the second flash of a critical).
func _burst_modern(at: Vector3, back: Vector3, camera_dir: Vector3, color: Color, size: float, sparks: int, speed: float, life: float, spark_kind: String, spray: Vector3) -> void:
	var gpu: bool = FX_COMBAT.gpu() and spark_kind != ""
	var e := _new_effect("burst", at, maxf(life, 36.0) if gpu else life)
	if e.is_empty():
		return
	e["size"] = size
	var flash: MeshInstance3D = _fxc.flash_quad(color.lerp(Color(1.0, 0.95, 0.85), 0.4), size * 2.2)
	if flash != null:
		(e.node as Node3D).add_child(flash)
		e["flash"] = flash
	if gpu:
		var dir := spray if spray != Vector3.ZERO else (back * 0.8 + Vector3.UP * 0.3 + camera_dir * 0.4).normalized()
		if _fxc.sparks(spark_kind, e.node, at, dir, color.lightened(0.2)) != null:
			e["gpu"] = true
			# The films: a small puff of white-grey smoke rises from a hit.
			if spark_kind == "hit" or spark_kind == "crit":
				_fxc.wisps(e.node, at, dir)
			return
	if spark_kind == "":
		return
	for n in sparks:
		var d := Vector3(_rng.randf_range(-1.0, 1.0), _rng.randf_range(-0.4, 1.0), _rng.randf_range(-1.0, 1.0))
		d = (d.normalized() + back * 0.8).normalized()
		_add_part(e, size * 0.2, color.lightened(0.25), d * speed * _rng.randf_range(0.5, 1.0))


func _new_effect(kind: String, at: Vector3, life: float) -> Dictionary:
	if _live.size() >= MAX_LIVE:
		return {}
	var node := Node3D.new()
	_root.add_child(node)
	node.global_position = at
	var e := {"kind": kind, "node": node, "born": _born, "life": life, "parts": [], "size": 0.5}
	_live.append(e)
	return e


func _add_part(e: Dictionary, size: float, color: Color, velocity: Vector3, mesh: Mesh = null) -> void:
	var m := MeshInstance3D.new()
	m.mesh = mesh if mesh != null else _quad
	m.material_override = _material(color, true)
	m.scale = Vector3(size, size, size)
	(e.node as Node3D).add_child(m)
	e.parts.append({"node": m, "size": size, "vel": velocity})


# ---- damage numbers ----

func _make_number(i: int, text: String, critical: bool, small: bool, life: float = 0.0, tint := Color(0.0, 0.0, 0.0, 0.0)) -> void:
	if _live.size() >= MAX_LIVE:
		return
	# Stack under older numbers of the same target that are still low.
	var stack := 0
	for e in _live:
		if e.kind == "number" and e.index == i and (_born - float(e.born)) < 18.0:
			stack += 1
	var label := _number_label(text, critical, small)
	if small:
		label.modulate = Color(0.75, 0.82, 0.95, 0.9)
	elif critical:
		label.modulate = Color(1.0, 0.72, 0.15)
	elif tint.a > 0.0:
		# A damage type's colour (TYPE_COLORS), lightened to read on the outline.
		label.modulate = tint.lightened(0.15)
	else:
		label.modulate = Color(1.0, 1.0, 1.0)
	_root.add_child(label)
	var start := _entity_base(i) + Vector3(_rng.randf_range(-0.15, 0.15), _heights_for(i).y + 0.25 + 0.3 * stack, 0.0)
	label.global_position = start
	_live.append({
		"kind": "number", "node": label, "born": _born, "life": life if life > 0.0 else NUMBER_LIFE * (1.3 if critical else 1.0),
		"rise": NUMBER_RISE * (0.4 if life > 0.0 else 1.0),
		"index": i, "start": start, "critical": critical, "color": label.modulate, "parts": [],
	})


static func _number_label(text: String, critical: bool, small: bool) -> Label3D:
	var label := Label3D.new()
	label.text = text
	label.billboard = BaseMaterial3D.BILLBOARD_ENABLED
	label.shaded = false
	label.double_sided = true
	label.no_depth_test = true
	label.fixed_size = false
	label.render_priority = 10
	label.outline_render_priority = 9
	label.pixel_size = 0.0075
	label.font_size = 40 if small else (72 if critical else 48)
	label.outline_size = 10
	label.outline_modulate = Color(0.0, 0.0, 0.0, 0.9)
	return label


# ---- live effects ----

func _update_live() -> void:
	for n in range(_live.size() - 1, -1, -1):
		var e: Dictionary = _live[n]
		var node: Node = e.node
		if node == null or not is_instance_valid(node):
			_live.remove_at(n)
			continue
		var p := (_now - float(e.born)) / float(e.life)
		if p >= 1.0:
			_free_node(node)
			_live.remove_at(n)
			continue
		p = maxf(p, 0.0)
		match str(e.kind):
			"number":
				_update_number(e, p)
			_:
				_update_burst(e, p)


func _update_burst(e: Dictionary, p: float) -> void:
	var seconds := p * float(e.life) / TICK_HZ
	if e.has("flash"):
		_fxc.set_flash_progress(e.flash, p * float(e.life) / float(e.get("flash_ticks", FLASH_TICKS)))
	if e.has("gpu"):
		FX_COMBAT.hold_under(e.node, _held)
	for part in e.parts:
		var m: MeshInstance3D = part.node
		var vel: Vector3 = part.vel
		var size := float(part.size)
		if vel == Vector3.ZERO:
			# Flash: swells fast, fades.
			var swell := 0.6 + 0.8 * (1.0 - pow(1.0 - p, 3.0))
			m.scale = Vector3.ONE * size * swell
			m.transparency = clampf(pow(p, 1.5), 0.0, 1.0)
		else:
			m.position = vel * seconds * (1.0 - 0.5 * p) + Vector3(0.0, -2.2 * seconds * seconds, 0.0)
			m.scale = Vector3.ONE * size * (1.0 - 0.7 * p)
			m.transparency = clampf(p * p, 0.0, 1.0)


func _update_number(e: Dictionary, p: float) -> void:
	var label: Label3D = e.node
	var ease_out := 1.0 - pow(1.0 - p, 2.0)
	var start: Vector3 = e.start
	label.global_position = start + Vector3(0.0, float(e.get("rise", NUMBER_RISE)) * ease_out, 0.0)
	var pop := 1.0
	if p < 0.12:
		pop = lerpf(1.5 if bool(e.critical) else 1.25, 1.0, p / 0.12)
	label.scale = Vector3.ONE * pop
	var color: Color = e.color
	var fade := 1.0 if p < 0.6 else 1.0 - (p - 0.6) / 0.4
	label.modulate = Color(color.r, color.g, color.b, color.a * fade)
	label.outline_modulate = Color(0.0, 0.0, 0.0, 0.9 * fade)


# ---- resources ----

func _material(color: Color, billboard: bool) -> StandardMaterial3D:
	var key := "%s:%s" % [color.to_html(true), billboard]
	if _materials.has(key):
		return _materials[key]
	var m := StandardMaterial3D.new()
	m.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	m.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	m.blend_mode = BaseMaterial3D.BLEND_MODE_ADD
	m.disable_fog = true
	m.cull_mode = BaseMaterial3D.CULL_DISABLED
	m.depth_draw_mode = BaseMaterial3D.DEPTH_DRAW_DISABLED
	m.albedo_color = color
	if billboard:
		m.albedo_texture = _glow
		m.billboard_mode = BaseMaterial3D.BILLBOARD_ENABLED
		m.billboard_keep_scale = true
	_materials[key] = m
	return m


func _make_glow() -> Texture2D:
	var gradient := Gradient.new()
	gradient.offsets = PackedFloat32Array([0.0, 0.3, 1.0])
	gradient.colors = PackedColorArray([Color(1, 1, 1, 1), Color(1, 1, 1, 0.5), Color(1, 1, 1, 0)])
	var tex := GradientTexture2D.new()
	tex.gradient = gradient
	tex.fill = GradientTexture2D.FILL_RADIAL
	tex.fill_from = Vector2(0.5, 0.5)
	tex.fill_to = Vector2(1.0, 0.5)
	tex.width = 64
	tex.height = 64
	return tex


func _free_node(node: Variant) -> void:
	if is_instance_valid(node) and node is Node:
		var n := node as Node
		if _fxc != null:
			# Pooled flashes and particles go back to their pools; a bolt's light frees its place.
			for c in n.get_children():
				_fxc.bolt_gone(c)
			_fxc.give_back_under(n)
		if n.get_parent() != null:
			n.get_parent().remove_child(n)
		n.free()


func _sync_serials() -> void:
	if world == null:
		return
	var changed := false
	if world.has_method("audio_install_serial"):
		var s := int(world.audio_install_serial())
		changed = changed or (_install_serial >= 0 and s != _install_serial)
		_install_serial = s
	if world.has_method("module_serial"):
		var m := int(world.module_serial())
		changed = changed or (_module_serial >= 0 and m != _module_serial)
		_module_serial = m
	if changed:
		reset()
