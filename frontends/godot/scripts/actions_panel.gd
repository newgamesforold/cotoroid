# SPDX-License-Identifier: GPL-3.0-or-later
#
# Player actions (protocol v11, ADR-0030): the leader's power list (the key map's open_abilities, K),
# the Use button of an item that needs a target, and the choices of a locked
# door or container (Security, Bash, and in KotOR II a mine). Presentation only: every button is a
# command (use_item, cast_power, lock_action, interact) and the core accepts
# or refuses it. What a locked object offers, and whether each choice would
# be accepted now, is read from the core (object_actions); the power list is
# the core's query (leader_powers). A power or item that needs a target is
# armed, and the next click on an entity is its target (on_click); Esc
# disarms. A Ctrl click on a hostile creature opens the menu over it (Attack, the attack
# modes the leader has for the weapon in hand, the skill buttons).
#
# Combat interface (ADR-0047): the sends go through combat_commands.gd. The inventory's Use
# button sends a friendly item as a free use (at once, no queue touched; with the "Takes an action"
# setting, in a fight, an order instead, combat/item_mode); an item thrown at an
# enemy and a feat or power armed from the bar are orders. `arm` also serves the action bar's keys
# (combat_hud.gd): a bar key with no target arms its slot and the next click is the target.
extends CanvasLayer

const UI := preload("res://scripts/ui_kit.gd")
const KEYMAP := preload("res://scripts/keymap.gd")
const PAD_HUB := preload("res://scripts/pad_hub.gd")
const COMMANDS := preload("res://scripts/combat_commands.gd")
const TIP_BUTTON := preload("res://scripts/tip_button.gd")
const ACTION_TIP := preload("res://scripts/action_tooltip.gd")

var world: Object
## The sender of combat commands (made in `setup`; the HUD's notice line is wired by module.gd).
var commands

## The power list and the menus are framed panels (the kit's modal look, sized in units); the
## width of each, in units.
const POWERS_UNITS := 27.0
const CHOICE_UNITS := 17.0

var _root: Control
var _powers_panel: PanelContainer
var _powers_title: Label
var _force_label: Label
var _force_meter: Control
var _powers_scroll: ScrollContainer
var _powers_rows: VBoxContainer
var _powers_hints: HBoxContainer
var _powers_close: Button
var _powers_open := false
var _choice_panel: PanelContainer
var _choice_title: Label
var _choice_rows: VBoxContainer
var _hint: Label
var _hint_chip: PanelContainer
var _toast_chip: PanelContainer
var _shown_sig := ""
var _icons := {}
# What waits for a target click: {"kind": "item"|"power", "id": int, "label": String}.
var _armed := {}
var _choice_index := -1
# The paused-use toast: a use or a cast sent while the clock is held waits
# in the queue, and once the core accepts it the player is told it will run when the game
# goes on. Command ids waiting for their outcome (with the frames they have waited), the
# label, and its remaining seconds.
const TOAST_TEXT := "Will use when unpaused"
const TOAST_SECONDS := 2.0
const WATCH_FRAMES := 180
var _watching: Array[Dictionary] = []
var _toast: Label
var _toast_left := 0.0
var _toasts_shown := 0


# Skills with an action (protocol v28, ADR-0042): skill row, label. Treat Injury and Repair have
# none here: the research describes their healing only through kits, so the player
# uses a medpac or repair kit; the core's UseSkill path stays for scripts' ActionUseSkill.
const SKILL_ENTRIES := [
	{"skill": 0, "label": "Computer Use"},
]

# The attack modes (ADR-0022 amendment 12): the word the core's attack_modes rows carry,
# and the label shown. Which of them the leader has, and which fit the weapon in hand, is
# the core's answer (attack_modes); the core refuses the rest.
const MODE_LABELS := {
	"flurry": "Flurry",
	"rapid-shot": "Rapid Shot",
	"power-attack": "Power Attack",
	"critical-strike": "Critical Strike",
	"sniper-shot": "Sniper Shot",
	"power-blast": "Power Blast",
}


func setup(w: Object) -> void:
	world = w
	commands = COMMANDS.new(w)
	name = "Actions"
	_root = Control.new()
	_root.name = "Root"
	_root.set_anchors_preset(Control.PRESET_FULL_RECT)
	_root.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_root)

	# The power list: a compact framed panel at the right, in the bar picker's language. It does not
	# dim or block the world, because a power or skill armed from it is aimed with a click there.
	_powers_panel = PanelContainer.new()
	_powers_panel.name = "Powers"
	_powers_panel.visible = false
	UI.frame(_powers_panel, UI.DEEP, UI.LINE, 1.5, 0.9, 1.1)
	_root.add_child(_powers_panel)
	var page := VBoxContainer.new()
	UI.gap(page, 0.55)
	_powers_panel.add_child(page)
	_powers_title = UI.text("Powers", "title")
	page.add_child(_powers_title)
	var force := HBoxContainer.new()
	UI.gap(force, 0.5)
	_force_label = UI.text("", "small")
	force.add_child(_force_label)
	_force_meter = UI.meter(0.0, UI.FP)
	_force_meter.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_force_meter.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	force.add_child(_force_meter)
	page.add_child(force)
	_powers_scroll = ScrollContainer.new()
	_powers_scroll.follow_focus = true
	_powers_scroll.name = "Scroll"
	_powers_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	page.add_child(_powers_scroll)
	_powers_rows = VBoxContainer.new()
	_powers_rows.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.gap(_powers_rows, 0.3)
	_powers_scroll.add_child(_powers_rows)
	var foot := HBoxContainer.new()
	UI.gap(foot, 1.0)
	_powers_hints = HBoxContainer.new()
	UI.gap(_powers_hints, 0.3)
	_powers_hints.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	foot.add_child(_powers_hints)
	_powers_close = UI.button("Close", toggle_powers)
	_powers_close.name = "Close"
	_powers_close.alignment = HORIZONTAL_ALIGNMENT_CENTER
	foot.add_child(_powers_close)
	page.add_child(foot)

	# The choices of a locked object and the menu over a hostile target: a small framed menu that
	# opens at the pointer.
	_choice_panel = PanelContainer.new()
	_choice_panel.name = "Choices"
	_choice_panel.visible = false
	UI.frame(_choice_panel, UI.DEEP, UI.LINE, 1.5, 0.45, 0.6)
	UI.min_size(_choice_panel, CHOICE_UNITS)
	_root.add_child(_choice_panel)
	var box := VBoxContainer.new()
	UI.gap(box, 0.4)
	_choice_panel.add_child(box)
	_choice_title = UI.as_role(Label.new(), "", "name", Color.TRANSPARENT, true)
	UI.min_size(_choice_title, CHOICE_UNITS - 1.2)
	_choice_rows = VBoxContainer.new()
	UI.gap(_choice_rows, 0.3)
	box.add_child(_choice_title)
	box.add_child(UI.rule())
	box.add_child(_choice_rows)

	# The line that says a target is awaited, and the paused-use toast under it: chips at the top
	# centre, below the module's "Paused" chip.
	_hint = UI.as_role(Label.new(), "", "body", UI.GOLD)
	_hint_chip = UI.top_chip(_root, _hint, 7.0)
	_toast = UI.as_role(Label.new(), TOAST_TEXT, "body")
	# Above the inventory panel the use came from.
	var toast_layer := CanvasLayer.new()
	toast_layer.layer = 11
	var toast_root := Control.new()
	toast_root.set_anchors_preset(Control.PRESET_FULL_RECT)
	toast_root.mouse_filter = Control.MOUSE_FILTER_IGNORE
	toast_layer.add_child(toast_root)
	add_child(toast_layer)
	_toast_chip = UI.top_chip(toast_root, _toast, 9.6)
	UI.show_chip(_hint_chip, _hint, false)
	UI.show_chip(_toast_chip, _toast, false)
	_root.set_meta("ui_on_unit", _place_powers)
	UI.adopt(_root)
	UI.adopt(toast_root)


# Places the power list at the right edge, under the top margin, and keeps its list within the
# window.
func _place_powers() -> void:
	if _powers_panel == null:
		return
	var vp := _root.get_viewport().get_visible_rect().size
	var u := float(UI.u)
	_powers_panel.set_anchors_preset(Control.PRESET_TOP_LEFT)
	_powers_panel.offset_right = vp.x - 2.0 * u
	_powers_panel.offset_left = maxf(_powers_panel.offset_right - POWERS_UNITS * u, 2.0 * u)
	_powers_panel.offset_top = 2.0 * u
	_powers_panel.offset_bottom = _powers_panel.offset_top
	_fit_powers()


# The list is as tall as its rows, up to what is left under the title and above the foot.
func _fit_powers() -> void:
	if _powers_rows == null or _root == null or not _root.is_inside_tree():
		return
	var cap := _root.get_viewport().get_visible_rect().size.y * 0.7 - 10.0 * UI.u
	_powers_scroll.custom_minimum_size.y = clampf(_powers_rows.get_combined_minimum_size().y, 0.0, maxf(cap, 4.0 * UI.u))


func toggle_powers() -> void:
	_powers_open = not _powers_open
	_shown_sig = ""
	_fill_powers()


## Whether the powers list is wanted open (it shows on the next frame).
func powers_wanted() -> bool:
	return _powers_open


func powers_visible() -> bool:
	return _powers_panel != null and _powers_panel.visible


func choice_visible() -> bool:
	return _choice_panel != null and _choice_panel.visible


func armed() -> bool:
	return not _armed.is_empty()


# The Use button of the inventory panel. An item whose power is cast at an
# enemy waits for a target click; a mine is laid; any other is used on the leader.
func begin_use(item: int) -> void:
	if world.has_method("is_mine") and world.is_mine(item):
		lay_mine(item)
		return
	if world.item_needs_target(item):
		arm("item", item, "the item", "", "order")
	else:
		# A friendly item is free: it takes effect at once, so no "will use" toast. With the
		# "Takes an action" setting (in a fight) it is an order, which waits like any other.
		_use_friendly(item, -1)


# Sends a friendly item; as an order (the setting, in a fight) a use sent while the clock is held
# shows the "will use" toast once the core accepts it.
func _use_friendly(item: int, index: int) -> void:
	var as_order: bool = commands.item_takes_action()
	var id: int = commands.item(item, index, false)
	if as_order:
		_watch(id)


## Shows the "will use" toast for a command sent elsewhere (the HUD's quick keys), when the clock
## is held and the core accepts it.
func watch_sent(id: int) -> void:
	_watch(id)


func _arm(kind: String, id: int, label: String, mode: String = "") -> void:
	arm(kind, id, label, mode, "")


## Waits for a click: kind "item" (thrown), "friend_item" (a party member takes it), "power",
## "mode", "skill" or "attack"; `queue` "order" sends a feat, power or throw as an order.
func arm(kind: String, id: int, label: String, mode: String = "", queue: String = "") -> void:
	_armed = {"kind": kind, "id": id, "label": label, "mode": mode, "queue": queue}
	_hint.text = ("Click an enemy or the floor for %s (Esc cancels)" if kind == "item" else "Click a target for %s (Esc cancels)") % label
	UI.show_chip(_hint_chip, _hint, true)


## The armed use, or {}.
func armed_use() -> Dictionary:
	return _armed


## A friendly item armed for a party member (a portrait click, or the next-member key).
func arm_friend_item(item: int, label: String) -> void:
	arm("friend_item", item, label, "", "order" if commands.item_takes_action() else "free")


## Whether the armed use can go to a place on the floor (a thrown item).
func armed_for_floor() -> bool:
	return _armed.get("kind", "") == "item"


## A place on the floor for the armed thrown item: true when it took it.
func on_floor_click(point: Vector3) -> bool:
	if not armed_for_floor():
		return false
	var id: int = _armed["id"]
	disarm()
	_watch(commands.item_at(id, point))
	return true


## A click on a party member's frame (entity `index`): true when it was the target of an armed
## friendly item.
func on_party_click(index: int) -> bool:
	if _armed.is_empty() or _armed["kind"] != "friend_item" or index < 0:
		return false
	var id: int = _armed["id"]
	disarm()
	_use_friendly(id, index)
	return true

func disarm() -> void:
	_armed = {}
	UI.show_chip(_hint_chip, _hint, false)


# What a locked object is called in its title: its own localized name, else what kind of
# thing it is. Never the tag.
func _object_name(index: int) -> String:
	var shown := ""
	if world.has_method("placeable_display_name"):
		shown = world.placeable_display_name(index)
	if shown != "":
		return shown
	return "The door" if world.entity_kind(index) == "door" else "It"


# Offers the choices of a locked object; false when the object offers none
# (the click is then an ordinary Interact).
func offer(index: int) -> bool:
	var extras: Array = world.object_actions(index)
	if extras.is_empty():
		return false
	_choice_index = index
	_begin_menu("%s is locked" % _object_name(index))
	_menu_button("Try to open", _on_try_open)
	for extra in extras:
		if extra["action"] == "mine":
			_menu_button(mine_label(extra), _on_attach_mine.bind(int(extra["item"])), not extra["available"])
			continue
		_menu_button("Security" if extra["action"] == "security" else "Bash", _on_lock_action.bind(extra["action"]), not extra["available"])
	_menu_button("Cancel", _close_choice)
	_show_menu()
	return true


## The entry of the mine the core offers on a lock: its name, and whether it is enough.
static func mine_label(extra: Dictionary) -> String:
	var mine := str(extra.get("name", ""))
	var label := "Blast with %s" % (mine if mine != "" else "a mine")
	return label if bool(extra.get("opens", false)) else label + " (too weak)"


# What a creature is called in the menu over it: its own name.
func _creature_name(index: int) -> String:
	var shown := ""
	if world.has_method("entity_name"):
		shown = str(world.entity_name(index))
	return shown if shown != "" else "Target"


# Starts the small menu: its title, and no rows yet.
func _begin_menu(title: String) -> void:
	UI.as_role(_choice_title, title, "name", Color.TRANSPARENT, true)
	UI.clear(_choice_rows)


# A menu button; with `tip`, a button whose hover shows what `tip` builds (action_tooltip.gd).
func _menu_button(label: String, on_press: Callable, disabled := false, icon := "", tip := Callable()) -> void:
	var plain: Button
	if tip.is_valid():
		# UI.button's build, as a button that can show the styled tooltip.
		var t := TIP_BUTTON.new()
		t.text = label
		t.disabled = disabled
		t.alignment = HORIZONTAL_ALIGNMENT_LEFT
		t.pressed.connect(on_press)
		UI.SOUND.wire(t)
		t.tooltip_text = label
		t.set_tip(tip)
		plain = t
	else:
		plain = UI.button(label, on_press, disabled)
	var button := _with_icon(plain, icon)
	_choice_rows.add_child(button)


# A button with the picture `path` in front of its text (none when the file is missing).
func _with_icon(button: Button, path: String) -> Button:
	return UI.with_picture(button, _icon(path))


# A power's picture as a control, or null.
func _picture(path: String) -> TextureRect:
	var tex := _icon(path)
	if tex == null:
		return null
	var pic := TextureRect.new()
	pic.name = "Icon"
	pic.texture = tex
	pic.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	pic.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	pic.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	pic.mouse_filter = Control.MOUSE_FILTER_IGNORE
	UI.min_size(pic, 2.0, 2.0)
	return pic


# An icon from an absolute file path, cached (null for none).
func _icon(path: String) -> Texture2D:
	return UI.picture(path, _icons)


# Shows the menu at the pointer, kept inside the window, with the first choice focused.
func _show_menu() -> void:
	_choice_panel.visible = true
	_choice_panel.reset_size()
	var vp := get_viewport().get_visible_rect().size
	var size := _choice_panel.get_combined_minimum_size()
	var at := get_viewport().get_mouse_position() + Vector2(UI.u, UI.u) * 0.5
	var edge := float(UI.u)
	_choice_panel.position = Vector2(
		clampf(at.x, edge, maxf(edge, vp.x - size.x - edge)),
		clampf(at.y, edge, maxf(edge, vp.y - size.y - edge)))
	for row in _choice_rows.get_children():
		if row is Button and not row.disabled:
			UI.focus.call_deferred(row)
			break


# The mode buttons the leader's attack_modes rows give: the modes it has a rank in whose
# kind fits the weapon in hand, as {"mode": word, "label": String, "rank": int}.
func mode_entries() -> Array:
	var out: Array = []
	for row in world.attack_modes():
		if not row["fits"]:
			continue
		var word: String = row["mode"]
		out.append({"mode": word, "label": MODE_LABELS.get(word, word), "rank": row["rank"], "icon": str(row.get("icon", ""))})
	return out


# The menu over a hostile target: Attack, one button per attack mode the
# leader has for the weapon in hand, and the skill buttons. Each says on hover what it does
# (action_tooltip.gd). Every button is a command the
# core accepts or refuses. False when `index` is not a creature the core makes Attack the
# default action on (the click is then an ordinary Interact).
func offer_attack(index: int) -> bool:
	if not world.is_attackable(index):
		return false
	_choice_index = index
	_begin_menu(_creature_name(index))
	_menu_button("Attack", _on_try_open, false, "", ACTION_TIP.attack_tip)
	for entry in mode_entries():
		_menu_button("%s (rank %d)" % [entry["label"], entry["rank"]], _on_mode_attack.bind(entry["mode"]), false, entry["icon"],
				ACTION_TIP.mode_tip.bind(world, entry["mode"], entry["label"]))
	for entry in SKILL_ENTRIES:
		_menu_button(entry["label"], _on_menu_skill.bind(entry["skill"]), false, "",
				ACTION_TIP.skill_tip.bind(world, entry["skill"], entry["label"]))
	_menu_button("Cancel", _close_choice)
	_show_menu()
	return true


# How the core's refusal of a trap command reads (substring of the reason -> sentence).
const TRAP_REJECT_TEXT := {
	"NotATrap": "There is no trap there",
	"NotDetected": "That trap has not been found yet",
	"NotDisarmable": "That trap cannot be disarmed",
	"NotRecoverable": "That trap has nothing to recover",
	"Untrained": "You are not trained for that",
	"AlreadyMined": "There is already a mine on it",
	"WrongItem": "You no longer have that mine",
	"NotLocked": "It is no longer locked",
	"KeyRequired": "Only its key opens that lock",
}
const TRAP_WATCH_FRAMES := 180
const NOTICE_SECONDS := 3.0
var _trap_watch: Array[Dictionary] = []


## A refusal of Disarm, Recover or a mine on a lock in words; a plain line for a reason this does not name.
static func trap_reject_text(reason: String) -> String:
	for key in TRAP_REJECT_TEXT:
		if reason.contains(key):
			return TRAP_REJECT_TEXT[key]
	return "Cannot do that now"


## Shows a line in the toast for a few seconds.
func notify(text: String) -> void:
	if _toast == null or text == "":
		return
	_toasts_shown += 1
	_toast.text = text
	UI.show_chip(_toast_chip, _toast, true)
	_toast_left = NOTICE_SECONDS


# The menu over a detected trap (a row of `detected_traps`): Disarm, and Recover where the kit
# comes back. Every button is a command; the core accepts or refuses it. False when the trap
# has no entity index to send a command to.
func offer_trap(row: Dictionary) -> bool:
	var index := int(row.get("id", -1))
	if index < 0:
		return false
	_choice_index = index
	_begin_menu(str(row.get("name", "Mine")))
	var can: bool = bool(row.get("disarmable", false)) and world.leader_works_on_mines()
	_menu_button("Disarm", _on_trap_action.bind("disarm"), not can)
	if bool(row.get("recoverable", false)):
		_menu_button("Recover", _on_trap_action.bind("recover"), not can)
	_menu_button("Cancel", _close_choice)
	_show_menu()
	return true


func _on_trap_action(word: String) -> void:
	var index := _choice_index
	_close_choice()
	var id: int = world.trap_action(word, index)
	if id >= 0:
		_trap_watch.append({"id": id, "frames": 0})


## Lays the mine `item` where the leader stands; a refusal is said in words.
func lay_mine(item: int) -> void:
	var id: int = commands.lay(item)
	_watch(id)
	if id >= 0:
		_trap_watch.append({"id": id, "frames": 0})


func _update_trap_watch() -> void:
	for n in range(_trap_watch.size() - 1, -1, -1):
		var w: Dictionary = _trap_watch[n]
		var outcome: String = world.command_outcome(int(w.id))
		w["frames"] = int(w.frames) + 1
		if outcome == "rejected":
			_trap_watch.remove_at(n)
			notify(trap_reject_text(world.command_reject_reason(int(w.id))))
		elif outcome != "pending" or int(w.frames) > TRAP_WATCH_FRAMES:
			_trap_watch.remove_at(n)


func _on_mode_attack(mode: String) -> void:
	var index := _choice_index
	_close_choice()
	_watch(world.mode_attack(mode, index))


func _on_menu_skill(skill: int) -> void:
	var index := _choice_index
	_close_choice()
	_watch(world.use_skill(skill, index))


# A left click on entity `index` (or -1): true when the click was used here
# (an armed target, the choices of a locked object, or - with `menu`, the Ctrl click - the
# menu over a hostile target).
func on_click(index: int, menu: bool = false, shift: bool = false) -> bool:
	if index < 0:
		return false
	if not _armed.is_empty():
		var kind: String = _armed["kind"]
		var id: int = _armed["id"]
		var mode: String = _armed.get("mode", "")
		# Keep an order armed from the bar. Shift+click also queues the chosen action.
		var order: bool = _armed.get("queue", "") == "order" or shift
		disarm()
		if kind == "item":
			_watch(commands.item(id, index, true))
		elif kind == "friend_item":
			_use_friendly(id, index)
		elif kind == "skill":
			_watch(world.use_skill(id, index))
		elif kind == "mode":
			_watch(commands.mode(mode, index, order))
		elif kind == "attack":
			commands.attack(index, order)
		else:
			_watch(commands.power(id, index, order))
		return true
	if menu and offer_attack(index):
		return true
	return offer(index)


func _on_try_open() -> void:
	var index := _choice_index
	_close_choice()
	world.interact(index)


func _on_lock_action(action: String) -> void:
	var index := _choice_index
	_close_choice()
	world.lock_action(action, index)


func _on_attach_mine(item: int) -> void:
	var index := _choice_index
	_close_choice()
	var id: int = world.attach_mine(item, index)
	_watch(id)
	if id >= 0:
		_trap_watch.append({"id": id, "frames": 0})


func _close_choice() -> void:
	_choice_panel.visible = false
	_choice_index = -1


# Watches the outcome of command `id` when it was sent while the clock is held.
func _watch(id: int) -> void:
	if id >= 0 and world.clock_held():
		_watching.append({"id": id, "frames": 0})


# Shows the toast for TOAST_SECONDS.
func _show_toast() -> void:
	_toasts_shown += 1
	_toast.text = TOAST_TEXT
	UI.show_chip(_toast_chip, _toast, true)
	_toast_left = TOAST_SECONDS


# How many toasts were shown (the headless check reads it).
func toasts_shown() -> int:
	return _toasts_shown


func _update_toast(delta: float) -> void:
	for n in range(_watching.size() - 1, -1, -1):
		var w: Dictionary = _watching[n]
		var outcome: String = world.command_outcome(int(w.id))
		w["frames"] = int(w.frames) + 1
		if outcome == "accepted":
			_watching.remove_at(n)
			# Only while the clock is still held: a use that went through at once needs no word.
			if world.clock_held():
				_show_toast()
		elif outcome != "pending" or int(w.frames) > WATCH_FRAMES:
			_watching.remove_at(n)
	if _toast_left > 0.0:
		_toast_left -= delta
		if _toast_left <= 0.0:
			UI.show_chip(_toast_chip, _toast, false)


func _process(delta: float) -> void:
	if world == null or not world.has_module():
		return
	_update_toast(delta)
	_update_trap_watch()
	commands.update()
	var talking: bool = world.dialogue_active()
	var was_open := _powers_panel.visible
	_powers_panel.visible = _powers_open and not talking
	if talking:
		_choice_panel.visible = false
		disarm()
	PAD_HUB.hold(self, _powers_panel.visible or _choice_panel.visible)
	if _powers_panel.visible:
		# The list changes when the points, the powers or the modes change: refresh then, so the
		# buttons stay put (and keep the keyboard focus) while nothing does.
		var sig := _powers_signature()
		if sig != _shown_sig:
			_shown_sig = sig
			_fill_powers()
		if not was_open:
			UI.focus.call_deferred(_powers_close)


func _powers_signature() -> String:
	return "%s|%s|%s" % [world.leader_force_points(), world.leader_powers(), mode_entries()]


func _fill_powers() -> void:
	if _powers_rows == null:
		return
	UI.clear(_powers_rows)
	var fp: Array = world.leader_force_points()
	_force_label.text = "Force %d / %d" % [fp[0], fp[1]] if fp.size() == 2 else ""
	_force_label.visible = fp.size() == 2
	_force_meter.visible = fp.size() == 2
	if fp.size() == 2:
		UI.set_meter(_force_meter, float(fp[0]) / float(maxi(1, fp[1])))
	UI.key_hints(_powers_hints, [[&"ui_accept", "Cast"], [KEYMAP.OPEN_ABILITIES, "Close"]])
	_powers_rows.add_child(UI.section("Force powers"))
	var rows: Array = world.leader_powers()
	if rows.is_empty():
		_powers_rows.add_child(UI.empty("No powers known"))
	for p in rows:
		var row := HBoxContainer.new()
		var pic := _picture(str(p.get("icon", "")))
		if pic != null:
			row.add_child(pic)
		var label := UI.as_role(Label.new(), str(p["label"]), "body")
		label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		label.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		row.add_child(label)
		var why := ACTION_TIP.blocked_text(str(p.get("blocked", "")))
		var cost := UI.as_role(Label.new(), "Force %d" % int(p["cost"]) if why == "" else why, "small", UI.WARN if (not p["affordable"] or why != "") else Color.TRANSPARENT)
		cost.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		row.add_child(cost)
		var cast := UI.button("Cast", _on_cast.bind(p["spell"], p["label"], p["hostile"]), not p["affordable"] or why != "")
		cast.alignment = HORIZONTAL_ALIGNMENT_CENTER
		row.add_child(cast)
		_powers_rows.add_child(row)
	# The attack modes of the weapon in hand: arm one, then click a target.
	var modes := mode_entries()
	if not modes.is_empty():
		_powers_rows.add_child(UI.section("Attack modes"))
		for entry in modes:
			_powers_rows.add_child(_with_icon(UI.button("%s (rank %d)" % [entry["label"], entry["rank"]], _arm.bind("mode", -1, entry["label"], entry["mode"])), entry["icon"]))
	_powers_rows.add_child(UI.section("Skills"))
	for entry in SKILL_ENTRIES:
		_powers_rows.add_child(UI.button(entry["label"], _arm.bind("skill", entry["skill"], entry["label"])))
	_fit_powers()


func _on_cast(spell: int, label: String, hostile: bool) -> void:
	# A power cast against an enemy waits for a target click; any other is
	# cast on the leader.
	if hostile:
		_arm("power", spell, label)
	else:
		_watch(world.cast_power(spell, -1))


# Esc disarms a waiting target, then closes the choices.
# Keys come through `_unhandled_key_input` (the key handler of old, which tests call), the pad through `_unhandled_input`.
func _unhandled_key_input(event: InputEvent) -> void:
	_handle_unhandled(event)


func _unhandled_input(event: InputEvent) -> void:
	if not (event is InputEventKey):
		_handle_unhandled(event)


func _handle_unhandled(event: InputEvent) -> void:
	var pad := PAD_HUB.cancel(event)
	if pad or (event is InputEventKey and event.pressed and not event.echo and KEYMAP.matches(event, KEYMAP.CLOSE_PANEL)):
		if armed():
			disarm()
			get_viewport().set_input_as_handled()
		elif choice_visible():
			_close_choice()
			get_viewport().set_input_as_handled()
		elif pad and powers_visible():
			toggle_powers()
			get_viewport().set_input_as_handled()
