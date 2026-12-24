# SPDX-License-Identifier: GPL-3.0-or-later
#
# Smoke test for the size and colour of the modern blaster bolt and lightsaber blade
# (scripts/fx_combat.gd, scripts/fx_combat_saber.gd). Synthetic only: a
# generated texture and hand-built emitter nodes, nothing from the game.
#   - texture_profile reads the bright bar and the soft edge of a texture as shares of the quad;
#   - the quad's length is `size + blurlength * speed` (or 5 sizes when unset), width is the size;
#   - the bolt's drawn dimensions are those numbers times the profile, they scale with the quad
#     (so no size is chosen in the script), and they reach the shaders;
#   - the colour follows the data: a tinted emitter gives its colour, a white one gives none (the
#     weapon's colour is used), and the colour reaches the shader;
#   - a saber's glow planes now take the body shader and are put back by detach, and the colour
#     comes from the texture.
# Prints FX_BOLT_LOOK_SMOKE_OK.
extends Node

const FX_COMBAT := preload("res://scripts/fx_combat.gd")
const FX_SABER := preload("res://scripts/fx_combat_saber.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")

var _failures := 0


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("fx_bolt_look_smoke FAIL: %s" % what)


# A 64 x 64 streak: columns 24..39 and rows 10..53 at full value, a dim shoulder around it.
func _streak_image() -> Image:
	var img := Image.create(64, 64, false, Image.FORMAT_RGBA8)
	for y in 64:
		for x in 64:
			var v := 0.0
			if x >= 24 and x <= 39 and y >= 10 and y <= 53:
				v = 1.0
			elif x >= 20 and x <= 43 and y >= 6 and y <= 57:
				v = 0.2
			img.set_pixel(x, y, Color(v, v, v, 1.0))
	return img


func _emitter(size: float, blur: float, colour: Array, render := "motion_blur") -> Node3D:
	var n := Node3D.new()
	n.set_meta("extras", {"kotor": {"type": "emitter",
		"emitter": {"update": "explosion", "render": render, "texture_uri": "fx.png"},
		"static_controllers": {"sizestart": [size], "sizemid": [size], "sizeend": [size],
			"blurlength": [blur], "colormid": colour}}})
	return n


func _run() -> void:
	MODERN_FX.tier = MODERN_FX.FULL
	# --- the profile ---
	var p := FX_COMBAT.texture_profile(_streak_image())
	_check(is_equal_approx(float(p.w_core), 16.0 / 64.0) and is_equal_approx(float(p.l_core), 44.0 / 64.0), "the bright bar is 16 of 64 columns and 44 of 64 rows (%s)" % p)
	_check(is_equal_approx(float(p.w_edge), 24.0 / 64.0) and is_equal_approx(float(p.l_edge), 52.0 / 64.0), "the soft edge is 24 columns and 52 rows (%s)" % p)
	_check(FX_COMBAT.texture_profile(Image.create(8, 8, false, Image.FORMAT_RGBA8)).is_empty(), "a black image has no profile")

	# --- the quad ---
	_check(is_equal_approx(FX_COMBAT.quad_length(0.09, 0.01, 42.0, true), 0.09 + 0.42), "length is size + blurlength x speed")
	_check(is_equal_approx(FX_COMBAT.quad_length(0.09, 10.0, 42.0, true), 0.45), "an unset blurlength (10) gives 5 sizes")
	_check(is_equal_approx(FX_COMBAT.quad_length(0.09, 0.01, 42.0, false), 0.09), "a quad that is not motion blur is its size")

	# --- the bolt follows the model ---
	var dir := "user://bolt_look"
	DirAccess.make_dir_recursive_absolute(dir)
	_streak_image().save_png(dir + "/fx.png")
	var model := Node3D.new()
	model.set_meta("cotoroid_glb_path", dir + "/model.glb")
	model.add_child(_emitter(0.09, 0.01, [0.93, 0.11, 0.0]))
	var look := FX_COMBAT.model_look(model, 42.0)
	_check(is_equal_approx(float(look.width), 0.09) and is_equal_approx(float(look.length), 0.51), "look: width %.3f length %.3f" % [look.width, look.length])
	_check(not (look.profile as Dictionary).is_empty() and is_equal_approx(float(look.profile.w_core), 0.25), "look: the profile is read from the emitter texture")
	_check(look.colour != null and look.colour.r > look.colour.b + 0.5, "a tinted emitter gives its colour (%s)" % look.colour)
	var fxc: RefCounted = FX_COMBAT.new(null)
	var bolt: Node3D = fxc.bolt(look.colour, look.width, look.length, false, look.profile)
	var dims: Dictionary = bolt.get_meta("bolt_dims")
	_check(is_equal_approx(float(dims.core), 0.09 * 0.25) and is_equal_approx(float(dims.length), 0.51 * 52.0 / 64.0), "bolt dims: core %.4f length %.4f" % [dims.core, dims.length])
	var body := bolt.find_child("ProjectileFx0", true, false) as MeshInstance3D
	var core_mat := body.material_override as ShaderMaterial
	_check(is_equal_approx(float(core_mat.get_shader_parameter("width")), float(dims.core) * FX_COMBAT.BOLT_CORE_WIDEN) and is_equal_approx(float(core_mat.get_shader_parameter("body_length")), float(dims.length)), "the shader gets the dimensions")
	# The drawn bar is the model's widened by BOLT_CORE_WIDEN; the glow is the edge widened by BOLT_GLOW_WIDEN (across, in metres).
	var glow_mat := body.material_overlay as ShaderMaterial
	_check(is_equal_approx(float(glow_mat.get_shader_parameter("spread")), float(dims.edge) * FX_COMBAT.BOLT_GLOW_WIDEN / (float(dims.core) * FX_COMBAT.BOLT_CORE_WIDEN)), "the glow is the edge widened by BOLT_GLOW_WIDEN")
	var tint: Color = core_mat.get_shader_parameter("tint")
	_check(tint.r > 0.9 and tint.b < 0.1, "the shader gets the colour")
	# Twice the quad, twice the bolt: no size is chosen in the script.
	var bolt2: Node3D = fxc.bolt(look.colour, look.width * 2.0, look.length * 2.0, false, look.profile)
	var dims2: Dictionary = bolt2.get_meta("bolt_dims")
	_check(is_equal_approx(float(dims2.core), float(dims.core) * 2.0) and is_equal_approx(float(dims2.length), float(dims.length) * 2.0), "dimensions scale with the quad")
	# The model's size, not the old film-still streak (1.2 to 2 m long, 8 cm wide).
	_check(float(dims.length) < 0.6 and float(dims.core) * FX_COMBAT.BOLT_CORE_WIDEN < 0.05, "the bolt stays far narrower than the first pass (8-12 cm)")
	# A white emitter says no colour: the weapon colour is used.
	var white := Node3D.new()
	white.set_meta("cotoroid_glb_path", dir + "/model.glb")
	white.add_child(_emitter(0.07, 0.01, [1.0, 1.0, 1.0]))
	_check(FX_COMBAT.model_look(white, 42.0).colour == null, "a white emitter gives no colour")
	# A different colour reaches a different material.
	var blue: Node3D = fxc.bolt(Color(0.4, 0.7, 1.0), 0.07, 0.49, false, look.profile)
	var blue_core := (blue.find_child("ProjectileFx0", true, false) as MeshInstance3D).material_override as ShaderMaterial
	var blue_tint: Color = blue_core.get_shader_parameter("tint")
	_check(blue_tint.b > 0.9 and blue_core != core_mat, "another colour, another material")
	for n in [bolt, bolt2, blue, model, white]:
		(n as Node).free()
	fxc.clear()

	# --- the saber ---
	var weapon := Node3D.new()
	var blade := MeshInstance3D.new()
	blade.name = "blade"
	var quad := QuadMesh.new()
	var mat := StandardMaterial3D.new()
	var timg := Image.create(8, 8, false, Image.FORMAT_RGBA8)
	for y in 8:
		for x in 8:
			timg.set_pixel(x, y, Color(1.0, 0.1, 0.05, 1.0))
	mat.albedo_texture = ImageTexture.create_from_image(timg)
	quad.material = mat
	blade.mesh = quad
	blade.set_meta("extras", {"kotor": {"type": "saber"}})
	weapon.add_child(blade)
	var plane := MeshInstance3D.new()
	var pquad := QuadMesh.new()
	var pmat := StandardMaterial3D.new()
	pmat.albedo_texture = mat.albedo_texture
	pmat.set_meta("extras", {"kotor": {"blending": "additive"}})
	pquad.material = pmat
	plane.mesh = pquad
	weapon.add_child(plane)
	add_child(weapon)
	var rec := FX_SABER.attach(weapon)
	var c: Color = rec.colour
	_check(c.r > 0.99 and c.g < 0.2, "the blade colour is the texture's (%s)" % c)
	_check(plane.visible and plane.material_override is ShaderMaterial, "the glow plane is drawn with the body shader, not hidden")
	_check((blade.material_override as ShaderMaterial).get_shader_parameter("blade_tex") != null, "the body shader has the texture")
	# The blade strips are flat: each is drawn as a capsule round its centre line, facing the camera
	# (drawn fixed, a blade pointing at the camera showed a star).
	var half := _strip_half(blade)
	var edge: Vector2 = (blade.material_override as ShaderMaterial).get_shader_parameter("across_edge")
	_check(half.x > 0.0 and half.y > 0.0, "a flat blade strip is measured for the capsule (%s)" % half)
	_check(edge.length() > 0.1, "the texture's across line runs centre to edge (%s)" % edge)
	_check(_strip_half(plane).y > 0.0, "a glow strip is drawn as a capsule too")
	# A transparent view (the inventory model) keeps its alpha: the body and halo add colour without
	# alpha (premultiplied, alpha 0), never blend_add, which added alpha too and drew a black star
	# (the pixels are checked by smoke/saber_ui_alpha.tscn, which needs a window).
	for sh: Shader in [FX_SABER.CORE, FX_SABER.HALO]:
		_check(sh.code.contains("blend_premul_alpha, fog_disabled") and not sh.code.contains("blend_add, ") and sh.code.contains("ALPHA = 0.0;"),
				"%s adds colour without alpha" % sh.resource_path)
	var solid := MeshInstance3D.new()
	var box := BoxMesh.new()
	box.size = Vector3(0.1, 1.0, 0.1)
	solid.mesh = box
	solid.set_meta("extras", {"kotor": {"type": "saber"}})
	var solid_weapon := Node3D.new()
	solid_weapon.add_child(solid)
	add_child(solid_weapon)
	var solid_rec := FX_SABER.attach(solid_weapon)
	_check(not solid_rec.is_empty() and _strip_half(solid) == Vector2.ZERO,
			"a blade mesh with thickness is drawn as it is, not as a capsule")
	FX_SABER.detach(solid_rec)
	solid_weapon.free()
	FX_SABER.detach(rec)
	_check(plane.material_override == null and plane.visible and blade.material_override == null, "detach puts the original back")
	weapon.free()

	# The model views (inventory, character sheet, level-up, party) draw a held blade as the world does:
	# modern at tier 1 and up, the original at 0, restyled when the tier changes.
	await _view_blades()

	if _failures == 0:
		print("FX_BOLT_LOOK_SMOKE_OK")
	get_tree().quit(1 if _failures > 0 else 0)


func _view_blades() -> void:
	var VIEW: GDScript = load("res://scripts/inv_model_view.gd")
	var was := MODERN_FX.tier
	var view: SubViewportContainer = VIEW.new()
	view.size = Vector2(64, 64)
	add_child(view)
	view.set_active(true)
	var parts := {}
	MODERN_FX.tier = MODERN_FX.FAST
	MODERN_FX.version += 1
	view.set_subject("blade", func() -> Node3D:
		var body := Node3D.new()
		var w := Node3D.new()
		w.set_meta(VIEW.WEAPON_META, true)
		body.add_child(w)
		var blade := MeshInstance3D.new()
		var quad := QuadMesh.new()
		var mat := StandardMaterial3D.new()
		mat.albedo_color = Color(1.0, 0.2, 0.1)
		quad.material = mat
		blade.mesh = quad
		blade.set_meta("extras", {"kotor": {"type": "saber"}})
		w.add_child(blade)
		var glow := MeshInstance3D.new()
		var gquad := QuadMesh.new()
		var gmat := StandardMaterial3D.new()
		gmat.blend_mode = BaseMaterial3D.BLEND_MODE_ADD
		gquad.material = gmat
		glow.mesh = gquad
		body.add_child(glow)
		parts["blade"] = blade
		parts["glow"] = glow
		return body)
	var blade: MeshInstance3D = parts["blade"]
	var glow: MeshInstance3D = parts["glow"]
	_check(blade.material_override is ShaderMaterial and (blade.material_override as ShaderMaterial).shader == FX_SABER.CORE,
			"a preview weapon's blade takes the modern body shader at tier 2")
	_check(glow.get_surface_override_material(0) is ShaderMaterial, "a plain glow of the preview model adds without alpha")
	_check(view.is_processing(), "the view drives its blades every frame")
	MODERN_FX.tier = MODERN_FX.OFF
	MODERN_FX.version += 1
	await get_tree().process_frame
	await get_tree().process_frame
	_check(blade.material_override == null, "at tier 0 the blade is the original again")
	_check(blade.get_surface_override_material(0) == null and glow.get_surface_override_material(0) is ShaderMaterial,
			"at tier 0 a blade that is not additive keeps its material and the glow still adds without alpha")
	view.set_active(false)
	view.free()
	MODERN_FX.tier = was
	MODERN_FX.version += 1

# The capsule measure a blade mesh's body shader got (zero: none, drawn as it is).
func _strip_half(mi: MeshInstance3D) -> Vector2:
	var v: Variant = (mi.material_override as ShaderMaterial).get_shader_parameter("strip_half")
	return v if v is Vector2 else Vector2.ZERO

func _ready() -> void:
	_run.call_deferred()
