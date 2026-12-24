# SPDX-License-Identifier: GPL-3.0-or-later
#
# The one place a creature's model is made from the asset cache. Presentation only.
#
# Shared steps (static, used by module.gd's `_instance`, `_attach_head` and `_attach_to_hook`,
# title_backdrop.gd's `_model` and this script's own loader):
# * `load_template`: the cached GLB through GLTFDocument, the emitters, the mesh effects and the
#   lighting's `process_model`, giving the template a model is copied from;
# * `copy_of`: a fresh copy of a template, which plays the template's clips (clip_share.gd; every clip
#   carries the model's transition time and has both a position and a rotation track per node);
# * `attach_head`: a head model on the body's `headhook` (KotOR bodies and heads are separate
#   models; ARMOUR_BODIES.head_on finds it again);
# * `attach_to_hook`: a held item (or any model) on a named hook.
#
# A body with no entity. `new()`, `setup(world, lighting)` and then `build_body(...)` make a
# body from a model, a texture and a head model alone, with the head attached and the hands
# filled: what character creation needs to preview an `appearance.2da` row. `world` is a
# CotoroidWorld with a content profile open (or anything with `model_path(resref)`); `lighting`
# is optional (an area_lighting.gd node: without it the materials stay as the converter wrote
# them, which is right for a lit preview). The caller owns the node `build_body` returns, and
# calls `free_templates` when it is done with the loader.
extends RefCounted

const EMITTERS := preload("res://scripts/emitters.gd")
const MESH_FX := preload("res://scripts/mesh_fx.gd")
const ROOM_LOOPS := preload("res://scripts/room_loops.gd")
const FIXUPS := preload("res://scripts/material_fixups.gd")
const ARMOUR_BODIES := preload("res://scripts/armour_bodies.gd")
const LOAD_PROFILE := preload("res://scripts/load_profile.gd")
const LENS_FLARES := preload("res://scripts/lens_flares.gd")
const AREA_LIGHTING := preload("res://scripts/area_lighting.gd")
const CLIP_SHARE := preload("res://scripts/clip_share.gd")

## The Animation meta key that holds a clip's MDL transition seconds.
const TRANSITION_META := "kotor_transition"
## Marks a model held on a hand hook (a weapon): body looks leave it out (body_twins.gd has the same name).
const HELD_WEAPON_META := "held_weapon"

## A library of at least this many clips is copied on the worker threads.
const PARALLEL_CLIPS := 8

## The CotoroidWorld (or stand-in) that answers `model_path`.
var world: Object = null
## An optional area_lighting.gd node whose `process_model` styles the materials.
var lighting: Object = null
## Emitter counts of the models loaded, as module.gd's `emitter_stats`.
var emitter_stats := {"emitters": 0, "drawn": 0, "skipped": 0}
## Head attach counts, as module.gd's `head_stats`.
var head_stats := {"wanted": 0, "attached": 0, "no_glb": 0, "no_hook": 0}

var _templates := {}
var _bodies := ARMOUR_BODIES.new()
var _transitions := {}


## Uses `world_` for `model_path` and `lighting_` (may be null) for `process_model`.
func setup(world_: Object, lighting_: Object = null) -> void:
	world = world_
	lighting = lighting_


# ---------------------------------------------------------------- shared steps

## The document-level `extras.kotor` of a converted model (empty when absent).
static func model_extras(state: GLTFState) -> Dictionary:
	var extras: Variant = state.get_json().get("extras", null)
	var kotor: Variant = extras.get("kotor", null) if extras is Dictionary else null
	return kotor if kotor is Dictionary else {}


## {animation name -> MDL transition seconds} from the glTF animations' extras.kotor.transition.
## Godot's importer drops animation extras, but GLTFState keeps the document JSON, so it is read
## from there. Empty for a file without them.
static func read_transitions(state: GLTFState) -> Dictionary:
	var out := {}
	var animations: Variant = state.get_json().get("animations", [])
	if not animations is Array:
		return out
	for a in animations:
		if not a is Dictionary or not a.has("name"):
			continue
		var extras: Variant = a.get("extras", {})
		var kotor: Variant = extras.get("kotor", {}) if extras is Dictionary else {}
		if kotor is Dictionary and kotor.has("transition"):
			out[String(a["name"])] = float(kotor["transition"])
	return out


## Loads the converted model at `path` as a template: {"node": Node3D or null, "transitions":
## {clip name -> seconds}}. With `moves` false its clips are never played (a room), so its
## sprites need not follow them. `lighting` (may be null) processes the materials and lights;
## `stats` (may be null) gets the emitter counts added. A model that `prefetched` holds (made by
## model_prefetch.gd on worker threads) is not parsed again.
static func load_template(path: String, lighting_: Object, moves: bool, stats: Variant) -> Dictionary:
	if path == "":
		return {"node": null, "transitions": {}}
	var parsed: Dictionary = prefetched.get(path, {})
	prefetched.erase(path)
	if parsed.is_empty():
		parsed = parse(path)
	return finish(parsed, lighting_, moves, stats)


## The models parsed ahead by model_prefetch.gd, by file path: `parse` results that
## `load_template` takes (once) instead of reading the file.
static var prefetched := {}


## Frees the prefetched models nothing asked for; returns how many. Call when the scene is built.
static func drop_prefetched() -> int:
	var n := 0
	for parsed in prefetched.values():
		var node: Node = parsed["node"]
		if node != null:
			node.free()
		n += 1
	prefetched.clear()
	return n


## Frees the prefetched models of `paths` that nothing took (a door prefetch the leader walked
## away from); returns how many.
static func drop_prefetched_paths(paths: PackedStringArray) -> int:
	var n := 0
	for path in paths:
		var parsed: Dictionary = prefetched.get(path, {})
		if parsed.is_empty():
			continue
		prefetched.erase(path)
		var node: Node = parsed["node"]
		if node != null:
			node.free()
		n += 1
	return n


## How much of a `parse` is done once its file is read, and once its scene is made (the rest is the
## clip copies), as measured over the models of three saves.
const PARSE_APPENDED := 0.45
const PARSE_GENERATED := 0.7


## The part of `load_template` that touches nothing shared: the glTF document of the GLB at `path`
## made into a node tree (not in a scene) and what the document says besides it. Safe on a worker
## thread (model_prefetch.gd). {"path", "node" (null when the file does not load), "transitions",
## "tracks", "detonations", "mesh_tracks", "extras", "kib", "append_us", "generate_us"}.
## `tell` (if given) is called with how much is done (0 to 1) after each step, on this thread.
static func parse(path: String, tell := Callable()) -> Dictionary:
	var out := {"path": path, "node": null, "transitions": {}, "append_us": 0, "generate_us": 0, "kib": 0}
	var doc := GLTFDocument.new()
	var state := GLTFState.new()
	var timed := LOAD_PROFILE.on
	var t0 := Time.get_ticks_usec()
	if timed:
		out["kib"] = FileAccess.get_file_as_bytes(path).size() / 1024
		t0 = Time.get_ticks_usec()
	if doc.append_from_file(path, state) != OK:
		return out
	var t1 := Time.get_ticks_usec()
	if tell.is_valid():
		tell.call(PARSE_APPENDED)
	var node := doc.generate_scene(state)
	out["append_us"] = t1 - t0
	out["generate_us"] = Time.get_ticks_usec() - t1
	if node == null:
		return out
	out["node"] = node
	out["transitions"] = read_transitions(state)
	out["tracks"] = EMITTERS.read_tracks(state)
	out["detonations"] = EMITTERS.read_detonations(state)
	out["mesh_tracks"] = MESH_FX.read_tracks(state)
	out["extras"] = model_extras(state)
	if tell.is_valid():
		tell.call(PARSE_GENERATED)
	share_clips(node, out["transitions"])
	return out


## Stunt variant GLBs parsed (ahead on worker threads by model_prefetch.gd, or when staging first
## asked for one), by file path: `parse_stunt` results that `stunt_library` makes actors' libraries
## from. Kept until `drop_stunts` (a module change), so a second actor of the same body and stunt
## does not parse again.
static var stunt_prefetched := {}


## Forgets the parsed stunt variants (the clips they hold are freed with their last reference).
static func drop_stunts() -> void:
	stunt_prefetched.clear()


## The animation side of a stunt variant GLB (ADR-0033), which nothing about an actor changes:
## {"path", "ok", "clips": {clip name -> Animation, with its transition time as meta}, "ready":
## [{clip name -> Animation} ...]}. `ready` holds `copies` sets of clip copies made ahead, which
## `stunt_library` takes one at a time (the clips of a set are shaped to one actor, so each actor
## needs its own). The glTF scene is only a carrier and is freed here. Worker-thread safe where
## `parse` is (windowed; the renderer's tables are not safe headless).
static func parse_stunt(path: String, copies := 0) -> Dictionary:
	var out := {"path": path, "ok": false, "clips": {}, "ready": []}
	if path == "":
		return out
	var doc := GLTFDocument.new()
	var state := GLTFState.new()
	if doc.append_from_file(path, state) != OK:
		return out
	var inst := doc.generate_scene(state)
	if inst == null:
		return out
	var transitions := read_transitions(state)
	var players := inst.find_children("*", "AnimationPlayer", true, false)
	if players.is_empty():
		inst.free()
		return out
	var source_player: AnimationPlayer = players[0] as AnimationPlayer
	var clips: Dictionary = out["clips"]
	for lib_name in source_player.get_animation_library_list():
		var orig_lib: AnimationLibrary = source_player.get_animation_library(lib_name)
		if orig_lib == null:
			continue
		for anim_name in orig_lib.get_animation_list():
			var orig_anim: Animation = orig_lib.get_animation(anim_name)
			if orig_anim == null:
				continue
			# The clip itself outlives the freed scene (a Resource is reference counted); nothing
			# changes it, copies are made from it.
			if transitions.has(anim_name):
				orig_anim.set_meta(TRANSITION_META, transitions[anim_name])
			clips[anim_name] = orig_anim
	inst.free()
	out["ok"] = true
	for c in copies:
		out["ready"].append(clone_clips(clips, false))
	return out


## {clip name -> copy} of `clips` (`clone_clip`); with `parallel` a set of `PARALLEL_CLIPS` clips or
## more is copied by the worker threads while this waits.
static func clone_clips(clips: Dictionary, parallel: bool) -> Dictionary:
	var names := clips.keys()
	var made: Array = []
	made.resize(names.size())
	var one := func(k: int) -> void:
		made[k] = clone_clip(clips[names[k]])
	if parallel and names.size() >= PARALLEL_CLIPS:
		var group := WorkerThreadPool.add_group_task(one, names.size(), -1, true, "Copying stunt clips")
		WorkerThreadPool.wait_for_group_task_completion(group)
	else:
		for k in names.size():
			one.call(k)
	var out := {}
	for k in names.size():
		out[names[k]] = made[k]
	return out


## The "stunts" animation library of one actor from a `parse_stunt` result: its own copy of each
## clip, without the tracks that resolve to nothing under `target_root` (may be null), and with a
## position and a rotation key for each Node3D track it lacks them for, taken from `target_root`'s
## node (so the mixer never defaults an unkeyed component to zero). Main thread: it reads the
## actor's nodes, which are in the scene.
static func stunt_library(parsed: Dictionary, target_root: Node3D) -> AnimationLibrary:
	var ready: Array = parsed["ready"]
	var picked: Dictionary = ready.pop_back() if not ready.is_empty() else clone_clips(parsed["clips"], true)
	var new_lib := AnimationLibrary.new()
	for anim_name in picked:
		var anim: Animation = picked[anim_name]
		if target_root != null:
			drop_unresolved_tracks(anim, target_root)
		var has_pos := {}
		var has_rot := {}
		for t in range(anim.get_track_count()):
			var p := String(anim.track_get_path(t))
			var tt := anim.track_get_type(t)
			if tt == Animation.TYPE_POSITION_3D:
				has_pos[p] = true
			elif tt == Animation.TYPE_ROTATION_3D:
				has_rot[p] = true
		for t in range(anim.get_track_count()):
			var p := String(anim.track_get_path(t))
			if ":" in p: # Skeleton bone track
				continue
			var target_node: Node3D = null
			if target_root != null:
				target_node = target_root.get_node_or_null(p) as Node3D
			if target_node == null:
				continue
			if not has_pos.get(p, false):
				var tr := anim.add_track(Animation.TYPE_POSITION_3D)
				anim.track_set_path(tr, p)
				anim.position_track_insert_key(tr, 0.0, target_node.position)
				has_pos[p] = true
			if not has_rot.get(p, false):
				var tr := anim.add_track(Animation.TYPE_ROTATION_3D)
				anim.track_set_path(tr, p)
				anim.rotation_track_insert_key(tr, 0.0, target_node.quaternion)
				has_rot[p] = true
		new_lib.add_animation(anim_name, anim)
	return new_lib


## The rest of `load_template`, on the main thread: the metadata, the emitters, the lighting's
## materials and the mesh effects of a `parse` result.
static func finish(parsed: Dictionary, lighting_: Object, moves: bool, stats: Variant) -> Dictionary:
	var node: Node3D = parsed["node"]
	var transitions: Dictionary = parsed["transitions"]
	var path: String = parsed["path"]
	if LOAD_PROFILE.on:
		LOAD_PROFILE.add(parsed["append_us"], "gltf_append")
		LOAD_PROFILE.add(parsed["generate_us"], "gltf_generate")
		LOAD_PROFILE.add_count("glb_kib", parsed["kib"])
		LOAD_PROFILE.models.append([path.get_file().get_basename(), parsed["kib"], parsed["append_us"] / 1000.0, parsed["generate_us"] / 1000.0, path])
	if node != null:
		var t0 := LOAD_PROFILE.begin()
		# The file the model came from, for the projectile and flash emitters' textures
		# (EMITTERS.fx_attach, called by combat_fx.gd).
		node.set_meta(EMITTERS.FX_META, path)
		# Clips' keyed emitter controllers (converter version 11), for apply and EMITTERS.update;
		# none in an older cache.
		node.set_meta(EMITTERS.TRACKS_META, parsed["tracks"])
		# The clips' `detonate` events, for the explosion emitters (scripts/detonation.gd).
		node.set_meta(EMITTERS.DETONATE_META, parsed["detonations"])
		node.set_meta(MESH_FX.TRACKS_META, parsed["mesh_tracks"])
		fit_keyed_lengths(node)
		LOAD_PROFILE.end("read_tracks", t0)
		t0 = LOAD_PROFILE.begin()
		var counted: Dictionary = EMITTERS.apply(node, path, moves)
		LOAD_PROFILE.end("emitters_apply", t0)
		if stats is Dictionary:
			for k in counted:
				stats[k] = int(stats.get(k, 0)) + int(counted[k])
		# Lightmapped materials, the model's fog setting and its light nodes.
		if lighting_ != null:
			t0 = LOAD_PROFILE.begin()
			lighting_.process_model(node, parsed["extras"])
			LOAD_PROFILE.end("process_model", t0)
		# Danglymeshes and the meshes a clip keys get shaders that can sway and glow.
		t0 = LOAD_PROFILE.begin()
		MESH_FX.prepare(node)
		LOAD_PROFILE.end("mesh_fx_prepare", t0)
		# Lens flares of lamps that carry flare textures: separate nodes, the lights are untouched.
		var flares: int = LENS_FLARES.attach(node)
		if stats is Dictionary and flares > 0:
			stats["lens_flares"] = int(stats.get("lens_flares", 0)) + flares
	return {"node": node, "transitions": transitions}


## A fresh copy of `template`. It plays the template's own clips, which every copy shares
## (clip_share.gd; `share_clips` prepared them), so a copy costs its nodes and no clips. With `own`
## its clip libraries are its own, for a copy that changes them (minigame_view.gd puts clips in and
## out of its libraries): the clips of a library are copied by the worker threads, one clip a task,
## while this waits.
static func copy_of(template: Node3D, own := false) -> Node3D:
	var inst: Node3D = template.duplicate() as Node3D
	if not own:
		return inst
	for found in inst.find_children("*", "AnimationPlayer", true, false):
		var player := found as AnimationPlayer
		for lib_name in player.get_animation_library_list():
			var library: AnimationLibrary = player.get_animation_library(lib_name)
			if library == null:
				continue
			player.remove_animation_library(lib_name)
			player.add_animation_library(lib_name, copy_library(library))
	return inst


## Makes the clips of `node` (a model just read) ready to be played by every copy of it: each gets
## its transition time (`transitions`) and the keys it lacks (`complete_clip`), and the libraries
## are marked shared. Touches nothing shared (worker thread).
static func share_clips(node: Node3D, transitions: Dictionary) -> void:
	for found in node.find_children("*", "AnimationPlayer", true, false):
		var player := found as AnimationPlayer
		var ap_root: Node = player.get_node_or_null(player.root_node)
		if ap_root == null:
			ap_root = node
		for lib_name in player.get_animation_library_list():
			var library: AnimationLibrary = player.get_animation_library(lib_name)
			if library == null:
				continue
			for clip in library.get_animation_list():
				complete_clip(library.get_animation(clip), clip, transitions, ap_root)
			library.set_meta(CLIP_SHARE.SHARED_META, true)


## Gives each clip of `inst` that keys glow, fade, light or emitter values the length the content
## states (`ROOM_LOOPS.fit_length`), so those values follow the clip to its end: a placeable's
## `on` or `damage` can reach Godot about 1 ms long.
static func fit_keyed_lengths(inst: Node3D) -> void:
	var keyed := {}
	for meta in [EMITTERS.TRACKS_META, MESH_FX.TRACKS_META]:
		if inst.has_meta(meta):
			for clip in inst.get_meta(meta):
				keyed[String(clip).to_lower()] = true
	if keyed.is_empty():
		return
	for found in inst.find_children("*", "AnimationPlayer", true, false):
		var player := found as AnimationPlayer
		for lib_name in player.get_animation_library_list():
			var library: AnimationLibrary = player.get_animation_library(lib_name)
			if library == null:
				continue
			for clip in library.get_animation_list():
				if keyed.has(String(clip).to_lower()):
					ROOM_LOOPS.fit_length(inst, library.get_animation(clip), String(clip))


## A copy of `library` (`clone_clip`), marked as no longer shared. A library of `PARALLEL_CLIPS` clips
## or more is copied by the worker threads while this waits.
static func copy_library(library: AnimationLibrary) -> AnimationLibrary:
	var names := library.get_animation_list()
	var copies: Array = []
	copies.resize(names.size())
	var one := func(k: int) -> void:
		copies[k] = clone_clip(library.get_animation(names[k]))
	if names.size() >= PARALLEL_CLIPS:
		var group := WorkerThreadPool.add_group_task(one, names.size(), -1, true, "Copying clips")
		WorkerThreadPool.wait_for_group_task_completion(group)
	else:
		for k in names.size():
			one.call(k)
	var new_lib: AnimationLibrary = AnimationLibrary.new()
	for k in names.size():
		new_lib.add_animation(names[k], copies[k])
	return new_lib


## A copy of `a` (`CLIP_SHARE.clone_clip`).
static func clone_clip(a: Animation) -> Animation:
	return CLIP_SHARE.clone_clip(a)


## Gives clip `anim` of a model its transition time and, for every non-bone Node3D track, both a
## position and a rotation key (of the nodes `ap_root` holds), so the AnimationMixer never defaults
## an unkeyed component to zero. The reserved constant lip pose clips keep the keys they have.
static func complete_clip(anim: Animation, anim_name: String, transitions: Dictionary, ap_root: Node) -> void:
	if anim == null:
		return
	if transitions.has(anim_name):
		anim.set_meta(TRANSITION_META, transitions[anim_name])
	# Reserved constant lip pose clips must not acquire importer-padded components.
	if anim_name.begins_with("__cotoroid_lip_pose_"):
		return
	# Ensure non-bone Node3D tracks have both position and rotation
	# so AnimationMixer never defaults an unkeyed transform component to (0,0,0).
	var has_pos := {}
	var has_rot := {}
	for t in range(anim.get_track_count()):
		var p := String(anim.track_get_path(t))
		var tt := anim.track_get_type(t)
		if tt == Animation.TYPE_POSITION_3D:
			has_pos[p] = true
		elif tt == Animation.TYPE_ROTATION_3D:
			has_rot[p] = true
	for t in range(anim.get_track_count()):
		var p := String(anim.track_get_path(t))
		if ":" in p: # Skeleton bone track, not Node3D
			continue
		var target_node: Node3D = ap_root.get_node_or_null(p) as Node3D
		if target_node == null:
			continue
		if not has_pos.get(p, false):
			var tr := anim.add_track(Animation.TYPE_POSITION_3D)
			anim.track_set_path(tr, p)
			anim.position_track_insert_key(tr, 0.0, target_node.position)
			has_pos[p] = true
		if not has_rot.get(p, false):
			var tr := anim.add_track(Animation.TYPE_ROTATION_3D)
			anim.track_set_path(tr, p)
			anim.rotation_track_insert_key(tr, 0.0, target_node.quaternion)
			has_rot[p] = true


## Removes the tracks of `anim` that do not resolve under `root`: a missing node, or a bone its
## Skeleton3D lacks. A stunt variant can key bones the actor's own model lacks (a head model has
## no finger bones); those tracks drive nothing, and the mixer warns about each one whenever it
## rebuilds its caches. Returns how many were removed.
static func drop_unresolved_tracks(anim: Animation, root: Node) -> int:
	var dropped := 0
	for t in range(anim.get_track_count() - 1, -1, -1):
		var path := anim.track_get_path(t)
		var node := root.get_node_or_null(NodePath(String(path.get_concatenated_names())))
		var bone_missing := node is Skeleton3D and path.get_subname_count() > 0 \
				and (node as Skeleton3D).find_bone(path.get_subname(0)) < 0
		if node == null or bone_missing:
			anim.remove_track(t)
			dropped += 1
	return dropped


## Sets the loop mode of `anim` only when it differs: setting it always emits `changed`, which
## makes every mixer playing it rebuild its track caches (and repeat its warnings), so a per-frame
## set cost a rebuild every frame (a cutscene at under 1 fps).
static func set_looping(anim: Animation, looping: bool) -> void:
	var mode := Animation.LOOP_LINEAR if looping else Animation.LOOP_NONE
	if anim.loop_mode != mode:
		anim.loop_mode = mode


## Attaches the head model `head_model` at the `headhook` of `body`. `loader` is a Callable that
## makes a fresh copy of a model by resref (a Node3D or null), such as module.gd's `_instance`.
## `stats` (may be null) counts wanted, attached, no_glb and no_hook. Presentation only: which
## creatures have a head, and which head, is decided by the core. Returns the head's
## AnimationPlayer or null.
static func attach_head(body: Node3D, head_model: String, loader: Callable, stats: Variant = null) -> AnimationPlayer:
	_count(stats, "wanted")
	var head: Node3D = loader.call(head_model)
	if head == null:
		_count(stats, "no_glb")
		return null
	var head_player: AnimationPlayer = null
	var players := head.find_children("*", "AnimationPlayer", true, false)
	if not players.is_empty():
		head_player = players[0] as AnimationPlayer
	# The hook node, or (the importer may have turned it into a bone of the body
	# skeleton) an attachment made for the bone.
	var holder := ARMOUR_BODIES.hook_holder(body, "headhook", "HeadHook")
	if holder != null:
		holder.add_child(head)
		_count(stats, "attached")
		return head_player
	head.free()
	_count(stats, "no_hook")
	return null


## Attaches `child_model` (made by `loader`) to the hook `hook_name` of `body` (a Node3D or a
## bone of its Skeleton3D). Null when the model or the hook is missing.
static func attach_to_hook(body: Node3D, hook_name: String, child_model: String, loader: Callable) -> Node3D:
	if child_model == "":
		return null
	var child: Node3D = loader.call(child_model)
	if child == null:
		return null
	var holder := ARMOUR_BODIES.hook_holder(body, hook_name.to_lower(), hook_name.capitalize())
	if holder != null:
		holder.add_child(child)
		# A held weapon: the looks drawn on the body leave it out (scripts/body_twins.gd `in_held_weapon`).
		if hook_name.to_lower() in ["rhand", "lhand"]:
			child.set_meta(HELD_WEAPON_META, true)
		FIXUPS.apply(child)
		return child
	child.free()
	return null


static func _count(stats: Variant, key: String) -> void:
	if stats is Dictionary:
		stats[key] = int(stats.get(key, 0)) + 1


# ---------------------------------------------------------------- a body with no entity

## A fresh copy of the converted model `model`, or null when the cache has none. The copy is
## cached as a template per loader; it has no emitter drivers (nothing here steps them).
func instance(model: String) -> Node3D:
	if model == "" or world == null:
		return null
	if not _templates.has(model):
		var path := String(world.call("model_path", model)) if world.has_method("model_path") else ""
		var loaded := load_template(path, lighting, true, emitter_stats)
		_templates[model] = loaded["node"]
		_transitions[model] = loaded["transitions"]
	var template: Node3D = _templates[model]
	if template == null:
		return null
	var inst := copy_of(template)
	EMITTERS.sync_visibility(inst)
	return inst


## Whether `model` is loaded here already (or known to have no file).
func has_template(model: String) -> bool:
	return _templates.has(model)


## A body for the preview of an appearance row, with no entity and no scene:
## * `body_model`: the body model resref (adapter: the `model` of `body_appearance_for`, which
##   the creation adapter returns); when the cache lacks it, `fallback_model` (the row's
##   `modela`) is tried; null when neither is there.
## * `texture`: the body texture resref (the `texture` of the same answer; "" keeps the model's
##   own). It is looked up as `textures/<resref>.png` beside the GLB, with the `01` fallback.
## * `head_model`: the head model resref (`heads.2da`/portrait row; "" for none), attached at
##   `headhook` through `attach_head`.
## * `hands`: {"right": model, "left": model} held items hung on `rhand` / `lhand`.
## * `head_texture`: the dark-side face of the head ("" for its own).
## The caller owns the node. Nothing touches a scene or the core.
func build_body(body_model: String, texture := "", head_model := "", fallback_model := "", hands := {}, head_texture := "") -> Node3D:
	var used := body_model
	var body := instance(body_model)
	if body == null and fallback_model != "":
		used = fallback_model
		body = instance(fallback_model)
	if body == null:
		return null
	FIXUPS.apply(body)
	ARMOUR_BODIES.mark_body(body)
	if texture != "":
		_bodies.dress_preview(world, body, texture, used, fallback_model if fallback_model != "" else used)
	var loader := Callable(self, "instance")
	if head_model != "":
		attach_head(body, head_model, loader, head_stats)
		if head_texture != "":
			_bodies.dress_preview_head(world, body, head_texture, head_model)
	var rw: String = hands.get("right", "")
	if rw != "" and rw != "-":
		attach_to_hook(body, "rhand", rw, loader)
	var lw: String = hands.get("left", "")
	if lw != "" and lw != "-":
		attach_to_hook(body, "lhand", lw, loader)
	return body


## Frees the cached templates. Bodies already built keep working.
func free_templates() -> void:
	for t in _templates.values():
		if t != null:
			t.free()
	_templates.clear()
	_transitions.clear()


## The lighting node a preview body is styled with (character creation, the party screen's fallback):
## the one already in the scene (the module's, or the title backdrop's when the creator is over the
## title), so a second one never sets the global shader values (key light, ambient) the first set;
## only when there is none (scratch_lighting) one of its own.
static func preview_lighting(host: Node) -> Node3D:
	if host.is_inside_tree():
		for found in host.get_tree().get_nodes_in_group(AREA_LIGHTING.GRAPHICS_GROUP):
			if is_instance_valid(found) and found is Node3D and (found as Node).has_method("process_model"):
				return found
	return scratch_lighting(host, null)


## A lighting node of its own for a host with no lighting in the scene: `host` gets a small SubViewport with its own 3D world, holding a
## camera, an Environment and an area_lighting.gd node set up with `world` (may be null). Its
## `process_model` then gives a body the modern surface materials, lightmaps and lights at the
## current effects tier, as the world's models get; the node joins the Graphics group, so the
## Graphics page's rows reach it. Free `holder` (the node's `get_parent()`) with the host.
static func scratch_lighting(host: Node, world_: Object = null) -> Node3D:
	var holder := SubViewport.new()
	holder.name = "PreviewLightingHolder"
	holder.own_world_3d = true
	holder.size = Vector2i(2, 2)
	holder.render_target_update_mode = SubViewport.UPDATE_DISABLED
	var camera := Camera3D.new()
	holder.add_child(camera)
	var env_node := WorldEnvironment.new()
	env_node.environment = Environment.new()
	holder.add_child(env_node)
	var node: Node3D = AREA_LIGHTING.new()
	node.name = "AreaLighting"
	holder.add_child(node)
	host.add_child(holder)
	node.setup(world_, camera, env_node)
	return node
