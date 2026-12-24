# SPDX-License-Identifier: GPL-3.0-or-later
#
# Compiles every shader file of the frontend, so that the Rust test can read the log for Godot's
# SHADER ERROR. A shader that fails to compile is not an error to a script: its mesh draws plain
# grey, which is how the shockwave of a scripted explosion showed as a world-sized grey plane
# Godot compiles on setting the code, also headless.
extends Node

const SHADERS := "res://shaders"
# The effects redesign keeps its shaders beside its scripts.
const MORE_SHADERS := ["res://scripts/fx_redesign/shaders"]
const EMITTERS := preload("res://scripts/emitters.gd")
# Files that are templates, given a #define by the script that uses them.
# fx_particle.gdshader takes any of its defines together (scripts/fx_particles.gd `_particle_shader`): every combination it can make.
const VARIANTS := {
	"area_sky.gdshader": ["ENV_CUBE", "ENV_2D"],
	"fx_particle.gdshader": ["NONE_SET", "ADDITIVE", "STREAK", "ADDITIVE\n#define STREAK", "LIT", "LIT\n#define STREAK", "SIXWAY"],
}


func _ready() -> void:
	var count := 0
	for file in DirAccess.get_files_at(SHADERS):
		if not file.ends_with(".gdshader"):
			continue
		var path := "%s/%s" % [SHADERS, file]
		if VARIANTS.has(file):
			for define in VARIANTS[file]:
				var shader := Shader.new()
				shader.code = "#define %s\n%s" % [define, FileAccess.get_file_as_string(path)]
		else:
			load(path)
		count += 1
	for dir in MORE_SHADERS:
		for file in DirAccess.get_files_at(dir):
			if file.ends_with(".gdshader"):
				load("%s/%s" % [dir, file])
				count += 1
	# Shaders written by scripts: the sheet particles of emitters.gd, one per blend.
	for blend in ["lighten", "punch", "normal"]:
		var built: Shader = EMITTERS._sheet_particle_shader(blend)
		var shader := Shader.new()
		shader.code = built.code
		count += 1
	print("SHADERS_COMPILE_SMOKE_OK %d" % count)
	get_tree().quit(0)
