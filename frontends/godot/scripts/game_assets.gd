# SPDX-License-Identifier: GPL-3.0-or-later
#
# The per-game title assets (ADR-0064 decision 10, phase K2-1): the names of the content the
# title screen and its start-up draw on, one entry per game, keyed by the game id the core
# reports (CotoroidWorld.active_game(): "k1" or "k2", the game of the active content profile).
# Nothing in the scripts names a game's content outside this table. Names only: the content
# itself is read from the profile's resource stack and the asset cache, never from the project.
#
#   title           the game's name, shown when the logo texture is missing
#   menu_music      the StreamMusic track the menu loops
#   startup_movies  the movies played before the menu, in order (a movie the profile does not
#                   hold is skipped by the movie layer)
#   logo_texture    the logo's texture resref (a cache texture)
#   menu_model      the model of the menu scene behind the menu (the evolving backdrop's fallback)
#   menu_scenes     the scene for each value of the title's Sith Lord (title.gd); [] = menu_model
#   menu_hidden     meshes of the menu scene that are not drawn
#   accent, text   the colours of the menu bars and their labels
#   shot_table      the vista table (title_shots.gd) for the evolving backdrop; "" for none
#
# KotOR I's values are the ones the title always used (provisional where title.gd said so: the start-up movies and the music).
# KotOR II's are chosen from the names its content
# holds and are all PROVISIONAL until they are checked against the original game.
extends RefCounted

const K1 := "k1"
const K2 := "k2"

const TABLE := {
	"k1": {
		"title": "Knights of the Old Republic",
		"menu_music": "mus_theme_cult",
		"startup_movies": ["legal", "biologo", "leclogo"],
		"logo_texture": "logo_sw_02",
		"menu_model": "mainmenu",
		"menu_scenes": [],
		"menu_hidden": [],
		"accent": Color(0.4, 0.86, 1.0),
		"text": Color(0.5, 0.64, 0.76),
		"shot_table": "res://data/title_shots.json",
	},
	# KotOR II, from its content's names (the movie files, StreamMusic, the GUI texture pack, the
	# model archive) and from screenshots of the original's menu:
	#  * startup_movies: its Movies folder holds legal, leclogo and obsidianent (and aspyr, the
	#    Steam port's own logo, left out); the order is a guess.
	#  * menu_scenes: the value the last save carried from the story global
	#    GBL_MAIN_SITH_LORD picks the scene: 0 Sion, 1 Nihilus with two Twi'leks and a cannok
	#    (TSLRCM's), 2 Nihilus, 3 Kreia in dark robes, 4 a room for the player's character (not
	#    drawn yet); any other value, and no save yet, Sion. menu_model is the first.
	#    `mainmenu` itself is KotOR I's scene (Malak), left over in the archive: never shown.
	#  * menu_hidden: the plane behind the figure is black with two green lines across it. The owner
	#    does not want the lines, and black is what is behind the plane anyway.
	#  * menu_music: mus_sion whatever the scene.
	#  * accent, text: the green of the original's menu bars (mainmenu8x6_p.gui), the text lighter
	#    so it reads at our size.
	#  * logo_texture: swpc_tex_gui.erf holds kotor2logo (K2CP's override carries a larger copy).
	#  * shot_table: no vistas are picked for KotOR II, so the evolving backdrop falls to the menu
	#    scene.
	"k2": {
		"title": "Knights of the Old Republic II",
		"menu_music": "mus_sion",
		"startup_movies": ["legal", "obsidianent", "leclogo"],
		"logo_texture": "kotor2logo",
		"menu_model": "mainmenu01",
		"menu_scenes": ["mainmenu01", "mainmenu02", "mainmenu03", "mainmenu04", "mainmenu05"],
		"menu_hidden": ["plane01"],
		"accent": Color(0.16, 0.8, 0.62),
		"text": Color(0.42, 0.78, 0.68),
		"shot_table": "",
	},
}


## The table entry for `game`. An empty or unknown game (no profile could be opened, so the core
## has no game to report) gets KotOR I's: the title still shows something, and the profile's own
## error is on the screen.
static func for_game(game: String) -> Dictionary:
	return TABLE[game] if TABLE.has(game) else TABLE[K1]


## The game the title is for, from a world or a stand-in that may not know (`active_game`).
static func game_of(world: Object) -> String:
	if world != null and world.has_method("active_game"):
		return String(world.active_game())
	return ""


## Resolves a `--game=` value against `--profile=` (`profile`, may be empty) with the setup
## object (a CotoroidSetup or a stand-in with profile_for_game/game_of_profile/last_error).
## Returns {"profile": text} or {"error": text}. KotOR II while it is off, an unknown game, a
## profile of the other game and a build without the setup are all refused, never replaced.
static func resolve_arg(game: String, profile: String, setup: Object) -> Dictionary:
	if setup == null or not setup.has_method("profile_for_game"):
		return {"error": "--game=%s cannot be used: this build has no game setup" % game}
	var resolved := String(setup.profile_for_game(game))
	if resolved == "":
		return {"error": "--game=%s: %s" % [game, String(setup.last_error())]}
	if profile != "":
		var of_profile := String(setup.game_of_profile(profile))
		if of_profile != game.strip_edges().to_lower():
			return {"error": "--game=%s and --profile=%s name different games" % [game, profile]}
		return {"profile": profile}
	return {"profile": resolved}


## A CotoroidSetup reading `config_path` (the configuration file the caller's world reads; empty =
## search), or null in a build without the extension class.
static func new_setup(config_path := "") -> Object:
	if not ClassDB.class_exists("CotoroidSetup"):
		return null
	var setup: Object = ClassDB.instantiate("CotoroidSetup")
	if setup != null and config_path != "" and setup.has_method("use_config_file"):
		setup.use_config_file(config_path)
	return setup
