# SPDX-License-Identifier: GPL-3.0-or-later
#
# The upgrade bench (protocol v30, ADR-0030 amendment 5, specs/items.md section 16). A workspace
# screen (specs/ui-design-language.md section 6), not a tab of the inventory: the core opens it as
# its own modal context (a script's ShowUpgradeScreen sets PlayContext::UpgradeScreen) and the
# design review asks for the bench to be a
# separate screen. The panel is shown exactly while the core says the upgrade screen is open and
# goes with UpgradeScreenClosed. Three panes:
#   - left, the items with upgrade slots: worn items first, then the packs (the core's order),
#     each with its filled slots over its slot count; a benched companion's worn gear sits between them,
#     under "Worn by <tag> (not in the party)" (ADR-0030 amendment 16);
#   - middle, the chosen item's figures (`item_stats`) and its slots: what each holds, or that it
#     is empty;
#   - right, the chosen slot: for an empty one the pack items that fit and, for the one chosen, its
#     description, the item's figures with it installed (the core's `upgrade_preview_stats`, each
#     change marked; a property the upgrade switches on shows as a new line) and Install; for a
#     filled one what is installed, the figures without it and Remove.
#     The item's gated properties (`gates`) are not listed: a list of every
#     property waiting for an upgrade told the player about upgrades they do not have yet, and the
#     preview already shows what the chosen upgrade does.
#
# Presentation only: the core decides which slots an item has, which pack items fit a slot, which
# properties wait for which upgrade, and every refusal (Query::UpgradeScreen and
# Query::UpgradeItem). Every button is a command (install_upgrade, remove_upgrade,
# close_upgrade_screen); the core accepts or refuses it. The footer stays empty for a done install
# or removal (the slots show it) and says in player words when the core refused one. Nothing is greyed because of a
# rule. No skill, cost or check is shown because the core has none. Choosing a slot or a
# candidate only changes what the panel shows. Esc and Close send CloseUpgradeScreen. The windowed
# scene holds the core's clock while the screen is open (CotoroidWorld.set_hold_clock_for_screens;
# a headless run does not). Nothing is shown during a conversation.
#
# KotOR II (ADR-0065, specs/items.md section 18): the same screen has two more tabs, "Create" (the
# station's recipes with their cost in components or chemicals, the skill each needs, and why one
# cannot be made yet) and "Break down" (the pack items the station breaks down and what each gives,
# with a confirm step when the core says the result is large: `needs_confirm`). The core says which tabs exist: `upgrade_disabled`
# (always at the lab station) hides Upgrade, `creation_disabled` hides the other two, and a game
# without crafting (KotOR I: `craft_screen_view` is empty) has no tabs at all. Create and Break down
# send CraftItem and BreakDownItem; the core decides and refuses. The lists, costs, ranks and the
# party's piece count are the core's.
extends CanvasLayer

const KEYMAP := preload("res://scripts/keymap.gd")
const PAD_HUB := preload("res://scripts/pad_hub.gd")
const UI := preload("res://scripts/ui_kit.gd")
const TILE := preload("res://scripts/ui_tile.gd")
const LOGIC := preload("res://scripts/inventory_logic.gd")

# Any object with the calls of CotoroidWorld it uses (a smoke passes a stand-in).
var world

var _root: Control
var _message: Label
var _close_button: Button
var _hosts_box: VBoxContainer
var _slots_box: VBoxContainer
var _detail_box: VBoxContainer
var _title: Label
var _tabs_box: HBoxContainer
var _upgrade_panes: HBoxContainer
var _craft_box: VBoxContainer
var _craft_head: Label
var _list_box: VBoxContainer
var _craft_detail: VBoxContainer
# (ADR-0065) The tab shown ("upgrade", "create", "break"; "" until the first fill), the recipe and the
# breakdown item chosen (-1: none), the item awaiting its confirm (-1: none) and the last views.
var _tab := ""
var _recipe := -1
var _break_item := -1
var _confirm := -1
# The recipe awaiting its confirm (-1: none): a creation above the core's threshold.
var _confirm_recipe := -1
# The last install sent [host, slot, upgrade] and whether the core answered that it would
# take the worn host off its wearer (the player then confirms with the unequipping install).
var _last_install := []
var _unequip_ask := false
var _station := "workbench"
var _upgrade_off := false
var _creation_off := false
var _craft := {}
# What a new opening starts on, for the gallery and the smoke: "tab", "recipe", "break" (an item), "confirm".
var start_state := {}
# The host item the middle shows (-1: none yet), the slot the right shows (-1: none) and, for an
# empty slot, the candidate chosen to install (-1: none).
var _selected := -1
var _slot := -1
var _fit := -1
var _seen := ""
var _opening_serial := -1
var _was_shown := false
var _icons := {}
var _quiet_until := 0


func setup(w) -> void:
	world = w
	name = "Upgrade"
	# Above the HUD text and the item panels.
	layer = 8
	var made: Dictionary = UI.workspace("Upgrade items", close_screen)
	_root = made["root"]
	_root.visible = false
	add_child(_root)
	_close_button = made["close_button"]
	_message = made["message"]
	_title = made["title"]
	_tabs_box = made["top"]
	UI.key_hints(made["hints"], [[&"ui_updown", "Browse"], [&"ui_accept", "Select"], [KEYMAP.CLOSE_PANEL, "Close"]])
	var panes := HBoxContainer.new()
	panes.size_flags_vertical = Control.SIZE_EXPAND_FILL
	UI.gap(panes, 1.0)
	made["body"].add_child(panes)
	_upgrade_panes = panes
	_hosts_box = _pane(panes, "Items with upgrade slots", 0.9, true)
	_slots_box = _pane(panes, "Item and its slots", 1.0, false)
	_detail_box = _pane(panes, "Upgrade", 1.1, false)
	# The item creation and breakdown tabs: the party's pieces over a list and the chosen entry.
	_craft_box = VBoxContainer.new()
	_craft_box.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_craft_box.visible = false
	UI.gap(_craft_box, 0.4)
	made["body"].add_child(_craft_box)
	_craft_head = UI.text("", "name", UI.GOLD)
	_craft_box.add_child(_craft_head)
	var craft_panes := HBoxContainer.new()
	craft_panes.size_flags_vertical = Control.SIZE_EXPAND_FILL
	UI.gap(craft_panes, 1.0)
	_craft_box.add_child(craft_panes)
	_list_box = _pane(craft_panes, "Create", 1.0, true)
	_craft_detail = _pane(craft_panes, "Item", 1.0, false)


# One pane: a heading over a scrolling well. Returns the box its content goes in.
func _pane(panes: Control, heading: String, ratio: float, well: bool) -> VBoxContainer:
	var pane := VBoxContainer.new()
	pane.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	pane.size_flags_stretch_ratio = ratio
	UI.gap(pane, 0.25)
	var head := UI.section(heading)
	pane.add_child(head)
	var holder: Control = PanelContainer.new()
	if well:
		UI.frame(holder, UI.DEEP, UI.LINE, 1.0, 0.5, 0.3)
	else:
		UI.frame(holder, UI.PANEL, UI.LINE, 1.0, 0.9, 1.0)
	holder.size_flags_vertical = Control.SIZE_EXPAND_FILL
	var scroll := ScrollContainer.new()
	scroll.follow_focus = true
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	var content := VBoxContainer.new()
	content.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.gap(content, 0.4 if not well else 0.2)
	scroll.add_child(content)
	holder.add_child(scroll)
	content.set_meta("heading", head)
	pane.add_child(holder)
	panes.add_child(pane)
	return content


func panel_visible() -> bool:
	return _root != null and _root.visible


# The item the middle shows (-1: none).
func selected_host() -> int:
	return _selected


# Sends CloseUpgradeScreen; the core closes the screen and the panel goes with it.
func close_screen() -> int:
	return world.close_upgrade_screen()


# A short name for an item row: the core's name, else its tag, else its base item row.
func _item_name(item: Dictionary) -> String:
	var label := LOGIC.item_name(item)
	if item.get("stack", 1) > 1:
		label += " x%d" % item["stack"]
	return label


# The item's icon from the adapter (`item_icon`: the path of a cached PNG, "" for none), or null.
func _icon_of(item: Dictionary) -> Texture2D:
	if item.has("icon"):
		return UI.picture(str(item["icon"]), _icons)
	return UI.item_icon(world, item, _icons)


# Where a host is: the wearer by the name the core gives (the player's own name, a companion's first
# and last name), else their tag; a benched companion's gear is marked as such.
func _where(wearer: int, wearer_tag: String, benched_name := "", wearer_name := "") -> String:
	# (ADR-0030 amendment 16) A companion who is not in the party now: their worn gear is here too.
	if benched_name != "":
		return "Worn by %s (not in the party)" % benched_name
	if wearer < 0:
		return "In the pack"
	var who := wearer_name if wearer_name != "" else wearer_tag
	return "Worn by %s" % (who if who != "" else "a party member")


func _process(_delta: float) -> void:
	if world == null or not world.has_module():
		return
	var wanted: bool = world.upgrade_screen_open() and not world.dialogue_active()
	_root.visible = wanted
	PAD_HUB.hold(self, wanted)
	if not wanted:
		_seen = ""
		_opening_serial = -1
		_was_shown = false
		return
	# Rebuild only when the core's numbers moved or the selection did.
	if _signature() == _seen:
		return
	_fill()
	if not _was_shown:
		_was_shown = true
		_refocus.bind(_row_for(_first_key())).call_deferred()


func _signature() -> String:
	return "%d/%d/%d/%d/%d/%s/%d/%d/%d/%d/%s" % [world.upgrade_screen_serial(), world.upgrade_change_serial(), _selected, _slot, _fit, _tab, _recipe, _break_item, _confirm, _confirm_recipe, str(_unequip_ask)]


func _fill() -> void:
	var focused := get_viewport().gui_get_focus_owner()
	var refocus := ""
	if focused != null and focused.has_meta("key"):
		refocus = str(focused.get_meta("key"))
	var view: Dictionary = world.upgrade_screen_view()
	var hosts: Array = view.get("hosts", [])
	_station = str(view.get("station", "workbench"))
	_upgrade_off = bool(view.get("upgrade_disabled", false))
	_creation_off = bool(view.get("creation_disabled", false))
	_craft = world.craft_screen_view() if world.has_method("craft_screen_view") else {}
	# A new opening starts from the item the call named, else the first host; the tab the core's
	# flags choose (Create when upgrading is off).
	var serial: int = world.upgrade_screen_serial()
	if serial != _opening_serial:
		_opening_serial = serial
		_selected = view.get("selected", -1)
		_slot = -1
		_fit = -1
		_tab = str(start_state.get("tab", ""))
		_recipe = int(start_state.get("recipe", -1))
		_break_item = int(start_state.get("break", -1))
		_confirm = int(start_state.get("confirm", -1))
		_confirm_recipe = int(start_state.get("confirm_recipe", -1))
	var tabs := available_tabs()
	if not _tab in tabs:
		_tab = tabs[0]
	_fill_tabs(tabs)
	_title.text = "Lab station" if _station == "lab" else ("Workbench" if not _craft.is_empty() else "Upgrade items")
	_upgrade_panes.visible = _tab == "upgrade"
	_craft_box.visible = _tab != "upgrade"
	var known := false
	for h in hosts:
		if h["item"] == _selected:
			known = true
	if not known:
		_selected = hosts[0]["item"] if not hosts.is_empty() else -1
		_slot = -1
		_fit = -1
	_unequip_ask = "would_unequip" in world.upgrade_message() and not _last_install.is_empty()
	_message.text = _player_message(world.upgrade_message())
	_message.add_theme_color_override("font_color", UI.OK if _is_done(world.upgrade_message()) else UI.ERROR)
	if _tab == "upgrade":
		_fill_hosts(hosts)
		_fill_detail()
	else:
		_fill_craft()
	_seen = _signature()
	if refocus != "":
		_refocus.bind(_row_for(refocus)).call_deferred()


# The tabs the core's flags leave: Upgrade unless upgrading is off (always at the lab station),
# Create and Break down unless item creation is off or the game has no crafting (KotOR I).
func available_tabs() -> Array:
	var tabs := []
	var crafts := not _craft.is_empty() and not _creation_off
	if not _upgrade_off or not crafts:
		tabs.append("upgrade")
	if crafts:
		tabs.append("create")
		tabs.append("break")
	return tabs


func current_tab() -> String:
	return _tab


## Shows tab `tab` ("upgrade", "create" or "break") when the core's flags leave it.
func select_tab(tab: String) -> void:
	if tab == _tab or not tab in available_tabs():
		return
	_tab = tab
	_confirm = -1
	_confirm_recipe = -1


func _fill_tabs(tabs: Array) -> void:
	UI.clear(_tabs_box)
	_tabs_box.visible = tabs.size() > 1
	var labels := {"upgrade": "Upgrade", "create": "Create", "break": "Break down"}
	for t in tabs:
		var b := UI.tab(labels[t], select_tab.bind(t), t == _tab)
		b.name = "Tab_%s" % t
		b.set_meta("key", "tab/%s" % t)
		_tabs_box.add_child(b)


# The key of the row the focus starts on.
func _first_key() -> String:
	match _tab:
		"create":
			return "recipe/%d" % _recipe
		"break":
			return "break/%d" % _break_item
	return "host/%d" % _selected


# The first list row of the tab shown, else Close.
func _first_row() -> Control:
	var box: Control = _list_box if _tab != "upgrade" else _hosts_box
	for c in box.find_children("*", "Button", true, false):
		if c.has_meta("key"):
			return c
	return _close_button


# The footer in player words: nothing for a done install or removal (the slots show it), a short
# line when the core refused one. The core's own message ("install refused: cannot_upgrade:...")
# is a developer's line and stays out of the game. A made item or a broken-down one is said.
func _player_message(core: String) -> String:
	if core.begins_with("crafted recipe "):
		var made := _recipe_by_row(int(core.get_slice(" ", 2)))
		return "Made %s." % (_recipe_name(made) if not made.is_empty() else "the item")
	if core.begins_with("broke down item "):
		return "Broken down into %d %s." % [int(core.get_slice(" ", 5)), _pieces_word()]
	if not "refused" in core:
		return ""
	if core.begins_with("install"):
		if "level_too_high" in core:
			return "That upgrade is too advanced for this item."
		if "would_unequip" in core:
			return "Installing it would take the item off."
		return "That upgrade could not be installed."
	if core.begins_with("remove"):
		return "That upgrade could not be removed."
	if core.begins_with("craft") or core.begins_with("break down"):
		return _craft_refusal(core.get_slice(":", core.get_slice_count(":") - 1).strip_edges())
	return ""


func _is_done(core: String) -> bool:
	return core.begins_with("crafted recipe ") or core.begins_with("broke down item ")


# One line for a craft or breakdown the core refused (the reason is the last word of its message).
func _craft_refusal(reason: String) -> String:
	match reason:
		"skill_too_low":
			return "Your skill is too low to make that."
		"not_enough_pieces":
			return "There are not enough %s." % _pieces_word()
		"creation_disabled":
			return "Nothing can be made or broken down here."
		"no_crafting":
			return "Nothing can be made here."
		"wrong_station":
			return "That cannot be made here."
		"template_unavailable", "no_such_recipe":
			return "That cannot be made."
		"no_such_item", "not_possessed":
			return "That item is not in the packs."
		"wrong_item_station":
			return "That is broken down at the other station."
		"plot_item":
			return "That item cannot be broken down."
		"is_piece":
			return "These are the parts themselves."
		"has_upgrades":
			return "Take its upgrades out first."
		"nothing_to_gain":
			return "That would give nothing."
	return "That could not be done."


# "components" or "chemicals": what the station spends, in lower case.
func _pieces_word() -> String:
	return str(_craft.get("piece", "components"))


func _row_for(key: String) -> Control:
	for box in [_hosts_box, _slots_box, _detail_box, _list_box, _craft_detail, _tabs_box]:
		for c in (box as Node).find_children("*", "Button", true, false):
			if c.has_meta("key") and str(c.get_meta("key")) == key:
				return c
	return _first_row()


# The icon of the item a recipe makes, or null.
func _recipe_icon(recipe: Dictionary) -> Texture2D:
	if not world.has_method("template_icon"):
		return null
	var found = world.template_icon(str(recipe.get("template", "")))
	return found if found is Texture2D else UI.picture(str(found), _icons)


# A list row: icon, name, right-aligned figure. `key` identifies it across rebuilds.
func _row(key: String, label: String, sub: String, icon: Texture2D, on: bool, action: Callable) -> Button:
	var b = TILE.new("row")
	b.text = label
	b.sub = sub
	b.initial = label.substr(0, 1)
	b.icon_tex = icon
	b.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.min_size(b, 0.0, 2.6)
	b.set_pressed_no_signal(on)
	b.set_meta("key", key)
	b.pressed.connect(action)
	b.focus_entered.connect(_on_row_focus.bind(action), CONNECT_DEFERRED)
	return b


# The head of a card: the item's large icon (when the data has one) beside its name.
func _head(title: String, icon: Texture2D) -> Control:
	var head := HBoxContainer.new()
	UI.gap(head, 0.8)
	if icon != null:
		var rect := TextureRect.new()
		rect.texture = icon
		rect.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		rect.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
		rect.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		UI.min_size(rect, 4.5, 4.5)
		head.add_child(rect)
	var label := UI.text(title, "name", UI.GOLD, true)
	label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	label.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	head.add_child(label)
	return head


# Focus moving onto a row chooses it, unless the panel itself put the focus back after a rebuild.
func _on_row_focus(action: Callable) -> void:
	if Engine.get_process_frames() > _quiet_until:
		action.call()


# Puts the focus back on a rebuilt row without that choosing anything.
func _refocus(control: Control) -> void:
	_quiet_until = Engine.get_process_frames() + 3
	UI.focus(control)


func _fill_hosts(hosts: Array) -> void:
	UI.clear(_hosts_box)
	if hosts.is_empty():
		_hosts_box.add_child(UI.empty("Nothing can be upgraded"))
		return
	var last := ""
	for h in hosts:
		var where := _where(h["equipped_by"], h.get("equipped_tag", ""), h.get("benched_name", ""), h.get("equipped_name", ""))
		if where != last:
			last = where
			_hosts_box.add_child(UI.section(where))
		var b := _row("host/%d" % h["item"], _item_name(h), "%d / %d" % [h["filled"], h["slot_count"]], _icon_of(h),
				h["item"] == _selected, select_host.bind(h["item"]))
		b.set_meta("sub", "%d/%d" % [h["filled"], h["slot_count"]])
		b.set_meta("where", where)
		var desc: String = h.get("description", "")
		if desc != "":
			b.tooltip_text = desc
		_hosts_box.add_child(b)


## Shows the slots of the host item `item` (a click on the list).
func select_host(item: int) -> void:
	if item == _selected:
		return
	_selected = item
	_slot = -1
	_fit = -1


## Shows slot `slot` of the chosen item on the right.
func select_slot(slot: int) -> void:
	if slot == _slot:
		return
	_slot = slot
	_fit = -1


## Chooses the pack item `item` to install into the chosen slot.
func select_fit(item: int) -> void:
	_fit = item


func _fill_detail() -> void:
	UI.clear(_slots_box)
	UI.clear(_detail_box)
	if _selected < 0:
		_slots_box.add_child(UI.empty("Nothing can be upgraded"))
		return
	var view: Dictionary = world.upgrade_item_view(_selected)
	if view.is_empty():
		_slots_box.add_child(UI.empty("That item is gone"))
		return
	var item: Dictionary = view["item"]
	_slots_box.add_child(_head(_item_name(item), _icon_of(item)))
	_slots_box.add_child(UI.text("%s  /  %s" % [LOGIC.type_line(item), _where(view["equipped_by"], view.get("equipped_tag", ""), view.get("benched_name", ""), view.get("equipped_name", ""))], "small", UI.DIM, true))
	var desc: String = item.get("description", "")
	if desc != "":
		_slots_box.add_child(UI.text(desc, "small", UI.TEXT, true))
	var now := _stats_now(_selected)
	if bool(now.get("ok", false)):
		_slots_box.add_child(_figures(now, {}))
	_slots_box.add_child(UI.rule())
	var slots: Array = view["slots"]
	# Keep the chosen slot while it is there; else the first empty one, else the first.
	var found := false
	for s in slots:
		if s["slot"] == _slot:
			found = true
	if not found:
		_slot = -1
		for s in slots:
			if _slot < 0 and (s["installed"] as Dictionary).is_empty():
				_slot = s["slot"]
		if _slot < 0 and not slots.is_empty():
			_slot = slots[0]["slot"]
		_fit = -1
	for s in slots:
		_slots_box.add_child(_slot_row(s))
	var chosen := {}
	for s in slots:
		if s["slot"] == _slot:
			chosen = s
	_fill_slot_detail(view, chosen)


func _slot_row(slot: Dictionary) -> Button:
	var installed: Dictionary = slot["installed"]
	var label := "Empty"
	if not installed.is_empty():
		label = _installed_name(installed)
	var sub := "Colour" if slot.get("colour", false) else "Slot %d" % (int(slot["slot"]) + 1)
	var b := _row("slot/%d" % slot["slot"], label, sub, _icon_of(installed), slot["slot"] == _slot, select_slot.bind(slot["slot"]))
	b.set_meta("slot_label", label)
	# The core's upgrade type for the slot: a tooltip for the curious, not text to read.
	b.tooltip_text = "Lightsaber colour crystal" if slot.get("colour", false) else "Upgrade type %d" % slot["upgrade_type"]
	if installed.is_empty() and not slot.get("colour", false):
		b.initial = "+"
	return b


static func _installed_name(installed: Dictionary) -> String:
	var iname: String = installed.get("name", "")
	if iname == "":
		iname = installed["tag"] if installed.get("tag", "") != "" else "upgrade row %d" % installed["row"]
	return iname


# (ADR-0030 amendment 16) The chosen item's figures now (the core's `item_stats`; {} when the world
# has no such call, as a smoke's stand-in may not).
func _stats_now(item: int) -> Dictionary:
	if world == null or not world.has_method("item_stats"):
		return {}
	return world.item_stats(item)


# `before` {}: the figure rows of `stats` and its property lines. Else only what changes from
# `before` (green better, red worse; LOGIC.changes_bbcode), or a dim line when nothing does.
func _figures(stats: Dictionary, before: Dictionary) -> Control:
	var label := RichTextLabel.new()
	label.bbcode_enabled = true
	label.fit_content = true
	label.scroll_active = false
	label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	if before.is_empty():
		label.text = LOGIC.stats_bbcode(LOGIC.stat_rows(stats, {"ok": false}), stats.get("properties", []), "")
	else:
		label.text = LOGIC.changes_bbcode(stats, before)
		if label.text == "":
			label.text = "[color=#809cb8]No change to its figures[/color]"
	return label


# Under an install or a removal: what the core says would change on the host, so the effect is seen
# before the button is pressed (only the figures and properties that change). Nothing when the core
# gives no preview (a colour slot, an upgrade the bench would refuse).
func _add_preview(box: Control, title: String, host: int, slot: int, upgrade: int) -> void:
	if world == null or not world.has_method("upgrade_preview_stats"):
		return
	var after: Dictionary = world.upgrade_preview_stats(host, slot, upgrade)
	var now := _stats_now(host)
	if not bool(after.get("ok", false)) or not bool(now.get("ok", false)):
		return
	box.add_child(UI.section(title))
	var figures := _figures(after, now)
	figures.name = "Preview"
	box.add_child(figures)


# The right pane for the chosen slot: the candidates and Install, or what is installed and Remove.
func _fill_slot_detail(view: Dictionary, slot: Dictionary) -> void:
	if slot.is_empty():
		_detail_box.add_child(UI.empty("This item has no slots"))
		return
	var host: int = view["item"]["item"]
	var installed: Dictionary = slot["installed"]
	if slot.get("colour", false):
		_fill_colour_detail(view, slot)
		return
	if installed.is_empty():
		_detail_box.add_child(UI.section("Fits slot %d" % (int(slot["slot"]) + 1)))
		var fits: Array = slot["fits"]
		if fits.is_empty():
			_detail_box.add_child(UI.empty("Nothing in the packs fits"))
			return
		var known := false
		for c in fits:
			if c["item"] == _fit:
				known = true
		if not known:
			_fit = fits[0]["item"]
		var chosen := {}
		for c in fits:
			var b := _row("fit/%d" % c["item"], LOGIC.item_name(c), "", _icon_of(c), c["item"] == _fit, select_fit.bind(c["item"]))
			_detail_box.add_child(b)
			if c["item"] == _fit:
				chosen = c
		_detail_box.add_child(_candidate_card(view, slot, chosen))
	else:
		_detail_box.add_child(UI.section("Installed in slot %d" % (int(slot["slot"]) + 1)))
		var card: Array = UI.card()
		card[1].add_child(_head(_installed_name(installed), _icon_of(installed)))
		var desc: String = installed.get("description", "")
		if desc != "":
			card[1].add_child(UI.text(desc, "body", UI.TEXT, true))
		_add_preview(card[1], "Without it", host, int(slot["slot"]), -1)
		var remove := UI.button("Remove", remove_from.bind(host, slot["slot"]))
		remove.alignment = HORIZONTAL_ALIGNMENT_CENTER
		UI.min_size(remove, 8.0, 2.4)
		remove.size_flags_horizontal = Control.SIZE_SHRINK_BEGIN
		card[1].add_child(remove)
		_detail_box.add_child(card[0])


# A lightsaber's colour slot: the crystal that sets the blade now, which can be
# swapped for another colour from the packs but never removed; the core refuses an emptying and says
# so. The swap keeps the saber's installed upgrades.
func _fill_colour_detail(view: Dictionary, slot: Dictionary) -> void:
	var host: int = view["item"]["item"]
	var installed: Dictionary = slot["installed"]
	_detail_box.add_child(UI.section("Colour crystal"))
	if not installed.is_empty():
		var card: Array = UI.card()
		card[1].add_child(_head(_installed_name(installed), _icon_of(installed)))
		var desc: String = installed.get("description", "")
		if desc != "":
			card[1].add_child(UI.text(desc, "body", UI.TEXT, true))
		_detail_box.add_child(card[0])
	var fits: Array = slot["fits"]
	if fits.is_empty():
		_detail_box.add_child(UI.empty("No other colour crystal in the packs"))
		return
	_detail_box.add_child(UI.section("Swap for"))
	var known := false
	for c in fits:
		if c["item"] == _fit:
			known = true
	if not known:
		_fit = fits[0]["item"]
	var chosen := {}
	for c in fits:
		var b := _row("fit/%d" % c["item"], LOGIC.item_name(c), "", _icon_of(c), c["item"] == _fit, select_fit.bind(c["item"]))
		_detail_box.add_child(b)
		if c["item"] == _fit:
			chosen = c
	var card2: Array = UI.card()
	card2[1].add_child(_head(LOGIC.item_name(chosen), _icon_of(chosen)))
	var cdesc: String = chosen.get("description", "")
	if cdesc != "":
		card2[1].add_child(UI.text(cdesc, "body", UI.TEXT, true))
	var swap := UI.primary("Swap", install_into.bind(host, slot["slot"], chosen["item"]))
	UI.min_size(swap, 8.0, 2.4)
	swap.size_flags_horizontal = Control.SIZE_SHRINK_BEGIN
	swap.name = "Install"
	card2[1].add_child(swap)
	_add_unequip_confirm(card2[1], host, int(slot["slot"]), int(chosen["item"]))
	_detail_box.add_child(card2[0])


# After the core refused an install on a worn item because it would come off: say so and
# offer the install that takes it off.
func _add_unequip_confirm(parent: Control, host: int, slot: int, upgrade: int) -> void:
	if not _unequip_ask or _last_install != [host, slot, upgrade]:
		return
	var warn := UI.text("This item needs something its wearer lacks, so it will be taken off. Install anyway?", "small", UI.WARN, true)
	warn.name = "Warning"
	parent.add_child(warn)
	var yes := UI.primary("Install and take off", install_into_unequipping.bind(host, slot, upgrade))
	yes.name = "ConfirmInstall"
	yes.set_meta("key", "confirm_install_button")
	UI.min_size(yes, 8.0, 2.4)
	yes.size_flags_horizontal = Control.SIZE_SHRINK_BEGIN
	parent.add_child(yes)


func _candidate_card(view: Dictionary, slot: Dictionary, c: Dictionary) -> Control:
	var host: int = view["item"]["item"]
	var card: Array = UI.card()
	card[1].add_child(_head(LOGIC.item_name(c), _icon_of(c)))
	var desc: String = c.get("description", "")
	if desc != "":
		card[1].add_child(UI.text(desc, "body", UI.TEXT, true))
	_add_preview(card[1], "With this upgrade", host, int(slot["slot"]), int(c["item"]))
	var install := UI.primary("Install", install_into.bind(host, slot["slot"], c["item"]))
	UI.min_size(install, 8.0, 2.4)
	install.size_flags_horizontal = Control.SIZE_SHRINK_BEGIN
	install.name = "Install"
	card[1].add_child(install)
	_add_unequip_confirm(card[1], host, int(slot["slot"]), int(c["item"]))
	return card[0]


# ------------------------------------------------------------------- item creation (ADR-0065) ----

func _recipe_by_row(row: int) -> Dictionary:
	for r in _craft.get("recipes", []):
		if int(r["recipe"]) == row:
			return r
	return {}


# A recipe's name: the core's text, else its template.
func _recipe_name(r: Dictionary) -> String:
	var n: String = r.get("name", "")
	return n if n != "" else str(r.get("template", "recipe %d" % int(r.get("recipe", -1))))


# The skill a recipe needs, "Name rank".
func _skill_line(r: Dictionary) -> String:
	var skill: String = r.get("skill_name", "")
	if skill == "":
		skill = "skill %d" % int(r.get("skill", 0))
	return "%s %d" % [skill, int(r.get("rank", 0))]


# The pieces the station spends, with a capital: "Components", "Chemicals".
func _pieces_title() -> String:
	return _pieces_word().capitalize()


# Why a recipe cannot be made yet: one line per unmet need, from the core's three flags. Empty when
# it can be made.
func _recipe_blockers(r: Dictionary) -> Array:
	var out := []
	if not bool(r.get("template_known", true)):
		out.append("This item is not available")
	if not bool(r.get("skill_met", true)):
		out.append("Needs %s" % _skill_line(r))
	if not bool(r.get("affordable", true)):
		out.append("Needs %d %s" % [int(r["cost"]), _pieces_word()])
	return out


## Shows recipe `recipe` on the right.
func select_recipe(recipe: int) -> void:
	if recipe != _recipe:
		_confirm_recipe = -1
	_recipe = recipe


## Shows the breakdown item `item` on the right; the confirm of another item is dropped.
func select_break(item: int) -> void:
	if item != _break_item:
		_confirm = -1
	_break_item = item


## Breaks `item` down: at once when the core says the yield is within its threshold, else asks first
## (more than min(250, HitDice * 50) pieces).
func ask_break(item: int) -> void:
	for it in _craft.get("breakdown", []):
		if int(it["item"]) == item and not bool(it.get("needs_confirm", false)):
			break_down(item)
			return
	_confirm = item


## Makes recipe `recipe`: at once when its cost is within the core's threshold (HitDice * 50), else asks first.
func ask_craft(recipe: int) -> void:
	for r in _craft.get("recipes", []):
		if int(r["recipe"]) == recipe and not bool(r.get("needs_confirm", false)):
			craft_recipe(recipe)
			return
	_confirm_recipe = recipe


func cancel_craft() -> void:
	_confirm_recipe = -1


func cancel_break() -> void:
	_confirm = -1


# Create: the recipes by category then name (the content names no categories); Break down: the
# core's order of the pack items.
func _fill_craft() -> void:
	UI.clear(_list_box)
	UI.clear(_craft_detail)
	_craft_head.text = "%s  %d" % [_pieces_title(), int(_craft.get("pieces", 0))]
	_craft_head.tooltip_text = "Asks first above %d to make or %d to gain" % [int(_craft.get("confirm_cost_above", 0)), int(_craft.get("confirm_yield_above", 0))]
	(_list_box.get_meta("heading") as Label).text = "Items to create" if _tab == "create" else "Items to break down"
	(_craft_detail.get_meta("heading") as Label).text = "Recipe" if _tab == "create" else "Break down"
	if _tab == "create":
		_fill_recipes()
	else:
		_fill_breakdown()


func _sorted_recipes() -> Array:
	var list: Array = (_craft.get("recipes", []) as Array).duplicate()
	list.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
		if int(a["group"]) != int(b["group"]):
			return int(a["group"]) < int(b["group"])
		var na := _recipe_name(a).to_lower()
		var nb := _recipe_name(b).to_lower()
		if na != nb:
			return na < nb
		return int(a["recipe"]) < int(b["recipe"]))
	return list


func _fill_recipes() -> void:
	var list := _sorted_recipes()
	if list.is_empty():
		_list_box.add_child(UI.empty("Nothing can be made here"))
		return
	var known := false
	for r in list:
		if int(r["recipe"]) == _recipe:
			known = true
	if not known:
		_recipe = int(list[0]["recipe"])
	var chosen := {}
	for r in list:
		var sub := "%d  /  %s" % [int(r["cost"]), _skill_line(r)]
		var b := _row("recipe/%d" % int(r["recipe"]), _recipe_name(r), sub, _recipe_icon(r), int(r["recipe"]) == _recipe, select_recipe.bind(int(r["recipe"])))
		var why := _recipe_blockers(r)
		if not why.is_empty():
			# Greyed, with the reason for a tooltip and the detail.
			b.modulate = Color(1, 1, 1, 0.55)
			b.tooltip_text = "; ".join(why)
			b.set_meta("blocked", true)
		b.set_meta("sub", sub)
		_list_box.add_child(b)
		if int(r["recipe"]) == _recipe:
			chosen = r
	var card: Array = UI.card()
	card[1].add_child(_head(_recipe_name(chosen), _recipe_icon(chosen)))
	var desc: String = chosen.get("description", "")
	if desc != "":
		card[1].add_child(UI.text(desc, "body", UI.TEXT, true))
	var cost_line := UI.text("Cost: %d %s (you have %d)" % [int(chosen["cost"]), _pieces_word(), int(_craft.get("pieces", 0))], "body", UI.TEXT, true)
	cost_line.name = "Cost"
	card[1].add_child(cost_line)
	var need_line := UI.text("Skill: %s" % _skill_line(chosen), "body", UI.TEXT, true)
	need_line.name = "Skill"
	card[1].add_child(need_line)
	var why2 := _recipe_blockers(chosen)
	for w in why2:
		var reason := UI.text(w, "small", UI.WARN, true)
		reason.name = "Reason"
		card[1].add_child(reason)
	if _confirm_recipe == int(chosen["recipe"]) and why2.is_empty():
		var ask_text := UI.text("This costs %d %s. Make it?" % [int(chosen["cost"]), _pieces_word()], "small", UI.WARN, true)
		ask_text.name = "Warning"
		card[1].add_child(ask_text)
		var crow := HBoxContainer.new()
		UI.gap(crow, 0.5)
		var cyes := UI.primary("Create", craft_recipe.bind(int(chosen["recipe"])))
		cyes.name = "Confirm"
		cyes.set_meta("key", "confirm_button")
		UI.min_size(cyes, 8.0, 2.4)
		crow.add_child(cyes)
		var cno := UI.button("Cancel", cancel_craft)
		cno.name = "Cancel"
		cno.set_meta("key", "cancel_button")
		cno.alignment = HORIZONTAL_ALIGNMENT_CENTER
		UI.min_size(cno, 8.0, 2.4)
		crow.add_child(cno)
		card[1].add_child(crow)
	else:
		var create := UI.primary("Create", ask_craft.bind(int(chosen["recipe"])), not why2.is_empty())
		create.name = "Create"
		create.set_meta("key", "create_button")
		UI.min_size(create, 8.0, 2.4)
		create.size_flags_horizontal = Control.SIZE_SHRINK_BEGIN
		card[1].add_child(create)
	_craft_detail.add_child(card[0])


func _fill_breakdown() -> void:
	var list: Array = _craft.get("breakdown", [])
	if list.is_empty():
		_list_box.add_child(UI.empty("Nothing in the packs can be broken down"))
		return
	var known := false
	for it in list:
		if int(it["item"]) == _break_item:
			known = true
	if not known:
		_break_item = int(list[0]["item"])
		_confirm = -1
	var chosen := {}
	for it in list:
		var sub := "+%d" % int(it["gives"])
		var b := _row("break/%d" % int(it["item"]), _item_name(it), sub, _icon_of(it), int(it["item"]) == _break_item, select_break.bind(int(it["item"])))
		b.set_meta("sub", sub)
		_list_box.add_child(b)
		if int(it["item"]) == _break_item:
			chosen = it
	var card: Array = UI.card()
	card[1].add_child(_head(_item_name(chosen), _icon_of(chosen)))
	var desc: String = chosen.get("description", "")
	if desc != "":
		card[1].add_child(UI.text(desc, "body", UI.TEXT, true))
	var gives := UI.text("Gives %d %s" % [int(chosen["gives"]), _pieces_word()], "body", UI.TEXT, true)
	gives.name = "Gives"
	card[1].add_child(gives)
	if _confirm == int(chosen["item"]):
		var warn := UI.text("This destroys the item. Break it down?", "small", UI.WARN, true)
		warn.name = "Warning"
		card[1].add_child(warn)
		var row := HBoxContainer.new()
		UI.gap(row, 0.5)
		var yes := UI.primary("Break down", break_down.bind(int(chosen["item"])))
		yes.name = "Confirm"
		yes.set_meta("key", "confirm_button")
		UI.min_size(yes, 8.0, 2.4)
		row.add_child(yes)
		var no := UI.button("Cancel", cancel_break)
		no.name = "Cancel"
		no.set_meta("key", "cancel_button")
		no.alignment = HORIZONTAL_ALIGNMENT_CENTER
		UI.min_size(no, 8.0, 2.4)
		row.add_child(no)
		card[1].add_child(row)
	else:
		var ask := UI.primary("Break down", ask_break.bind(int(chosen["item"])))
		ask.name = "BreakDown"
		ask.set_meta("key", "break_button")
		UI.min_size(ask, 8.0, 2.4)
		ask.size_flags_horizontal = Control.SIZE_SHRINK_BEGIN
		card[1].add_child(ask)
	_craft_detail.add_child(card[0])


# Sends CraftItem / BreakDownItem (the buttons' targets; the smoke calls them too).
func craft_recipe(recipe: int) -> int:
	_confirm_recipe = -1
	return world.craft_item(recipe)


func break_down(item: int) -> int:
	_confirm = -1
	return world.break_down_item(item)


# Sends InstallUpgrade / RemoveUpgrade (the buttons' targets; the smoke calls them too).
func install_into(host: int, slot: int, upgrade: int) -> int:
	_last_install = [host, slot, upgrade]
	return world.install_upgrade(host, slot, upgrade)


## Sends the install that also takes the worn host off its wearer (the player confirmed).
func install_into_unequipping(host: int, slot: int, upgrade: int) -> int:
	_last_install = []
	return world.install_upgrade_unequipping(host, slot, upgrade)


func remove_from(host: int, slot: int) -> int:
	return world.remove_upgrade(host, slot)


# Esc closes the screen (the core keeps it open until CloseUpgradeScreen is accepted).
# Keys come through `_unhandled_key_input` (the key handler of old, which tests call), the pad through `_unhandled_input`.
func _unhandled_key_input(event: InputEvent) -> void:
	_handle_unhandled(event)


func _unhandled_input(event: InputEvent) -> void:
	if not (event is InputEventKey):
		_handle_unhandled(event)


func _handle_unhandled(event: InputEvent) -> void:
	if panel_visible() and (PAD_HUB.cancel(event) or (event is InputEventKey and event.pressed and not event.echo and KEYMAP.matches(event, KEYMAP.CLOSE_PANEL))):
		close_screen()
		get_viewport().set_input_as_handled()
