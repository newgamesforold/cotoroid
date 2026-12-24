# SPDX-License-Identifier: GPL-3.0-or-later
#
# Head gear and lit lightsaber blades.
# Presentation only: the core says which model the
# head slot holds and whether an entity is in combat; nothing here decides an
# outcome.
#
# Head gear. A mask is hung on the head model's `gogglehook` (any case), in
# addition to the head (reone and KotOR.js do the same). The hook may have
# become a bone of the head's skeleton; both are searched. A head without the
# hook, an entity without a head, or a mask model the cache does not have, is
# skipped and counted (`stats`). The mask is rebuilt when the model name changes
# and removed when it empties. Its `visible` follows `entity_head_gear_hidden`
# (the conversation's head-gear flag).
#
# Blades. A held weapon whose AnimationPlayer has both `powerup` and
# `powerdown` is a lightsaber, recognised by its clips and never by name. A
# blade is lit while its wielder is in combat (our design; whether the original
# lights one outside combat is UNKNOWN): `powerup` plays on the
# rising edge, `powerdown` on the falling edge. A weapon built while the
# wielder is in either state starts at the end pose of that state (a seek to
# the end of `powerup` or of `powerdown`; the importer gives the 0-length
# `powered` and `off` clips a length of 0.001 s, and `powered` no tracks, so
# they are not used). An edge that comes mid-transition starts the opposite
# clip at the matching fraction, so the blade does not jump. The clips freeze
# while the clock is held, as the other loops do. The blade is part of the
# weapon node, so it hides with the weapon (a conversation).
#
# Modern blades (tier 1 and up, scripts/fx_combat_saber.gd): the `saber` mesh gets a white-hot core
# shader and a halo, the separate additive glow planes are hidden so the glow is drawn once, a swept
# trail (tier 2 and up) and one soft light (at most four blades at a time). Rebuilt when the tier
# changes, put back at tier 0.
#
# `module` below is scripts/module.gd; `source`, when set, answers the three
# gear queries in place of the module's world (the smoke test's seam).
extends RefCounted

const FIXUPS := preload("res://scripts/material_fixups.gd")
const ARMOUR_BODIES := preload("res://scripts/armour_bodies.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const FX_SABER := preload("res://scripts/fx_combat_saber.gd")

const HOOK := "gogglehook"
const POWER_UP := "powerup"
const POWER_DOWN := "powerdown"

# Stand-in for the world's gear queries (entity_head_gear_model,
# entity_head_gear_hidden, entity_weapon_ready); null means module.world.
var source: Object = null

# Counts for reports and tests. Head gear: `wanted` models asked for,
# `attached` built, `no_glb` the cache has no model, `no_hook` the head has no
# hook or the entity no head. Blades: distinct `sabers` seen, `powerups` and
# `powerdowns` started on an edge, `built_lit` and `built_dark` weapons that
# started at an end pose, `lit_seen` distinct sabers that were lit at some time.
var stats := {
	"wanted": 0,
	"attached": 0,
	"no_glb": 0,
	"no_hook": 0,
	"sabers": 0,
	"powerups": 0,
	"powerdowns": 0,
	"built_lit": 0,
	"built_dark": 0,
	"lit_seen": 0,
	"snapped": 0,
}

# Entity index -> the head gear model name last asked for ("" for none).
var _head_model := {}
# Entity index -> {"node": the mask's root, "holder": a BoneAttachment3D made for it or null}.
var _head_node := {}
# Entity index * 2 (+ 1 for the left hand) -> {"weapon": the weapon node's
# instance id, "player": its AnimationPlayer or null, "lit": -1 not yet
# posed, 0 dark, 1 lit, "from_hold": the clip was paused by the clock hold,
# "ever_lit": bool}.
var _blades := {}
# Entity index -> true: the next blade edge of that wielder snaps to its end pose
# (SetLightsaberPowered with bShowTransition FALSE); consumed at that edge.
var _instant := {}
# The world this listens to for the Lightsaber presentation event (connected once).
var _listening: Object = null


# Forgets every entity (a module change or a restore: the nodes are gone).
func reset() -> void:
	_instant.clear()
	_head_model.clear()
	_head_node.clear()
	for key in _blades:
		FX_SABER.forget(_blades[key].get("fx", {}))
	_blades.clear()


# Forgets the head gear of entity `i` (its head was freed with a body swap, so
# the mask went with it). It is built again for the next head.
func forget_head(i: int) -> void:
	_head_model.erase(i)
	_head_node.erase(i)


# Applies the additive-glow material fix-ups to a node attached after the scene
# was built (scripts/material_fixups.gd runs once over the built scene only).
static func fix_materials(node: Node) -> void:
	if node != null:
		FIXUPS.apply(node)


# One frame for entity `i` of `module`: its head gear and the blades it holds.
func update(module: Node, i: int) -> void:
	_listen(module)
	_update_head_gear(module, i)
	_update_blades(module, i)


# Connects once to the world's step_events for the Lightsaber change's transition flag.
func _listen(module: Node) -> void:
	var world: Object = module.world
	if world == null or world == _listening or not world.has_signal("step_events"):
		return
	_listening = world
	world.step_events.connect(_on_step_events.bind(world), CONNECT_DEFERRED)


func _on_step_events(events_json: String, world: Object) -> void:
	var parsed: Variant = JSON.parse_string(events_json)
	if parsed is Array:
		ingest(parsed, world)


# Reads the Lightsaber presentation events of a step: a change without a transition marks the
# wielder's next edge instant, one with a transition clears the mark. A new module clears all.
func ingest(events: Array, world: Object) -> void:
	for event in events:
		if not event is Dictionary or event.is_empty():
			continue
		if event.has("ModuleChanged"):
			_instant.clear()
			continue
		var pres: Variant = event.get("Presentation")
		if not pres is Dictionary or not pres.get("change") is Dictionary:
			continue
		var change: Dictionary = pres["change"]
		var p: Variant = change.get("Lightsaber")
		if not p is Dictionary or not p.get("entity") is Dictionary:
			continue
		var id: Dictionary = p["entity"]
		var idx: int = world.entity_index_for_id(int(id.get("index", -1)), int(id.get("generation", 0)))
		if idx < 0:
			continue
		if bool(p.get("transition", true)):
			_instant.erase(idx)
		else:
			# The state the snap is for (1 lit, 0 dark), or -1 (the override was lifted:
			# the next edge, whichever way).
			_instant[idx] = (1 if bool(p.get("powered", false)) else 0) if bool(p.get("overridden", false)) else -1


func _source(module: Node) -> Object:
	return source if source != null else module.world


# ---------------------------------------------------------------- head gear

func _update_head_gear(module: Node, i: int) -> void:
	var src := _source(module)
	var wanted: String = src.entity_head_gear_model(i)
	if wanted != _head_model.get(i, ""):
		_remove_head_gear(i)
		_head_model[i] = wanted
		if wanted != "":
			stats["wanted"] += 1
			var built := _build_head_gear(module, i, wanted)
			if not built.is_empty():
				_head_node[i] = built
				stats["attached"] += 1
	var entry: Dictionary = _head_node.get(i, {})
	if entry.is_empty():
		return
	var node: Node3D = entry["node"]
	if not is_instance_valid(node):
		_head_node.erase(i)
		return
	var shown: bool = not src.entity_head_gear_hidden(i)
	if node.visible != shown:
		node.visible = shown


func _remove_head_gear(i: int) -> void:
	var entry: Dictionary = _head_node.get(i, {})
	_head_node.erase(i)
	if entry.is_empty():
		return
	for key in ["node", "holder"]:
		var n: Node = entry[key]
		if n != null and is_instance_valid(n):
			if n.get_parent() != null:
				n.get_parent().remove_child(n)
			n.queue_free()


# {"node", "holder"} of the mask built on the head of entity `i`, or {} when it
# is skipped (counted).
func _build_head_gear(module: Node, i: int, model: String) -> Dictionary:
	return _hang_on_head(module, _head_root(module, i), model)


# A mask `model` for the head of a body shown outside the scene (the inventory screen's model
# view), hung the way the scene hangs it. Counted in `stats` too. True when it was attached.
func attach_preview(module: Node, body: Node3D, model: String) -> bool:
	return not _hang_on_head(module, ARMOUR_BODIES.head_on(body), model).is_empty()


func _hang_on_head(module: Node, head: Node3D, model: String) -> Dictionary:
	if head == null:
		stats["no_hook"] += 1
		return {}
	var holder: Node3D = null
	var made: Node3D = null
	var hook: Node = module._find_node_ci(head, HOOK)
	if hook is Node3D:
		holder = hook
	else:
		# The importer may have turned the hook into a bone of the head skeleton.
		for skeleton in head.find_children("*", "Skeleton3D", true, false):
			for b in skeleton.get_bone_count():
				if skeleton.get_bone_name(b).to_lower() == HOOK:
					var attachment := BoneAttachment3D.new()
					attachment.name = "GogglesHook"
					skeleton.add_child(attachment)
					attachment.bone_name = skeleton.get_bone_name(b)
					holder = attachment
					made = attachment
					break
			if holder != null:
				break
	if holder == null:
		stats["no_hook"] += 1
		return {}
	var mask: Node3D = module._instance(model)
	if mask == null:
		stats["no_glb"] += 1
		if made != null:
			made.get_parent().remove_child(made)
			made.free()
		return {}
	holder.add_child(mask)
	# Attached after the scene was built: its materials miss the build-time pass.
	fix_materials(mask)
	return {"node": mask, "holder": made}


# The root of the head model built for entity `i`, or null when it has none.
func _head_root(module: Node, i: int) -> Node3D:
	if i >= module._head_players.size():
		return null
	var player: AnimationPlayer = module._head_players[i]
	if player != null and is_instance_valid(player):
		return player.get_parent() as Node3D
	# A head model with no clips has no AnimationPlayer: it is what hangs on the
	# body's headhook (the hook node, or the attachment made for a bone), the child
	# of the hook that the body model did not bring (the models hang their own neck there).
	var body: Node3D = module._nodes[i]
	if body == null:
		return null
	return ARMOUR_BODIES.head_on(body)


# ------------------------------------------------------------------- blades

func _update_blades(module: Node, i: int) -> void:
	var weapons := [module._right_weapon_node[i], module._left_weapon_node[i]]
	if weapons[0] == null and weapons[1] == null:
		_drop_blade(i * 2)
		_drop_blade(i * 2 + 1)
		return
	var lit := false
	var held := false
	var queried := false
	for side in 2:
		var weapon: Node3D = weapons[side]
		var key := i * 2 + side
		if weapon == null or not is_instance_valid(weapon):
			_drop_blade(key)
			continue
		var blade: Dictionary = _blades.get(key, {})
		if blade.is_empty() or blade["weapon"] != weapon.get_instance_id():
			FX_SABER.forget(blade.get("fx", {}))
			blade = {"weapon": weapon.get_instance_id(), "player": _saber_player(weapon), "lit": -1, "from_hold": false, "ever_lit": false, "fx": {}, "fx_version": -1}
			_blades[key] = blade
			if blade["player"] != null:
				stats["sabers"] += 1
		if blade["player"] != null:
			if not queried:
				# Asked once, and only for an entity that holds a saber.
				lit = _lit(module, i)
				held = module.world.entity_anim_is_held(i)
				queried = true
			_drive_blade(blade, lit, held, i)
			_style_blade(module, blade, weapon, lit, held)


# The AnimationPlayer of `weapon` when it has both blade clips, else null.
func _saber_player(weapon: Node) -> AnimationPlayer:
	for p in weapon.find_children("*", "AnimationPlayer", true, false):
		var player := p as AnimationPlayer
		if player.has_animation(POWER_UP) and player.has_animation(POWER_DOWN):
			return player
	return null


# Whether entity `i`'s blade should be lit: a script's override when there is one, else in combat
# or drawn by the player (the action bar's key, X).
func _lit(module: Node, i: int) -> bool:
	var src := _source(module)
	var ov: int = src.entity_saber_override(i) if src.has_method("entity_saber_override") else -1
	if ov >= 0:
		return ov == 1
	return src.entity_weapon_ready(i)


func _drive_blade(blade: Dictionary, lit: bool, held: bool, entity: int = -1) -> void:
	var player: AnimationPlayer = blade["player"]
	var want := 1 if lit else 0
	var clip := POWER_UP if lit else POWER_DOWN
	if blade["lit"] == -1:
		# Built in this state: the end pose, not the transition.
		player.play(clip, 0.0)
		player.seek(player.get_animation(clip).length, true)
		player.pause()
		blade["lit"] = want
		blade["from_hold"] = false
		stats["built_lit" if lit else "built_dark"] += 1
	elif blade["lit"] == want and _instant.get(entity, -1) == want:
		# Already in the state the snap was for: nothing to snap, so the flag must not
		# make a later, unrelated edge instant.
		_instant.erase(entity)
	elif blade["lit"] != want:
		if _instant.has(entity) and int(_instant[entity]) in [-1, want]:
			# Shown without a transition: straight to the end pose.
			_instant.erase(entity)
			player.play(clip, 0.0)
			player.seek(player.get_animation(clip).length, true)
			player.pause()
			blade["lit"] = want
			blade["from_hold"] = false
			stats["snapped"] += 1
			if lit and not blade["ever_lit"]:
				blade["ever_lit"] = true
				stats["lit_seen"] += 1
			return
		# An edge. A transition still running is reversed at the matching
		# fraction; otherwise the clip starts from its first frame.
		var start := 0.0
		var assigned := player.assigned_animation
		if assigned != "" and assigned != clip and (player.is_playing() or blade["from_hold"]):
			var other := player.get_animation(assigned)
			if other.length > 0.0 and player.current_animation_position < other.length:
				start = (1.0 - player.current_animation_position / other.length) * player.get_animation(clip).length
		player.play(clip, 0.0)
		player.seek(start, true)
		blade["lit"] = want
		blade["from_hold"] = false
		stats["powerups" if lit else "powerdowns"] += 1
	if lit and not blade["ever_lit"]:
		blade["ever_lit"] = true
		stats["lit_seen"] += 1
	# While the clock is held the clip freezes where it is, and goes on from
	# there on release.
	if held:
		if player.is_playing():
			player.pause()
			blade["from_hold"] = true
	elif blade["from_hold"]:
		blade["from_hold"] = false
		if not player.is_playing() and player.current_animation_position < player.current_animation_length:
			player.play()


# Forgets the blade record at `key`, giving back its light (the weapon went with its entity).
# The colour of the blade entity `i` holds in its main hand (`left` false) or off hand, or null when
# it holds no lightsaber there: the drawn blade's own colour when it has one, else read from the model.
func blade_colour(module: Node, i: int, left: bool) -> Variant:
	var weapon: Node3D = module.get_entity_weapon_node(i, left)
	if weapon == null or not is_instance_valid(weapon):
		return null
	var fx: Dictionary = (_blades.get(i * 2 + (1 if left else 0), {}) as Dictionary).get("fx", {})
	if not fx.is_empty() and fx.get("weapon") == weapon:
		return fx.colour
	return FX_SABER.weapon_colour(weapon)


func _drop_blade(key: int) -> void:
	if _blades.has(key):
		FX_SABER.forget(_blades[key].get("fx", {}))
		_blades.erase(key)


# The modern drawing of the blade (scripts/fx_combat_saber.gd) at tier 1 and up: built when the
# blade first shows, rebuilt when the tier changes (the Graphics page applies live), put back
# at tier 0, and driven every frame from the wielder's state.
func _style_blade(module: Node, blade: Dictionary, weapon: Node3D, lit: bool, held: bool) -> void:
	var wanted := MODERN_FX.at_least(MODERN_FX.LOW)
	var fx: Dictionary = blade["fx"]
	if not fx.is_empty() and (not wanted or int(blade["fx_version"]) != MODERN_FX.version):
		FX_SABER.detach(fx)
		fx = {}
		blade["fx"] = fx
		blade["fx_version"] = -1
	if wanted and fx.is_empty() and int(blade["fx_version"]) != MODERN_FX.version:
		fx = FX_SABER.attach(weapon)
		blade["fx"] = fx
		blade["fx_version"] = MODERN_FX.version
	if not fx.is_empty():
		FX_SABER.update(fx, lit, module.get_process_delta_time(), held)
