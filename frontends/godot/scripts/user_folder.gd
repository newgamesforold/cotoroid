# SPDX-License-Identifier: GPL-3.0-or-later
#
# The exported game's own user folder. Every run of this project used to share Godot's
# `app_userdata/Cotoroid (Godot frontend)`: the installed game, a developer's editor runs and the
# smoke tests. Smoke runs once rotated the installed game's log away while it was frozen,
# and they shared one settings file. An exported build (feature `template`) now keeps
# `%APPDATA%\Cotoroid` (project.godot: `config/custom_user_dir_name.template`); editor runs keep the
# old folder, and the tests give Godot a home of their own (tests/common `godot_command`).
#
# On an exported build's first start this carries the player's files over from the old folder:
# the settings, the action bars, the character presets, the movies seen and the pad bindings. A
# file already in the new folder is never overwritten, and the old folder is left as it is. First
# in the autoload list, so it runs before anything reads those files. Presentation only.
extends Node

## The folder every run shared before, under the OS data folder (`%APPDATA%` on Windows,
## `$XDG_DATA_HOME` on Linux).
const OLD_FOLDER := "Godot/app_userdata/Cotoroid (Godot frontend)"
const OLD_FOLDER_UNIX := "godot/app_userdata/Cotoroid (Godot frontend)"
## The player's files there.
const CARRIED: Array[String] = ["settings.cfg", "action_bars.cfg", "character_presets.cfg", "movies.cfg", "pad_bindings.cfg"]


static func old_folder_relative() -> String:
	return OLD_FOLDER if OS.get_name() == "Windows" else OLD_FOLDER_UNIX


func _init() -> void:
	if OS.has_feature("template"):
		carry_over(OS.get_data_dir().path_join(old_folder_relative()), OS.get_user_data_dir())


## Copies each CARRIED file that `from` has and `to` lacks into `to` (made if missing). Returns the
## names copied. Nothing when the two are the same folder or `from` does not exist.
static func carry_over(from: String, to: String) -> PackedStringArray:
	var copied := PackedStringArray()
	if from.simplify_path() == to.simplify_path() or not DirAccess.dir_exists_absolute(from):
		return copied
	DirAccess.make_dir_recursive_absolute(to)
	for file_name in CARRIED:
		var src := from.path_join(file_name)
		var dst := to.path_join(file_name)
		if FileAccess.file_exists(src) and not FileAccess.file_exists(dst):
			if DirAccess.copy_absolute(src, dst) == OK:
				copied.append(file_name)
	return copied
