# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the Pazaak panel (protocol v30, ADR-0043). Loads
# scenes/module.tscn with the user args of the module smoke test (--content=<dir>
# --cache=<dir> --module=<m>, the synthetic module whose load script puts fourteen
# Pazaak cards in the pack and asks for a match), presses the real buttons and prints
# one line per observation (`pazaak: name=value`). Run it with `--fixed-fps 60` so it
# is not paced in real time:
#   godot --headless --fixed-fps 60 --path frontends/godot res://smoke/module_pazaak.tscn -- --content=<dir> --cache=<dir> --module=<m> --hold-clock=1 [--end=quit]
#   opened            the match opened (tick)
#   open_serial       matches opened so far (1)
#   hold_clock        the scene asks to hold the clock for screens
#   panel_visible     the panel is shown
#   stage             the wager stage first
#   ticks_while_open  core ticks that passed in 60 frames with the match open (the
#                     clock is never held for a match: > 0)
#   held              Pazaak cards the chooser lists
#   default_chosen    cards ticked when it opened (the core's default, ten)
#   stake_max         the picker's top (min of the call's maximum and the credits)
#   refusal_*         the core's refusal names for a stake above the limit, a card
#                     and a turn command in the wager stage (sent through the adapter)
#   full_refused      ticking an eleventh card is refused
#   chosen            cards ticked after the player's changes (4)
#   side_deck_chosen  the core was handed a chosen deck
#   wager, hand       the stake and the hand's size once started
#   hand_in_deck      the dealt hand is the four ticked cards
#   hand_buttons      buttons in the hand (a flip card has two)
#   tables            the opponent's and the player's table text once the first cards fell
#   end               `play` (default) or `quit`: how the run ends
#   flip_minus        quit run: the table shows the flip card played as a minus card
#   second_card       quit run: a second card in the same turn is refused by name
#   buttons_after_card  quit run: the hand buttons are disabled after a card is played
#   forfeit_asks      quit run: Forfeit asks first and the match stays open until it is answered
#   sets_seen         play run: the highest number of sets won by both sides
#   turns             play run: player turns taken through the buttons
#   result            the match's end (won, lost or quit) and the credits
#   credits_ok        the credits moved by exactly the stake in the direction the end says
#   toast             the result line the panel shows after the match
#   closed            the panel is hidden and the context is the world again
#   late_command      the refusal name of a command after the match (no_pazaak_match)
#   running_again     core ticks pass after the match
extends Node

var _main: Node3D
var _world: CotoroidWorld


func _ready() -> void:
	_main = load("res://scenes/module.tscn").instantiate()
	add_child(_main)
	_run.call_deferred()


func _say(name: String, value: Variant) -> void:
	print("pazaak: %s=%s" % [name, value])


func _until(cond: Callable, limit: int) -> bool:
	for i in limit:
		if cond.call():
			return true
		await get_tree().physics_frame
	return cond.call()


func _frames(n: int) -> void:
	for i in n:
		await get_tree().physics_frame


func _button(node: Node, text: String) -> Button:
	if node is Button and node.text == text and node.is_visible_in_tree():
		return node
	for child in node.get_children():
		var found := _button(child, text)
		if found != null:
			return found
	return null


# Sends a command through the adapter and returns the core's refusal name ("accepted"
# when it was accepted).
func _answer(id: int) -> String:
	await _frames(3)
	var result: Dictionary = _world.pazaak_result(id)
	return result["reason"] if result["state"] == "refused" else result["state"]


func _stage() -> String:
	return String(_world.pazaak_view().get("stage", ""))


func _fail(text: String, code: int) -> void:
	printerr("module_pazaak: " + text)
	get_tree().quit(code)


func _run() -> void:
	await _frames(3)
	if not _main.get("loaded"):
		_fail("module did not load", 3)
		return
	_world = _main.get_node("World")
	var panel = _main.get("_pazaak")
	var end := "play"
	for arg in OS.get_cmdline_user_args():
		if arg == "--end=quit":
			end = "quit"
	var opened: bool = await _until(func(): return _world.pazaak_open(), 600)
	_say("opened", _world.tick() if opened else "no")
	if not opened:
		_say("stopped_at", "tick %d, %s" % [_world.tick(), _world.control_text()])
		get_tree().quit(1)
		return
	await _frames(3)
	_say("open_serial", _world.pazaak_serial())
	_say("hold_clock", _world.hold_clock_for_screens())
	_say("panel_visible", panel.panel_visible())
	_say("stage", panel.stage())
	var start_tick := _world.tick()
	await _frames(60)
	_say("ticks_while_open", _world.tick() - start_tick)
	_say("held", panel.chooser_count())
	_say("default_chosen", panel.chosen_count())
	_say("stake_max", panel.stake_max())
	var view := _world.pazaak_view()
	_say("credits", view["credits"])
	_say("max_wager", view["max_wager"])

	# The core's refusals, through the adapter.
	_say("refusal_wager", await _answer(_world.pazaak_wager(view["max_bet"] + 1)))
	_say("refusal_card", await _answer(_world.pazaak_play_card(0, false)))
	_say("refusal_turn", await _answer(_world.pazaak_end_turn()))
	_say("still_wager", panel.stage() == "wager")

	# The chooser: ten ticked is full; untick all ten and pick two flip cards, a plus
	# and a minus card (indices 12, 13, 1, 6): the whole deck is the hand.
	_say("full_refused", not panel.toggle_card(10))
	for i in 10:
		panel.toggle_card(i)
	for i in [12, 13, 1, 6]:
		panel.toggle_card(i)
	_say("chosen", panel.chosen_count())
	panel.set_stake(20)
	panel.start()
	var started: bool = await _until(func(): return _stage() != "wager" and _stage() != "", 300)
	_say("started", started)
	await _frames(2)
	view = _world.pazaak_view()
	_say("side_deck_chosen", _world.pazaak_side_deck_chosen())
	_say("wager", view["wager"])
	_say("hand", view["hand"].size())
	var texts := []
	for h in view["hand"]:
		texts.append(h["text"])
	texts.sort()
	_say("hand_in_deck", texts == ["+/-1", "+/-2", "+2", "-1"])
	_say("hand_buttons", panel.hand_buttons().size())
	# Wait for the first player turn, with cards on both tables.
	var turn: bool = await _until(func(): return _stage() == "player_turn", 3000)
	_say("player_turn", turn)
	if not turn:
		get_tree().quit(1)
		return
	await _frames(2)
	_say("tables", "%s | %s" % [panel.table_text("opponent"), panel.table_text("player")])
	var esc := InputEventKey.new()
	esc.keycode = KEY_ESCAPE
	esc.pressed = true
	panel._unhandled_key_input(esc)
	await _frames(2)
	_say("esc_visible", panel.panel_visible())
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--out="):
			await RenderingServer.frame_post_draw
			get_viewport().get_texture().get_image().save_png(arg.substr(6))
			_say("picture", arg.substr(6))
	_say("end", end)

	if end == "quit":
		# Play the flip card as a minus card through its real button.
		var entry = null
		for e in panel.hand_buttons():
			if e[1] and e[2].text.begins_with("-") and _world.pazaak_view()["hand"][e[0]]["kind"] == "flip":
				entry = e
				break
		if entry == null:
			_fail("no flip button", 4)
			return
		var want: String = entry[2].text + "*"
		entry[2].emit_signal("pressed")
		await _frames(3)
		_say("flip_minus", want in panel.table_text("player"))
		var other: int = 0 if entry[0] != 0 else 1
		_say("second_card", await _answer(_world.pazaak_play_card(other, false)))
		var all_off := true
		for e in panel.hand_buttons():
			if not e[2].disabled:
				all_off = false
		_say("buttons_after_card", "disabled" if all_off else "enabled")
		# Forfeit asks first: the match goes on until the question is answered.
		var quit := _button(panel, "Forfeit…")
		if quit == null:
			_fail("no Forfeit button", 4)
			return
		quit.emit_signal("pressed")
		await _frames(3)
		_say("forfeit_asks", panel.warning_visible() and _world.pazaak_open())
		var confirm := _button(panel, "Forfeit")
		if confirm == null:
			_fail("no Forfeit confirmation", 4)
			return
		confirm.emit_signal("pressed")
		await _frames(3)
	else:
		var turns := 0
		var sets_seen := 0
		for i in 60000:
			if not _world.pazaak_open():
				break
			var v := _world.pazaak_view()
			if not v.is_empty():
				sets_seen = maxi(sets_seen, v["player"]["sets_won"] + v["opponent"]["sets_won"])
			if v.is_empty() or v["stage"] != "player_turn":
				await get_tree().physics_frame
				continue
			var total: int = v["player"]["total"]
			var pressed := false
			if total > 20 or total < 17 and v["can_play_card"] and total >= 15:
				# Over the limit (or close to it): a card that lands on 20 or less.
				for e in panel.hand_buttons():
					var delta := int(e[2].text)
					if not e[2].disabled and total + delta <= 20 and (total > 20 or total + delta >= 18):
						e[2].emit_signal("pressed")
						pressed = true
						break
			if not pressed:
				var b := _button(panel, "Stand" if total >= 17 else "End turn")
				if b == null or b.disabled:
					await get_tree().physics_frame
					continue
				b.emit_signal("pressed")
			turns += 1
			await _frames(3)
		_say("turns", turns > 0)
		_say("sets_seen", sets_seen)
	var gone: bool = await _until(func(): return not _world.pazaak_open(), 600)
	_say("ended", gone)
	await _frames(5)
	var ended := _world.pazaak_last_end()
	_say("result", "%s %s" % [ended.get("end", "none"), ended.get("credits", -1)])
	var credits_ok := false
	if not ended.is_empty():
		var before: int = view["credits"]
		var after: int = ended["credits"]
		credits_ok = (after == before + ended["wager"]) if ended["end"] == "won" else (after == before - ended["wager"])
	_say("credits_ok", credits_ok)
	_say("toast", "'%s'" % panel.toast_text())
	_say("closed", (not panel.panel_visible()) and not _world.pazaak_open())
	_say("late_command", await _answer(_world.pazaak_stand()))
	var ticks := _world.tick()
	await _frames(60)
	_say("running_again", _world.tick() > ticks)
	get_tree().quit(0)
