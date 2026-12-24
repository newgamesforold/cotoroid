# SPDX-License-Identifier: GPL-3.0-or-later
#
# The movies the player has seen, and whether the start-up movies have played once: frontend
# state in its own file, `user://movies.cfg` (a Godot ConfigFile), apart from settings.cfg
# (which holds only what the player chose) and from every save (a movie seen is a fact about
# the player and this install, not about a game). Read by the Movies item of the main menu
# (title.gd) and by the start-up policy; written by `movie_screen.gd`, which records every
# movie that ends or is skipped, so the in-game ones (module.gd's polling), the start-up ones
# and the menu's own all land here.
#
#   [movies]
#   startup_seen = true
#   seen = ["biologo", "legal", ...]     (lowercase resrefs, sorted, no duplicates)
#
# * `--movies-file=<file>` (user args) names another file, so a test never touches the real
#   one; a headless run without it reads and writes no file at all (the list then lives in
#   memory for the run, which is all a smoke needs).
# * A missing, unreadable or corrupt file means nothing seen and no start-up run yet; it never
#   stops the game.
# * Start-up policy (`startup_due`): the setting `display/startup_movies` ("first", "every",
#   "never"), the flag `startup_seen` and the process-level `startup_run` (the title scene is
#   rebuilt when the pause menu returns to it; the movies must not replay within one run).
extends RefCounted

const DEFAULT_PATH := "user://movies.cfg"
const SECTION := "movies"

static var path := DEFAULT_PATH
static var _seen := PackedStringArray()
static var startup_seen := false
## True once the start-up movies have been offered in this process (not persisted).
static var startup_run := false
static var _loaded := false
## The last problem reading or writing the file ("" when none).
static var problem := ""
## The game whose movies the file holds (the core's game id: "k1", "k2"); KotOR I's section is
## `[movies]` as always, another game's is `[movies_<game>]`. Set by the title (set_game).
static var game := ""


static func parse_args(args: PackedStringArray) -> void:
	for arg in args:
		if arg.begins_with("--movies-file="):
			path = arg.substr(14)
			_loaded = false


## The file in use: `path`, except that a headless run never touches the real user://movies.cfg
## unless `--movies-file=<file>` names a file.
static func _file() -> String:
	if path == DEFAULT_PATH and DisplayServer.get_name() == "headless":
		return ""
	return path


## Forgets what is in memory and reads the file again at the next call (the smokes' reset).
static func reset() -> void:
	_seen = PackedStringArray()
	startup_seen = false
	startup_run = false
	_loaded = false
	problem = ""


static func load_file() -> bool:
	_seen = PackedStringArray()
	startup_seen = false
	_loaded = true
	problem = ""
	var file := _file()
	if file == "" or not FileAccess.file_exists(file):
		return false
	var cfg := ConfigFile.new()
	var err := cfg.load(file)
	if err != OK:
		problem = "movies file unreadable (error %d): nothing seen" % err
		return false
	var flag: Variant = cfg.get_value(_section(), "startup_seen", false)
	startup_seen = typeof(flag) == TYPE_BOOL and flag
	var listed: Variant = cfg.get_value(_section(), "seen", PackedStringArray())
	if typeof(listed) == TYPE_ARRAY or typeof(listed) == TYPE_PACKED_STRING_ARRAY:
		for item in listed:
			if typeof(item) == TYPE_STRING:
				_insert(String(item))
	return true


static func ensure() -> void:
	if not _loaded:
		load_file()


# Keeps `_seen` sorted and free of duplicates. Returns true when `resref` was new.
static func _insert(resref: String) -> bool:
	var name := resref.strip_edges().to_lower()
	if name == "":
		return false
	var at := _seen.find(name)
	if at >= 0:
		return false
	_seen.append(name)
	_seen.sort()
	return true


## The resrefs seen so far, sorted (lowercase).
static func list() -> PackedStringArray:
	ensure()
	return _seen.duplicate()


static func has(resref: String) -> bool:
	ensure()
	return _seen.has(resref.strip_edges().to_lower())


## Records a movie as seen (a movie that ended or was skipped). Writes the file only when the
## list grew. Returns true when it was new.
static func add(resref: String) -> bool:
	ensure()
	if not _insert(resref):
		return false
	save_file()
	return true


## Records that the start-up movies have played (the "first launch only" flag).
static func mark_startup_seen() -> void:
	ensure()
	if startup_seen:
		return
	startup_seen = true
	save_file()


static func save_file() -> String:
	ensure()
	var file := _file()
	if file == "":
		problem = ""
		return problem
	var cfg := ConfigFile.new()
	# The other game's section stays (an unreadable file is simply replaced).
	if FileAccess.file_exists(file):
		cfg.load(file)
	cfg.set_value(_section(), "startup_seen", startup_seen)
	cfg.set_value(_section(), "seen", _seen)
	var err := cfg.save(file)
	problem = "" if err == OK else "movies file not saved (error %d)" % err
	return problem


## Whether the start-up movies are to play now. `mode` is the setting's value, `forced` the
## command line (`--startup-movies=1`: 1, `=0`: 0, absent: -1) which beats everything else
## (including a headless run and `startup_run`), `headless` whether there is no display.
static func startup_due(mode: String, already_seen: bool, already_run: bool, headless: bool, forced := -1) -> bool:
	if forced == 0:
		return false
	if forced == 1:
		return true
	if headless or already_run:
		return false
	match mode:
		"every":
			return true
		"never":
			return false
	return not already_seen


static func _section() -> String:
	return SECTION if game == "" or game == "k1" else "%s_%s" % [SECTION, game]


## Switches to `next`'s movies ("k1", "k2", "" = KotOR I's); the file is read again at the next call.
static func set_game(next: String) -> void:
	if next == game:
		return
	game = next
	_seen = PackedStringArray()
	startup_seen = false
	_loaded = false
