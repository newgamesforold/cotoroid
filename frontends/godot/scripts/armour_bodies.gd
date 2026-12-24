# SPDX-License-Identifier: GPL-3.0-or-later
#
# Armour bodies. The armour a creature wears
# changes its body model and its body texture. Presentation only: the core says
# which body model (`entity_body_model`, "" = the descriptor's own, which is
# `entity_model`) and which texture (`entity_body_texture`, "" = the model's own
# textures) a creature shows now; nothing here decides an outcome.
#
# Build. `build` returns the body model of an entity as it should be shown at
# once (so an entity that already wears armour at the load never flashes its
# naked body). A body model the cache does not have falls back to the
# descriptor's model (counted).
#
# The head is the child of the old `headhook` that the body model did not bring
# (the models hang their own neck there: see `head_on`).
#
# Poll. `update` compares the two answers with what is shown, every frame and
# only for creatures and the player; a change swaps the body in place: the
# entity node and its transform stay, the head, the weapons (and the mask, which
# hangs on the head) are moved to the new body's hooks rather than rebuilt, the
# body's clip and phase carry over when the new model has the clip (otherwise
# the animation state restarts on the next update), and the ambient and
# material hooks run on the new meshes (the new model goes through the same
# `module._instance` as every model). A head or weapon whose hook the new body
# lacks is dropped and counted.
#
# Texture. A non-empty texture replaces the albedo of every textured surface of
# the BODY model (not the head, weapons or mask: they are attached after). The
# texture is `textures/<resref>.png` beside the `models/` folder of the cache,
# loaded once per resref. Each entity gets its own copies of the materials it
# changes (as surface overrides), so the creatures that share the model are
# not touched. A StandardMaterial3D copy keeps everything else (lightmap,
# roughness, transparency); a ShaderMaterial copy (area_lighting.gd's room
# shader or surface.gdshader) sets its `albedo_tex` uniform and is registered
# with the lighting (`adopt_material`) so the lighting mode and the surface
# level still reach it. An additive glow surface and a surface without a
# diffuse texture are left alone (counted). A texture the cache lacks keeps the
# model's own (counted).
#
# Dark-side faces. `entity_head_texture` names the texture the head shows at the
# creature's alignment ("" = the head's own). `update_head` puts it on the head's
# main texture (a mesh of the head that uses another texture keeps it) in place,
# as per-entity copies like the body's, and takes it off again when the alignment
# rises; a head hung on later (after a disguise) is dressed on the next look.
#
# `--bodies=0|1` (default 1): 0 shows every creature with its descriptor's
# model and textures, as before (for comparing).
#
# `module` is scripts/module.gd (or a stand-in with the same members, as in
# smoke/armour_bodies.gd); `source`, when set, answers the two queries in place
# of the module's world.
extends RefCounted

const CLIP_SHARE := preload("res://scripts/clip_share.gd")
const FIXUPS := preload("res://scripts/material_fixups.gd")
const CACHE_TEXTURES := preload("res://scripts/cache_textures.gd")

const ALBEDO_UNIFORM := "albedo_tex"

# `--bodies=0` switches the whole feature off.
var enabled := true
# Stand-in for the world's two body queries; null means module.world.
var source: Object = null

# Counts for reports and tests.
#   entities_changed: distinct entities that showed a body model or texture other
#     than the descriptor's (at the build or after a swap)
#   built_changed: entities built already wearing armour (no visible swap)
#   swaps: bodies replaced in place after the build
#   textured: body models given a texture; texture_surfaces: surfaces changed
#   missing_models / missing_textures: asked for, not in the cache (fell back)
#   texture_fallbacks: textures used under the same name with the last two digits 01
#   skipped_additive / skipped_untextured: surfaces left alone
#   no_surface: a texture was loaded but no surface took it
#   dark_heads: heads given a dark-side face (a change of stage counts again)
#   dropped_heads / dropped_weapons: the new body had no hook for them
var stats := {
	"entities_changed": 0,
	"built_changed": 0,
	"swaps": 0,
	"textured": 0,
	"texture_surfaces": 0,
	"missing_models": 0,
	"missing_textures": 0,
	"texture_fallbacks": 0,
	"skipped_additive": 0,
	"skipped_untextured": 0,
	"no_surface": 0,
	"dropped_heads": 0,
	"dropped_weapons": 0,
	"dark_heads": 0,
}

# Entity index -> the {model, texture} last asked for.
var _shown := {}
# Entity index -> the {model, texture} the body really has ("" texture: none applied).
var _applied := {}
# Entity index -> the body model's root node.
var _roots := {}
# Entities that are never polled (not a creature or the player, or the feature is off).
var _skip := {}
# Entity index -> the ShaderMaterial copies registered with the lighting.
var _copies := {}
# Entity index -> {"texture", "head": the head node, "restore": [[mesh, surface, override before]],
# "copies": the ShaderMaterial copies registered with the lighting} of a head with a dark-side face.
var _heads := {}
# Texture file -> Texture2D of the textures this node has been given (the loader, cache_textures.gd,
# owns the loading and the cache).
var _textures := {}
var _changed := {}


# Reads `--bodies=0|1`. Returns true when `arg` was one.
func parse_arg(arg: String) -> bool:
	if not arg.begins_with("--bodies="):
		return false
	var value := arg.substr(9)
	if value == "0":
		enabled = false
	elif value == "1":
		enabled = true
	else:
		printerr("unknown --bodies value: %s" % value)
	return true


# Forgets every entity (a module change or a restore: the nodes are gone). The
# texture cache stays.
func reset(module: Node = null) -> void:
	var lighting: Object = module.get("lighting") if module != null else null
	if lighting != null:
		var all: Array = []
		for i in _copies:
			all.append_array(_copies[i])
		for i in _heads:
			all.append_array(_heads[i].copies)
		if not all.is_empty():
			lighting.release_materials(all)
	_shown.clear()
	_applied.clear()
	_roots.clear()
	_skip.clear()
	_copies.clear()
	_heads.clear()
	_changed.clear()


# One line for the HUD.
func text() -> String:
	return "bodies %s: changed %d (built %d, swapped %d), textured %d (%d surfaces), missing: models %d, textures %d (fallback to 01: %d); skipped: additive %d, untextured %d, no surface %d; dropped: heads %d, weapons %d; dark faces %d" % [
		"on" if enabled else "off", stats.entities_changed, stats.built_changed, stats.swaps, stats.textured,
		stats.texture_surfaces, stats.missing_models, stats.missing_textures, stats.texture_fallbacks, stats.skipped_additive,
		stats.skipped_untextured, stats.no_surface, stats.dropped_heads, stats.dropped_weapons, stats.dark_heads,
	]


func _source(module: Node) -> Object:
	return source if source != null else module.world


static func _has_queries(src: Object) -> bool:
	return src != null and src.has_method("entity_body_model") and src.has_method("entity_body_texture")


# What entity `i` should show now: {"model", "texture"} (both "" when the feature
# is off, the world cannot say, or there is no armour).
func wanted(module: Node, i: int) -> Dictionary:
	var src := _source(module)
	if not enabled or not _has_queries(src):
		return {"model": "", "texture": "", "headless": false}
	return {"model": String(src.entity_body_model(i)), "texture": String(src.entity_body_texture(i)), "headless": src.has_method("entity_head_hidden") and bool(src.entity_head_hidden(i))}


# ---------------------------------------------------------------- hooks

static func find_ci(root: Node, wanted_name: String) -> Node:
	var stack: Array[Node] = [root]
	while not stack.is_empty():
		var n: Node = stack.pop_back()
		if String(n.name).to_lower() == wanted_name:
			return n
		stack.append_array(n.get_children())
	return null


# The node a model hangs on at hook `hook_name` (lowercase) of `body`: the hook
# node, or a BoneAttachment3D made for the bone of that name (the importer may
# have turned the hook into a bone). Null when the body has neither.
static func hook_holder(body: Node, hook_name: String, attach_name: String) -> Node3D:
	var hook := find_ci(body, hook_name)
	if hook is Node3D:
		return hook
	for skeleton in body.find_children("*", "Skeleton3D", true, false):
		for b in skeleton.get_bone_count():
			if skeleton.get_bone_name(b).to_lower() == hook_name:
				var attachment := BoneAttachment3D.new()
				attachment.name = attach_name
				skeleton.add_child(attachment)
				attachment.bone_name = skeleton.get_bone_name(b)
				return attachment
	return null


# What a body model's `headhook` already holds when it is made. The models
# hang their own neck there (a `necklwr_g` mesh node), so what hangs on the hook
# later (the head model, `module._attach_head`) cannot be told from it by its
# position: `mark_body` tags the model's own children of the hook, and
# `head_on` returns the one that is not tagged (a swap used to
# take the first child, the neck, and left the head to be freed with the old
# body).
const BODY_PART := "cotoroid_body_part"


# Tags the children `body` has on its `headhook` as its own. Called on every body
# model as it is made, before anything is attached.
static func mark_body(body: Node) -> void:
	var hook := find_ci(body, "headhook")
	if hook == null:
		return
	for child in hook.get_children():
		child.set_meta(BODY_PART, true)


# The head model hanging on `body`'s `headhook`: the child of the hook that the
# body model did not bring. Null when there is none.
static func head_on(body: Node) -> Node3D:
	var hook := find_ci(body, "headhook")
	if hook == null:
		return null
	for child in hook.get_children():
		if child is Node3D and not child.has_meta(BODY_PART) and not child.is_queued_for_deletion():
			return child
	return null


# ---------------------------------------------------------------- build

# The body model of entity `i` (kind `kind`) as it should be shown now, or null
# when the cache has none. The caller adds it to the entity's node.
func build(module: Node, i: int, kind: String) -> Node3D:
	var base: String = module.world.entity_model(i)
	if not enabled or (kind != "creature" and kind != "player") or not _has_queries(_source(module)):
		_skip[i] = true
		var plain: Node3D = module._instance(base)
		if plain != null:
			mark_body(plain)
		return plain
	var want := wanted(module, i)
	var made := _make(module, i, want)
	_shown[i] = want
	if made.is_empty():
		return null
	_applied[i] = {"model": made.model, "texture": made.texture}
	_roots[i] = made.node
	_adopt(module, i, made)
	if made.model != base or made.texture != "":
		_note_changed(i)
		stats.built_changed += 1
	return made.node


## The body model entity `i` really shows (its armour's, or the descriptor's model when this
## class did not build it or the armour's model is missing). Stunt variants are converted for
## this model: a variant of another body keys nodes the shown one does not have.
func shown_model(module: Node, i: int) -> String:
	var applied: Dictionary = _applied.get(i, {})
	var model: String = applied.get("model", "")
	return model if model != "" else String(module.world.entity_model(i))


func _note_changed(i: int) -> void:
	if not _changed.has(i):
		_changed[i] = true
		stats.entities_changed += 1


# Instances the body for `want` with its texture applied, not yet in the tree:
# {"node", "model", "texture", "copies": [[copy, original]]}, or {} when not even
# the descriptor's model is in the cache.
func _make(module: Node, i: int, want: Dictionary) -> Dictionary:
	var base: String = module.world.entity_model(i)
	var used := base
	var node: Node3D = null
	if want.model != "" and want.model != base:
		node = module._instance(want.model)
		if node != null:
			used = want.model
		else:
			stats.missing_models += 1
	if node == null:
		node = module._instance(base)
	if node == null:
		return {}
	# A model first built now misses the build-time pass over the module.
	FIXUPS.apply(node)
	mark_body(node)
	var out := {"node": node, "model": used, "texture": "", "copies": []}
	if want.texture != "":
		_dress(module.world, node, want.texture, used, base, out)
	return out


# A body for entity `i` to show outside the scene (the inventory screen's model view): the
# armour it wears now, or `model` / `texture` when given (a preview of armour in the pack).
# Not registered with the lighting and not counted as a swap; the caller owns the node.
func preview(module: Node, i: int, model := "", texture := "") -> Node3D:
	var want := wanted(module, i)
	if model != "":
		want = {"model": model, "texture": texture}
	var made := _make(module, i, want)
	return made.get("node") as Node3D


# Gives the body model `root` (outside any scene, with no entity) the body texture `resref`, found
# beside the GLB of `model` (or of `base` when that is not in the cache) through `world.model_path`.
# The copies are not registered with any lighting. Returns true when a surface took the texture.
# Used by creature_model.gd `build_body`.
func dress_preview(world: Object, root: Node3D, resref: String, model: String, base: String) -> bool:
	var out := {"texture": "", "copies": []}
	_dress(world, root, resref, model, base, out)
	return out.texture != ""


# Registers the ShaderMaterial copies of an accepted body with the lighting.
func _adopt(module: Node, i: int, made: Dictionary) -> void:
	var lighting: Object = module.get("lighting")
	var list: Array = []
	for pair in made.copies:
		list.append(pair[0])
		if lighting != null:
			lighting.adopt_material(pair[0], pair[1])
	if not list.is_empty():
		_copies[i] = list


func _release(module: Node, i: int) -> void:
	var list: Array = _copies.get(i, [])
	_copies.erase(i)
	var lighting: Object = module.get("lighting")
	if lighting != null and not list.is_empty():
		lighting.release_materials(list)


# ---------------------------------------------------------------- texture

# `textures/<resref>` (.dds or .png by the cache version; cache_textures.gd) of the cache that `model`'s glb sits in, loaded once; when
# it is missing, the same name with its last two digits replaced by `01`.
func _texture(world: Object, resref: String, model: String, base: String) -> Texture2D:
	var glb: String = world.model_path(model)
	if glb == "":
		glb = world.model_path(base)
	if glb == "" or resref == "":
		return null
	var dir := glb.get_base_dir().get_base_dir().path_join("textures")
	var name := resref.to_lower()
	var tex := CACHE_TEXTURES.texture_in(dir, name, true, true)
	if tex != null:
		_textures[CACHE_TEXTURES.path_in(dir, name)] = tex
		return tex
	# The core's fallback: the same name with its last two digits replaced by 01.
	var n := name.length()
	if n >= 2 and name.substr(n - 2).is_valid_int() and name.substr(n - 2) != "01":
		tex = CACHE_TEXTURES.texture_in(dir, name.substr(0, n - 2) + "01", true, true)
		if tex != null:
			_textures[CACHE_TEXTURES.path_in(dir, name.substr(0, n - 2) + "01")] = tex
			stats.texture_fallbacks += 1
	return tex


static func _is_additive(material: Material) -> bool:
	var extras: Variant = material.get_meta("extras") if material.has_meta("extras") else null
	var kotor: Variant = extras.get("kotor", null) if extras is Dictionary else null
	return kotor is Dictionary and kotor.get("blending", "") == "additive"


# A copy of `material` with `tex` as its diffuse texture, or null when it is
# not one that has one.
static func _retextured(material: Material, tex: Texture2D) -> Material:
	var copy: Material = null
	if material is StandardMaterial3D:
		if (material as StandardMaterial3D).albedo_texture == null:
			return null
		var std := material.duplicate() as StandardMaterial3D
		std.albedo_texture = tex
		copy = std
	elif material is ShaderMaterial:
		var shader_material := material as ShaderMaterial
		if shader_material.shader == null or shader_material.get_shader_parameter(ALBEDO_UNIFORM) == null:
			return null
		var shaded := material.duplicate() as ShaderMaterial
		shaded.set_shader_parameter(ALBEDO_UNIFORM, tex)
		copy = shaded
	else:
		return null
	# Keep the converter's data (the camera collision and the lighting tell additive glows by it).
	for key in material.get_meta_list():
		copy.set_meta(key, material.get_meta(key))
	return copy


# Gives the textured surfaces of the body model `root` the texture `resref`
# (as per-entity surface overrides). Fills `out.texture` and `out.copies`.
func _dress(world: Object, root: Node3D, resref: String, model: String, base: String, out: Dictionary) -> void:
	var tex := _texture(world, resref, model, base)
	if tex == null:
		stats.missing_textures += 1
		return
	var made := {}
	var surfaces := 0
	for found in root.find_children("*", "MeshInstance3D", true, false):
		var mesh_instance := found as MeshInstance3D
		if mesh_instance.mesh == null:
			continue
		for s in mesh_instance.mesh.get_surface_count():
			var material := mesh_instance.get_active_material(s)
			if material == null:
				continue
			if _is_additive(material):
				stats.skipped_additive += 1
				continue
			var copy: Material = made.get(material)
			if copy == null:
				copy = _retextured(material, tex)
				if copy == null:
					stats.skipped_untextured += 1
					continue
				made[material] = copy
				if copy is ShaderMaterial:
					out.copies.append([copy, material])
			mesh_instance.set_surface_override_material(s, copy)
			surfaces += 1
	if surfaces == 0:
		stats.no_surface += 1
		return
	out.texture = resref
	stats.textured += 1
	stats.texture_surfaces += surfaces


# ---------------------------------------------------------------- dark-side faces

# The diffuse texture of `material`, or null.
static func _albedo_of(material: Material) -> Texture2D:
	if material is StandardMaterial3D:
		return (material as StandardMaterial3D).albedo_texture
	if material is ShaderMaterial and (material as ShaderMaterial).shader != null:
		return (material as ShaderMaterial).get_shader_parameter(ALBEDO_UNIFORM) as Texture2D
	return null


# Gives the head model `head` the texture `tex` wherever it uses its main one (the texture most of
# its surfaces have). A mask hung on the head is left out. Returns {"restore", "copies"}:
# what to put back, and [[copy, original]] of the ShaderMaterials.
static func dress_head(head: Node3D, tex: Texture2D) -> Dictionary:
	var out := {"restore": [], "copies": []}
	var goggles := find_ci(head, "gogglehook")
	var uses := {}
	var surfaces: Array = []
	for found in head.find_children("*", "MeshInstance3D", true, false):
		var mesh_instance := found as MeshInstance3D
		if mesh_instance.mesh == null or (goggles != null and goggles.is_ancestor_of(mesh_instance)):
			continue
		for s in mesh_instance.mesh.get_surface_count():
			var material := mesh_instance.get_active_material(s)
			var own := _albedo_of(material)
			if own == null or _is_additive(material):
				continue
			uses[own] = int(uses.get(own, 0)) + 1
			surfaces.append([mesh_instance, s, material, own])
	var main: Texture2D = null
	for own in uses:
		if main == null or uses[own] > uses[main]:
			main = own
	var made := {}
	for entry in surfaces:
		if entry[3] != main:
			continue
		var material: Material = entry[2]
		if not made.has(material):
			made[material] = _retextured(material, tex)
			if made[material] is ShaderMaterial:
				out.copies.append([made[material], material])
		var mesh_instance: MeshInstance3D = entry[0]
		out.restore.append([mesh_instance, entry[1], mesh_instance.get_surface_override_material(entry[1])])
		mesh_instance.set_surface_override_material(entry[1], made[material])
	return out


func _head_texture_wanted(module: Node, i: int) -> String:
	var src := _source(module)
	if not enabled or src == null or not src.has_method("entity_head_texture"):
		return ""
	return String(src.entity_head_texture(i))


# The face entity `i` shows follows its alignment. Cheap while nothing changes.
func update_head(module: Node, i: int) -> void:
	var want := _head_texture_wanted(module, i)
	var shown: Dictionary = _heads.get(i, {})
	if shown.is_empty() and want == "":
		return
	var alive := not shown.is_empty() and is_instance_valid(shown.head)
	if alive and shown.texture == want:
		return
	var root: Node3D = _roots.get(i, null)
	var head: Node3D = null
	var tex: Texture2D = null
	if want != "" and root != null and is_instance_valid(root):
		head = head_on(root)
		if head != null:
			tex = _texture(module.world, want, String(module.world.entity_head(i)), String(module.world.entity_model(i)))
	# A dark texture the cache lacks keeps the one shown before.
	if head != null and tex == null and alive and not shown.restore.is_empty():
		shown.texture = want
		stats.missing_textures += 1
		return
	if not shown.is_empty():
		if alive:
			for entry in shown.restore:
				if is_instance_valid(entry[0]):
					(entry[0] as MeshInstance3D).set_surface_override_material(entry[1], entry[2])
		var lighting: Object = module.get("lighting")
		if lighting != null and not shown.copies.is_empty():
			lighting.release_materials(shown.copies)
		_heads.erase(i)
	if head == null:
		return
	# Remembered even when the cache lacks the texture: the head keeps its own and is not asked again.
	var entry := {"texture": want, "head": head, "restore": [], "copies": []}
	_heads[i] = entry
	if tex == null:
		stats.missing_textures += 1
		return
	var dressed := dress_head(head, tex)
	entry.restore = dressed.restore
	for pair in dressed.copies:
		entry.copies.append(pair[0])
		if module.get("lighting") != null:
			module.lighting.adopt_material(pair[0], pair[1])
	stats.dark_heads += 1


# The same face on a body outside the scene (`preview`), once its head is on.
func dress_head_preview(module: Node, i: int, body: Node3D) -> void:
	var want := _head_texture_wanted(module, i)
	if want != "":
		dress_preview_head(module.world, body, want, String(module.world.entity_head(i)))


# Gives the head on `body` (no entity, no scene) the texture `resref` of the cache `head_model`
# sits in. Returns true when it did.
func dress_preview_head(world: Object, body: Node3D, resref: String, head_model: String) -> bool:
	var head := head_on(body)
	var tex := _texture(world, resref, head_model, head_model) if head != null else null
	return tex != null and not dress_head(head, tex).restore.is_empty()


# ---------------------------------------------------------------- poll and swap

# One frame for entity `i` of `module`: swaps its body when the armour changed, and gives the head
# the face of its alignment.
func update(module: Node, i: int) -> void:
	if _skip.has(i) or not _shown.has(i):
		return
	_update_body(module, i)
	update_head(module, i)


func _update_body(module: Node, i: int) -> void:
	var want := wanted(module, i)
	var shown: Dictionary = _shown[i]
	if shown.model == want.model and shown.texture == want.texture:
		return
	_swap(module, i, want)


func _swap(module: Node, i: int, want: Dictionary) -> void:
	_shown[i] = want
	var old: Node3D = _roots.get(i, null)
	if old == null or not is_instance_valid(old) or i >= module._nodes.size() or module._nodes[i] == null:
		return
	var made := _make(module, i, want)
	if made.is_empty():
		return
	var applied: Dictionary = _applied.get(i, {})
	# A texture the cache lacks (a dark one) keeps the one shown before on the same body model.
	if want.texture != "" and made.texture == "" and applied.get("texture", "") != "" and made.model == applied.get("model", ""):
		made.node.free()
		return
	if made.model == applied.get("model", "") and made.texture == applied.get("texture", ""):
		# What was wanted is what is shown (a model or texture the cache lacks).
		made.node.free()
		return
	var holder: Node3D = module._nodes[i]
	var old_player: AnimationPlayer = module._body_players[i]
	var carried := _capture(old_player)
	# Found before the head and the weapons are attached: they have players too.
	var new_player: AnimationPlayer = null
	var players: Array = made.node.find_children("*", "AnimationPlayer", true, false)
	if not players.is_empty():
		new_player = players[0] as AnimationPlayer

	# The head (and the mask on it) and the weapons move to the new body's hooks.
	# A disguise whose model brings its own head drops the separate one;
	# a body that has a headhook and shows no disguise brings it back.
	var headless: bool = bool(want.get("headless", false)) and made.model == want.model
	var head := head_on(old)
	if head != null:
		head.get_parent().remove_child(head)
		var new_hook := hook_holder(made.node, "headhook", "HeadHook") if not headless else null
		if new_hook != null:
			new_hook.add_child(head)
		else:
			head.free()
			module._head_players[i] = null
			if not headless:
				stats.dropped_heads += 1
			module._gear.forget_head(i)
	elif not headless and module._head_players[i] == null and module.world.has_method("entity_head"):
		var head_name := String(module.world.entity_head(i))
		if head_name != "" and find_ci(made.node, "headhook") != null:
			module._head_players[i] = module._attach_head(made.node, head_name)
			module._gear.forget_head(i)
	for left in [false, true]:
		var nodes: Array = module._left_weapon_node if left else module._right_weapon_node
		var models: Array = module._left_weapon_model if left else module._right_weapon_model
		var weapon: Node3D = nodes[i]
		if weapon == null or not is_instance_valid(weapon) or weapon.get_parent() == null:
			continue
		weapon.get_parent().remove_child(weapon)
		var hook_name := "lhand" if left else "rhand"
		var new_holder := hook_holder(made.node, hook_name, hook_name.capitalize())
		if new_holder != null:
			new_holder.add_child(weapon)
		else:
			weapon.free()
			nodes[i] = null
			models[i] = ""
			stats.dropped_weapons += 1

	holder.add_child(made.node)
	holder.move_child(made.node, old.get_index())
	holder.remove_child(old)
	var emitters: Array = module._emitter_roots
	for k in range(emitters.size() - 1, -1, -1):
		if emitters[k]["root"] == old:
			emitters.remove_at(k)
	if old_player != null:
		module._cut_next.erase(old_player.get_instance_id())
	old.queue_free()
	_release(module, i)
	module._body_players[i] = new_player
	# The staged actor's stunt clips lived on the old player.
	module._stunt_libs_loaded.erase(i)
	_restore(module, i, new_player, carried)
	_roots[i] = made.node
	_applied[i] = {"model": made.model, "texture": made.texture}
	_adopt(module, i, made)
	_note_changed(i)
	stats.swaps += 1


# The clip state of a body player worth carrying to the new body's player.
func _capture(player: AnimationPlayer) -> Dictionary:
	if player == null or not is_instance_valid(player) or player.assigned_animation == "":
		return {}
	var anim := player.get_animation(player.assigned_animation)
	return {
		"clip": CLIP_SHARE.clip_name(player.assigned_animation),
		"position": player.current_animation_position,
		"speed": player.speed_scale,
		"playing": player.is_playing(),
		"loop_mode": anim.loop_mode if anim != null else Animation.LOOP_NONE,
	}


# Puts the new player on the clip and phase the old one was at. When it cannot
# (no clip of that name, no player), the module's animation state for the entity
# restarts on the next update.
func _restore(module: Node, i: int, player: AnimationPlayer, carried: Dictionary) -> void:
	if player == null or carried.is_empty() or not player.has_animation(carried.clip):
		module._playing_serial[i] = -1
		module._playing_body_clip[i] = ""
		module._playing_locomotion[i] = false
		return
	var anim := player.get_animation(carried.clip)
	player.play(CLIP_SHARE.for_looping(player, carried.clip, carried.loop_mode != Animation.LOOP_NONE), 0.0)
	player.speed_scale = carried.speed
	player.seek(minf(carried.position, anim.length if anim != null else carried.position), true)
	if not carried.playing:
		player.pause()
