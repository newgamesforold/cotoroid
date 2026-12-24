# SPDX-License-Identifier: GPL-3.0-or-later
#
# A script beam (`EffectBeam`, protocol Presentation `Beam`): a lightning bolt between two bodies,
# or, by the effect's VFX_* name (`style_of`), a flame, cold, ion, stun or drain look built by
# `fx_beam_styles.gd` (ADR-0026 am. 30).
# The beam model of the effect (`v_*_dur`, from the effect's visualeffects.2da `progfx_duration`;
# `world.visual_effect_beam_model`) holds lightning emitters whose bolt runs from the emitter to
# a `reference` child. This node keeps such a model (or, with none, one default bolt) and points
# every bolt at the target each frame (`fx_lightning_bolt.gd` `set_target`), so the ribbon
# follows both bodies; the look (jagged restrike, glow, branches, light) is the lightning
# drawer's (`fx_lightning.gd`, modern-effects tier). The model's meshes are hidden: the
# original's beam models carry no body to show, only the emitters.
# The lightning is the modern layering (fx_lightning_bolt.gd `beam_mode`): a white-hot core in a
# coloured bloom, a main channel re-rolled piece by piece every 1 to 3 ticks, many short forks, a
# real light flashing with the strikes, a brief afterglow and arcs crawling over the target.
# Presentation only; the core decided nothing about the look or the length.
#
# `point` finds the end of a beam on a body from the converted model's hook nodes, so a
# frontend with other bodies falls back to heights above the entity's feet. Generic: nothing
# here names a module, tag or effect number.
extends Node3D

const LIGHTNING_FX := preload("res://scripts/fx_lightning.gd")
const BOLT := preload("res://scripts/fx_lightning_bolt.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")

# The `nBodyPart` values of EffectBeam (BODY_NODE_*), as the hook node of the converted
# creature models, then the height above the feet used when that hook is missing.
const BODY_HAND := 0
const BODY_CHEST := 1
const BODY_HEAD := 2
const BODY_LEFT_HAND := 3
const BODY_RIGHT_HAND := 4
const HOOKS := {
	BODY_HAND: ["rhand"],
	BODY_CHEST: ["impact", "chest"],
	BODY_HEAD: ["headhook", "head"],
	BODY_LEFT_HAND: ["lhand"],
	BODY_RIGHT_HAND: ["rhand"],
}
const HEIGHTS := {
	BODY_HAND: Vector3(0.25, 1.0, 0.0),
	BODY_CHEST: Vector3(0.0, 1.0, 0.0),
	BODY_HEAD: Vector3(0.0, 1.7, 0.0),
	BODY_LEFT_HAND: Vector3(-0.25, 1.0, 0.0),
	BODY_RIGHT_HAND: Vector3(0.25, 1.0, 0.0),
}
const MISS_SIDE := 0.7          # a missed beam ends this far beside the target, metres
const MISS_LIFT := 0.15
const STANDING_BOLTS := 2       # the bolts a standing beam keeps of its model's (five in the lightning beam)
const LIGHT_TIER := 2           # the lightning's light and forks need this effects tier

const STYLES := preload("res://scripts/fx_beam_styles.gd")

var bolts: Array[MeshInstance3D] = []
var model: Node3D = null
var _start := Vector3.ZERO
var _end := Vector3.ZERO
var _style := "lightning"
var _look: RefCounted = null     # fx_beam_styles.gd, for every style but lightning
var _tier_version := -1
var _held := false


## The beam's kind from its effect's VFX_* constant name ("" when unknown): "flame", "cold",
## "ion", "stun", "drain" or "lightning". Checked in that order on the upper-cased name by
## substring, so a name that says two things takes the first (a "COLD" ion ray is cold). The
## ion test needs the word to start after a "_" (or the start) so names such as "MOTION" or "LEGION" are not
## taken for it. LIGHTNING, STORM, SHOCK and anything unknown are lightning.
static func style_of(effect_name: String) -> String:
	var n := effect_name.to_upper()
	if n.contains("FLAME"):
		return "flame"
	if n.contains("COLD"):
		return "cold"
	if ("_" + n).contains("_ION"):
		return "ion"
	if n.contains("STUN"):
		return "stun"
	if n.contains("DRAIN") or n.contains("DEATH"):
		return "drain"
	return "lightning"


func style() -> String:
	return _style


## The game's clock is held: the procedural looks stand still.
func set_held(held: bool) -> void:
	_held = held


## Called each frame by visual_fx.gd with the frame's seconds; false never (the life is the
## caller's). Runs the procedural looks' clocks and follows tier changes.
func advance(delta: float) -> bool:
	if _look != null:
		if _tier_version != MODERN_FX.version:
			_apply_tier()
		_look.tick(delta, _held)
	elif _tier_version != MODERN_FX.version:
		_apply_tier()
	return true


func _apply_tier() -> void:
	_tier_version = MODERN_FX.version
	if _look != null:
		_look.apply_tier(MODERN_FX.tier)
		return
	# Lightning: every bolt is drawn at every tier; the forks and crawling arcs come from tier 2
	# and the light from tier 2 (fx_lightning_bolt.gd `beam_mode`).
	for bolt in bolts:
		if is_instance_valid(bolt):
			LIGHTNING_FX.apply_tier(bolt, maxi(MODERN_FX.tier, 1))


## `source_model` is the converted beam model or null; `seed` decorrelates the bolts. `style`
## is `style_of`'s: "lightning" draws the model's bolts (or one default bolt); another kind
## frees the model and draws its own procedural look (fx_beam_styles.gd). `standing`: scenery that
## arcs from object to object for good, drawn with fewer and slower bolts from their own budget.
func build(source_model: Node3D, seed: int, style := "lightning", standing := false) -> void:
	top_level = true
	if style != "lightning":
		_style = style
		if source_model != null:
			source_model.free()    # its lightning emitters must not show
		_look = STYLES.new()
		_look.setup(self, style, seed)
		_apply_tier()
		return
	if source_model != null:
		model = source_model
		add_child(model)
		for m in model.find_children("*", "MeshInstance3D", true, false):
			if (m as Node).get_script() != BOLT:
				(m as Node3D).visible = false
		for b in model.find_children("*", "MeshInstance3D", true, false):
			if (b as Node).get_script() == BOLT:
				bolts.append(b as MeshInstance3D)
	if bolts.is_empty():
		# A model with no lightning emitter, or none cached: one default bolt (blue-white).
		var c := {"sizemid": [0.1], "alphamid": [1.0], "lightningzigzag": [12.0], "lightningsubdiv": [2.0]}
		var bolt := LIGHTNING_FX.make({"branch_count": 3}, c, seed)
		if bolt != null:
			add_child(bolt)
			bolts.append(bolt)
	if standing:
		for extra in bolts.slice(STANDING_BOLTS):
			extra.free()
		bolts.resize(mini(bolts.size(), STANDING_BOLTS))
		for i in bolts.size():
			bolts[i].standing = true
			bolts[i].lit = i == 0
			bolts[i].fork_slots = BOLT.STANDING_FORKS
			bolts[i].crawl_enabled = false
	# A script beam is shown at every effects tier (the original draws it): tier 0 hides model
	# lightning, so a beam's bolts are switched on, take at least tier 1 and leave the
	# particle tier group (whose tier changes would hide them again).
	for bolt in bolts:
		bolt.remove_from_group("fx_particle_extras")
		bolt.set_on(true)
		# The modern bolt: white-hot core in a bloom, piecewise re-rolled channel, short-lived
		# forks, a light flashing with the strikes (from effects tier 2), an afterglow and arcs
		# crawling over the target.
		bolt.beam_mode = true
		bolt.light_tier = LIGHT_TIER
		bolt.bloom_k = 0.6
	_apply_tier()


func bolt_count() -> int:
	return bolts.size()


func ends() -> Array[Vector3]:
	return [_start, _end]


## Draws the beam from `a` to `b` (world metres).
func set_ends(a: Vector3, b: Vector3) -> void:
	_start = a
	_end = b
	if _look != null:
		position = a     # top level: the world position, in the tree or not
		_look.set_ends(a, b)
		for bolt in bolts:
			if is_instance_valid(bolt) and bolt.is_inside_tree():
				bolt.set_target(bolt.to_local(b))
		return
	global_position = a
	if bolts.is_empty():
		return
	# The model's emitter need not sit on its root: put the first bolt's origin on `a`.
	if bolts[0].is_inside_tree():
		global_position += a - bolts[0].global_position
	for bolt in bolts:
		if is_instance_valid(bolt) and bolt.is_inside_tree():
			bolt.set_target(bolt.to_local(b))


## Where a missed beam ends: a little beside `target`, seen from `from`.
static func miss_point(from: Vector3, target: Vector3, flip: bool) -> Vector3:
	var dir := target - from
	dir.y = 0.0
	var side := dir.cross(Vector3.UP)
	side = side.normalized() if side.length() > 0.001 else Vector3.RIGHT
	return target + side * (-MISS_SIDE if flip else MISS_SIDE) + Vector3(0.0, MISS_LIFT, 0.0)


## The point of a body for `body_part`: the creature model's hook node, else a height above the
## feet. `module` gives `get_entity_node(i)`; `cache` keeps hook lookups by node and name.
static func point(world: Object, module: Object, entity: int, body_part: int, cache: Dictionary) -> Vector3:
	var part := body_part if HOOKS.has(body_part) else BODY_CHEST
	var base: Vector3 = world.interpolated_position(entity)
	var node: Variant = null
	if module != null and module.has_method("get_entity_node"):
		node = module.get_entity_node(entity)
	if is_instance_valid(node) and node is Node3D and (node as Node3D).is_inside_tree():
		for wanted in HOOKS[part]:
			var hook := _find(node as Node3D, wanted, cache)
			if hook != null:
				return hook.global_position
	return base + (HEIGHTS[part] as Vector3)


static func _find(root: Node3D, wanted: String, cache: Dictionary) -> Node3D:
	var key := "%d:%s" % [root.get_instance_id(), wanted]
	# A miss is cached as `false`; a hit whose node has left the body since (a model swap: taken off, freed
	# later) is looked up again.
	if cache.has(key):
		var cached: Variant = cache[key]
		if typeof(cached) == TYPE_BOOL:
			return null
		if is_instance_valid(cached) and root.is_ancestor_of(cached):
			return cached
		cache.erase(key)
	var found: Node3D = null
	var stack: Array[Node] = [root]
	while not stack.is_empty() and found == null:
		var n: Node = stack.pop_back()
		if n is Node3D and String(n.name).to_lower() == wanted:
			found = n
		stack.append_array(n.get_children())
	cache[key] = found if found != null else false
	return found


## The hook node `wanted` (lowercase name) under a creature model, or null; `cache` keeps the
## lookups (as `point` does). For the effect models that hang on a body node (visual_fx.gd).
static func hook(root: Node3D, wanted: String, cache: Dictionary) -> Node3D:
	return _find(root, wanted, cache)
