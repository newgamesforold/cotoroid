# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke test of the exported game's one-time carry-over (scripts/user_folder.gd): the
# player's files in the old shared folder are copied into the game's own, a file already there is
# never overwritten, a file not in the list stays behind, and nothing happens when the old folder is
# missing or is the new one. Synthetic files under user:// only. Prints USER_FOLDER_OK.
extends Node

const USER_FOLDER := preload("res://scripts/user_folder.gd")

var _failures := 0


func _ready() -> void:
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("user_folder_smoke FAIL: %s" % what)


func _write(path: String, text: String) -> void:
	var f := FileAccess.open(path, FileAccess.WRITE)
	f.store_string(text)
	f.close()


func _read(path: String) -> String:
	return FileAccess.get_file_as_string(path)


func _run() -> void:
	# The test reads this: a test's Godot has a home of its own (tests/common `godot_command`).
	print("user_folder: user_dir=%s" % OS.get_user_data_dir())
	var root := ProjectSettings.globalize_path("user://user_folder_smoke")
	var old := root.path_join("old")
	var new := root.path_join("new/Cotoroid")
	for d in [old, new]:
		if DirAccess.dir_exists_absolute(d):
			for f in DirAccess.get_files_at(d):
				DirAccess.remove_absolute(d.path_join(f))
	DirAccess.make_dir_recursive_absolute(old)
	_write(old.path_join("settings.cfg"), "old settings")
	_write(old.path_join("movies.cfg"), "old movies")
	_write(old.path_join("pad_bindings.cfg"), "old pads")
	_write(old.path_join("stray.cfg"), "a smoke's file")

	_check(USER_FOLDER.carry_over(old, old).is_empty(), "nothing when both are the same folder")
	_check(USER_FOLDER.carry_over(root.path_join("missing"), new).is_empty(), "nothing from a missing folder")

	# The new folder does not exist yet; it already holds pad bindings of its own once made.
	DirAccess.make_dir_recursive_absolute(new)
	_write(new.path_join("pad_bindings.cfg"), "new pads")
	var copied := USER_FOLDER.carry_over(old, new)
	_check(Array(copied) == ["settings.cfg", "movies.cfg"], "copies the player's files it lacks (%s)" % [copied])
	_check(_read(new.path_join("settings.cfg")) == "old settings", "settings carried over")
	_check(_read(new.path_join("pad_bindings.cfg")) == "new pads", "a file already there is kept")
	_check(not FileAccess.file_exists(new.path_join("stray.cfg")), "a file not in the list stays behind")
	_check(FileAccess.file_exists(old.path_join("settings.cfg")), "the old folder is left as it is")
	_check(USER_FOLDER.carry_over(old, new).is_empty(), "a second start copies nothing")

	# Into a folder that does not exist yet.
	var fresh := root.path_join("fresh/Cotoroid")
	if DirAccess.dir_exists_absolute(fresh):
		for f in DirAccess.get_files_at(fresh):
			DirAccess.remove_absolute(fresh.path_join(f))
	var into_fresh := USER_FOLDER.carry_over(old, fresh)
	_check(into_fresh.size() == 3 and FileAccess.file_exists(fresh.path_join("pad_bindings.cfg")), "makes the new folder (%s)" % [into_fresh])

	if _failures == 0:
		print("USER_FOLDER_OK")
		get_tree().quit(0)
	else:
		get_tree().quit(1)
