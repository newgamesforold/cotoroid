# SPDX-License-Identifier: GPL-3.0-or-later
#
# The surface, atmosphere and shadow stations of the effects gallery (smoke/effects_gallery.gd):
# fog, sky, water, decal edges, flipbook surfaces, force fields, holograms, the corpse
# dissolve, contact and real shadows, and the lightmap filter. Real sources are converted models
# the picker chose by their own data (smoke/effects_gallery_pick.gd): a lightmapped room, a
# sky box (a mesh over 300 m whose texture shows something), real water (the surface rule of
# scripts/surface_materials.gd `is_real_water`), a flipbook or blended double-sided surface, a
# force cage or a hologram (a model whose clip keys an alpha and that takes the force-field
# shader; the content's "water" procedure marks the cages), a skinned body whose materials take
# the dissolve. Synthetic ones are built in code. Materials go through area_lighting.gd
# `process_model`, as module.gd does.
extends RefCounted

const MESH_FX := preload("res://scripts/mesh_fx.gd")
const FX_DISSOLVE := preload("res://scripts/fx_surface_dissolve.gd")
const EMITTERS := preload("res://scripts/emitters.gd")
const FIELD_RIPPLE := preload("res://scripts/fx_field_ripple.gd")
const ATMOSPHERE_LOOK := preload("res://smoke/fx_atmosphere_look.gd")


func build(g: Node, id: String) -> Dictionary:
	match id:
		"lightmap", "fog":
			return _room(g, id)
		"sky":
			return _sky(g)
		"water", "decal", "flipbook":
			return _surface(g, id)
		"hologram", "forcefield":
			return _hologram(g, id)
		"dissolve", "shadow":
			return _bodies(g, id)
	return {}


static func _checker(a: Color, b: Color, size := 64, cell := 8) -> ImageTexture:
	var img := Image.create(size, size, true, Image.FORMAT_RGBA8)
	for y in size:
		for x in size:
			img.set_pixel(x, y, a if ((x / cell) + (y / cell)) % 2 == 0 else b)
	img.generate_mipmaps()
	return ImageTexture.create_from_image(img)


static func _std(texture: Texture2D, extras := {}) -> StandardMaterial3D:
	var m := StandardMaterial3D.new()
	m.albedo_texture = texture
	if not extras.is_empty():
		m.set_meta("extras", {"kotor": extras})
	return m


# ---- lightmapped room: the lightmap filter, and the fog the area asks for ----

func _room(g: Node, id: String) -> Dictionary:
	var source := "synthetic"
	var note := "a box room with a coarse lightmap"
	var room := Node3D.new()
	room.name = "Room"
	g.rooms.add_child(room)
	g.show_backdrop(false)
	var cand: Dictionary = g.candidate("lightmap")
	var real: Node3D = g.model(str(cand.resref), false, false) if not cand.is_empty() else null
	var eye := Vector3(0.0, 1.6, 3.0)
	var target := Vector3(0.0, 1.5, -4.0)
	if real != null:
		room.add_child(real)
		source = "real"
		note = "%s  (%s)" % [cand.resref, cand.note]
		var box: AABB = g.box_of(real)
		eye = Vector3(box.get_center().x, box.position.y + 1.7, box.get_center().z)
		target = Vector3(box.end.x, eye.y, box.get_center().z) if box.size.x >= box.size.z else Vector3(box.get_center().x, eye.y, box.end.z)
	else:
		var mi := MeshInstance3D.new()
		var cube := BoxMesh.new()
		cube.size = Vector3(10.0, 4.0, 14.0)
		if "add_uv2" in cube:
			cube.add_uv2 = true
		var mat := _std(_checker(Color(0.75, 0.72, 0.66), Color(0.62, 0.6, 0.55)))
		mat.cull_mode = BaseMaterial3D.CULL_FRONT
		mat.ao_enabled = true
		mat.ao_on_uv2 = true
		mat.ao_texture = _checker(Color(1, 1, 1), Color(0.45, 0.45, 0.5), 8, 2)
		cube.material = mat
		mi.mesh = cube
		mi.position = Vector3(0.0, 2.0, 0.0)
		room.add_child(mi)
		g.lighting.process_model(room, {})
	g.look_from(eye, target)
	if id == "fog":
		g.set_area({"fog_on": true, "fog_near": 2.0, "fog_far": 40.0, "fog_color": Color(0.45, 0.5, 0.58)})
		note += "  | haze from tier 3; the check is whether it is gentle, not milky"
	else:
		note += "  | look at the lightmap edges at tiers 0, 1 and above"
	return {"source": source, "note": note, "moments": [30, 90]}


# ---- sky ----

func _sky(g: Node) -> Dictionary:
	var source := "synthetic"
	var note := "a dome, bright on one half and black on the other"
	g.show_backdrop(false)
	var root := Node3D.new()
	g.stage.add_child(root)
	var cand: Dictionary = g.candidate("sky")
	var real: Node3D = g.model(str(cand.resref), false, false) if not cand.is_empty() else null
	var centre := Vector3.ZERO
	if real != null:
		root.add_child(real)
		source = "real"
		note = "%s  (%s)" % [cand.resref, cand.note]
		centre = g.box_of(real).get_center()
	else:
		var look: Node = ATMOSPHERE_LOOK.new()
		var sphere := SphereMesh.new()
		sphere.radius = 800.0
		sphere.height = 1600.0
		var material := _std(look._sky_texture(), {"surface": {"sky": true}})
		material.cull_mode = BaseMaterial3D.CULL_DISABLED
		look.free()
		sphere.material = material
		var dome := MeshInstance3D.new()
		dome.mesh = sphere
		root.add_child(dome)
		g.lighting.process_model(root, {})
	g.look_from(centre, centre + Vector3(0.0, 0.5, -1.0))
	g.camera.rotation_degrees = Vector3(28.0, 0.0, 0.0)
	var camera: Camera3D = g.camera
	var step := func(_dt: float, _frame: int) -> void:
		# The parallax of the cloud layers shows as the camera drifts sideways.
		camera.position.x += 0.1
	return {"source": source, "note": note + "  | the camera drifts sideways; look for clouds and stars from tier 2", "step": step, "moments": [30, 150]}


# ---- water, decals, flipbooks ----

func _surface(g: Node, id: String) -> Dictionary:
	var source := "synthetic"
	var note := "built in code"
	var root := Node3D.new()
	g.rooms.add_child(root)
	var cand: Dictionary = g.candidate(id)
	var real: Node3D = g.model(str(cand.resref), false, false) if not cand.is_empty() else null
	var centre := Vector3(0.0, 0.3, 0.0)
	var span := 5.0
	var pitch := 38.0 if id != "decal" else 55.0
	if real != null:
		root.add_child(real)
		source = "real"
		note = "%s  (%s)" % [cand.resref, cand.note]
		var box: AABB = g.box_of(real, cand.get("focus", []))
		if box.size == Vector3.ZERO:
			box = g.box_of(real)
		centre = box.get_center()
		span = clampf(maxf(box.size.x, box.size.z) * 0.7 + 2.5, 3.0, 16.0)
		if id == "water":
			# Real water in a room: look across the surface from a standing height, over the
			# bounds of the water mesh, with the room lit.
			span = clampf(maxf(box.size.x, box.size.z) * 0.5 + 3.0, 6.0, 20.0)
			centre = Vector3(box.get_center().x, box.position.y, box.get_center().z)
			pitch = 15.0
			g.set_area({"ambient": Color(0.75, 0.75, 0.78)})
		g.show_backdrop(false)
	else:
		_synthetic_surface(g, root, id)
	g.aim(centre, span, 25.0, pitch)
	if id == "water":
		note += "  | foam at the shore is untuned"
	return {"source": source, "note": note, "moments": [40, 120]}


func _synthetic_surface(g: Node, root: Node3D, id: String) -> void:
	match id:
		"water":
			var bed := MeshInstance3D.new()
			var slab := BoxMesh.new()
			slab.size = Vector3(10.0, 0.2, 10.0)
			slab.material = _std(_checker(Color(0.45, 0.4, 0.3), Color(0.35, 0.3, 0.22), 64, 16))
			bed.mesh = slab
			bed.position = Vector3(0.0, -0.6, 0.0)
			root.add_child(bed)
			for p in [Vector3(1.5, -0.1, 1.0), Vector3(-2.0, 0.0, -1.0), Vector3(0.0, 0.1, -2.5)]:
				var rock := MeshInstance3D.new()
				var rb := BoxMesh.new()
				rb.size = Vector3(1.0, 1.0, 1.0)
				rb.material = _std(_checker(Color(0.5, 0.5, 0.5), Color(0.4, 0.4, 0.42)))
				rock.mesh = rb
				rock.position = p
				root.add_child(rock)
			var water := MeshInstance3D.new()
			var plane := PlaneMesh.new()
			plane.size = Vector2(10.0, 10.0)
			plane.subdivide_width = 8
			plane.subdivide_depth = 8
			var wm := _std(_checker(Color(0.2, 0.4, 0.55), Color(0.25, 0.5, 0.62), 64, 4), {"surface": {"procedure": "water", "water_alpha": 0.6}})
			wm.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
			plane.material = wm
			water.mesh = plane
			root.add_child(water)
		"decal":
			var pad := MeshInstance3D.new()
			var slab2 := BoxMesh.new()
			slab2.size = Vector3(6.0, 0.2, 6.0)
			slab2.material = _std(_checker(Color(0.55, 0.55, 0.58), Color(0.5, 0.5, 0.53), 64, 16))
			pad.mesh = slab2
			pad.position = Vector3(0.0, -0.1, 0.0)
			root.add_child(pad)
			var mark := MeshInstance3D.new()
			var quad := QuadMesh.new()
			quad.size = Vector2(3.0, 3.0)
			quad.orientation = PlaneMesh.FACE_Y
			var img := Image.create(64, 64, true, Image.FORMAT_RGBA8)
			for y in 64:
				for x in 64:
					var d := Vector2(x - 31.5, y - 31.5).length() / 28.0
					img.set_pixel(x, y, Color(0.05, 0.04, 0.04, clampf(1.0 - d, 0.0, 1.0) * 0.9))
			img.generate_mipmaps()
			var dm := _std(ImageTexture.create_from_image(img))
			dm.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
			dm.cull_mode = BaseMaterial3D.CULL_DISABLED
			quad.material = dm
			mark.mesh = quad
			mark.position = Vector3(0.0, 0.01, 0.0)
			root.add_child(mark)
		"flipbook":
			var img2 := Image.create(128, 128, true, Image.FORMAT_RGBA8)
			for y in 128:
				for x in 128:
					var cx := x / 32
					var cy := y / 32
					var d := Vector2(x % 32 - 15.5, y % 32 - 15.5).length()
					var ring := absf(d - (3.0 + 3.5 * float(cx + 4 * cy) / 3.0)) < 2.0
					img2.set_pixel(x, y, Color.from_hsv(float(cx + 4 * cy) / 16.0, 0.7, 1.0) if ring else Color(0.1, 0.1, 0.14))
			img2.generate_mipmaps()
			var card := MeshInstance3D.new()
			var q2 := QuadMesh.new()
			q2.size = Vector2(2.4, 2.4)
			var fm := _std(ImageTexture.create_from_image(img2), {"surface": {"cycle": {"numx": 4, "numy": 4, "fps": 5.0}}})
			fm.cull_mode = BaseMaterial3D.CULL_DISABLED
			q2.material = fm
			card.mesh = q2
			card.position = Vector3(0.0, 1.3, 0.0)
			root.add_child(card)
	g.lighting.process_model(root, {})


# ---- force field, hologram ----

# Takes the particles, sprites, fog volumes and lights of a model away, so that its emitters
# (a haze, sparks) do not hide the surface the station is about.
func _strip_emitters(node: Node3D) -> void:
	EMITTERS.strip_sprites(node)
	for found in node.find_children("*", "Node", true, false):
		if not is_instance_valid(found):
			continue
		if found is CPUParticles3D or found is GPUParticles3D or found is FogVolume or (found is OmniLight3D and found.name == "ParticlesLight") or found is MultiMeshInstance3D:
			found.get_parent().remove_child(found)
			found.free()


# The station `id` is "forcefield" (the content's force cages: the surface procedure the content calls
# water, a distortion over an additive texture) or "hologram" (any other keyed translucent surface).
func _hologram(g: Node, id := "hologram") -> Dictionary:
	var source := "synthetic"
	var note := "a translucent panel whose clip keys its opacity"
	var cand: Dictionary = g.candidate(id)
	var node: Node3D = g.model(str(cand.resref), false, true) if not cand.is_empty() else null
	if node != null:
		source = "real"
		note = "%s  (%s)" % [cand.resref, cand.note]
		_strip_emitters(node)
	else:
		node = Node3D.new()
		node.name = "Model"
		var panel := MeshInstance3D.new()
		panel.name = "panel"
		var quad := QuadMesh.new()
		quad.size = Vector2(2.0, 2.4)
		var mat := _std(_checker(Color(0.2, 0.55, 0.9), Color(0.5, 0.8, 1.0), 64, 8), {"blending": "additive"})
		mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
		mat.blend_mode = BaseMaterial3D.BLEND_MODE_ADD
		mat.cull_mode = BaseMaterial3D.CULL_DISABLED
		var am := ArrayMesh.new()
		am.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, quad.get_mesh_arrays())
		am.surface_set_material(0, mat)
		panel.mesh = am
		panel.position = Vector3(0.0, 1.3, 0.0)
		panel.set_meta("extras", {"kotor": {"mesh": {}}})
		node.add_child(panel)
		var track := {"c": 1, "t": PackedFloat32Array([0.0, 0.5, 1.0, 1.5, 2.0]), "v": PackedFloat32Array([1.0, 0.45, 0.9, 0.45, 1.0])}
		node.set_meta(MESH_FX.TRACKS_META, {"pulse": {"length": 2.0, "meshes": {"panel": {"alpha": track}}, "lights": {}}})
		g.lighting.process_model(node, {})
		MESH_FX.prepare(node)
		MESH_FX.bind(node)
	g.stage.add_child(node)
	# A solid slab behind, so the edge glow and scanlines are seen against something.
	var slab := MeshInstance3D.new()
	var sb := BoxMesh.new()
	sb.size = Vector3(4.0, 3.0, 0.2)
	sb.material = _std(_checker(Color(0.3, 0.3, 0.32), Color(0.26, 0.26, 0.28), 64, 16))
	slab.mesh = sb
	slab.position = Vector3(0.0, 1.5, -1.2)
	# Marked, so the gallery's check of what the station draws does not count it.
	slab.set_meta("gallery_keep", true)
	g.stage.add_child(slab)
	var clip := ""
	var length := 2.0
	var tracks: Variant = node.get_meta(MESH_FX.TRACKS_META, {}) if node.has_meta(MESH_FX.TRACKS_META) else {}
	if tracks is Dictionary:
		# The clip whose keyed alpha shows the most (a clip that keys 0 only keeps the surface hidden).
		var best := 0.2
		for name in tracks:
			for m in tracks[name].get("meshes", {}).values():
				if m.has("alpha"):
					var peak := 0.0
					for v in m.alpha.get("v", []):
						peak = maxf(peak, float(v))
					if peak > best:
						best = peak
						clip = str(name)
						length = maxf(float(tracks[name].get("length", 2.0)), 0.5)
	if clip == "":
		note += "  | no keyed alpha clip found"
	var box: AABB = g.box_of(node)
	g.aim(box.get_center() if box.size != Vector3.ZERO else Vector3(0, 1.3, 0), maxf(box.size.length() * 1.5, 1.6), 25.0, 10.0)
	var step := func(_dt: float, frame: int) -> void:
		if clip != "":
			MESH_FX.update(node, clip, fposmod(float(frame) / 60.0, length))
		# A force field is struck every 2.5 seconds, at a different spot each time (what a shot that
		# hits a wall next to it does in the game: scripts/fx_field_ripple.gd).
		if id == "forcefield" and frame % 150 == 20:
			var b: AABB = g.box_of(node)
			var k := (frame / 150) % 3
			var spot := b.get_center() + Vector3(b.size.x * (0.22 * (k - 1)), b.size.y * (0.15 * (1 - k)), b.size.z * (0.2 * (k - 1)))
			FIELD_RIPPLE.hit(g.get_tree(), spot, 0.5)
	return {"source": source, "note": note, "step": step, "moments": [30, 75]}


# ---- bodies: the dissolve, and the shadows ----

func _body(g: Node, index: int, lit := true) -> Array:
	var list: Array = g.pick.list_for("creature")
	if not list.is_empty():
		var cand: Dictionary = list[(g.variant + index) % list.size()]
		var real: Node3D = g.model(str(cand.resref), false, true, lit)
		if real != null:
			return [real, "real", str(cand.resref)]
	var body := Node3D.new()
	var tex := _checker(Color(0.3, 0.4, 0.55), Color(0.35, 0.45, 0.6), 64, 8)
	var torso := MeshInstance3D.new()
	var capsule := CapsuleMesh.new()
	capsule.radius = 0.28
	capsule.height = 1.5
	capsule.material = _std(tex)
	torso.mesh = capsule
	torso.position = Vector3(0.0, 0.75, 0.0)
	body.add_child(torso)
	var head := MeshInstance3D.new()
	var ball := SphereMesh.new()
	ball.radius = 0.16
	ball.height = 0.32
	ball.material = _std(_checker(Color(0.75, 0.6, 0.5), Color(0.7, 0.55, 0.45), 16, 4))
	head.mesh = ball
	head.position = Vector3(0.0, 1.65, 0.0)
	body.add_child(head)
	return [body, "synthetic", "capsule and sphere"]


func _bodies(g: Node, id: String) -> Dictionary:
	if id == "dissolve":
		# Through the area lighting (as the module builds a body) and without it: the dissolve needs
		# plain materials, and the lighting pass may replace them.
		var lit_made := _body(g, 0, true)
		var lit_ok := 0
		var lit_total := 0
		for mi in (lit_made[0] as Node3D).find_children("*", "MeshInstance3D", true, false):
			lit_total += 1
			lit_ok += 1 if FX_DISSOLVE.apply(mi as MeshInstance3D) else 0
		(lit_made[0] as Node3D).free()
		var made := _body(g, 0, false)
		var body: Node3D = made[0]
		g.stage.add_child(body)
		var meshes: Array = body.find_children("*", "MeshInstance3D", true, false)
		var tier: int = g.tier
		var dissolving := 0
		if tier >= 1:
			for mi in meshes:
				if FX_DISSOLVE.apply(mi as MeshInstance3D):
					dissolving += 1
		var box: AABB = g.box_of(body)
		var height := maxf(box.size.y, 1.8)
		g.aim(Vector3(box.get_center().x, box.get_center().y, box.get_center().z), height * 2.4, 30.0, 10.0)
		var note := "%s  | shown unlit: %d of %d meshes take the dissolve at tier %d; loaded through the area lighting %d of %d do" % [made[2], dissolving, meshes.size(), tier, lit_ok, lit_total]
		var step := func(_dt: float, frame: int) -> void:
			var p := clampf(fposmod(float(frame) / 60.0, 4.5) / 3.5, 0.0, 1.0)
			for mi in meshes:
				if dissolving > 0:
					FX_DISSOLVE.set_progress(mi as GeometryInstance3D, p)
				else:
					(mi as GeometryInstance3D).transparency = p
		return {"source": made[1], "note": note, "step": step, "moments": [30, 90, 150]}
	# shadow: three bodies on a floor that the shadow pass treats as a room.
	g.show_backdrop(false)
	var room := Node3D.new()
	room.name = "RoomA"
	g.rooms.add_child(room)
	var floor_mesh := MeshInstance3D.new()
	var slab := BoxMesh.new()
	slab.size = Vector3(14.0, 0.2, 14.0)
	var floor_mat := StandardMaterial3D.new()
	floor_mat.albedo_color = Color(0.72, 0.72, 0.74)
	slab.material = floor_mat
	floor_mesh.mesh = slab
	floor_mesh.position = Vector3(0.0, -0.1, 0.0)
	floor_mesh.layers = 2
	room.add_child(floor_mesh)
	var actors: Array = []
	var source := "synthetic"
	var note := ""
	for i in 3:
		var made := _body(g, i)
		var body: Node3D = made[0]
		body.position = Vector3(-1.6 + 1.6 * i, 0.0, 0.3 * (i % 2))
		g.stage.add_child(body)
		for mi in body.find_children("*", "MeshInstance3D", true, false):
			(mi as MeshInstance3D).layers = 1
		actors.append(body)
		if made[1] == "real":
			source = "real"
		note = made[2] if note == "" else note
	g.lighting.set_actor_source(func() -> Array: return actors)
	g.aim(Vector3(0.0, 0.8, 0.0), 6.0, 25.0, 28.0)
	return {"source": source, "note": note + "  | blobs from tier 2, a real shadow at tier 4", "moments": [40, 100]}
