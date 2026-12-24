# SPDX-License-Identifier: GPL-3.0-or-later
#
# Twins of a body's own meshes, shared by the looks drawn on a creature's skin: the status looks
# (scripts/status_look.gd, where this code started) and the Force aura of the effects redesign
# (scripts/fx_redesign/fx_body_aura.gd). Each visible ArrayMesh of the body gets a twin beside it
# (same mesh, skin and skeleton, so a skinned body moves it) with the look's material; the
# originals are not touched, so the hover halo's overlay and every other look on them stay as they
# were. A look never twins another look's twin (TWIN_METAS), nor a weapon the body holds: like the
# hex shield, a look on the body leaves the weapons in its hands out. When the
# body is rebuilt (an armour or disguise swap frees the old meshes) `sync` reports the pairs stale
# and the look makes them again.
#
# A twin list is an Array of [original MeshInstance3D, twin MeshInstance3D] pairs the look keeps.
extends RefCounted

const PICK_HALO := preload("res://scripts/pick_halo.gd")

## The metas that mark a twin made by a body look (prog_fx.gd, status_look.gd, fx_body_aura.gd).
const TWIN_METAS := ["shell_twin", "status_twin", "aura_twin"]
## The meta creature_model.gd `attach_to_hook` puts on a model held on a hand hook (a weapon).
const HELD_WEAPON_META := "held_weapon"
## `sync` result bits.
const STALE := 1
const SHOWN := 2


static func is_twin(mi: Node) -> bool:
	for m in TWIN_METAS:
		if mi.has_meta(m):
			return true
	return false


## True when `mi` is part of a weapon held by `body` (a node between them carries HELD_WEAPON_META).
static func in_held_weapon(mi: Node, body: Node) -> bool:
	var n := mi
	while n != null and n != body:
		if n.has_meta(HELD_WEAPON_META):
			return true
		n = n.get_parent()
	return false


## Makes a twin beside each visible ArrayMesh of `body` and appends the pairs to `twins`. The twin is
## named `twin_name`, carries the meta `meta` and draws with `material`. Returns the world top of the
## twinned meshes that are in the tree (-INF when none).
static func make(body: Node3D, material: Material, twin_name: String, meta: String, twins: Array) -> float:
	var top := -INF
	for mi in PICK_HALO.surface_meshes(body):
		if is_twin(mi) or mi.get_parent() == null or in_held_weapon(mi, body):
			continue
		if not (mi.mesh is ArrayMesh):
			continue
		var twin := MeshInstance3D.new()
		twin.name = twin_name
		twin.set_meta(meta, true)
		twin.mesh = mi.mesh
		twin.skin = mi.skin
		twin.skeleton = mi.skeleton
		twin.transform = mi.transform
		twin.layers = mi.layers
		twin.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		twin.material_override = material
		mi.get_parent().add_child(twin)
		twins.append([mi, twin])
		if mi.is_inside_tree():
			top = maxf(top, (mi.global_transform * mi.mesh.get_aabb()).end.y)
	return top


## Shows each twin when its original shows (`on` false hides them all). Returns STALE when a pair
## lost its original or its twin (the body was rebuilt), and SHOWN when any original is visible.
static func sync(twins: Array, on := true) -> int:
	var flags := 0
	for pair in twins:
		var original: Variant = pair[0]
		var twin: Variant = pair[1]
		if not (is_instance_valid(original) and is_instance_valid(twin)):
			flags |= STALE
			continue
		var vis: bool = (original as MeshInstance3D).is_visible_in_tree()
		(twin as MeshInstance3D).visible = vis and on
		if vis:
			flags |= SHOWN
	return flags


## Frees every twin and empties the list.
static func free_all(twins: Array) -> void:
	for pair in twins:
		var twin: Variant = pair[1]
		if is_instance_valid(twin):
			var node := twin as Node
			if node.get_parent() != null:
				node.get_parent().remove_child(node)
			node.free()
	twins.clear()
