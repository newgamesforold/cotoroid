# SPDX-License-Identifier: GPL-3.0-or-later
#
# The hand-off between the title scene and the module scene (main menu).
# Static state that survives a scene change:
#
# * a *request* from the title: {kind: "new" | "load", profile, module, file, player, mode}. "new"
#   names the module a new game starts in and the character creator's `player` (empty: the
#   default player), "load" the save file (a bare name from
#   CotoroidWorld.list_saves) a Continue or a Load restores. module.gd takes it in `_ready`
#   only when no command-line start argument is given (`--module`, `--content`, `--load`,
#   `--from-save`, `--from-cotoroid-save`): those keep working exactly as before and win.
# * a *notice* for the title: when a title-started start fails, the module scene sends the
#   player back to the title with the core's message, which the title shows under its items.
# * `back_to_title` is the one way back to the title (the pause menu's and the death
#   screen's "Main menu"); the old scene, its world included, is freed by the scene change.
#
# Presentation only: nothing here is core state, a hash or a save.
extends RefCounted

const TITLE_SCENE := "res://scenes/title.tscn"
const MODULE_SCENE := "res://scenes/module.tscn"

## The user-arg prefixes (after `--`) that start a game by themselves and so skip the title.
const START_ARGS := ["--module=", "--content=", "--load=", "--from-save=", "--from-cotoroid-save="]

static var request := {}
static var notice := ""
## The profile the title switched to (the Switch game entry), kept for the rest of the process so a
## `--profile=`/`--game=` argument cannot undo it when the title reloads.
static var switched_profile := ""
## (ADR-0031 amendment 26) A load that came back because the save's content differs: {file, check}
## (`check` is CotoroidWorld.check_saved's), for the title to ask with save_forward.gd.
static var choice := {}


## Whether the command line names a start (any of START_ARGS).
static func start_args_given(args := OS.get_cmdline_user_args()) -> bool:
	for arg in args:
		for prefix in START_ARGS:
			if String(arg).begins_with(prefix):
				return true
	return false


## A new game in `module`. `player` is the character creator's player (the `pc_*` values of
## CotoroidWorld.creation_args); empty for the default player.
static func request_new(profile: String, module: String, player := {}) -> void:
	request = {"kind": "new", "profile": profile, "module": module, "file": "", "player": player.duplicate(true)}


## A load of the listed save `file`. `mode` is how (CotoroidWorld.load_saved_mode: "exact" or
## empty, "forward", "own"; ADR-0031 amendment 26), chosen on the title by save_forward.gd.
static func request_load(profile: String, file: String, mode := "") -> void:
	request = {"kind": "load", "profile": profile, "module": "", "file": file, "mode": mode}


static func has_request() -> bool:
	return not request.is_empty()


## The pending request (empty when none), and forgets it.
static func take_request() -> Dictionary:
	var taken := request
	request = {}
	return taken


static func set_choice(file: String, check: Dictionary) -> void:
	choice = {"file": file, "check": check}


## The pending choice (empty when none), and forgets it.
static func take_choice() -> Dictionary:
	var taken := choice
	choice = {}
	return taken


static func set_notice(text: String) -> void:
	notice = text


## The message for the title (empty when none), and forgets it.
static func take_notice() -> String:
	var taken := notice
	notice = ""
	return taken


## Changes to the title scene; the running scene is freed (and its world with it).
static func back_to_title(tree: SceneTree) -> void:
	request = {}
	tree.change_scene_to_file.call_deferred(TITLE_SCENE)
