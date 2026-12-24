# SPDX-License-Identifier: GPL-3.0-or-later
#
# A body that fades out instead of vanishing (ADR-0025 amendment 6).
# The core removes a dead creature 60 s after its death (`FadeOut` with no hold, then
# `EntityDestroyed`) and module.gd hides its node from then on. This
# leaves a detached copy of the node where it lay and fades the copy's meshes to see-through over
# FADE_SECONDS, then frees it. Presentation only: the core never reads it, the copy has no
# collision, no click box, no label and no halo (a halo the body had when it went is taken off the
# copy), and the original node (which module.gd keeps by index) is untouched. A creature whose
# appearance delays its removal (`destroyobjectdelay`, no `FadeOut`) is faded the same way when
# it goes, if it was a corpse the frame before. A creature a script removed while alive, and every
# creature of a module left behind, is not faded.
# A script's `DestroyObject` without `bNoFade` (presentation change `FadeOut`, same step as the
# `EntityDestroyed`) gets the same treatment whether the object was alive or dead: the copy stays
# fully visible for `hold_ticks` (`fDelayUntilFade`) and then fades. A body that is both is faded
# once.
# A body bag is an ordinary new placeable at the body's spot: it is seen and clickable at once,
# under the fading body (the 30 s held copy that stood in for it is gone, section 389).
#
# Like pass_fade.gd it sets `GeometryInstance3D.transparency`, so it does not touch materials.
#
# Modern effects (group D): at effects tier 1 and up (scripts/modern_fx.gd) a mesh of the copy
# whose materials all can take it dissolves (shaders/fx_surface_dissolve.gdshader, a faint
# glow on the edge) over the same FADE_SECONDS instead of going transparent. The stand-in
# materials are surface overrides of the copy's own MeshInstance3D, so the original node and the
# shared meshes are untouched. A mesh that cannot (a material with more than a plain diffuse
# texture, a shader material, a non-mesh geometry node), and every mesh at tier 0, keep the
# transparency fade.
extends RefCounted

## Seconds the copy takes to go from opaque to gone.
const FADE_SECONDS := 1.5

const PASS_FADE := preload("res://scripts/pass_fade.gd")
const PICK_HALO := preload("res://scripts/pick_halo.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const DISSOLVE := preload("res://scripts/fx_surface_dissolve.gd")

# Entity index -> whether the entity was a corpse at the last update.
var _was_dead := {}
# Fading copies: each { "node": Node3D, "start": float (transparency it began at), "age": float,
# "hold": float (seconds still fully visible) }.
var _fading := []
# Entity index -> seconds to hold, for a `FadeOut` event whose entity has not been seen to go yet.
var _pending := {}
# Entity indexes whose copy was made by either path and who have not been alive since.
var _done := {}
var _world: Object = null

const TICK_HZ := 60.0


## Listens to the adapter's `step_events` for `FadeOut` presentation changes.
func setup(world: Object) -> void:
	_world = world
	if world != null and world.has_signal("step_events"):
		world.step_events.connect(_on_step_events, CONNECT_DEFERRED)


func _on_step_events(events_json: String) -> void:
	var parsed: Variant = JSON.parse_string(events_json)
	if parsed is Array:
		ingest(parsed)


## Notes the `FadeOut` changes among `events` (decoded `CoreEvent`s).
func ingest(events: Array) -> void:
	for event in events:
		if not event is Dictionary or event.is_empty():
			continue
		var kind: String = event.keys()[0]
		if kind != "Presentation" or not event[kind] is Dictionary:
			continue
		var change: Variant = event[kind].get("change")
		if not change is Dictionary or not change.has("FadeOut"):
			continue
		var p: Variant = change["FadeOut"]
		if not p is Dictionary or _world == null:
			continue
		var id: Variant = p.get("entity", {})
		if not id is Dictionary:
			continue
		var i := int(_world.entity_index_for_id(int(id.get("index", -1)), int(id.get("generation", -1))))
		if i >= 0 and not _done.has(i):
			_pending[i] = float(p.get("hold_ticks", 0)) / TICK_HZ


## Transparency (0 opaque .. 1 gone) after `age` seconds of a fade that began at `start`.
static func transparency_at(start: float, age: float) -> float:
	return clampf(start + (1.0 - start) * age / FADE_SECONDS, 0.0, 1.0)


## Call once per frame after module.gd has updated the entity nodes. `world` is the adapter,
## `nodes` the entity holders by index (module.gd's `_nodes`).
func update(world: Object, nodes: Array, delta: float, markers := PackedByteArray()) -> void:
	for i in nodes.size():
		# `markers[i]` set: a waypoint, trigger or the like, which never dies; only a script's fade
		# can concern it.
		if i < markers.size() and markers[i] != 0 and not _pending.has(i):
			continue
		var alive: bool = world.entity_alive(i)
		var was_dead: bool = _was_dead.get(i, false)
		_was_dead[i] = alive and world.entity_dead(i)
		if alive:
			_done.erase(i)
			continue
		if _done.has(i):
			_pending.erase(i)
			continue
		if _pending.has(i):
			# A script's fade or a body's removal, for a body or a living thing alike.
			begin(nodes[i], float(_pending[i]))
			_pending.erase(i)
			_done[i] = true
		elif was_dead:
			begin(nodes[i], 0.0)
			_done[i] = true
	_advance(0.0 if bool(world.clock_held()) else delta)


## Leaves a fading copy of `holder` where it stands. Returns the copy, or null when there is
## nothing to copy.
func begin(holder: Node3D, hold := 0.0) -> Node3D:
	if holder == null or not is_instance_valid(holder) or holder.get_parent() == null:
		return null
	var copy: Node3D = holder.duplicate()
	var parent := holder.get_parent()
	parent.add_child(copy)
	copy.global_transform = holder.global_transform
	copy.visible = true
	# `duplicate` carries the hover halo over (overlays and their meta) when the cursor was on the
	# body as it went; module.gd takes it off the original only, so the copy gives it back here.
	if copy.has_meta(PICK_HALO.SHAPE_META):
		copy.remove_meta(PICK_HALO.SHAPE_META)
	PICK_HALO.set_halo(copy, false)
	for node in copy.find_children("*", "MeshInstance3D", true, false):
		var mi := node as MeshInstance3D
		if mi.material_overlay != null and (mi.material_overlay == PICK_HALO.halo_material() or mi.material_overlay == PICK_HALO.glow_material()):
			mi.material_overlay = null
	# Keep the model only: no labels, halo markers or debug dots, and nothing that plays.
	for node in copy.find_children("*", "", true, false):
		if node is Label3D or node is CollisionObject3D or (node is GeometryInstance3D and not PASS_FADE.fades(node)):
			node.queue_free()
		elif node is AnimationPlayer:
			(node as AnimationPlayer).pause()
	var start := 0.0
	for node in copy.find_children("*", "GeometryInstance3D", true, false):
		start = maxf(start, (node as GeometryInstance3D).transparency)
	var dissolving := []
	var fading := []
	var dissolve_on := MODERN_FX.at_least(MODERN_FX.LOW)
	for node in copy.find_children("*", "GeometryInstance3D", true, false):
		if not PASS_FADE.fades(node):
			continue
		if dissolve_on and node is MeshInstance3D and DISSOLVE.apply(node as MeshInstance3D):
			dissolving.append(node)
		else:
			fading.append(node)
	_fading.append({"node": copy, "start": start, "age": 0.0, "hold": maxf(hold, 0.0), "dissolve": dissolving, "fade": fading})
	return copy


## Forgets everything (a module change: the fading copies go with the old scene).
func reset() -> void:
	_was_dead.clear()
	_pending.clear()
	_done.clear()
	_fading.clear()


## How many copies are fading now.
func fading_count() -> int:
	return _fading.size()


func _advance(delta: float) -> void:
	var keep := []
	for entry in _fading:
		var node: Node3D = entry["node"]
		if node == null or not is_instance_valid(node):
			continue
		var step := delta
		if float(entry.get("hold", 0.0)) > 0.0:
			var used := minf(step, float(entry["hold"]))
			entry["hold"] = float(entry["hold"]) - used
			step -= used
		entry["age"] = float(entry["age"]) + step
		var value := transparency_at(float(entry["start"]), float(entry["age"]))
		if value >= 1.0:
			node.queue_free()
			continue
		for mesh in entry["fade"]:
			if is_instance_valid(mesh):
				(mesh as GeometryInstance3D).transparency = value
		for mesh in entry["dissolve"]:
			if is_instance_valid(mesh):
				DISSOLVE.set_progress(mesh as GeometryInstance3D, value)
		keep.append(entry)
	_fading = keep
