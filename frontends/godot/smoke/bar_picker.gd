# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the action bar picker (scripts/bar_picker.gd, the stored layouts of
# scripts/combat_bar.gd and the HUD's Edit button): a stub world stands in for CotoroidWorld with
# synthetic data. It checks assign, move, swap, clear, one id once, reset to automatic, the
# persistence round trip through an injected scratch file, that a corrupt or malformed file falls
# back to the automatic layout, that a non-Jedi sees no Force sections, that a power learned later
# is added once and not again after the player removed it, that an id the character cannot use stays
# put, greyed, that a key press on a customised slot sends the right command and that an empty
# slot's key does nothing, the drag and drop callbacks, the click flows, hover and a slot key, the
# clock hold, and the Edit button and key. The scratch file is user://bar_picker_smoke_bars.cfg.
# Prints BAR_PICKER_OK.
extends Node

const HUD := preload("res://scripts/combat_hud.gd")
const PICKER := preload("res://scripts/bar_picker.gd")
const BAR := preload("res://scripts/combat_bar.gd")
const ACTIONS_PANEL := preload("res://scripts/actions_panel.gd")
const KEYMAP := preload("res://scripts/keymap.gd")
const SETTINGS := preload("res://scripts/settings.gd")

const SCRATCH := "user://bar_picker_smoke_bars.cfg"

var _failures := 0


class StubWorld extends Node:
	var rows: Array = []
	var modes: Array = []
	var powers: Array = []
	var quick: Array = []
	var hostiles := {3: true, 4: true, 5: true}
	var dead := {}
	var calls: Array = []
	var next_id := 1
	var outcomes := {}
	var reasons := {}
	var notices: Array = []
	var talking := false
	var preview := {}
	var tick_now := 100

	func has_module() -> bool:
		return true

	func dialogue_active() -> bool:
		return talking

	func input_suspended() -> bool:
		return talking

	func player_dead() -> bool:
		return false

	func tick() -> int:
		return tick_now

	func combat_status() -> Array:
		return rows

	func take_combat_notices() -> Array:
		var out := notices
		notices = []
		return out

	func hp_bars() -> Array:
		var out: Array = []
		for i in hostiles:
			if not dead.get(i, false):
				out.append({"index": i, "hp": 10, "max_hp": 20, "in_combat": true, "shows": true})
		return out

	func attack_modes() -> Array:
		return modes

	func leader_powers() -> Array:
		return powers

	func leader_weapon_icon() -> String:
		return ""

	func quickbar() -> Array:
		return quick

	# The adapter's serial moves when anything held changes: here, when the test edits the
	# quickbar.
	func item_serial() -> int:
		return hash(str(quick))

	func leader_index() -> int:
		return 0

	func attack_preview(target: int, mode: String) -> Dictionary:
		calls.append(["preview", target, mode])
		return preview

	# The adapter's rule (input.rs `action_target`): hovered, else selected, else current.
	func action_target(hovered: int, selected: int, current: int) -> Dictionary:
		if hovered >= 0:
			return {"index": hovered, "select": selected != hovered}
		var t := selected if selected >= 0 else current
		return {} if t < 0 else {"index": t, "select": false}

	func is_attackable(index: int) -> bool:
		return hostiles.has(index) and not dead.get(index, false)

	func entity_name(index: int) -> String:
		return entity_tag(index)

	func entity_tag(index: int) -> String:
		return "foe%d" % index

	func entity_alive(index: int) -> bool:
		return not dead.get(index, false)

	func entity_dead(index: int) -> bool:
		return dead.get(index, false)

	func set_leader(index: int) -> int:
		return _record(["set_leader", index])

	func hold_clock_for_screens() -> bool:
		return false

	func tactical_pause() -> bool:
		return false

	func clock_held() -> bool:
		return false

	func camera_is_content() -> bool:
		return false

	func item_needs_target(item: int) -> bool:
		return item >= 100

	func command_outcome(id: int) -> String:
		return outcomes.get(id, "accepted")

	func command_reject_reason(id: int) -> String:
		return reasons.get(id, "")

	func leader_force_points() -> Array:
		return [10, 10]

	func object_actions(_index: int) -> Array:
		return []

	func _record(call: Array) -> int:
		calls.append(call)
		next_id += 1
		return next_id

	func interact(index: int) -> int:
		return _record(["interact", index])

	func attack_queued(target: int, queue: String) -> int:
		return _record(["attack_queued", target, queue])

	func mode_attack(mode: String, target: int) -> int:
		return _record(["mode_attack", mode, target])

	func mode_attack_queued(mode: String, target: int, queue: String) -> int:
		return _record(["mode_attack_queued", mode, target, queue])

	func cast_power(power: int, target: int) -> int:
		return _record(["cast_power", power, target])

	func cast_power_queued(power: int, target: int, queue: String) -> int:
		return _record(["cast_power_queued", power, target, queue])

	func use_item(item: int, target: int) -> int:
		return _record(["use_item", item, target])

	func use_item_queued(item: int, target: int, queue: String) -> int:
		return _record(["use_item_queued", item, target, queue])

	func clear_orders(actor: int, action: int) -> int:
		return _record(["clear_orders", actor, action])


	var held := false
	var releases := 0

	func set_inventory_open(on: bool) -> void:
		held = on

	func input_release_all() -> void:
		releases += 1


var _world: StubWorld
var _hud: CanvasLayer
var _picker: CanvasLayer
var _state := {"hover": -1}


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("bar_picker FAIL: %s" % what)


func _key(code: Key, shift := false) -> InputEventKey:
	var ev := InputEventKey.new()
	ev.keycode = code
	ev.pressed = true
	ev.shift_pressed = shift
	return ev


func _member(entity: int, leader: bool, tag: String, in_combat: bool) -> Dictionary:
	return {"entity": entity, "leader": leader, "player": entity == 0, "alive": true, "tag": tag, "name": "Player" if entity == 0 else tag.capitalize(),
		"hp": 30, "max_hp": 40, "fp": 12, "max_fp": 20, "in_combat": in_combat, "current": {}, "has_round": false,
		"round_start": 0, "round_hit": 0, "round_visual_end": -1, "round_end": 0, "orders": [], "next_free_item": -1, "tick": 100}


func _power(spell: int, label: String, hostile: bool) -> Dictionary:
	return {"spell": spell, "label": label, "cost": 5, "range_mm": -1, "hostile": hostile, "affordable": true}


# The ids on the leader's bar as the picker's model has them (10 entries, "" for empty).
func _layout(key := "player") -> Array:
	return _hud.bar.layout(_world, 0, key, false)


func _slot(n: int) -> Button:
	return _picker.find_child("slot_%d" % n, true, false) as Button


func _entry(id: String) -> Button:
	return _picker.find_child("entry_%s" % id.replace(":", "_"), true, false) as Button


func _write(text: String) -> void:
	var f := FileAccess.open(SCRATCH, FileAccess.WRITE)
	f.store_string(text)
	f.close()


# A fresh bar model reading the scratch file: what the next run of the game would see.
func _reloaded() -> RefCounted:
	var b := BAR.new()
	b.path = SCRATCH
	return b


func _ids(slots: Array) -> Array:
	return slots.map(func(s: Dictionary) -> String: return s["id"])


func _ready() -> void:
	KEYMAP.install()
	SETTINGS.set_value(SETTINGS.COMBAT_AUTO_NEXT, false)
	DirAccess.remove_absolute(ProjectSettings.globalize_path(SCRATCH))
	_world = StubWorld.new()
	add_child(_world)
	_world.rows = [_member(0, true, "", false), _member(1, false, "ally_a", false)]
	_world.modes = [
		{"mode": "flurry", "rank": 1, "fits": true, "ranged": false},
		{"mode": "rapid-shot", "rank": 1, "fits": false, "ranged": true},
	]
	_world.powers = [_power(20, "Stun", true), _power(11, "Heal", false)]
	var camera := Camera3D.new()
	add_child(camera)
	camera.position = Vector3(0, 2, 5)
	camera.current = true
	var holder := Node3D.new()
	add_child(holder)
	var actions: Node = ACTIONS_PANEL.new()
	add_child(actions)
	actions.setup(_world)
	_hud = HUD.new()
	add_child(_hud)
	_hud.setup(_world)
	_hud.bar.path = SCRATCH
	_hud.camera = camera
	_hud.actions = actions
	_hud.node_of = func(_i: int) -> Node3D: return holder
	_hud.hovered_of = func() -> int: return _state["hover"]
	_hud.blocked_of = func() -> bool: return _picker.is_open()
	actions.commands.notice = Callable(_hud, "show_notice")
	_picker = PICKER.new()
	add_child(_picker)
	_picker.setup(_world, func() -> Object: return _hud)
	_hud.open_picker = func() -> void: _picker.open()
	_hud.update(0.1)

	# The automatic layout until customised; the picker opens on it and holds the clock.
	_check(_ids(_hud.bar.slots(_world, 0, false, "player")) == ["attack", "mode:flurry", "mode:rapid-shot", "power:20", "power:11"], "automatic layout")
	_check(not _hud.bar.is_custom("player"), "not customised yet")
	_check(not FileAccess.file_exists(SCRATCH), "nothing is written before an edit")
	_world.talking = true
	_check(not _picker.open(), "the picker does not open in a conversation")
	_world.talking = false
	_check(_picker.open() and _picker.is_open(), "the picker opens")
	_check(_world.held and _world.releases == 1, "it holds the clock and releases held keys")
	_check(_layout() == ["attack", "mode:flurry", "mode:rapid-shot", "power:20", "power:11", "", "", "", "", ""], "it starts from the automatic layout: %s" % [_layout()])
	_check(_picker.find_children("slot_*", "Button", true, false).size() == 10, "ten slots are shown")
	_check(_entry("attack") != null and _entry("mode:flurry") != null and _entry("mode:rapid-shot") != null and _entry("power:20") != null and _entry("power:11") != null, "every attack, mode and power has a card")
	_check((_entry("mode:rapid-shot").find_child("Sub", true, false) as Label).text == "Not for the weapon in hand", "a mode the weapon does not fit is marked")
	_check((_entry("power:20").find_child("Sub", true, false) as Label).text == "Force 5", "a power shows its Force cost")
	_check(_entry("power:20").find_child("OnBar", true, false) != null and (_entry("power:20").find_child("OnBar", true, false) as Label).text == "On bar: 4", "an entry on the bar shows its key")
	var headings := _picker.find_children("*", "Label", true, false).filter(func(l: Label) -> bool: return l.text.begins_with("FORCE"))
	_check(headings.size() == 2, "a Jedi sees both Force sections: %d" % headings.size())

	# Drag an entry onto a slot (the real drop callbacks); an id sits on the bar once.
	var data: Dictionary = _picker.entry_drag_data("power:11")
	_check(_slot(8)._can_drop_data(Vector2.ZERO, data), "a slot accepts an entry")
	_slot(8)._drop_data(Vector2.ZERO, data)
	_check(_layout() == ["attack", "mode:flurry", "mode:rapid-shot", "power:20", "", "", "", "power:11", "", ""], "dropping an entry on a slot moves it: %s" % [_layout()])
	_check(_layout().count("power:11") == 1, "an id is on the bar once")
	_check(_hud.bar.is_custom("player"), "the bar is customised now")
	_check(FileAccess.file_exists(SCRATCH), "and written when the edit is made")

	# Drag between slots: move into an empty one, swap two filled ones.
	data = _picker.slot_drag_data(3)
	_slot(6)._drop_data(Vector2.ZERO, data)
	_check(_layout() == ["attack", "mode:flurry", "mode:rapid-shot", "", "", "power:20", "", "power:11", "", ""], "a slot dragged to an empty one moves: %s" % [_layout()])
	data = _picker.slot_drag_data(0)
	_check(not _slot(1)._can_drop_data(Vector2.ZERO, data), "a slot is not a target for itself")
	_slot(8)._drop_data(Vector2.ZERO, data)
	_check(_layout() == ["power:11", "mode:flurry", "mode:rapid-shot", "", "", "power:20", "", "attack", "", ""], "two filled slots swap: %s" % [_layout()])
	_check(_picker.slot_drag_data(3) == null, "an empty slot cannot be dragged")

	# Clear: right-click, drag off the row, drop on a card.
	var right := InputEventMouseButton.new()
	right.button_index = MOUSE_BUTTON_RIGHT
	right.pressed = true
	_picker._on_slot_gui_input(right, 1)
	_check(_layout()[1] == "", "right-click clears a slot")
	data = _picker.slot_drag_data(2)
	_check(_picker._root._can_drop_data(Vector2.ZERO, data), "the backdrop accepts a dragged slot")
	_picker._root._drop_data(Vector2.ZERO, data)
	_check(_layout()[2] == "", "dropping a slot off the row clears it")
	_check(not _picker._root._can_drop_data(Vector2.ZERO, _picker.entry_drag_data("attack")), "but an entry dropped off the row does nothing")
	data = _picker.slot_drag_data(5)
	_entry("attack")._drop_data(Vector2.ZERO, data)
	_check(_layout()[5] == "", "a slot dropped on a card clears it")
	_check(_layout() == ["power:11", "", "", "", "", "", "", "attack", "", ""], "the rest is untouched: %s" % [_layout()])

	# Click flows: an entry then a slot; a slot then an entry; a slot then a slot; a slot twice.
	_entry("mode:flurry").pressed.emit()
	_check(_picker.selected_id == "mode:flurry", "a click picks an entry up")
	_slot(2).pressed.emit()
	_check(_layout()[1] == "mode:flurry" and _picker.selected_id == "", "then a slot puts it there")
	_slot(4).pressed.emit()
	_check(_picker.selected_slot == 3, "a click picks a slot")
	_entry("power:20").pressed.emit()
	_check(_layout()[3] == "power:20" and _picker.selected_slot == -1, "then an entry fills it: %s" % [_layout()])
	_slot(4).pressed.emit()
	_slot(9).pressed.emit()
	_check(_layout()[3] == "" and _layout()[8] == "power:20", "a slot then another slot moves or swaps: %s" % [_layout()])
	_slot(9).pressed.emit()
	_slot(9).pressed.emit()
	_check(_picker.selected_slot == -1, "a second click on the picked slot lets go")

	# Hover a card and press a slot key; with no card under the pointer the key does nothing.
	var before: Array = _layout()
	_picker._unhandled_key_input(_key(KEY_6))
	_check(_layout() == before, "a slot key with no card under the pointer does nothing")
	_entry("mode:rapid-shot").mouse_entered.emit()
	_check(_picker.hover_entry == "mode:rapid-shot", "hover is tracked")
	_picker._unhandled_key_input(_key(KEY_6))
	_check(_layout()[5] == "mode:rapid-shot", "pointing at a card and pressing 6 puts it in slot 6: %s" % [_layout()])
	_entry("mode:rapid-shot").mouse_exited.emit()
	_check(_picker.hover_entry == "", "leaving the card forgets it")
	_entry("attack").mouse_entered.emit()
	_picker._unhandled_key_input(_key(KEY_0))
	_check(_layout()[9] == "attack" and _layout().count("attack") == 1, "key 0 is slot 10, and the id moved: %s" % [_layout()])
	_entry("attack").mouse_exited.emit()

	# Persistence: another bar model reading the file sees the same layout; each character has their own.
	var again := _reloaded()
	_check(again.layout(_world, 0, "player", false) == _layout(), "the layout survives a reload: %s" % [again.layout(_world, 0, "player", false)])
	_check(not again.is_custom("ally_a"), "another character is untouched")
	_check(_world.rows[0]["tag"] == "" and BAR.character_key(_world.rows[0]) == "player" and BAR.character_key(_world.rows[1]) == "ally_a", "keys: player, else the tag")
	_hud.bar.assign(_world, 1, "ally_a", 0, "mode:flurry")
	_check(_reloaded().layout(_world, 1, "ally_a", false)[0] == "mode:flurry" and _reloaded().layout(_world, 0, "player", false) == _layout(), "a second character is stored beside the first")


	# Reset to automatic forgets the character's layout, in the file too.
	_picker.find_child("Reset", true, false).pressed.emit()
	_check(not _hud.bar.is_custom("player") and _layout() == ["attack", "mode:flurry", "mode:rapid-shot", "power:20", "power:11", "", "", "", "", ""], "reset brings the automatic layout back: %s" % [_layout()])
	_check(not _reloaded().is_custom("player") and _reloaded().is_custom("ally_a"), "and is written: only the reset character changes")
	_check((_picker.find_child("Reset", true, false) as Button).disabled, "Reset is disabled while the layout is automatic")

	# Esc and the picker key close it; the clock is released; the Edit button opens it.
	_picker._unhandled_key_input(_key(KEY_ESCAPE))
	_check(not _picker.is_open() and not _world.held, "Esc closes the picker and releases the clock")
	_hud.update(0.1)
	var edit := _hud._bar_box.get_node_or_null("slot_edit") as Button
	_check(edit != null and edit.text.begins_with("Edit"), "the bar ends with an Edit button")
	edit.pressed.emit()
	_check(_picker.is_open() and _world.held, "the Edit button opens the picker")
	_picker._unhandled_key_input(_key(KEY_Y))
	_check(not _picker.is_open(), "the picker key closes it")
	_check(KEYMAP.pressed(_key(KEY_Y), KEYMAP.OPEN_BAR_PICKER) and KEYMAP.row_of(KEYMAP.OPEN_BAR_PICKER)[1] == "combat", "the picker key is a rebindable action in the combat group, default Y")
	for preset in ["modern", "classic"]:
		KEYMAP.use_preset(preset)
		_check(KEYMAP.all_conflicts().is_empty() and KEYMAP.label(KEYMAP.OPEN_BAR_PICKER) == "Y", "%s: the picker key clashes with nothing: %s" % [preset, KEYMAP.all_conflicts()])
	KEYMAP.use_preset("modern")

	# A customised bar on the HUD: free slots are dim placeholders that keep their key; a key on one does nothing.
	_set_layout(["power:11", "", "power:20", "", "", "", "", "", "", ""])
	_hud.update(0.1)
	var shown: Array = _hud.bar.slots(_world, 0, false, "player")
	_check(shown.map(func(s: Dictionary) -> String: return s["kind"]) == ["power", "empty", "power"], "slots show up to the last filled one: %s" % [shown.map(func(s: Dictionary) -> String: return s["kind"])])
	_check(shown.map(func(s: Dictionary) -> int: return s["key_index"]) == [1, 2, 3], "positions and keys never shift")
	_check(_hud._slot_buttons.size() == 3 and _hud._slot_buttons[1].disabled and _hud._slot_buttons[1].modulate.a < 1.0, "the free slot is a dim, disabled placeholder")
	_check(_hud._bar_box.get_node_or_null("slot_edit") != null, "and the Edit button stays")
	_state["hover"] = 3
	_world.calls.clear()
	_hud.handle_key(_key(KEY_1))
	_check(_world.calls.back() == ["cast_power_queued", 11, -1, "order"], "a key on a customised slot sends that slot's command: %s" % [_world.calls.back()])
	_hud.handle_key(_key(KEY_3))
	_check(_world.calls.back() == ["cast_power_queued", 20, 3, "order"], "key 3 sends the power placed there")
	var sent: int = _world.calls.size()
	_hud.handle_key(_key(KEY_2))
	_hud.handle_key(_key(KEY_9))
	_check(_world.calls.size() == sent and _hud._notice_label.text == "", "the key of an empty slot, or past the last, does nothing at all")

	# A stored id the character cannot use stays in place, greyed, with the label it had.
	_world.powers = [_power(20, "Stun", true)]
	var gone: Array = _hud.bar.slots(_world, 0, false, "player")
	_check(_ids(gone) == ["power:11", "", "power:20"] and not gone[0]["enabled"] and gone[0]["label"] == "Heal" and gone[0]["kind"] == "power", "a forgotten power stays, greyed, still called Heal: %s" % [gone])
	_hud.update(0.1)
	sent = _world.calls.size()
	_hud.handle_key(_key(KEY_1))
	_check(_world.calls.size() == sent and _hud._notice_label.text == "Not available now", "and its key sends nothing")
	_picker.open()
	_check(_layout()[0] == "power:11" and (_slot(1).find_child("Face", true, false) as Control).modulate.a < 1.0, "the picker shows it greyed too")
	_picker.close()
	_world.powers = [_power(20, "Stun", true), _power(11, "Heal", false)]

	# A power learned after customising goes in the first empty slot, once; one the player removed stays out.
	_hud.bar.reset_character("player")
	_world.powers = [_power(20, "Stun", true)]
	_set_layout(["attack", "power:20", "", "", "", "", "", "", "", ""])
	_world.powers = [_power(20, "Stun", true), _power(11, "Heal", false)]
	_hud.bar.slots(_world, 0, true, "player")
	_check(_hud.bar.layout(_world, 0, "player", true)[2] == "", "a power learned in a fight waits for the fight to end")
	_hud.bar.slots(_world, 0, false, "player")
	_check(_layout() == ["attack", "power:20", "power:11", "", "", "", "", "", "", ""], "a new power takes the first empty slot: %s" % [_layout()])
	_picker.open()
	_picker.clear_slot(2)
	_picker.close()
	_hud.bar.slots(_world, 0, false, "player")
	_hud.bar.slots(_world, 0, false, "player")
	_check(_layout()[2] == "", "a power the player removed does not come back")
	_check(_reloaded().layout(_world, 0, "player", false) == _layout(), "not even after a reload")
	_world.powers.append(_power(30, "Push", true))
	_hud.bar.slots(_world, 0, false, "player")
	_check(_layout() == ["attack", "power:20", "power:30", "", "", "", "", "", "", ""], "the next new power goes in the first empty slot: %s" % [_layout()])
	# Powers known when the player first customises count as seen: a full bar never overflows into slot 1.
	_hud.bar.reset_character("player")
	_hud.bar.assign(_world, 0, "player", 9, "attack")
	_check(_layout().count("power:11") == 1 and _layout()[9] == "attack", "customising keeps the known powers where they were")

	# A character with no Force power: attacks only, no Force sections.
	_hud.bar.reset_character("player")
	_world.powers = []
	_picker.open()
	_picker.refresh()
	var force_heads := _picker.find_children("*", "Label", true, false).filter(func(l: Label) -> bool: return l.text.begins_with("FORCE"))
	_check(force_heads.is_empty() and _picker.find_children("entry_power_*", "Button", true, false).is_empty(), "no Force section and no power card without a power")
	_check(_entry("attack") != null and _entry("mode:rapid-shot") != null, "the attacks are all there")
	_check(_picker.find_children("*", "Label", true, false).any(func(l: Label) -> bool: return l.text == "ATTACKS"), "under an Attacks heading")
	_picker.close()
	_hud.update(0.1)
	_check(_hud._bar_box.get_node_or_null("slot_edit") != null, "and the Edit button is still there")
	_world.powers = [_power(20, "Stun", true), _power(11, "Heal", false)]
	_hud.bar.reset_character("player")

	# A missing, corrupt or malformed file falls back to the automatic layout and never errors.
	var auto := ["attack", "mode:flurry", "mode:rapid-shot", "power:20", "power:11"]
	DirAccess.remove_absolute(ProjectSettings.globalize_path(SCRATCH))
	_check(not _reloaded().is_custom("player") and _ids(_reloaded().slots(_world, 0, false, "player")) == auto, "a missing file gives the automatic layout")
	var bad_files := [
		"[[[ this is not a config\n=== ",
		"[player]\nslots=[\"bogus\", \"\", \"\", \"\", \"\", \"\", \"\", \"\", \"\", \"\"]\n",
		"[player]\nslots=5\n",
		"[player]\nslots=[\"attack\", \"attack\"]\n",
		"[player]\nslots=[1, 2]\n",
		"[player]\nslots=[\"\", \"\", \"\", \"\", \"\", \"\", \"\", \"\", \"\", \"\", \"attack\"]\n",
		"[player]\nname=\"no slots\"\n",
		"[player]\nslots=[\"power:x\"]\n",
		"",
	]
	for text in bad_files:
		_write(text)
		var c := _reloaded()
		_check(not c.is_custom("player") and _ids(c.slots(_world, 0, false, "player")) == auto, "a bad file falls back: %s" % [text.replace("\n", "|").left(40)])
	_write("[ally_a]\nslots=[\"mode:flurry\"]\n[player]\nslots=[\"attack\", \"attack\"]\n")
	var mixed := _reloaded()
	_check(mixed.is_custom("ally_a") and not mixed.is_custom("player"), "a bad entry does not spoil a good one")
	_write("[player]\nslots=[\"attack\"]\nseen=[5]\nlabels=3\n")
	_check(_reloaded().layout(_world, 0, "player", false)[0] == "attack", "loose seen and labels are ignored, the layout is kept")
	_write("[[[ broken")
	var healed := _reloaded()
	healed.assign(_world, 0, "player", 0, "power:20")
	_check(_reloaded().layout(_world, 0, "player", false)[0] == "power:20", "an edit after a corrupt file writes a good one")

	_power_lines()
	_conversation_powers()
	_finish()


func _tier(spell: int, label: String, line: int, tier: int) -> Dictionary:
	var p := _power(spell, label, true)
	p["line"] = line
	p["tier"] = tier
	return p


# Power lines (ADR-0047 amendment 7): one slot per line, its best tier the default, a tier the
# player picks from the hover column kept per character; an older layout's tier ids become lines.
func _power_lines() -> void:
	DirAccess.remove_absolute(ProjectSettings.globalize_path(SCRATCH))
	var all := [_tier(43, "Shock", 43, 0), _tier(20, "Stun", 20, 0), _tier(35, "Lightning", 43, 1), _tier(25, "Storm", 43, 2), _power(11, "Heal", false)]
	_world.powers = all
	var b := _reloaded()
	var shown: Array = b.slots(_world, 0, false, "player")
	_check(_ids(shown) == ["attack", "mode:flurry", "mode:rapid-shot", "power:43", "power:20", "power:11"], "one slot per line: %s" % [_ids(shown)])
	_check(int(shown[3]["spell"]) == 25 and shown[3]["label"] == "Storm", "the best tier is the default: %s" % [shown[3]["label"]])
	_check(shown[3]["members"].map(func(m: Dictionary) -> int: return int(m["spell"])) == [43, 35, 25], "the line lists its tiers lowest first")
	_check(shown[4]["members"].size() == 1, "a line of one lists itself")
	_check(b.catalog(_world, "player").filter(func(e: Dictionary) -> bool: return e["kind"] == "power").size() == 3, "the picker has one card per line")
	b.set_power_default("player", 43, 35)
	_check(int(b.slots(_world, 0, false, "player")[3]["spell"]) == 35, "a chosen tier becomes the default at once")
	_check(int(_reloaded().slots(_world, 0, false, "player")[3]["spell"]) == 35, "and is kept for the next run")
	_check(int(_reloaded().slots(_world, 0, false, "ally_a")[3]["spell"]) == 25, "per character")
	_world.powers = [all[0], all[1], all[3], all[4]]
	_check(int(_reloaded().slots(_world, 0, false, "player")[3]["spell"]) == 25, "a chosen tier no longer known falls back to the best")
	_world.powers = all

	# A layout stored before lines: a higher tier's id becomes its line, a second one of it empties.
	_write("[player]\nslots=[\"power:35\", \"power:25\", \"attack\", \"power:20\"]\nseen=[\"power:43\", \"power:35\", \"power:25\", \"power:20\", \"power:11\"]\n")
	var old := _reloaded()
	_check(old.layout(_world, 0, "player", false).slice(0, 4) == ["power:43", "", "attack", "power:20"], "an old layout reads as lines: %s" % [old.layout(_world, 0, "player", false)])
	# A new tier of a line already on the bar adds no slot.
	_write("[player]\nslots=[\"attack\", \"power:43\"]\nseen=[\"power:43\", \"power:20\", \"power:11\"]\n")
	var grown := _reloaded()
	_check(grown.layout(_world, 0, "player", false).slice(0, 3) == ["attack", "power:43", ""], "a new tier takes no slot: %s" % [grown.layout(_world, 0, "player", false)])
	_check(int(grown.slots(_world, 0, false, "player")[1]["spell"]) == 25, "and becomes the line's default")

	# The HUD's hover column: tiers lowest first, the default framed; a click picks, never casts.
	DirAccess.remove_absolute(ProjectSettings.globalize_path(SCRATCH))
	_hud.bar.reset_character("player")
	_hud.bar.set_power_default("player", 43, 25)
	_hud.update(0.1)
	var cast_before: int = _world.calls.size()
	_hud.open_power_column(3)
	var col: Control = _hud._power_col
	_check(col != null and col.visible, "the column opens over a line of three")
	var names: Array = _hud._power_col_buttons.map(func(x: Button) -> String: return x.name)
	_check(names == ["tier_43", "tier_35", "tier_25"], "lowest tier at the top, the best at the bottom: %s" % [names])
	(_hud._power_col_buttons[1] as Button).pressed.emit()
	_check(_hud.bar.power_default("player", 43) == 35 and int(_hud.bar.slots(_world, 0, false, "player")[3]["spell"]) == 35, "a click on a tier makes it the slot's default")
	_check(_world.calls.size() == cast_before, "and casts nothing")
	_hud.close_power_column()
	_hud.open_power_column(4)
	_check(_hud._power_col == null or not _hud._power_col.visible, "a line of one opens no column")
	_hud.bar.set_power_default("player", 43, 25)


# Conversation powers (ADR-0047 amendment 8) are on no bar and not in the picker; a stored slot
# that holds one is emptied, and stays free for what the player puts there.
func _conversation_powers() -> void:
	DirAccess.remove_absolute(ProjectSettings.globalize_path(SCRATCH))
	var trick := _tier(6, "Trick", 6, 0)
	var better := _tier(14, "Better Trick", 6, 1)
	for p in [trick, better]:
		p["hostile"] = false
		p["conversation"] = true
	_world.powers = [trick, _power(11, "Heal", false), better]
	var b := _reloaded()
	_check(_ids(b.slots(_world, 0, false, "player")) == ["attack", "mode:flurry", "mode:rapid-shot", "power:11"], "no conversation power on the automatic bar: %s" % [_ids(b.slots(_world, 0, false, "player"))])
	_check(b.catalog(_world, "player").filter(func(e: Dictionary) -> bool: return e["kind"] == "power").size() == 1, "nor in the picker")
	_check(b.power_label(_world, 6) == "Trick", "it keeps its name")
	_write("[player]\nslots=[\"attack\", \"power:6\", \"power:11\", \"power:14\"]\nseen=[\"power:6\", \"power:11\"]\n")
	_check(_reloaded().layout(_world, 0, "player", false).slice(0, 4) == ["attack", "", "power:11", ""], "a stored slot with one is emptied")
	_check(_reloaded().layout(_world, 0, "player", false).slice(0, 4) == ["attack", "", "power:11", ""], "and stays empty")


# Sets the player's bar to exactly `ids` (ten, "" for empty) through the model's edits.
func _set_layout(ids: Array) -> void:
	for i in 10:
		_hud.bar.clear_slot(_world, 0, "player", i)
	for i in 10:
		if ids[i] != "":
			_hud.bar.assign(_world, 0, "player", i, ids[i])


func _finish() -> void:
	if _failures == 0:
		print("BAR_PICKER_OK")
	DirAccess.remove_absolute(ProjectSettings.globalize_path(SCRATCH))
	get_tree().quit(1 if _failures > 0 else 0)
