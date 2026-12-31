# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check, in the real module scene with real content and a Cotoroid save, that a
# player in a fight can use what a player could use out of one
# (specs/interaction.md section 12).
# Loads scenes/module.tscn with the same user args as the other module smokes
# (--profile=k1-patched --from-cotoroid-save=<name>), plus
#   --guard=<index>      the hostile the leader fights
#   --terminal=<index>   a computer terminal (a placeable whose OnUsed starts a conversation)
#   --extra=<kind>:<index>   friend (a creature that talks), door (closed, unlocked) or body (one that holds something); repeatable
#   --members            also check the party members' picking
#   --case=<args>        one check with arguments of its own, joined by commas and without their
#                        dashes (--case=guard=2,terminal=14); repeatable. The module is loaded once,
#                        and before each further case the save is restored as a load in play does.
#                        `case=<number>` is printed before the lines of each, from 0.
# The leader is sent at the guard with the object click's own command (world.interact on a
# hostile is Attack, as in click_entity). When both are in combat the camera is turned until
# a terminal is on screen and a real left-button InputEventMouseButton is pushed through the
# viewport at its click box, so the HUD's panels, module.gd's _unhandled_input, the picking
# and the action panel all take part. One `combat_access: name=value` line per observation:
#   loaded            the save loaded (anything else: the rest is not run; the Rust test skips)
#   fight_on          the leader and the guard are in combat before the click
#   terminal_picked   pick_entity at the terminal's click box returns the terminal (a yaw was found)
#   click_result      the result line of the command the click sent
#   conversation      the terminal's conversation opened (a dialogue is active, kind computer)
#   walk_ticks        core ticks from the click to the conversation
#   foe_stands_down   the guard lives and is out of combat after 1,200 frames, with the conversation still open
#   camera_content    the conversation has the camera (a content camera; false: the orbit camera stays)
#   hud_hidden        the combat HUD is off the screen during the conversation
#   panel_open        the conversation panel is shown (a computer panel, not a cutscene)
#   leader_alive      the leader still stands after it
#   closed            abort_conversation was accepted and the world is the player's again
#   hud_back          the combat HUD is on the screen again
#   members           with --members, how many party members other than the leader are checked
#   member_picked_calm    every such member takes a click before the fight (a view was found)
#   member_looked_through in the fight, no click on a member's body picks that member (and some was on screen)
#   member_picked_armed   in the fight, with a friendly item armed, every member takes a click again
#   <kind>_picked, <kind>_done, <kind>_fight_on   each extra: the click picks it, does what it does out of a fight (a conversation opens, the door opens, the container opens), and the fight is still on
extends Node

const SETTLE_FRAMES := 8
const FIGHT_FRAMES_MAX := 1800
const CONVERSATION_FRAMES := 1200

var _main: Node3D
var _world: CotoroidWorld
var _guard := -1
var _terminal := -1
var _extras: Array = []
var _trace := false
var _members := false
var _cases: Array = []


func _ready() -> void:
	get_window().size = Vector2i(1280, 720)
	get_window().content_scale_size = Vector2i(1280, 720)
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--case="):
			_cases.append(arg.substr(7))
		else:
			_take_arg(arg)
	_main = load("res://scenes/module.tscn").instantiate()
	add_child(_main)
	_run.call_deferred()


func _take_arg(arg: String) -> void:
	if arg.begins_with("--guard="):
		_guard = int(arg.substr(8))
	elif arg.begins_with("--terminal="):
		_terminal = int(arg.substr(11))
	elif arg == "--trace":
		_trace = true
	elif arg == "--members":
		_members = true
	elif arg.begins_with("--extra="):
		_extras.append(arg.substr(8))


func _frames(n: int) -> void:
	for i in n:
		await get_tree().physics_frame


func _say(name: String, value: Variant) -> void:
	print("combat_access: %s=%s" % [name, value])


func _leader_row() -> Dictionary:
	for row in _world.combat_status():
		if bool(row.get("leader", false)):
			return row
	return {}


# The nearest living hostile to the leader (the core's hit-point bar rows), or -1.
func _nearest_hostile() -> int:
	var lp: Vector3 = _world.interpolated_position(_world.leader_index())
	var best := -1
	var best_d := INF
	for row in _world.hp_bars():
		var d := lp.distance_to(_world.interpolated_position(int(row["index"])))
		if d < best_d:
			best_d = d
			best = int(row["index"])
	return best


func _fight_on() -> bool:
	return _world.entity_in_combat(_world.leader_index()) and _world.entity_in_combat(_guard)


# The screen point of an entity's click box centre, or (-1, -1) when it is behind the camera.
func _screen_of(i: int, up: float = 0.5) -> Vector2:
	var holder: Node3D = _main.get("_nodes")[i]
	var box: AABB = _main.PICK_HALO.posed_box(holder)
	var centre: Vector3 = holder.global_transform * (box.position + box.size * Vector3(0.5, up, 0.5))
	var camera: Camera3D = _main.camera
	if camera.is_position_behind(centre):
		return Vector2(-1.0, -1.0)
	return camera.unproject_position(centre)


# Turns the orbit camera round the leader until a click at entity `i` picks it. Returns the
# screen point, or (-1, -1).
func _find_view(i: int) -> Vector2:
	for step in 24:
		_main.set("_yaw", float(step) * TAU / 24.0)
		await _frames(3)
		for up in [0.5, 0.75, 0.3, 0.9]:
			var screen := _screen_of(i, up)
			var size := get_viewport().get_visible_rect().size
			# The middle of the window, clear of the HUD frames and the bar (a click there is the HUD's).
			var clear := screen.x > size.x * 0.3 and screen.x < size.x * 0.7 and screen.y > size.y * 0.25 and screen.y < size.y * 0.6
			if clear and _main.pick_entity(screen) == i:
				return screen
	return Vector2(-1.0, -1.0)


func _click(screen: Vector2) -> void:
	var down := InputEventMouseButton.new()
	down.button_index = MOUSE_BUTTON_LEFT
	down.pressed = true
	down.position = screen
	down.global_position = screen
	Input.parse_input_event(down)
	var up := InputEventMouseButton.new()
	up.button_index = MOUSE_BUTTON_LEFT
	up.pressed = false
	up.position = screen
	up.global_position = screen
	Input.parse_input_event(up)


func _run() -> void:
	await _frames(SETTLE_FRAMES)
	if not _main.get("loaded"):
		_say("loaded", false)
		print("combat_access: status=", _main.get("_status"), " ", _main.get("label").text)
		get_tree().quit(0)
		return
	_world = _main.get_node("World")
	_say("loaded", true)
	if _cases.is_empty():
		await _check()
	var view := {}
	for key in ["_yaw", "_pitch", "_distance"]:
		view[key] = _main.get(key)
	for n in _cases.size():
		_say("case", n)
		if n > 0 and not await _load_again(view):
			break
		_guard = -1
		_terminal = -1
		_extras = []
		_members = false
		for arg in String(_cases[n]).split(","):
			_take_arg("--" + arg)
		await _check()
	get_tree().quit(0)


# The save as at the start, with the camera as it was then. False when the core refuses it.
func _load_again(view: Dictionary) -> bool:
	var saves: Object = _main.get("_saves")
	var ok := _world.restore_world_from(_main.get("profile"), saves.load_path)
	_say("restored", ok)
	if not ok:
		print("combat_access: status=", _world.last_error())
		return false
	await _main._after_restore()
	for key in view:
		_main.set(key, view[key])
	await _frames(SETTLE_FRAMES)
	return true


# One check: the fight, and in it whatever the arguments name.
func _check() -> void:
	if _guard < 0:
		_guard = _nearest_hostile()
		_say("guard", _guard)
	var members: Array = []
	if _members:
		for m in _world.party_members():
			if not bool(m["leader"]) and int(m["entity"]) >= 0 and _world.entity_alive(int(m["entity"])):
				members.append(int(m["entity"]))
		_say("members", members.size())
		var calm := not members.is_empty()
		for m in members:
			calm = calm and (await _find_view(m)).x >= 0.0
		_say("member_picked_calm", calm)
	# The fight: the leader attacks the guard (the click on a hostile sends Attack).
	_world.interact(_guard)
	for f in FIGHT_FRAMES_MAX:
		await _frames(1)
		if _fight_on():
			break
	await _frames(120)
	_say("fight_on", _fight_on())
	if _trace:
		var lp: Vector3 = _world.interpolated_position(_world.leader_index())
		for i in _world.entity_count():
			var k: String = _world.entity_kind(i)
			if k in ["door", "placeable", "creature"] and _world.entity_alive(i) and lp.distance_to(_world.interpolated_position(i)) < 14.0:
				print("combat_access: near #", i, " ", k, " ", _world.entity_tag(i), " d=", snappedf(lp.distance_to(_world.interpolated_position(i)), 0.1), " afford=", _world.is_affordance(i), " open=", _world.entity_open(i))
	_main.set("_distance", 12.0)
	await _frames(3)
	if _members and not members.is_empty():
		await _check_members(members)

	for extra in _extras:
		await _use_extra(extra)
	if _terminal >= 0:
		await _use_terminal()


# In the fight: a click on a member's body picks something else (the ray goes through), from
# every view round the leader; with a friendly item armed for a member, the member is picked again.
func _check_members(members: Array) -> void:
	var seen := 0
	var through := true
	var size := get_viewport().get_visible_rect().size
	for step in 24:
		_main.set("_yaw", float(step) * TAU / 24.0)
		await _frames(3)
		for m in members:
			for up in [0.5, 0.75, 0.3]:
				var screen := _screen_of(m, up)
				if screen.x < 0.0 or not Rect2(Vector2.ZERO, size).has_point(screen):
					continue
				seen += 1
				if _main.pick_entity(screen) == m:
					through = false
	_say("member_looked_through", through and seen > 0)
	var actions: Object = _main.get("_actions")
	var armed := actions != null
	if armed:
		actions.arm("friend_item", -1, "a test item")
		for m in members:
			armed = armed and (await _find_view(m)).x >= 0.0
		actions.disarm()
	_say("member_picked_armed", armed)


# The terminal, by a real click.
func _use_terminal() -> void:
	var screen := await _find_view(_terminal)
	_say("terminal_picked", screen.x >= 0.0)
	if screen.x < 0.0:
		return
	print("combat_access: click at ", screen, " of ", get_viewport().get_visible_rect().size)
	var tick_before: int = _world.tick()
	_click(screen)
	await _frames(2)
	_say("click_result", _world.last_result())
	var talked := false
	for f in FIGHT_FRAMES_MAX:
		await _frames(1)
		if _trace and f % 120 == 0:
			print("combat_access: trace tick=", _world.tick(), " pos=", _world.interpolated_position(_world.leader_index()), " row=", _leader_row().get("current", {}), " result=", _world.last_result(), " hp=", _leader_row().get("hp", -1))
		if _world.dialogue_active():
			talked = true
			break
	if _trace:
		_world.write_command_log(ProjectSettings.globalize_path("user://combat_access_cmds.json"))
	_say("conversation", talked and _world.dialogue_kind() == "computer")
	_say("walk_ticks", _world.tick() - tick_before)
	if not talked:
		return
	await _frames(CONVERSATION_FRAMES)
	_say("foe_stands_down", _world.entity_alive(_guard) and not _world.entity_in_combat(_guard) and _world.dialogue_active())
	var hud: Object = _main.get("_combat_hud")
	_say("camera_content", _world.camera_is_content())
	_say("hud_hidden", hud != null and not hud.on_screen())
	var panel: CanvasLayer = _main.get("_dialogue")
	_say("panel_open", panel != null and panel.visible)
	_say("leader_alive", not _world.player_dead() and int(_leader_row().get("hp", 0)) > 0)
	var result: int = _world.abort_conversation()
	await _frames(30)
	_say("closed", result >= 0 and not _world.dialogue_active() and not _world.input_suspended())
	_say("hud_back", hud != null and hud.on_screen())


# Whether the locked-object panel (Try to open, Security, Bash) is up.
func _choice_open() -> bool:
	var actions: Object = _main.get("_actions")
	if actions == null:
		return false
	var choice: Control = actions.get("_choice_panel")
	return choice != null and choice.visible


# One more object by the real click: `kind:index`, kind friend, door or body.
func _use_extra(extra: String) -> void:
	var parts := extra.split(":")
	var kind := parts[0]
	var index := int(parts[1])
	if not _world.entity_alive(index):
		_say(kind + "_picked", false)
		return
	var screen := await _find_view(index)
	_say(kind + "_picked", screen.x >= 0.0)
	if screen.x < 0.0:
		return
	_click(screen)
	var done := false
	for f in 900:
		await _frames(1)
		if kind == "friend" and _world.dialogue_active():
			done = true
		elif kind == "door" and (_world.entity_open(index) or _choice_open()):
			done = true
		elif kind == "body" and _world.container_open() and _world.container_index() == index:
			done = true
		if done:
			break
	_say(kind + "_done", done)
	if kind == "door":
		_say("door_locked_panel", _choice_open())
	_say(kind + "_fight_on", _fight_on())
	if kind == "friend" and done:
		_world.abort_conversation()
	elif kind == "body" and done:
		_world.close_container()
	await _frames(30)
