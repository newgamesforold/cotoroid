# SPDX-License-Identifier: GPL-3.0-or-later
#
# The store (protocol v19, ADR-0037, specs/stores.md). A workspace screen
# (specs/ui-design-language.md section 6): what the store sells on the left, the party's pack with
# what the store pays beside it, and the chosen item's card on the right, with the credits in gold
# at the top. Presentation only: the core owns the store, the prices and the credits. It is shown
# exactly while the core has a store open (a script's OpenStore reports StoreOpened) and not during
# a conversation. Each list row shows the core's resolved name (protocol v20), its icon where the
# data has one and the price of one unit; the card shows the name, the kind, the core's description,
# the price and the action. Buy, Sell and Sell all are commands (buy_item, sell_item); the core
# accepts or refuses them. A trade that goes through shows no message (the credits and the lists
# change); a refused one shows a plain sentence in the footer in the refusal colour (player_message:
# "buy refused: cannot_trade:not_enough_credits" reads "Not enough credits."). The panel never works out
# a price or a balance, and it does not grey a button because of the credits: a refusal is the
# core's to give. It greys Buy when the core says the store sells nothing, Sell when the store buys
# nothing, and a pack item the core's own offer refuses (plot items, for example), with the core's
# reason in the card.
#
# A row names an item by the core's name, else its script tag, else "base N" (the fallback when the
# core gives no text). Esc and Close send CloseStore. The windowed scene holds the core's clock
# while the store is shown (CotoroidWorld.set_hold_clock_for_screens; a headless run does not), as
# it does for the inventory.
extends CanvasLayer

const KEYMAP := preload("res://scripts/keymap.gd")
const PAD_HUB := preload("res://scripts/pad_hub.gd")
const UI := preload("res://scripts/ui_kit.gd")
const TILE := preload("res://scripts/item_tile.gd")
const TIP := preload("res://scripts/item_tooltip.gd")
const LOGIC := preload("res://scripts/inventory_logic.gd")

# A CotoroidWorld (untyped so that the gallery can pass a stand-in).
var world

var _root: Control
var _credits: BoxContainer
var _message: Label
var _close_button: Button
var _buy_rows: VBoxContainer
var _sell_rows: VBoxContainer
var _card_empty: Label
var _card_body: VBoxContainer
var _card_icon: TextureRect
var _card_name: Label
var _card_kind: Label
var _card_desc: Label
var _card_stats: RichTextLabel
var _price_stat: VBoxContainer
var _count_stat: VBoxContainer
var _card_note: Label
var _primary: Button
var _all: Button
# The chosen row: its side ("buy" or "sell", "" for none) and the item handle.
var _side := ""
var _chosen := -1
var _stock: Array = []
var _pack: Array = []
var _sells := true
var _buys := true
var _buttons := {}
var _icons := {}
var _seen := ""
var _was_shown := false


func setup(w) -> void:
	world = w
	name = "Store"
	# Above the HUD text and the item panels.
	layer = 8
	var made: Dictionary = UI.workspace("Store", close_store)
	_root = made["root"]
	_root.visible = false
	add_child(_root)
	_close_button = made["close_button"]
	_message = made["message"]
	PAD_HUB.hints(made["hints"], [[&"ui_updown", "Browse"], [&"ui_accept", "Select"], [KEYMAP.CLOSE_PANEL, "Close"]], [["X", "Other list"]])
	_credits = UI.stat_inline("0", "Credits", UI.GOLD)
	_credits.name = "Credits"
	made["top"].add_child(_credits)
	var panes := HBoxContainer.new()
	panes.size_flags_vertical = Control.SIZE_EXPAND_FILL
	UI.gap(panes, 1.0)
	made["body"].add_child(panes)
	_buy_rows = _list_pane(panes, "For sale", "Price of one unit")
	_sell_rows = _list_pane(panes, "Your pack", "What the store pays for one unit")
	_build_card(panes)


# One list pane: a heading, a caption and a scrolling well of rows. Returns the rows' box.
func _list_pane(panes: Control, heading: String, caption: String) -> VBoxContainer:
	var pane := VBoxContainer.new()
	pane.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	pane.size_flags_stretch_ratio = 0.9
	UI.gap(pane, 0.25)
	pane.add_child(UI.section(heading))
	pane.add_child(UI.text(caption, "small", Color(0, 0, 0, 0), true))
	var well := PanelContainer.new()
	UI.frame(well, UI.DEEP, UI.LINE, 1.0, 0.5, 0.3)
	well.size_flags_vertical = Control.SIZE_EXPAND_FILL
	var scroll := ScrollContainer.new()
	scroll.follow_focus = true
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	var rows := VBoxContainer.new()
	rows.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.gap(rows, 0.2)
	scroll.add_child(rows)
	well.add_child(scroll)
	pane.add_child(well)
	panes.add_child(pane)
	return rows


func _build_card(panes: Control) -> void:
	var card: Array = UI.card()
	var frame: Control = card[0]
	frame.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	frame.size_flags_stretch_ratio = 1.1
	panes.add_child(frame)
	var body: VBoxContainer = card[1]
	_card_empty = UI.empty("Select an item to see it here")
	body.add_child(_card_empty)
	_card_body = VBoxContainer.new()
	_card_body.size_flags_vertical = Control.SIZE_EXPAND_FILL
	UI.gap(_card_body, 0.8)
	body.add_child(_card_body)
	body.size_flags_vertical = Control.SIZE_EXPAND_FILL
	var head := HBoxContainer.new()
	UI.gap(head, 0.8)
	_card_icon = TextureRect.new()
	_card_icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	_card_icon.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	_card_icon.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	UI.min_size(_card_icon, 4.5, 4.5)
	head.add_child(_card_icon)
	_card_name = UI.text("", "name", UI.GOLD, true)
	_card_name.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_card_name.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	head.add_child(_card_name)
	_card_body.add_child(head)
	_card_kind = UI.section("")
	_card_body.add_child(_card_kind)
	var scroll := ScrollContainer.new()
	scroll.follow_focus = true
	scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	_card_desc = UI.text("", "body", UI.TEXT, true)
	_card_desc.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	var scroll_box := VBoxContainer.new()
	scroll_box.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.gap(scroll_box, 0.6)
	_card_stats = RichTextLabel.new()
	_card_stats.bbcode_enabled = true
	_card_stats.fit_content = true
	_card_stats.scroll_active = false
	_card_stats.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_card_stats.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_card_stats.visible = false
	scroll_box.add_child(_card_stats)
	scroll_box.add_child(_card_desc)
	scroll.add_child(scroll_box)
	_card_body.add_child(scroll)
	var stats := HBoxContainer.new()
	UI.gap(stats, 2.0)
	_price_stat = UI.stat("", "", UI.GOLD)
	_count_stat = UI.stat("", "")
	stats.add_child(_price_stat)
	stats.add_child(_count_stat)
	_card_body.add_child(stats)
	_card_note = UI.text("", "small", UI.WARN, true)
	_card_body.add_child(_card_note)
	var actions := HBoxContainer.new()
	UI.gap(actions, 0.5)
	_primary = UI.primary("Buy", _on_primary)
	_primary.name = "Primary"
	UI.min_size(_primary, 8.0, 2.4)
	_all = UI.button("Sell all", _on_all)
	_all.alignment = HORIZONTAL_ALIGNMENT_CENTER
	_all.name = "SellAll"
	UI.min_size(_all, 6.0, 2.4)
	actions.add_child(_primary)
	actions.add_child(_all)
	_card_body.add_child(actions)


func panel_visible() -> bool:
	return _root != null and _root.visible


# Sends CloseStore; the core closes the store and the panel goes with it.
func close_store() -> int:
	return world.close_store()


# The core's name for an item, else its tag, else its base item row; with its stack.
func _item_name(item: Dictionary) -> String:
	var label := LOGIC.item_name(item)
	if item["stack"] > 1:
		label += " x%d" % item["stack"]
	return label


# The item's icon from the adapter (`item_icon`: the path of a cached PNG, "" for none), or null.
func _icon_of(item: Dictionary) -> Texture2D:
	return UI.item_icon(world, item, _icons)


func _process(_delta: float) -> void:
	if world == null or not world.has_module():
		return
	var wanted: bool = world.store_open() and not world.dialogue_active()
	_root.visible = wanted
	PAD_HUB.hold(self, wanted)
	if not wanted:
		_seen = ""
		_was_shown = false
		return
	# Rebuild only when the core's numbers moved.
	var signature := "%d/%d/%d/%d" % [world.store_serial(), world.item_serial(), world.store_message_serial(), world.store_credits()]
	if signature == _seen:
		return
	_seen = signature
	_fill()
	if not _was_shown:
		_was_shown = true
		Callable(UI, "focus").bind(_first_focus()).call_deferred()


func _first_focus() -> Control:
	if _buttons.has(_key(_side, _chosen)):
		return _buttons[_key(_side, _chosen)]
	return _close_button


static func _key(side: String, item: int) -> String:
	return "%s/%d" % [side, item]


func _fill() -> void:
	var focused := get_viewport().gui_get_focus_owner()
	var refocus := ""
	for key in _buttons:
		if _buttons[key] == focused:
			refocus = key
	UI.clear(_buy_rows)
	UI.clear(_sell_rows)
	_buttons.clear()
	(_credits.get_node("Value") as Label).text = _group(world.store_credits())
	_message.text = player_message(world.store_message())
	_message.add_theme_color_override("font_color", UI.ERROR)
	_sells = world.store_sells()
	_buys = world.store_buys()
	_stock = world.store_stock()
	_pack = world.store_pack()
	if _stock.is_empty():
		_buy_rows.add_child(UI.empty("Nothing for sale"))
	elif not _sells:
		_buy_rows.add_child(UI.empty("This store sells nothing"))
	for entry in _stock:
		_add_row(_buy_rows, "buy", entry)
	if _pack.is_empty():
		_sell_rows.add_child(UI.empty("Your pack is empty"))
	elif not _buys:
		_sell_rows.add_child(UI.empty("This store buys nothing"))
	for entry in _pack:
		_add_row(_sell_rows, "sell", entry)
	_keep_choice()
	_mark()
	_show_card()
	if refocus != "" and _buttons.has(refocus):
		Callable(UI, "focus").bind(_buttons[refocus]).call_deferred()


static func _group(n: int) -> String:
	var digits := str(absi(n))
	var out := ""
	while digits.length() > 3:
		out = "," + digits.substr(digits.length() - 3) + out
		digits = digits.substr(0, digits.length() - 3)
	return ("-" if n < 0 else "") + digits + out


func _add_row(rows: VBoxContainer, side: String, entry: Dictionary) -> void:
	var b = TILE.new("row")
	b.text = _item_name(entry)
	b.sub = "%d cr" % entry["price"]
	b.initial = LOGIC.type_line(entry).substr(0, 1)
	b.icon_tex = _icon_of(entry)
	b.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.min_size(b, 0.0, 2.6)
	var item := int(entry["item"])
	b.set_tip(_item_tip.bind(entry), "%s
%d cr" % [LOGIC.row_text(entry), int(entry["price"])])
	b.pressed.connect(select.bind(side, item))
	b.focus_entered.connect(select.bind(side, item))
	if side == "sell" and entry["refusal"] != "":
		b.modulate.a = 0.55
	rows.add_child(b)
	_buttons[_key(side, item)] = b


# The chosen row stays chosen while it is still listed; otherwise the first of its side, else the
# first of the other side, else nothing.
func _keep_choice() -> void:
	if _entry_of(_side, _chosen).is_empty():
		var order := ["buy", "sell"] if _side != "sell" else ["sell", "buy"]
		_side = ""
		_chosen = -1
		for side in order:
			var list := _stock if side == "buy" else _pack
			if not list.is_empty():
				_side = side
				_chosen = int(list[0]["item"])
				break


func _entry_of(side: String, item: int) -> Dictionary:
	if side == "":
		return {}
	for entry in (_stock if side == "buy" else _pack):
		if int(entry["item"]) == item:
			return entry
	return {}


## Shows the item `item` of `side` ("buy": the store's stock, "sell": the leader's pack) in the card.
func select(side: String, item: int) -> void:
	if side == _side and item == _chosen:
		return
	_side = side
	_chosen = item
	_mark()
	_show_card()


func _mark() -> void:
	for key in _buttons:
		(_buttons[key] as Button).set_pressed_no_signal(key == _key(_side, _chosen))
		(_buttons[key] as Button).queue_redraw()


func _show_card() -> void:
	var entry := _entry_of(_side, _chosen)
	_card_empty.visible = entry.is_empty()
	_card_body.visible = not entry.is_empty()
	if entry.is_empty():
		return
	var selling := _side == "sell"
	_card_name.text = LOGIC.item_name(entry)
	_card_icon.texture = _icon_of(entry)
	_card_icon.visible = _card_icon.texture != null
	_card_kind.text = LOGIC.type_line(entry).to_upper()
	var desc: String = entry.get("description", "")
	_card_desc.text = desc if desc != "" else "No description."
	var g: Dictionary = _gather(entry)
	_card_stats.text = TIP.card_bbcode(g["stats"], g["other"], g["other_name"], g["effects"])
	_card_stats.visible = _card_stats.text != ""
	(_price_stat.get_node("Value") as Label).text = "%s cr" % _group(int(entry["price"]))
	_set_caption(_price_stat, "Store pays" if selling else "Price")
	var count := _count_stat
	count.visible = bool(entry.get("infinite", false)) or int(entry["stack"]) > 1
	if bool(entry.get("infinite", false)):
		(count.get_node("Value") as Label).text = "Unlimited"
		_set_caption(count, "In stock")
	else:
		(count.get_node("Value") as Label).text = "x%d" % int(entry["stack"])
		_set_caption(count, "In your pack" if selling else "In stock")
	var refusal: String = entry.get("refusal", "") if selling else ""
	var note := ""
	var can := false
	if selling:
		can = _buys and refusal == ""
		if not _buys:
			note = "This store buys nothing."
		elif refusal != "":
			note = "The store will not buy this: %s." % refusal.replace("_", " ").replace(":", ", ")
	else:
		can = _sells
		if not _sells:
			note = "This store sells nothing."
	_card_note.text = note
	_card_note.visible = note != ""
	_primary.text = "Sell" if selling else "Buy"
	_primary.disabled = not can
	_all.visible = selling and int(entry["stack"]) > 1
	_all.disabled = not can


# The row the leader wears in the slot the item would go to (the comparison); {} for none. The core
# answers `item_options` and `item_stats` for any item handle, the store's stock included.
func _worn_for(entry: Dictionary) -> Dictionary:
	if world == null or int(entry.get("equip_slots", 0)) == 0 or not world.has_method("item_options"):
		return {}
	var leader := _leader()
	if leader < 0:
		return {}
	return LOGIC.compare_target(world.item_options(leader, int(entry["item"])), world.member_equipment(leader), -1)


func _leader() -> int:
	if world == null or not world.has_method("party_members"):
		return -1
	for m in world.party_members():
		if bool(m["leader"]):
			return int(m["actor"])
	return -1


func _gather(entry: Dictionary) -> Dictionary:
	return TIP.gather(world, entry, _worn_for(entry), _leader())


func _item_tip(entry: Dictionary) -> String:
	var g: Dictionary = _gather(entry)
	return TIP.tooltip_bbcode(entry, g["stats"], g["other"], g["other_name"], g["effects"])


# The caption under a stat's number (its second label).
func _set_caption(stat: VBoxContainer, content: String) -> void:
	(stat.get_child(1) as Label).text = content.to_upper()


func _on_primary() -> void:
	if _side == "buy":
		_on_buy(_chosen, 1)
	elif _side == "sell":
		_on_sell(_chosen, 1)


func _on_all() -> void:
	var entry := _entry_of(_side, _chosen)
	if _side == "sell" and not entry.is_empty():
		_on_sell(_chosen, int(entry["stack"]))


func _on_buy(item: int, count: int) -> void:
	world.buy_item(item, count)


func _on_sell(item: int, count: int) -> void:
	world.sell_item(item, count)


# Esc closes the store (the core keeps it open until CloseStore is accepted).
# Keys come through `_unhandled_key_input` (the key handler of old, which tests call), the pad through `_unhandled_input`.
func _unhandled_key_input(event: InputEvent) -> void:
	_handle_unhandled(event)


func _unhandled_input(event: InputEvent) -> void:
	if not (event is InputEventKey):
		_handle_unhandled(event)


func _handle_unhandled(event: InputEvent) -> void:
	if not panel_visible():
		return
	if PAD_HUB.cancel(event) or (event is InputEventKey and event.pressed and not event.echo and KEYMAP.matches(event, KEYMAP.CLOSE_PANEL)):
		close_store()
		get_viewport().set_input_as_handled()
	elif event is InputEventJoypadButton and event.pressed and event.button_index == JOY_BUTTON_X:
		swap_list()
		get_viewport().set_input_as_handled()


# X: the focus moves to the other list (what you buy, what you sell).
func swap_list() -> void:
	var focused := get_viewport().gui_get_focus_owner()
	var here := ""
	for key in _buttons:
		if _buttons[key] == focused:
			here = String(key).get_slice("/", 0)
	var want := "sell" if here != "sell" else "buy"
	for key in _buttons:
		if String(key).begins_with(want + "/"):
			UI.focus(_buttons[key])
			return


# The footer's words for the core's store message: nothing for a trade that went through (the core
# words those as "bought ..." / "sold ...", which are for logs and smoke tests), a sentence for a
# refusal ("buy refused: cannot_trade:not_enough_credits" -> "Not enough credits.").
static func player_message(message: String) -> String:
	var at := message.find("refused: ")
	if at < 0:
		return ""
	var reason := message.substr(at + "refused: ".length()).trim_prefix("cannot_trade:")
	match reason:
		"not_enough_credits":
			return "Not enough credits."
		"not_enough_stock":
			return "The store has no more of that."
		"store_does_not_sell":
			return "This store sells nothing."
		"store_does_not_buy":
			return "This store buys nothing."
		"plot_item":
			return "The store will not buy that."
		"not_possessed", "not_in_pack", "no_such_item":
			return "That item is no longer in the pack."
	return "The store refused (%s)." % reason.replace("_", " ").replace(":", ", ")
