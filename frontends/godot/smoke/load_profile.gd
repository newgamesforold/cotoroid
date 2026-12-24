# SPDX-License-Identifier: GPL-3.0-or-later
#
# Where a module load spends its time. Loads scenes/module.tscn with
# the user args of the module smoke (--profile=<p> --module=<m>), with the timers of
# scripts/load_profile.gd on, then lets it run --frames=<n> frames (default 90) and prints counts
# and times only, never text:
#   load_profile: <phase>=<ms> n=<count>   one per phase (nested phases are inclusive)
#   load_profile_total: load_ms=<n>         add_child of the scene, as the player waits for it
#   load_profile_frames: first=<ms,...> median=<ms> max_after=<ms>   the frames after the load
#   load_profile_gap: ms=<n> frames_during=<n>   longest stretch with no frame while loading
# Run headless (no GPU work: upload and shader compiles do not show) or in a window
# (`-w --resolution 1600x900`, where the first frames after the load show them).
extends Node

const LOAD_PROFILE := preload("res://scripts/load_profile.gd")
const PHASES := [
	"core_load", "refresh_area", "build_rooms", "build_entities", "overlays_fixups", "panels_and_rest",
	"template_total", "model_path", "gltf_append", "gltf_generate", "read_tracks", "emitters_apply",
	"process_model", "mesh_fx_prepare", "copy_of", "bind", "entity_body", "entity_head", "entity_weapons", "room_collision", "door_collision", "entity_tag_and_nodes",
	"glb_kib", "prefetch_wait", "prefetched", "prefetch_unused", "stunt_prefetched", "stunt_parsed_late",
]

var _main: Node3D
var _frames := 90
var _during := 0
var _last_usec := 0
var _gap_usec := 0
var _deltas: Array = []
var _counting := true
var _anonymous := RegEx.create_from_string("@[A-Za-z0-9]+@[0-9]+")


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--frames="):
			_frames = arg.substr(9).to_int()
	LOAD_PROFILE.enable()
	get_tree().process_frame.connect(_on_frame)
	_main = load("res://scenes/module.tscn").instantiate()
	_last_usec = Time.get_ticks_usec()
	var started := Time.get_ticks_usec()
	add_child(_main)
	# With a loading screen up the scene builds over several frames (it waits for them); `loaded`
	# goes true in the frame in which the build that follows it, all in one go, is done.
	while not _main.get("loaded") and _counting and Time.get_ticks_usec() - started < 120000000:
		await get_tree().process_frame
	var load_us := Time.get_ticks_usec() - started
	_gap_usec = maxi(_gap_usec, Time.get_ticks_usec() - _last_usec)
	_counting = false
	print("load_profile_total: load_ms=%.1f" % (float(load_us) / 1000.0))
	if _main.get("loaded"):
		print("load_profile_tick: %d" % _main.get_node("World").tick())
	if "--signature" in OS.get_cmdline_user_args() and _main.get("loaded"):
		_print_signature()
	LOAD_PROFILE.report(PHASES)
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--dump-models="):
			var f := FileAccess.open(arg.substr(14), FileAccess.WRITE)
			for m in LOAD_PROFILE.models:
				f.store_line("%s,%d,%.1f,%.1f,%s" % [m[0], m[1], m[2], m[3], m[4] if m.size() > 4 else ""])
	var by_cost := LOAD_PROFILE.models.duplicate()
	by_cost.sort_custom(func(a, b): return a[2] + a[3] > b[2] + b[3])
	for m in by_cost.slice(0, 10):
		print("load_profile_model: %s kib=%d append=%.0f generate=%.0f" % [m[0], m[1], m[2], m[3]])
	print("load_profile_gap: ms=%.1f frames_during=%d" % [float(_gap_usec) / 1000.0, _during])
	if _main.get("loaded"):
		_print_textures()
	_deltas.clear()
	_last_usec = Time.get_ticks_usec()
	_run.call_deferred()


func _on_frame() -> void:
	var now := Time.get_ticks_usec()
	if _counting:
		_during += 1
		_gap_usec = maxi(_gap_usec, now - _last_usec)
	else:
		_deltas.append(now - _last_usec)
	_last_usec = now


func _run() -> void:
	while _deltas.size() < _frames:
		await get_tree().process_frame
	if not _main.get("loaded"):
		printerr("load_profile: module did not load")
		get_tree().quit(3)
		return
	var first := []
	for d in _deltas.slice(0, 8):
		first.append("%.0f" % (float(d) / 1000.0))
	var rest := _deltas.slice(mini(8, _deltas.size() - 1))
	rest.sort()
	print("load_profile_frames: first=%s median=%.1f max_after=%.1f" % [
		",".join(first), float(rest[rest.size() / 2]) / 1000.0, float(rest[-1]) / 1000.0])
	get_tree().quit(0)


# ---------------------------------------------------------------- textures in the scene
# The distinct textures the built scene's materials hold (StandardMaterial3D slots and ShaderMaterial
# parameters, on every mesh surface and override), with an estimate of their video memory: the
# Image data size with its mips as stored, RGB8 counted as RGBA8 (the renderer uploads it so), a
# cube map six faces. Headless the renderer is a dummy, so this is an estimate from the images, not
# a reading of the GPU; it is the same estimate for both cache layouts.
#   load_profile_textures: distinct=<n> vram_kib=<n> no_mips=<n>
#   load_profile_textures_format: <Image.Format>=<count>,<kib> ...
func _print_textures() -> void:
	var seen := {}
	for root_name in ["Rooms", "Entities"]:
		var root := _main.get_node_or_null(root_name)
		if root == null:
			continue
		for n in root.find_children("*", "GeometryInstance3D", true, false):
			var mats: Array = []
			var gi := n as GeometryInstance3D
			mats.append(gi.material_override)
			mats.append(gi.material_overlay)
			if n is MeshInstance3D and (n as MeshInstance3D).mesh != null:
				var mi := n as MeshInstance3D
				for s in mi.mesh.get_surface_count():
					mats.append(mi.get_active_material(s))
					mats.append(mi.mesh.surface_get_material(s))
			for m in mats:
				_collect_textures(m, seen)
	var total := 0
	var no_mips := 0
	var by_format := {}
	for t in seen.values():
		var img: Image = null
		var faces := 1
		if t is Texture2D:
			img = (t as Texture2D).get_image()
		elif t is Cubemap:
			img = (t as Cubemap).get_layer_data(0)
			faces = 6
		if img == null:
			by_format["none"] = by_format.get("none", [0, 0])
			by_format["none"][0] += 1
			continue
		var size := img.get_data_size() * faces
		if img.get_format() == Image.FORMAT_RGB8:
			size = size * 4 / 3
		if not img.has_mipmaps():
			no_mips += 1
		total += size
		var key := str(img.get_format())
		if not by_format.has(key):
			by_format[key] = [0, 0]
		by_format[key][0] += 1
		by_format[key][1] += size
	print("load_profile_textures: distinct=%d vram_kib=%d no_mips=%d" % [seen.size(), total / 1024, no_mips])
	var parts := PackedStringArray()
	for k in by_format:
		parts.append("%s=%d,%d" % [k, by_format[k][0], by_format[k][1] / 1024])
	print("load_profile_textures_format: %s" % " ".join(parts))


func _collect_textures(m: Material, seen: Dictionary) -> void:
	if m == null:
		return
	if m is BaseMaterial3D:
		for p in ["albedo_texture", "emission_texture", "normal_texture", "detail_albedo", "roughness_texture", "metallic_texture", "ao_texture"]:
			var t: Variant = m.get(p)
			if t is Texture:
				seen[(t as Texture).get_rid()] = t
	elif m is ShaderMaterial and (m as ShaderMaterial).shader != null:
		var sm := m as ShaderMaterial
		for u in sm.shader.get_shader_uniform_list():
			var v: Variant = sm.get_shader_parameter(u["name"])
			if v is Texture2D or v is Cubemap:
				seen[(v as Texture).get_rid()] = v
	if m.next_pass != null:
		_collect_textures(m.next_pass, seen)


# ---------------------------------------------------------------- scene signature
# A text of the built scene (rooms and entities): node paths, classes, transforms, meshes,
# materials, clips (counts, lengths, loop modes, the tracks' paths and key counts and values
# but not the key times, which `clone_clip` keeps in 64 bits where `duplicate` rounded them to
# 32) and light settings, and its SHA-256, to compare two ways of building the same module.
func _signature_of(root: Node, text: PackedStringArray) -> void:
	var base := root.get_parent()
	for n in [root] + root.find_children("*", "", true, false):
		# Names a node is given by the engine (`@Type@12`) count up in creation order, which threads change.
		var line := "%s|%s" % [_anonymous.sub(String(base.get_path_to(n)), "@N", true), n.get_class()]
		if n is Node3D:
			var t: Transform3D = n.transform
			line += "|T%s" % [_r(t.origin) + _r(t.basis.x) + _r(t.basis.y) + _r(t.basis.z)]
			line += "|v%d" % [1 if n.visible else 0]
		for k in n.get_meta_list():
			line += "|m:" + String(k)
		if n is MeshInstance3D and n.mesh != null:
			var mi := n as MeshInstance3D
			line += "|S%d|A%s" % [mi.mesh.get_surface_count(), _r(mi.mesh.get_aabb().size)]
			for s in mi.mesh.get_surface_count():
				line += "|M" + _material(mi.get_active_material(s))
		elif n is Light3D:
			line += "|L%s,%s,%s" % [str(snappedf(n.light_energy, 0.0001)), str(n.light_color), str(snappedf(n.omni_range if n is OmniLight3D else 0.0, 0.0001))]
		elif n is AnimationPlayer:
			for lib_name in n.get_animation_library_list():
				var lib: AnimationLibrary = n.get_animation_library(lib_name)
				for clip in lib.get_animation_list():
					var a: Animation = lib.get_animation(clip)
					line += "|C%s,%d,%s,%d,%s" % [clip, a.get_track_count(), str(snappedf(a.length, 0.0001)), a.loop_mode, str(a.get_meta("kotor_transition", "-"))]
					var acc := PackedStringArray()
					for i in a.get_track_count():
						var s := "%s:%d:%d" % [String(a.track_get_path(i)), a.track_get_type(i), a.track_get_key_count(i)]
						if a.track_get_key_count(i) > 0:
							s += ":" + str(a.track_get_key_value(i, 0)) + ":" + str(a.track_get_key_value(i, a.track_get_key_count(i) - 1))
						acc.append(s)
					line += "," + ",".join(acc).sha256_text().substr(0, 12)
		text.append(line)


func _material(m: Material) -> String:
	if m == null:
		return "-"
	var s := m.get_class()
	if m is BaseMaterial3D:
		var b := m as BaseMaterial3D
		s += ",%s,%d,%d,%d,%d" % [str(b.albedo_color), b.transparency, b.blend_mode, b.shading_mode, b.cull_mode]
		if b.albedo_texture != null:
			s += ",tex%dx%d" % [b.albedo_texture.get_width(), b.albedo_texture.get_height()]
	elif m is ShaderMaterial:
		var sm := m as ShaderMaterial
		s += ",%s" % [sm.shader.code.sha256_text().substr(0, 10) if sm.shader != null else "-"]
		for u in sm.shader.get_shader_uniform_list() if sm.shader != null else []:
			var v: Variant = sm.get_shader_parameter(u["name"])
			if v is Cubemap:
				s += ",%s=cube%dx%d" % [u["name"], v.get_width(), v.get_height()]
				continue
			s += ",%s=%s" % [u["name"], (("tex%dx%d" % [v.get_width(), v.get_height()]) if v is Texture2D else str(v))]
	return s


func _r(v: Vector3) -> String:
	return "%.4f,%.4f,%.4f;" % [v.x, v.y, v.z]


func _print_signature() -> void:
	var text := PackedStringArray()
	for name in ["Rooms", "Entities"]:
		var n := _main.get_node_or_null(name)
		if n != null:
			_signature_of(n, text)
	var all := "\n".join(text)
	print("load_profile_signature: %s lines=%d" % [all.sha256_text().substr(0, 16), text.size()])
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--dump-signature="):
			var f := FileAccess.open(arg.substr(17), FileAccess.WRITE)
			f.store_string(all)
