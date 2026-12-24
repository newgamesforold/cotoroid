# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke test of the armour bodies (scripts/armour_bodies.gd):
# a stand-in module and world with synthetic models built in code (a torso, a
# shader-material hand, an additive glow, hook nodes, clips) and textures written
# to user://; no game content. It tests the swap and the texture override:
#   - a creature built already wearing armour has the armour's body at once
#   - a change of armour swaps the body in place: the entity node and its
#     transform stay, the head (and its mask) and the weapon move to the new
#     body's hooks, the clip and phase carry over, the body player is the new one
#   - nothing is rebuilt while nothing changes
#   - a body texture replaces the albedo of the BODY model's surfaces only
#     (not the head, the mask or the weapon), as per-entity copies: another
#     creature that shares the model keeps its textures, the shared mesh is
#     untouched, other material properties are kept, an additive glow is left
#     alone, a ShaderMaterial copy sets `albedo_tex` and follows the lighting
#   - a missing texture keeps the one shown before (the model's own when none), a missing model keeps the
#     descriptor's, both counted
#   - the head (not the neck the model hangs on the same hook) survives every swap:
#     creature and player, with and without clips, armour on, off and to armour
#   - a head or weapon without a hook on the new body is dropped and counted
#   - shown_model (the body stunt variants are converted for) follows the body really shown
#   - a world without the two queries, and --bodies=0, are no-ops
# Prints ARMOUR_BODIES_SMOKE_OK.
extends Node

const ARMOUR_BODIES := preload("res://scripts/armour_bodies.gd")
const GEAR := preload("res://scripts/gear.gd")
const AREA_LIGHTING := preload("res://scripts/area_lighting.gd")
const DIR := "user://armour_bodies_smoke"

const HOOKS := ["headhook", "rhand", "lhand"]
# model -> {hooks, clips}. "missing" is not in the cache.
const MODELS := {
	"base": {"hooks": HOOKS, "clips": ["idle", "walk"]},
	"armour_a": {"hooks": HOOKS, "clips": ["idle", "walk"]},
	"armour_b": {"hooks": HOOKS, "clips": ["idle"]},
	"armour_noclip": {"hooks": HOOKS, "clips": ["other"]},
	"armour_nohook": {"hooks": ["rhand", "lhand"], "clips": ["idle", "walk"]},
	"armour_nohand": {"hooks": ["headhook"], "clips": ["idle", "walk"]},
}

var _failures := 0
var _camera: Camera3D
var _world_env: WorldEnvironment
var _shared := {}


# ---- the stand-in world ----

class FakeWorld extends RefCounted:
	var models := {}
	var bodies := {}
	var textures := {}
	var kinds := {}

	func entity_model(i: int) -> String:
		return models.get(i, "")

	func entity_kind(i: int) -> String:
		return kinds.get(i, "creature" if i != 9 else "door")

	func model_path(model: String) -> String:
		if model == "" or not model in MODELS_IN_CACHE:
			return ""
		return DIR + "/models/" + model + ".glb"

	func entity_body_model(i: int) -> String:
		return bodies.get(i, "")

	func entity_body_texture(i: int) -> String:
		return textures.get(i, "")

	var faces := {}

	func entity_head(_i: int) -> String:
		return "base"

	func entity_head_texture(i: int) -> String:
		return faces.get(i, "")


# A world that does not have the two queries (the Rust adapter before it had them).
class PlainWorld extends RefCounted:
	func entity_model(i: int) -> String:
		return "base"

	func entity_kind(_i: int) -> String:
		return "creature"

	func model_path(model: String) -> String:
		return DIR + "/models/" + model + ".glb"


class FakeGear extends RefCounted:
	var forgotten: Array = []

	func forget_head(i: int) -> void:
		forgotten.append(i)


const MODELS_IN_CACHE := ["base", "armour_a", "armour_b", "armour_noclip", "armour_nohook", "armour_nohand"]


# The members of scripts/module.gd that the armour bodies use.
class FakeModule extends Node3D:
	var world: Object
	var lighting: Node = null
	var test: Node
	var _nodes: Array = []
	var _body_players: Array = []
	var _head_players: Array = []
	var _left_weapon_node: Array = []
	var _right_weapon_node: Array = []
	var _left_weapon_model: Array = []
	var _right_weapon_model: Array = []
	var _emitter_roots: Array = []
	var _cut_next := {}
	var _stunt_libs_loaded := {}
	var _playing_serial: Array = []
	var _playing_body_clip: Array = []
	var _playing_locomotion: Array = []
	var _gear := FakeGear.new()
	var instances := 0

	func _instance(model: String, _sprites := true, _moves := true) -> Node3D:
		var node: Node3D = test._build_model(model)
		if node != null:
			instances += 1
		return node


func _ready() -> void:
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("armour_bodies_smoke FAIL: %s" % what)


# ---- synthetic models ----

func _png(resref: String, color: Color) -> void:
	var image := Image.create(4, 4, false, Image.FORMAT_RGBA8)
	image.fill(color)
	image.save_png("%s/textures/%s.png" % [DIR, resref])


func _std_texture(color: Color) -> ImageTexture:
	var image := Image.create(4, 4, false, Image.FORMAT_RGBA8)
	image.fill(color)
	return ImageTexture.create_from_image(image)


func _quad() -> ArrayMesh:
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = PackedVector3Array([Vector3(0, 0, 0), Vector3(1, 0, 0), Vector3(0, 0, 1)])
	arrays[Mesh.ARRAY_NORMAL] = PackedVector3Array([Vector3.UP, Vector3.UP, Vector3.UP])
	arrays[Mesh.ARRAY_TEX_UV] = PackedVector2Array([Vector2(0, 0), Vector2(1, 0), Vector2(0, 1)])
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	return mesh


# The shared pieces of a model (what a template shares between its instances).
func _parts(model: String) -> Dictionary:
	if _shared.has(model):
		return _shared[model]
	var torso := StandardMaterial3D.new()
	torso.albedo_texture = _std_texture(Color(0, 1, 0, 1))
	torso.roughness = 0.37
	torso.ao_enabled = true
	torso.ao_texture = _std_texture(Color(0.5, 0.5, 0.5, 1))
	torso.set_meta("extras", {"kotor": {"bitmap": model}})
	var glow := StandardMaterial3D.new()
	glow.albedo_texture = _std_texture(Color(1, 1, 0, 1))
	glow.set_meta("extras", {"kotor": {"blending": "additive"}})
	var bare := StandardMaterial3D.new()
	bare.albedo_color = Color(0.2, 0.2, 0.2, 1)
	var shader := Shader.new()
	shader.code = "shader_type spatial;\nuniform sampler2D albedo_tex : source_color;\nuniform vec4 albedo_color : source_color = vec4(1.0);\nuniform float classic = 0.0;\nvoid fragment() { ALBEDO = texture(albedo_tex, UV).rgb * albedo_color.rgb; }\n"
	var hand := ShaderMaterial.new()
	hand.shader = shader
	hand.set_shader_parameter("albedo_tex", _std_texture(Color(0, 0, 1, 1)))
	hand.set_shader_parameter("albedo_color", Color(0.5, 0.6, 0.7, 1))
	hand.set_meta("extras", {"kotor": {"bitmap": "hands"}})
	var out := {"torso": torso, "glow": glow, "bare": bare, "hand": hand, "mesh_torso": _quad(), "mesh_hand": _quad(), "mesh_glow": _quad(), "mesh_bare": _quad()}
	_shared[model] = out
	return out


func _mesh_node(node_name: String, mesh: ArrayMesh, material: Material) -> MeshInstance3D:
	mesh.surface_set_material(0, material)
	var n := MeshInstance3D.new()
	n.name = node_name
	n.mesh = mesh
	return n


func _build_model(model: String) -> Node3D:
	if not MODELS.has(model):
		return null
	var cfg: Dictionary = MODELS[model]
	var parts := _parts(model)
	var root := Node3D.new()
	root.name = "Body"
	root.set_meta("model", model)
	for hook in cfg.hooks:
		var h := Node3D.new()
		h.name = hook.to_upper()
		root.add_child(h)
		if hook == "headhook":
			# The models hang their own neck on the head hook; the head is added after it.
			var neck := MeshInstance3D.new()
			neck.name = "necklwr_g"
			neck.mesh = _quad()
			h.add_child(neck)
	root.add_child(_mesh_node("torso", parts.mesh_torso, parts.torso))
	root.add_child(_mesh_node("hands", parts.mesh_hand, parts.hand))
	root.add_child(_mesh_node("glow", parts.mesh_glow, parts.glow))
	root.add_child(_mesh_node("bare", parts.mesh_bare, parts.bare))
	var player := AnimationPlayer.new()
	player.name = "AnimationPlayer"
	var lib := AnimationLibrary.new()
	for clip in cfg.clips:
		var anim := Animation.new()
		anim.length = 2.0
		anim.loop_mode = Animation.LOOP_LINEAR if clip == "idle" else Animation.LOOP_NONE
		lib.add_animation(clip, anim)
	player.add_animation_library("", lib)
	root.add_child(player)
	return root


# A head with a mesh and a gogglehook that holds a mask, and a weapon.
func _head() -> Node3D:
	var head := Node3D.new()
	head.name = "Head"
	head.add_child(_mesh_node("headmesh", _quad(), _head_material()))
	var goggles := Node3D.new()
	goggles.name = "gogglehook"
	var mask := Node3D.new()
	mask.name = "Mask"
	mask.add_child(_mesh_node("maskmesh", _quad(), _head_material()))
	goggles.add_child(mask)
	head.add_child(goggles)
	var player := AnimationPlayer.new()
	player.name = "AnimationPlayer"
	head.add_child(player)
	return head


func _head_material() -> StandardMaterial3D:
	var m := StandardMaterial3D.new()
	m.albedo_texture = _std_texture(Color(1, 0.5, 0, 1))
	return m


func _weapon() -> Node3D:
	var w := Node3D.new()
	w.name = "Weapon"
	w.add_child(_mesh_node("weaponmesh", _quad(), _head_material()))
	return w


# ---- the stand-in entity build (module._build_entity in short) ----

func _new_module(world: Object, with_lighting: Node = null) -> FakeModule:
	var module := FakeModule.new()
	module.test = self
	module.world = world
	module.lighting = with_lighting
	add_child(module)
	return module


func _entity(module: FakeModule, bodies, i: int, with_head_player := true) -> Node3D:
	var holder := Node3D.new()
	holder.position = Vector3(1.0 + i, 0.0, 2.0)
	holder.rotation.y = 0.5
	var body: Node3D = bodies.build(module, i, module.world.entity_kind(i))
	var player: AnimationPlayer = null
	if body != null:
		holder.add_child(body)
		var players := body.find_children("*", "AnimationPlayer", true, false)
		player = players[0] if not players.is_empty() else null
	var head_player: AnimationPlayer = null
	if body != null:
		var head := _head()
		head_player = head.get_node("AnimationPlayer")
		if not with_head_player:
			head_player = null
			head.get_node("AnimationPlayer").free()
		ARMOUR_BODIES.hook_holder(body, "headhook", "HeadHook").add_child(head)
	holder.add_child(Label3D.new())
	module.add_child(holder)
	module._nodes.append(holder)
	module._body_players.append(player)
	module._head_players.append(head_player)
	module._playing_serial.append(0)
	module._playing_body_clip.append("idle")
	module._playing_locomotion.append(false)
	var rw: Node3D = _weapon()
	ARMOUR_BODIES.hook_holder(body, "rhand", "Rhand").add_child(rw) if body != null else rw.free()
	module._right_weapon_node.append(rw if body != null else null)
	module._right_weapon_model.append("w_blade")
	module._left_weapon_node.append(null)
	module._left_weapon_model.append("")
	return holder


func _body_of(holder: Node3D) -> Node3D:
	return holder.get_child(0) as Node3D


func _surface_texture(mi: MeshInstance3D) -> Color:
	var m: Material = mi.get_active_material(0)
	var tex: Texture2D = null
	if m is StandardMaterial3D:
		tex = (m as StandardMaterial3D).albedo_texture
	elif m is ShaderMaterial:
		tex = (m as ShaderMaterial).get_shader_parameter("albedo_tex")
	return tex.get_image().get_pixel(0, 0) if tex != null else Color(0, 0, 0, 0)


func _is(c: Color, expected: Color) -> bool:
	return absf(c.r - expected.r) < 0.01 and absf(c.g - expected.g) < 0.01 and absf(c.b - expected.b) < 0.01 and absf(c.a - expected.a) < 0.01


# ---- the run ----

func _run() -> void:
	DirAccess.make_dir_recursive_absolute(ProjectSettings.globalize_path(DIR + "/textures"))
	DirAccess.make_dir_recursive_absolute(ProjectSettings.globalize_path(DIR + "/models"))
	_png("tex_red", Color(1, 0, 0, 1))
	_png("tex_cyan", Color(0, 1, 1, 1))
	_png("tex_fb01", Color(1, 0, 1, 1))
	_camera = Camera3D.new()
	_camera.current = true
	add_child(_camera)
	_world_env = WorldEnvironment.new()
	_world_env.environment = Environment.new()
	add_child(_world_env)

	await _run_args()
	await _run_main()
	await _run_heads()
	await _run_dark_faces()
	await _run_hooks()
	await _run_noop()

	if _failures == 0:
		print("ARMOUR_BODIES_SMOKE_OK")
		get_tree().quit(0)
	else:
		printerr("armour_bodies_smoke: %d failure(s)" % _failures)
		get_tree().quit(1)


func _run_args() -> void:
	var b := ARMOUR_BODIES.new()
	_check(b.enabled, "default on")
	_check(b.parse_arg("--bodies=0") and not b.enabled, "--bodies=0")
	_check(b.parse_arg("--bodies=1") and b.enabled, "--bodies=1")
	_check(not b.parse_arg("--surfaces=1"), "another option is not taken")


# A head shows the face of its alignment, in place, and gets its own back.
func _run_dark_faces() -> void:
	var world := FakeWorld.new()
	for i in 2:
		world.models[i] = "base"
	var module := _new_module(world)
	var bodies := ARMOUR_BODIES.new()
	var holders := [_entity(module, bodies, 0), _entity(module, bodies, 1)]
	for i in 2:
		bodies.update(module, i)
	var head := ARMOUR_BODIES.head_on(_body_of(holders[0]))
	var face: MeshInstance3D = head.get_node("headmesh")
	# A second mesh of the main texture and one with another texture.
	var hair := _mesh_node("hair", _quad(), face.mesh.surface_get_material(0))
	var tongue := _mesh_node("tongue", _quad(), _parts("base").torso)
	head.add_child(hair)
	head.add_child(tongue)
	var mask: MeshInstance3D = head.get_node("gogglehook/Mask/maskmesh")
	var own := Color(1, 0.5, 0, 1)
	var close := func(m: MeshInstance3D, c: Color) -> bool:
		var got := _surface_texture(m)
		return absf(got.r - c.r) < 0.02 and absf(got.g - c.g) < 0.02 and absf(got.b - c.b) < 0.02
	_check(close.call(face, own) and bodies.stats.dark_heads == 0, "dark face: none at first")
	world.faces[0] = "tex_red"
	bodies.update(module, 0)
	bodies.update(module, 1)
	_check(close.call(face, Color(1, 0, 0)) and close.call(hair, Color(1, 0, 0)), "dark face: on every mesh of the head's main texture")
	_check(close.call(tongue, Color(0, 1, 0)), "dark face: a mesh with another texture keeps it")
	_check(close.call(mask, own), "dark face: not on the mask")
	_check(_is(_surface_texture(_body_of(holders[0]).get_node("torso")), Color(0, 1, 0, 1)), "dark face: not on the body")
	_check(close.call(ARMOUR_BODIES.head_on(_body_of(holders[1])).get_node("headmesh"), own), "dark face: not on another creature")
	_check(ARMOUR_BODIES.head_on(_body_of(holders[0])) == head, "dark face: the head is not rebuilt")
	bodies.update(module, 0)
	_check(bodies.stats.dark_heads == 1, "dark face: nothing to do while the stage stays")
	world.faces[0] = "tex_cyan"
	bodies.update(module, 0)
	_check(close.call(face, Color(0, 1, 1)), "dark face: the next stage")
	# It survives a change of armour.
	world.bodies[0] = "armour_a"
	bodies.update(module, 0)
	_check(ARMOUR_BODIES.head_on(_body_of(holders[0])) == head and close.call(face, Color(0, 1, 1)), "dark face: kept through an armour swap")
	# A face the cache lacks keeps the one shown before, asked for once.
	world.faces[0] = "tex_none"
	var missing: int = bodies.stats.missing_textures
	for _k in 3:
		bodies.update(module, 0)
	_check(close.call(face, Color(0, 1, 1)) and bodies.stats.missing_textures == missing + 1, "dark face: a missing one keeps the face shown before")
	# With nothing shown before it is the head's own.
	world.faces[1] = "tex_none"
	bodies.update(module, 1)
	_check(close.call(ARMOUR_BODIES.head_on(_body_of(holders[1])).get_node("headmesh"), own), "dark face: a missing one with none before shows the head's own")
	world.faces[0] = "tex_red"
	bodies.update(module, 0)
	world.faces[0] = ""
	world.faces[1] = ""
	bodies.update(module, 1)
	bodies.update(module, 0)
	_check(close.call(face, own) and face.get_surface_override_material(0) == null and bodies._heads.is_empty(), "dark face: back to the usual one")
	module.free()
	await get_tree().process_frame


func _run_main() -> void:
	var world := FakeWorld.new()
	for i in 4:
		world.models[i] = "base"
	world.models[9] = "base"
	# Entity 1 already wears armour at the load, with a texture.
	world.bodies[1] = "armour_a"
	world.textures[1] = "tex_red"
	var lighting: Node3D = AREA_LIGHTING.new()
	add_child(lighting)
	lighting.setup(null, _camera, _world_env)
	# The hand material is one the lighting built (the stand-in for process_model).
	var hand_original: ShaderMaterial = _parts("base").hand
	var hand_armour: ShaderMaterial = _parts("armour_a").hand
	lighting._lit_materials.append({"material": hand_armour})
	lighting._lit_materials.append({"material": hand_original})
	var module := _new_module(world, lighting)
	var bodies := ARMOUR_BODIES.new()
	module.set("_gear", FakeGear.new())
	var holders: Array = []
	for i in 4:
		holders.append(_entity(module, bodies, i))
	var door_body := _body_of(_entity(module, bodies, 9))
	_check(door_body.get_meta("model") == "base", "a door gets its own model")
	module._nodes.resize(4)

	# Built without armour: the descriptor's model, no texture, nothing counted.
	var b0 := _body_of(holders[0])
	_check(b0.get_meta("model") == "base", "no armour: the descriptor's model")
	_check(not (b0.get_node("torso") as MeshInstance3D).get_surface_override_material(0), "no armour: no override")
	# Built already wearing armour: no swap.
	var b1 := _body_of(holders[1])
	_check(b1.get_meta("model") == "armour_a", "armour at the build: the armour's model")
	_check(bodies.stats.built_changed == 1 and bodies.stats.swaps == 0 and bodies.stats.entities_changed == 1, "armour at the build: counted as built, not swapped")
	_check(_is(_surface_texture(b1.get_node("torso")), Color(1, 0, 0, 1)), "armour at the build: the texture is on the torso")
	_check(bodies._skip.has(9) and not bodies._skip.has(0), "a door is not polled")
	# Stunt variants are converted for the body shown, not the descriptor's model (an
	# empty bed at the start of the game for a player in clothes).
	_check(bodies.shown_model(module, 0) == "base" and bodies.shown_model(module, 1) == "armour_a", "shown model: the descriptor's without armour, the armour's with it")
	_check(bodies.shown_model(module, 9) == "base", "shown model: an entity never polled has the descriptor's")
	var instances0 := module.instances

	# Nothing changed: nothing is rebuilt.
	for k in 20:
		for i in 4:
			bodies.update(module, i)
	_check(module.instances == instances0 and bodies.stats.swaps == 0 and _body_of(holders[0]) == b0, "no rebuild while nothing changes")

	# The body swaps in place. Entity 0 plays idle at 0.8 s.
	var player0: AnimationPlayer = module._body_players[0]
	player0.play("idle")
	player0.seek(0.8, true)
	await get_tree().process_frame
	var head0: Node3D = module._head_players[0].get_parent()
	var weapon0: Node3D = module._right_weapon_node[0]
	var mask0: Node = head0.get_node("gogglehook/Mask")
	var pos0 := (holders[0] as Node3D).position
	var yaw0 := (holders[0] as Node3D).rotation.y
	world.bodies[0] = "armour_a"
	bodies.update(module, 0)
	var n0 := _body_of(holders[0])
	_check(n0 != b0 and n0.get_meta("model") == "armour_a", "swap: the body is the armour's")
	_check(bodies.shown_model(module, 0) == "armour_a", "swap: the shown model follows the armour")
	_check((holders[0] as Node3D).position == pos0 and is_equal_approx((holders[0] as Node3D).rotation.y, yaw0), "swap: the entity node and its transform stay")
	_check(bodies.stats.swaps == 1 and bodies.stats.entities_changed == 2, "swap: counted")
	_check(is_instance_valid(head0) and head0.get_parent().get_parent() == n0 and head0.get_parent().name.to_lower() == "headhook", "swap: the head moved to the new headhook")
	_check(mask0.get_parent().get_parent() == head0, "swap: the mask is still on the head")
	_check(weapon0 == module._right_weapon_node[0] and weapon0.get_parent().get_parent() == n0 and weapon0.get_parent().name.to_lower() == "rhand", "swap: the weapon moved to the new rhand")
	var new_player: AnimationPlayer = module._body_players[0]
	_check(new_player != player0 and n0.is_ancestor_of(new_player), "swap: the body player is the new body's")
	_check(new_player.assigned_animation == "idle" and absf(new_player.current_animation_position - 0.8) < 0.15 and new_player.is_playing(), "swap: the clip and phase carry over")
	_check(new_player.get_animation("idle").loop_mode == Animation.LOOP_LINEAR, "swap: the clip keeps its loop mode")
	_check(module._head_players[0] != null and module._head_players[0].get_parent() == head0, "swap: the head player is the same")
	_check(module._playing_serial[0] == 0, "swap: the state survives when the clip carries")
	_check(not is_instance_valid(b0) or b0.get_parent() == null, "swap: the old body left the entity")
	_check(module.instances == instances0 + 1, "swap: one model instanced")
	instances0 = module.instances
	for k in 10:
		bodies.update(module, 0)
	_check(module.instances == instances0 and bodies.stats.swaps == 1, "no second swap for the same answer")

	# A texture override on entity 0: body only, per-entity copies.
	var torso_shared: Material = (_parts("armour_a").torso as Material)
	var shared_tex_before := (torso_shared as StandardMaterial3D).albedo_texture
	world.textures[0] = "tex_red"
	bodies.update(module, 0)
	var b0t := _body_of(holders[0])
	_check(b0t != n0 and bodies.stats.swaps == 2 and bodies.stats.textured == 2, "texture: a body is made with it (counts)")
	var torso0: MeshInstance3D = b0t.get_node("torso")
	var hands0: MeshInstance3D = b0t.get_node("hands")
	_check(_is(_surface_texture(torso0), Color(1, 0, 0, 1)), "texture: the torso shows it")
	_check(_is(_surface_texture(hands0), Color(1, 0, 0, 1)), "texture: the shader material shows it")
	var torso_mat := torso0.get_active_material(0) as StandardMaterial3D
	_check(torso_mat != torso_shared and absf(torso_mat.roughness - 0.37) < 0.001 and torso_mat.ao_texture != null and torso_mat.ao_texture == (torso_shared as StandardMaterial3D).ao_texture, "texture: the copy keeps the other properties")
	_check(torso_mat.get_meta("extras") == torso_shared.get_meta("extras"), "texture: the copy keeps the metadata")
	_check((torso_shared as StandardMaterial3D).albedo_texture == shared_tex_before and _is(_surface_texture_of(torso_shared), Color(0, 1, 0, 1)), "texture: the shared material is untouched")
	var hand_copy := hands0.get_active_material(0) as ShaderMaterial
	var hand_shared: ShaderMaterial = _parts("armour_a").hand
	_check(hand_copy != hand_shared and hand_copy.shader == hand_shared.shader, "texture: the shader copy shares the shader")
	_check((hand_copy.get_shader_parameter("albedo_color") as Color).is_equal_approx(Color(0.5, 0.6, 0.7, 1)), "texture: the shader copy keeps its parameters")
	_check(_is(_surface_texture_of(hand_shared), Color(0, 0, 1, 1)), "texture: the shared shader material is untouched")
	_check((b0t.get_node("glow") as MeshInstance3D).get_surface_override_material(0) == null and bodies.stats.skipped_additive == 2, "texture: an additive glow is left alone (counted)")
	_check((b0t.get_node("bare") as MeshInstance3D).get_surface_override_material(0) == null and bodies.stats.skipped_untextured == 2, "texture: a surface with no diffuse texture is left alone (counted)")
	# Head, mask and weapon keep their own.
	var head_tex := _surface_texture(head0.get_node("headmesh"))
	_check(_is(head_tex, Color(1, 0.5, 0, 1)) and (head0.get_node("headmesh") as MeshInstance3D).get_surface_override_material(0) == null, "texture: the head is untouched")
	_check((mask0.get_node("maskmesh") as MeshInstance3D).get_surface_override_material(0) == null, "texture: the mask is untouched")
	_check((weapon0.get_node("weaponmesh") as MeshInstance3D).get_surface_override_material(0) == null, "texture: the weapon is untouched")
	# Entity 2 shares the armour model with no texture: its own textures.
	world.bodies[2] = "armour_a"
	bodies.update(module, 2)
	var torso2: MeshInstance3D = _body_of(holders[2]).get_node("torso")
	_check(torso2.get_surface_override_material(0) == null and _is(_surface_texture(torso2), Color(0, 1, 0, 1)), "texture: a creature that shares the model keeps its textures")
	# The texture is loaded once.
	_check(bodies._textures.size() == 1, "texture: loaded once per resref")
	# The lighting follows the copy.
	var lit_count: int = lighting._lit_materials.size()
	_check(lit_count == 4, "lighting: the copies are registered (2 originals, 2 copies)")
	lighting.set_mode("classic")
	_check(is_equal_approx(float(hand_copy.get_shader_parameter("classic")), 1.0), "lighting: the copy follows the mode")
	lighting.set_mode("modern")
	_check(is_equal_approx(float(hand_copy.get_shader_parameter("classic")), 0.0), "lighting: ... and back")
	# A second creature with the same texture: its own copies, the one texture.
	world.bodies[3] = "armour_a"
	world.textures[3] = "tex_red"
	bodies.update(module, 3)
	var torso3 := (_body_of(holders[3]).get_node("torso") as MeshInstance3D).get_active_material(0)
	_check(torso3 != torso_mat and bodies._textures.size() == 1, "texture: per-entity copies, one loaded texture")
	var lit_with_two: int = lighting._lit_materials.size()
	# A different texture on 0 (the old copies are released).
	world.textures[0] = "tex_cyan"
	bodies.update(module, 0)
	_check(_is(_surface_texture(_body_of(holders[0]).get_node("torso")), Color(0, 1, 1, 1)) and bodies._textures.size() == 2, "texture: a new texture")
	_check(lighting._lit_materials.size() == lit_with_two, "lighting: the old body's copies are released")

	# A missing texture keeps the one shown before on the same body model; counted.
	var missing_before: int = bodies.stats.missing_textures
	world.textures[0] = "tex_nowhere"
	bodies.update(module, 0)
	var torso0m: MeshInstance3D = _body_of(holders[0]).get_node("torso")
	_check(bodies.stats.missing_textures == missing_before + 1 and torso0m.get_surface_override_material(0) != null and _is(_surface_texture(torso0m), Color(0, 1, 1, 1)), "missing texture: the one shown before, counted")
	for k in 5:
		bodies.update(module, 0)
	_check(bodies.stats.missing_textures == missing_before + 1, "missing texture: counted once")

	# A texture named with other last digits falls back to the same name ending 01.
	var fallbacks_before: int = bodies.stats.texture_fallbacks
	missing_before = bodies.stats.missing_textures
	world.textures[0] = "tex_fb07"
	bodies.update(module, 0)
	var torso0f: MeshInstance3D = _body_of(holders[0]).get_node("torso")
	_check(_is(_surface_texture(torso0f), Color(1, 0, 1, 1)) and bodies.stats.texture_fallbacks == fallbacks_before + 1 and bodies.stats.missing_textures == missing_before, "texture fallback: the 01 texture is used, counted")
	world.textures[0] = "tex_fb01"
	bodies.update(module, 0)
	_check(bodies.stats.texture_fallbacks == fallbacks_before + 1 and _is(_surface_texture(_body_of(holders[0]).get_node("torso")), Color(1, 0, 1, 1)), "texture fallback: the 01 texture itself is no fallback")

	# A missing model keeps the descriptor's; counted. Back to no armour.
	world.textures[0] = ""
	world.bodies[0] = "ghost"
	bodies.update(module, 0)
	var swaps_g: int = bodies.stats.swaps
	_check(bodies.stats.missing_models == 1 and _body_of(holders[0]).get_meta("model") == "base", "missing model: the descriptor's, counted")
	_check(bodies.shown_model(module, 0) == "base", "missing model: the shown model is the descriptor's, not the one asked for")
	for k in 5:
		bodies.update(module, 0)
	_check(bodies.stats.missing_models == 1 and bodies.stats.swaps == swaps_g, "missing model: asked once")
	world.bodies[0] = ""
	bodies.update(module, 0)
	_check(_body_of(holders[0]).get_meta("model") == "base", "unequipped: the descriptor's model")

	# A clip the new model lacks restarts the animation state.
	module._body_players[1].play("idle")
	module._playing_serial[1] = 0
	world.bodies[1] = "armour_noclip"
	world.textures[1] = ""
	bodies.update(module, 1)
	_check(_body_of(holders[1]).get_meta("model") == "armour_noclip" and module._playing_serial[1] == -1 and module._playing_body_clip[1] == "", "a missing clip restarts the state on the next update")

	# Releasing everything forgets the copies.
	bodies.reset(module)
	var left := 0
	for entry in lighting._lit_materials:
		if entry.material != hand_original and entry.material != hand_armour:
			left += 1
	_check(left == 0 and bodies._shown.is_empty(), "reset: the copies are released")
	module.queue_free()
	lighting.queue_free()
	await get_tree().process_frame


func _surface_texture_of(m: Material) -> Color:
	var tex: Texture2D = null
	if m is StandardMaterial3D:
		tex = (m as StandardMaterial3D).albedo_texture
	elif m is ShaderMaterial:
		tex = (m as ShaderMaterial).get_shader_parameter("albedo_tex")
	return tex.get_image().get_pixel(0, 0) if tex != null else Color(0, 0, 0, 0)


# The head survives every swap ("when the player
# equips armour their head disappears"). The models hang their own neck on the
# head hook, ahead of the head model, so the head is not the hook's first child:
# a swap that took the first child moved the neck and left the head to be freed
# with the old body. Creature, player (the same build path) and a head without
# clips (no AnimationPlayer: what gear.gd finds it by), armour on, armour off,
# armour to armour, a body whose clips differ.
func _run_heads() -> void:
	var world := FakeWorld.new()
	for i in 3:
		world.models[i] = "base"
	world.kinds[1] = "player"
	var module := _new_module(world)
	var bodies := ARMOUR_BODIES.new()
	var gear := GEAR.new()
	var holders: Array = []
	for i in 3:
		holders.append(_entity(module, bodies, i, i != 2))
	var heads: Array = []
	for i in 3:
		var body := _body_of(holders[i])
		var hook := ARMOUR_BODIES.find_ci(body, "headhook")
		_check(hook.get_child_count() == 2 and hook.get_child(0).name == "necklwr_g", "head: the model's own neck is on the hook first (entity %d)" % i)
		var head := ARMOUR_BODIES.head_on(body)
		_check(head != null and head.name == "Head", "head: the head is told from the neck (entity %d)" % i)
		heads.append(head)
	var path := ["armour_a", "armour_b", "", "armour_noclip", "armour_a", ""]
	for step in path:
		for i in 3:
			world.bodies[i] = step
			bodies.update(module, i)
			var label := "entity %d (%s) after '%s'" % [i, world.kinds.get(i, "creature"), step]
			var body := _body_of(holders[i])
			var hook := ARMOUR_BODIES.find_ci(body, "headhook")
			var head: Node3D = heads[i]
			_check(is_instance_valid(head) and head.is_inside_tree() and head.is_visible_in_tree(), "head: still in the tree and visible, %s" % label)
			if not is_instance_valid(head):
				continue
			_check(head.get_parent() == hook and hook.get_parent() == body, "head: on the new body's headhook, %s" % label)
			_check(hook.get_child_count() == 2 and hook.get_child(0).name == "necklwr_g", "head: the new body keeps its own neck and gets no second one, %s" % label)
			_check(ARMOUR_BODIES.head_on(body) == head, "head: it is what head_on finds, %s" % label)
			_check(gear._head_root(module, i) == head, "head: gear.gd finds it, %s" % label)
			_check(head.get_node("gogglehook/Mask").get_parent().get_parent() == head, "head: the mask is on it, %s" % label)
			_check(head.get_node("headmesh") is MeshInstance3D and (head.get_node("headmesh") as MeshInstance3D).is_visible_in_tree(), "head: its mesh is visible, %s" % label)
			if i == 2:
				_check(module._head_players[i] == null, "head: a head without clips still has no player, %s" % label)
			else:
				_check(is_instance_valid(module._head_players[i]) and module._head_players[i].get_parent() == head, "head: its player is the same, %s" % label)
			_check(module._gear.forgotten.is_empty(), "head: gear was not told it was dropped, %s" % label)
	_check(bodies.stats.dropped_heads == 0 and bodies.stats.swaps >= 15, "head: nothing dropped over %d swaps" % bodies.stats.swaps)
	module.queue_free()
	await get_tree().process_frame


# A body without a hook for the head or a hand drops them (counted).
func _run_hooks() -> void:
	var world := FakeWorld.new()
	world.models[0] = "base"
	world.models[1] = "base"
	var module := _new_module(world)
	var bodies := ARMOUR_BODIES.new()
	var holders: Array = [_entity(module, bodies, 0), _entity(module, bodies, 1)]
	var weapon: Node3D = module._right_weapon_node[0]
	world.bodies[0] = "armour_nohook"
	bodies.update(module, 0)
	_check(bodies.stats.dropped_heads == 1 and module._head_players[0] == null and module._gear.forgotten == [0], "no headhook: the head is dropped, counted, the gear told")
	_check(module._right_weapon_node[0] == weapon and is_instance_valid(weapon) and weapon.get_parent().name.to_lower() == "rhand", "no headhook: the weapon still moved")
	world.bodies[1] = "armour_nohand"
	bodies.update(module, 1)
	_check(bodies.stats.dropped_weapons == 1 and module._right_weapon_node[1] == null and module._right_weapon_model[1] == "" and module._head_players[1] != null, "no rhand: the weapon is dropped, counted, the head kept")
	module.queue_free()
	await get_tree().process_frame


# A world without the queries, and --bodies=0.
func _run_noop() -> void:
	var plain := PlainWorld.new()
	var module := _new_module(plain)
	var bodies := ARMOUR_BODIES.new()
	var holder := _entity(module, bodies, 0)
	var body := _body_of(holder)
	_check(body.get_meta("model") == "base" and bodies._skip.has(0), "plain world: the descriptor's model")
	var before := module.instances
	for k in 10:
		bodies.update(module, 0)
	_check(module.instances == before and _body_of(holder) == body and bodies.stats.swaps == 0 and bodies.stats.entities_changed == 0, "plain world: update is a no-op")
	module.queue_free()

	var world := FakeWorld.new()
	world.models[0] = "base"
	world.bodies[0] = "armour_a"
	world.textures[0] = "tex_red"
	var off_module := _new_module(world)
	var off := ARMOUR_BODIES.new()
	off.parse_arg("--bodies=0")
	var off_holder := _entity(off_module, off, 0)
	var off_body := _body_of(off_holder)
	_check(off_body.get_meta("model") == "base" and (off_body.get_node("torso") as MeshInstance3D).get_surface_override_material(0) == null, "--bodies=0: the descriptor's model and textures")
	for k in 5:
		off.update(off_module, 0)
	_check(_body_of(off_holder) == off_body and off.stats.swaps == 0, "--bodies=0: no swap")
	_check(off.text().begins_with("bodies off"), "the HUD line says off")
	off_module.queue_free()
	await get_tree().process_frame
