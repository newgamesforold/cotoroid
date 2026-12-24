# SPDX-License-Identifier: GPL-3.0-or-later
#
# The player's settings: one table of settings, a Godot ConfigFile at
# user://settings.cfg read at start-up and written whenever one changes. A missing,
# unreadable or corrupt file (or a value of the wrong type) gives the defaults; it never
# stops the game. Settings are frontend state: nothing here is in a save or a snapshot.
#
# The Settings screen (settings_screen.gd, opened from the pause menu) draws whatever
# TABLE lists, so a later setting is one row. The key bindings are the
# "[keys]" section: the preset name and only the actions that differ from it
# (`preset="classic"`, `open_journal=["O", ""]`), written when they are not the Modern
# defaults and applied by `apply_keys()` at start-up, before any screen reads the key
# map (keymap.gd `configure` drops anything broken and keeps the preset's keys).
#
# * `get_value(key)` / `set_value(key, value)` (the write happens inside set_value);
# * `apply(world)` puts the settings that the core's adapter needs into a CotoroidWorld
#   (the game difficulty, the party tactics, ADR-0056, the host skip option, ADR-0018 amendment 5, and the minigame stand-in, ADR-0041). Call it after a world is created; the
#   adapter itself keeps the option across loads and restores.
# * `--settings=<file>` (user args) names another file, so a test never touches the real one;
#   a headless run without it reads and writes no file at all.
#
# Audio: the "[audio]" section, five volume sliders (settings_audio.gd lists the
# rows and the buses they set; `apply` puts them on the buses; the Settings page shows them on
# an Audio page of its own).
#
# Graphics: the "[graphics]" section, whose rows, presets and way of being
# put to work are settings_graphics.gd's (ROWS is appended to TABLE below, so they read and
# write like every other row; the Settings page shows them on a Graphics page of their own).
# `apply(world)` also puts them to work (`apply_graphics`), with no world needed. A "choice"
# row (kind "choice") has a sixth element: its options as [value, label] pairs, and only
# one of those values is accepted. Choosing a preset fills the quality rows; changing a
# quality row by hand names the preset it then equals, or "custom" (graphics `reconcile`).
extends RefCounted

const KEYMAP := preload("res://scripts/keymap.gd")
const GRAPHICS := preload("res://scripts/settings_graphics.gd")
const AUDIO := preload("res://scripts/settings_audio.gd")

const DEFAULT_PATH := "user://settings.cfg"

## Game difficulty: easy, normal or difficult. A global option, never part of a save;
## `apply(world)` puts it on every world the module scene creates or restores.
const DIFFICULTY := "gameplay/difficulty"
## Party tactics (ADR-0056): smart or classic. A global option like the difficulty; `apply(world)` puts it on
## every world the module scene creates or restores. Smart by default: the core's own value is Classic.
const PARTY_TACTICS := "gameplay/party_tactics"
## Enemy tactics (ADR-0056 decision 13): classic or smart. Classic by default, the same path as the party tactics.
const ENEMY_TACTICS := "gameplay/enemy_tactics"
## Whether companions use healing items / buff items from the pack of their own accord (both tactics). On by default.
const COMPANION_HEALING_ITEMS := "gameplay/companion_healing_items"
const COMPANION_BUFF_ITEMS := "gameplay/companion_buff_items"
const SKIP_ALL := "cutscenes/skip_all"
## The control system (control_style.gd): mouse_look (the mouse turns the camera, the target is what the screen
## centre points at) or cursor (a free cursor; hold the right button to turn the camera). Separate
## from the key presets (keymap.gd: Modern, Classic). The "controls/" rows are drawn on the Controls
## page (controls_screen.gd), not the General page.
const CONTROL_STYLE := "controls/style"
## Mouse look: how far the camera turns for each pixel the mouse moves (and the stick's speed).
const MOUSE_SENSITIVITY := "controls/mouse_sensitivity"
## The gamepad's right stick, the same scale (control_style.gd `sensitivity_scale`).
const STICK_SENSITIVITY := "controls/stick_sensitivity"
const INVERT_LOOK := "controls/invert_look"
## Mouse look and gamepad: the dot at the screen centre (control_style.gd). The soft target keeps its
## outline and name either way.
const SHOW_RETICLE := "controls/show_reticle"
## Autosave (ADR-0057): on entering an area, at the content's autosave call and when the galaxy
## map opens, into three rotating files (autosave.gd). A frontend option, never part of a save.
const AUTOSAVE := "saves/autosave"
const MINIGAME_STAND_IN := "minigames/stand_in"
const MINIGAME_AIM_SENSITIVITY := "minigames/aim_sensitivity"
const ENEMY_HP_BARS := "display/enemy_hp_bars"
## Status looks on creatures (poison, ...; ADR-0026 amendment 29).
const STATUS_LOOKS := "display/status_looks"
## Effect icons under each party portrait (frontend only).
const PARTY_EFFECTS := "display/party_effects"
const EVOLVING_MENU := "display/evolving_menu"
const STARTUP_MOVIES := "display/startup_movies"
## Play with the applied mod set (the `k1-modded` profile); the Mods page holds the switch too.
const USE_MODS := "content/use_mods"
## Whether the "How mods work" panel of the Mods page is open (open until the player closes it).
const MODS_HOWTO := "content/mods_howto_open"
const DIALOGUE_TEXT_SCALE := "dialogue/text_scale"
const DIALOGUE_OPACITY := "dialogue/panel_opacity"
const DIALOGUE_INPUT_LOCK := "dialogue/input_lock"
const DIALOGUE_TYPEWRITER := "dialogue/typewriter"
const COMBAT_PAUSE_SIGHTED := "combat/pause_sighted"
const COMBAT_PAUSE_ORDER_FAILED := "combat/pause_order_failed"
const COMBAT_PAUSE_MEMBER_LOW := "combat/pause_member_low"
const COMBAT_PAUSE_TARGET_DEAD := "combat/pause_target_dead"
const COMBAT_PAUSE_QUEUE_EMPTY := "combat/pause_queue_empty"
const COMBAT_PAUSE_EVERY_ROUND := "combat/pause_every_round"
## The Force wheel (force_wheel.gd) holds the clock while it is open.
const COMBAT_PAUSE_WHEEL := "combat/pause_wheel"
const COMBAT_SHOW_ODDS := "combat/show_odds"
const COMBAT_AUTO_NEXT := "combat/auto_next"
const COMBAT_ITEM_MODE := "combat/item_mode"
## A warning while an attack, power or grenade is aimed at a target it would be wasted on (ADR-0047 am. 4).
const COMBAT_HINTS := "combat/hints"
## Self-update (updater.gd, ADR-0061 am. 7): check GitHub once a day at launch and download new versions in the background (installing is always the player's choice from the main menu), and whether test versions count.
const UPDATES_AUTO := "updates/auto"
const UPDATES_PRERELEASES := "updates/prereleases"

## Each row: key ("section/name"), label, kind ("bool" or "choice"), default, help text
## and, for a choice, its options. The graphics rows follow the others.
const TABLE := [
	[DIFFICULTY, "Difficulty", "choice", "normal",
		"Changes the damage your party takes. Easy halves it; Difficult adds half again.",
		[["easy", "Easy"], ["normal", "Normal"], ["difficult", "Difficult"]]],
	[PARTY_TACTICS, "Party tactics", "choice", "smart",
		"Smart: your companions pick the attack that should do the most against their target, and stop using moves that "
		+ "would only miss. This makes the game somewhat easier. Classic: they fight exactly as in the original game.",
		[["smart", "Smart"], ["classic", "Classic"]]],
	[ENEMY_TACTICS, "Enemy tactics", "choice", "classic",
		"Classic: hostile creatures fight exactly as in the original game. Smart: they choose attack modes and powers the way "
		+ "your companions do, and stop catching their own allies in area powers. Their grenades are kept. "
		+ "Warning: this makes the game considerably harder.",
		[["classic", "Classic"], ["smart", "Smart"]]],
	[COMPANION_HEALING_ITEMS, "Companions use healing items", "bool", true,
		"Off keeps medpacs and repair kits for you."],
	[COMPANION_BUFF_ITEMS, "Companions use buff items", "bool", true,
		"Off keeps shields and stims for you."],
	[SKIP_ALL, "Allow skipping every cutscene", "bool", false,
		"Off: Esc twice skips only the conversations the game marks skippable. On: it skips any of them. "
		+ "Every line's scripts still run, but a scene built around its timing may look odd."],
	[CONTROL_STYLE, "Control system", "choice", "mouse_look",
		"Mouse look: the mouse turns the camera, the cursor is hidden and the left button acts on what the "
		+ "centre of the screen points at (it is outlined); Caps Lock shows the cursor while you need it. "
		+ "Cursor: a free cursor; click on things, hold the right button to turn the camera. "
		+ "F11 switches between them. A gamepad always aims with the screen centre. The keys are chosen "
		+ "separately (Key presets).",
		[["mouse_look", "Mouse look"], ["cursor", "Cursor"]]],
	[MOUSE_SENSITIVITY, "Mouse sensitivity", "slider", 50,
		"How fast the mouse turns the camera in Mouse look. 50 is the default; every 25 doubles or halves it."],
	[STICK_SENSITIVITY, "Gamepad look speed", "slider", 50,
		"How fast a gamepad's right stick turns the camera. 50 is the default; every 25 doubles or halves it."],
	[INVERT_LOOK, "Invert vertical look", "bool", false,
		"Moving the mouse or the right stick up tilts the camera down."],
	[SHOW_RETICLE, "Show reticle", "bool", true,
		"On: a small dot marks the centre of the screen in Mouse look and with a gamepad. "
		+ "Off: no dot; what you aim at is still outlined and named."],
	[AUTOSAVE, "Autosave", "bool", true,
		"On: the game saves by itself when you enter an area, when the story asks for it and when the galaxy map opens, "
		+ "once nothing is happening. It keeps three autosaves and replaces the oldest; your own saves are never touched."],
	[MINIGAME_STAND_IN, "Minigames: stand in (win)", "bool", false,
		"On: entering a swoop race or turret game wins it at once, through the game's own scripts, "
		+ "so the story goes on. Off: you play it."],
	[MINIGAME_AIM_SENSITIVITY, "Turret aim sensitivity", "choice", 0.1,
		"Degrees the turret turns for each pixel the mouse moves.",
		[[0.05, "Low"], [0.1, "Normal"], [0.2, "High"], [0.35, "Highest"]]],
	[ENEMY_HP_BARS, "Show enemy health bars", "bool", true,
		"A small bar over a hostile creature that is hurt, in combat or under the cursor."],
	[STATUS_LOOKS, "Show status effects on characters", "bool", true,
		"A glow on a creature that is poisoned (and other lasting conditions), for as long as it lasts. Needs the modern effects on."],
	[PARTY_EFFECTS, "Show effects under party portraits", "bool", true,
		"A row of small icons under each party member's frame for the effects on them that wear off (shields, poison, stuns, buffs), with the time or shield points left. Hover an icon for details."],
	[EVOLVING_MENU, "Evolving menu backdrop", "bool", true,
		"On: the main menu shows the area of your latest save behind it. Off: the original's menu scene. "
		+ "Takes effect when you leave Settings."],
	[USE_MODS, "Play with mods", "bool", false,
		"On: a new game or a load uses the mod set you applied on the Mods page (when its assets are built). Off: the configured content. Mods change only at the main menu."],
	[MODS_HOWTO, "Mods page: how mods work panel", "bool", true,
		"Whether the How mods work panel on the Mods page is open. Kept off the General page."],
	[STARTUP_MOVIES, "Startup movies", "choice", "first",
		"The studio logos that play before the main menu. A key or a click skips each one. Movies you have seen can be replayed from the Movies item.",
		[["first", "First launch only"], ["every", "Every launch"], ["never", "Never"]]],
	[UPDATES_AUTO, "Automatic updates", "bool", true,
		"Checks GitHub once a day at launch and downloads new versions in the background. Installing is always your choice from the main menu. Off: Cotoroid never goes online for updates."],
	[UPDATES_PRERELEASES, "Include test versions", "bool", false,
		"Also offers test releases (versions marked as pre-releases) that may be less stable. Needs automatic updates."],
	[DIALOGUE_TEXT_SCALE, "Conversation text size", "choice", 1.0,
		"The size of the lines and replies in a conversation and on a computer terminal.",
		[[0.85, "Small"], [1.0, "Normal"], [1.15, "Large"], [1.3, "Larger"], [1.5, "Largest"]]],
	[DIALOGUE_OPACITY, "Conversation panel background", "choice", 0.86,
		"How solid the panel behind conversation text is. More solid is easier to read over a bright scene.",
		[[0.6, "Light"], [0.75, "Medium"], [0.86, "Solid"], [1.0, "Opaque"]]],
	[DIALOGUE_INPUT_LOCK, "Reply safety delay", "choice", 0.35,
		"Replies ignore clicks and keys for a moment after they appear, so a press meant to skip a line "
		+ "cannot pick a reply by accident.",
		[[0.0, "None"], [0.2, "Short"], [0.35, "Normal"], [0.6, "Long"]]],
	[DIALOGUE_TYPEWRITER, "Terminal text types out", "bool", true,
		"On: a computer terminal's text appears as if typed (any key or click shows it all). Off: at once."],
	# The Combat page (ADR-0047, scripts/combat_pause.gd and combat_hud.gd).
	[COMBAT_PAUSE_SIGHTED, "Pause when an enemy is sighted", "bool", true,
		"Pauses once as an encounter starts, so shields, stims and weapons can be set before the first blow. "
		+ "Not for each further enemy. Held until a conversation or cutscene ends."],
	[COMBAT_PAUSE_ORDER_FAILED, "Pause when an order fails", "bool", false,
		"A queued feat, power or throw that cannot be carried out (no Force points, target gone)."],
	[COMBAT_PAUSE_MEMBER_LOW, "Pause when a party member is low", "bool", false,
		"When a member's health falls below a quarter."],
	[COMBAT_PAUSE_TARGET_DEAD, "Pause when the target dies", "bool", false, ""],
	[COMBAT_PAUSE_QUEUE_EMPTY, "Pause when nothing is queued", "bool", false,
		"When the leader has no attack and no orders left in a fight."],
	[COMBAT_PAUSE_EVERY_ROUND, "Pause every round", "bool", false, ""],
	[COMBAT_PAUSE_WHEEL, "Pause when a wheel opens", "bool", true,
		"The Force wheel (hold the left trigger and push the right stick) holds the clock while it is open and puts it back as it was when it closes."],
	[COMBAT_SHOW_ODDS, "Show hit chance and damage", "bool", true,
		"The target panel gives the chance to hit and the damage range; the reasons show while the breakdown key is held."],
	[COMBAT_HINTS, "Combat hints", "bool", true,
		"While you aim, the target panel warns when the attack would be wasted on the target (a shield that absorbs blaster bolts, an immunity, a power it resists) and names something you carry that would do better. "
		+ "A party member attacking to no effect gets the same warning above the queue."],
	[COMBAT_AUTO_NEXT, "Attack the nearest enemy when the target dies", "bool", true,
		"On sends an ordinary attack on the nearest enemy already in the fight that you can see; one that has not joined in is left alone. Off: the character waits for you."],
	[COMBAT_ITEM_MODE, "Friendly items in combat", "choice", "free",
		"Medpacs, stims and the like used in a fight. One free per round: at once, one for each character each round, "
		+ "and nothing queued is touched. Takes an action: the item joins the queue as an order, like a grenade, and uses up a round. "
		+ "Outside a fight an item is always used at once.",
		[["free", "One free per round"], ["action", "Takes an action"]]],
] + GRAPHICS.ROWS + AUDIO.ROWS

## Whether `key` belongs to the Combat page (its rows are drawn by settings_screen.gd `fill_combat`).
static func is_combat_key(key: String) -> bool:
	return key.begins_with("combat/")

## Whether `key` belongs to the Controls page's Control system section (controls_screen.gd).
static func is_controls_key(key: String) -> bool:
	return key.begins_with("controls/")

## Whether `key` belongs to the Mods page (the switch "Play with mods"); the General page leaves it out.
static func is_content_key(key: String) -> bool:
	return key.begins_with("content/")

## Feature flag for the evolving menu backdrop (the latest save's area behind the main menu).
## Off until it looks right (the original low-resolution textures make it look
## bad): the setting is then ignored, its row is hidden and the menu shows the original's menu
## scene. The smokes turn it on to keep the backdrop tested.
static var evolving_menu_feature := false


## True for a key the Settings pages leave out (a feature whose flag is off).
static func is_hidden_key(key: String) -> bool:
	return key == EVOLVING_MENU and not evolving_menu_feature


## Whether the evolving backdrop is wanted: the feature flag and the setting both on.
static func evolving_menu_on() -> bool:
	return evolving_menu_feature and bool(get_value(EVOLVING_MENU))


static var path := DEFAULT_PATH
static var _values := {}
static var _loaded := false
## The last problem reading or writing the file, for the screen to show ("" when none).
static var problem := ""
## The key preset and the actions that differ from it, as read from or written to the file
## (action name -> list of key names); keymap.gd turns them into bindings.
static var key_preset := "modern"
static var key_changes := {}
## What `apply_keys` dropped as broken (one text each), for the Controls page to show.
static var key_problems: Array = []


static func parse_args(args: PackedStringArray) -> void:
	for arg in args:
		if arg.begins_with("--settings="):
			path = arg.substr(11)
			_loaded = false


## The file in use: `path`, except that a headless run (the smokes) never touches the real
## user://settings.cfg unless `--settings=<file>` names a file: it gets no file at all.
static func _file() -> String:
	if path == DEFAULT_PATH and DisplayServer.get_name() == "headless":
		return ""
	return path


static func table() -> Array:
	return TABLE


static func defaults() -> Dictionary:
	var d := {}
	for row in TABLE:
		d[row[0]] = row[3]
	return d


## Reads the file. Returns true when a valid file was read; otherwise the values are
## the defaults (and `problem` says why when the file existed but could not be read).
static func load_file() -> bool:
	_values = defaults()
	_loaded = true
	key_preset = "modern"
	key_changes = {}
	key_problems = []
	problem = ""
	var file := _file()
	if file == "" or not FileAccess.file_exists(file):
		return false
	var cfg := ConfigFile.new()
	var err := cfg.load(file)
	if err != OK:
		problem = "settings file unreadable (error %d): defaults used" % err
		return false
	for row in TABLE:
		var section: String = String(row[0]).get_slice("/", 0)
		var setting: String = String(row[0]).get_slice("/", 1)
		var value: Variant = cfg.get_value(section, setting, row[3])
		if typeof(value) == typeof(row[3]) and _allowed(row[0], value):
			_values[row[0]] = value
	if cfg.has_section("keys"):
		var named: Variant = cfg.get_value("keys", "preset", "modern")
		if typeof(named) == TYPE_STRING:
			key_preset = named
		for action in cfg.get_section_keys("keys"):
			if action != "preset":
				key_changes[action] = cfg.get_value("keys", action)
	return true


static func ensure() -> void:
	if not _loaded:
		load_file()


static func get_value(key: String) -> Variant:
	ensure()
	return _values.get(key, defaults().get(key))


## Changes one setting and writes the file. Returns "" or the problem writing it (the
## value is kept for this run either way). An unknown key or a value of the wrong type
## is refused.
static func set_value(key: String, value: Variant) -> String:
	ensure()
	var d := defaults()
	if not d.has(key) or typeof(value) != typeof(d[key]):
		return "unknown setting or wrong type: %s" % key
	if not _allowed(key, value):
		return "not an option of %s: %s" % [key, str(value)]
	_values[key] = value
	if GRAPHICS.is_graphics_key(key):
		GRAPHICS.reconcile(_values, key)
	return save_file()


## Whether `value` is one of the options of the choice row `key` (any value of another row).
static func _allowed(key: String, value: Variant) -> bool:
	if not (GRAPHICS.allows(key, value) and AUDIO.allows(key, value)):
		return false
	for row in TABLE:
		if row[0] == key and String(row[2]) == "slider" and not GRAPHICS.is_graphics_key(key) and not AUDIO.is_audio_key(key):
			return typeof(value) == TYPE_INT and int(value) >= 0 and int(value) <= 100
		if row[0] == key and String(row[2]) == "choice" and not GRAPHICS.is_graphics_key(key):
			for option in row[5]:
				if typeof(option[0]) == typeof(value) and option[0] == value:
					return true
			return false
	return true


static func save_file() -> String:
	ensure()
	var cfg := ConfigFile.new()
	# The "[graphics]" section is written only once a graphics row differs from its default
	# (so a file of someone who never opened that page is what it always was), and then whole.
	var graphics_changed := false
	for row in GRAPHICS.ROWS:
		if _values.get(row[0], row[3]) != row[3]:
			graphics_changed = true
	# Likewise "[audio]".
	var audio_changed := false
	for row in AUDIO.ROWS:
		if _values.get(row[0], row[3]) != row[3]:
			audio_changed = true
	for row in TABLE:
		if GRAPHICS.is_graphics_key(row[0]) and not graphics_changed:
			continue
		if AUDIO.is_audio_key(row[0]) and not audio_changed:
			continue
		# The "[content]" section (Play with mods) only once it differs from its default.
		if is_content_key(row[0]) and _values.get(row[0], row[3]) == row[3]:
			continue
		cfg.set_value(String(row[0]).get_slice("/", 0), String(row[0]).get_slice("/", 1), _values.get(row[0], row[3]))
	if key_preset != "modern" or not key_changes.is_empty():
		cfg.set_value("keys", "preset", key_preset)
		for action in key_changes:
			cfg.set_value("keys", action, key_changes[action])
	var file := _file()
	if file == "":
		problem = ""
		return problem
	var err := cfg.save(file)
	problem = "" if err == OK else "settings not saved (error %d)" % err
	return problem


## Puts the settings the core's adapter needs into `world` (a CotoroidWorld).
static func apply(world) -> void:
	ensure()
	if world != null:
		world.set_skip_every_cutscene(bool(get_value(SKIP_ALL)))
		world.set_minigame_stand_in(bool(get_value(MINIGAME_STAND_IN)))
		_apply_difficulty(world)
		_apply_party_tactics(world)
		_apply_enemy_tactics(world)
		_apply_companion_items(world)
	apply_audio()
	# (A merge once dropped this call; the window mode and the rest of the graphics need it.)
	apply_graphics()


## Gives `world` the difficulty setting. The original keeps difficulty out of saves, so every created or
## restored world is given the current one. The core takes the command at any time; it is sent only
## when the world differs from the setting or the last value sent here was another (the snapshot
## trails a command by a tick), so an untouched Normal game spends no command.
static func _apply_difficulty(world) -> void:
	var want := String(get_value(DIFFICULTY))
	var sent := String(world.get_meta("difficulty_sent", "normal"))
	if String(world.difficulty()) == want and sent == want:
		return
	world.set_meta("difficulty_sent", want)
	world.set_difficulty(want)


## Gives `world` the party tactics setting (ADR-0056), as `_apply_difficulty` does: every created or restored
## world is given the current one, and a command is sent only when the world differs from the setting or the last
## value sent here was another. The core's own value is Classic, so the Smart default is sent once per world.
static func _apply_party_tactics(world) -> void:
	var want := String(get_value(PARTY_TACTICS))
	var sent := String(world.get_meta("party_tactics_sent", "classic"))
	if String(world.party_tactics()) == want and sent == want:
		return
	world.set_meta("party_tactics_sent", want)
	world.set_party_tactics(want)


## Gives `world` the enemy tactics setting, the same way as `_apply_party_tactics`. The core's own value is Classic, the default.
static func _apply_enemy_tactics(world) -> void:
	var want := String(get_value(ENEMY_TACTICS))
	var sent := String(world.get_meta("enemy_tactics_sent", "classic"))
	if String(world.enemy_tactics()) == want and sent == want:
		return
	world.set_meta("enemy_tactics_sent", want)
	world.set_enemy_tactics(want)


## Gives `world` the companion item settings. The core's own values are both on, the default; one command carries both flags.
static func _apply_companion_items(world) -> void:
	var healing := bool(get_value(COMPANION_HEALING_ITEMS))
	var buffs := bool(get_value(COMPANION_BUFF_ITEMS))
	var sent: Array = world.get_meta("companion_items_sent", [true, true])
	if world.companion_healing_items() == healing and world.companion_buff_items() == buffs and sent == [healing, buffs]:
		return
	world.set_meta("companion_items_sent", [healing, buffs])
	world.set_companion_items(healing, buffs)


## Puts the audio volumes on the buses (settings_audio.gd). Needs no world.
static func apply_audio() -> void:
	ensure()
	var values := {}
	for row in AUDIO.ROWS:
		values[row[0]] = get_value(row[0])
	AUDIO.apply(values)


## Puts the graphics settings to work (settings_graphics.gd `apply`): the window, the
## viewport and, if a module is loaded, its lighting. Only what changed since the last
## call is applied again.
static func apply_graphics() -> void:
	ensure()
	var values := {}
	for row in GRAPHICS.ROWS:
		values[row[0]] = get_value(row[0])
	GRAPHICS.apply(values)


## The key bindings. Call after `load_file`, before any screen reads the
## key map: installs the preset and the changes over it (keymap.gd `configure`) and keeps
## what it dropped in `key_problems`.
static func apply_keys() -> void:
	ensure()
	key_problems = KEYMAP.configure(key_preset, key_changes)


## Stores the live key map's preset and changes and writes the file. Returns "" or the
## problem writing it (the bindings stay in force for this run either way).
static func save_keys() -> String:
	ensure()
	key_preset = KEYMAP.current_preset()
	key_changes = KEYMAP.changes()
	return save_file()
