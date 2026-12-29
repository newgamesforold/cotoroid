# SPDX-License-Identifier: GPL-3.0-or-later
#
# The container panel and the Modern inventory screen (protocol v9, ADR-0025 amendment 1).
# Presentation only: the core owns the items.
#
# The container panel shows what the core reported when an Interact opened a container
# (ContainerOpened) and sends take (a click on an item) / take all. Putting is rare, so it is
# one toggle ("Put in...") that swaps the list for the party pack's items that are not plot
# items (PutItem, v33, ADR-0045: a click puts one in); the container's own script reacts. The
# title is the container's own name (the core's), never its tag.
#
# The inventory screen (key I) is a type A workspace of the design language (the kit's scaffold:
# title, party and credits in the top bar, key hints and the last message in the footer) with
# two pages. The EQUIPMENT page: the
# selected member's model in the middle (own viewport, drag to turn), the weapons and the
# stats on the left, the gear tiles grouped by body area on the right, the PACK button
# bottom left and the quick-access tiles (usable stacks) bottom right. The PACK page: the
# party's shared pack as a list with tabs, search and sort, the model beside it, and a card
# for the selected item (over the list at 1280x720 and below). A slot tile opens the pack
# page filtered to that slot (slot first). Every action is an existing command (`equip_for`,
# `unequip_for`, `use_item`); the core accepts or refuses it (the HUD shows the last result)
# and the screen only re-reads the queries when `item_serial` changes. The card shows the
# core's figures for the item (`item_stats`: damage dice, defence, attack, properties) and,
# for a pack item, the difference to what is worn in the slot it would go to (green better,
# red worse; the subtraction is presentation, the numbers are the core's). A click on a
# quick-access tile uses the item at once.
#
# Selection is persistent: a click or keyboard / controller focus selects a row, hover never
# does, and the selection survives member, tab, sort and search changes while the item is
# still listed. The pure logic (tabs, sort, search, destination, displaced items) is in
# `inventory_logic.gd`, checked headlessly by `smoke/inventory_smoke.gd`. The look is in
# `ui_kit.gd`, `ui_box.gd`, `ui_tile.gd` and `inv_model_view.gd`.
extends CanvasLayer

const KEYMAP := preload("res://scripts/keymap.gd")
const PAD_HUB := preload("res://scripts/pad_hub.gd")
const LOGIC := preload("res://scripts/inventory_logic.gd")
const UI := preload("res://scripts/ui_kit.gd")
const TILE := preload("res://scripts/item_tile.gd")
const TIP := preload("res://scripts/item_tooltip.gd")
const MODEL_VIEW := preload("res://scripts/inv_model_view.gd")

# The player pressed Use on a pack item (protocol v11, ADR-0030): the actions
# panel sends the command, asking for a target when the power needs one.
signal use_item(item: int)

# Sizes are multiples of the kit's unit `UI.u` (see specs/ui-design-language.md), text is in roles.
const ROW_HEIGHT_COMFORTABLE := 2.9
const ROW_HEIGHT_COMPACT := 2.0
const TILE_UNITS := 4.4
const TOAST_SECONDS := 4.0
const QUICK_SLOTS := 6
const PUT_TEXT := "Put in..."
const PUT_BACK_TEXT := "Back to contents"
const GEAR_GROUPS := [
	["Head", [LOGIC.HEAD, LOGIC.IMPLANT]],
	["Body", [LOGIC.BODY]],
	["Hands & arms", [LOGIC.HANDS, LOGIC.LEFT_ARM, LOGIC.RIGHT_ARM]],
	["Belt", [LOGIC.BELT]],
]
const STATS := [["defence", "Defence"], ["level", "Level"], ["melee", "Melee attack"],
		["ranged", "Ranged attack"], ["vitality", "Vitality"], ["force", "Force"]]

var world  # a CotoroidWorld (or a stand-in with the same calls, smoke/inventory_smoke.gd)
# The scene (scripts/module.gd) that builds a member's model; null: a silhouette is shown.
var model_host: Object = null

var _container_panel: PanelContainer
var _container_rows: VBoxContainer
var _container_title: Label
var _container_hint: Label
var _take_all_button: Button
var _put_toggle: Button
var _put_mode := false
var _seen_container := 0
var _seen_items := -1
var _inventory_open := false

# --- the inventory screen: widgets ---
var _root: Control
var _workspace: PanelContainer
var _body: HBoxContainer
var _member_box: HBoxContainer
var _credits_label: Label
var _density_button: Button
var _left_stack: VBoxContainer
var _right_stack: VBoxContainer
var _centre: Control
var _model: Control
var _name_label: Label
var _level_label: Label
var _equip_left: VBoxContainer
var _equip_right: VBoxContainer
# The scrolls the two equipment columns sit in, so that a short window scrolls them instead of clipping.
var _equip_left_view: ScrollContainer
var _equip_right_view: ScrollContainer
var _pack_left: VBoxContainer
var _slot_buttons := {}
var _stat_labels := {}
var _gear_caption: Label
var _pack_button: Button
var _quick_box: HFlowContainer
var _quick_tiles: Array = []
var _slot_chip: Button
var _tab_box: HFlowContainer
var _tab_buttons := {}
var _search: LineEdit
var _sort_option: OptionButton
var _reverse_button: Button
var _scroll: ScrollContainer
var _list: VBoxContainer
var _card: PanelContainer
var _card_icon: TextureRect
var _card_title: Label
var _card_type: Label
var _card_slots: Label
var _card_stats: RichTextLabel
var _card_desc: Label
var _dest_row: HBoxContainer
var _dest_option: OptionButton
var _equip_button: Button
var _displaced_label: Label
var _unequip_button: Button
var _use_button: Button
var _card_back: Button
var _toast: Label
var _hint_box: HBoxContainer
var _stat_grid: GridContainer
var _head_box: VBoxContainer
var _drag_hint: Label

# --- the inventory screen: state ---
var _members: Array = []
var _member := -1
# What the model view was last asked to preview (item, body model and texture, head gear).
var _preview := {}
var _sheets := {}
var _pack: Array = []
var _worn: Array = []
var _off_hand := "empty"
var _page := "equip"
var _tab := "all"
var _query := ""
var _sort_key := "type"
var _reverse := false
var _slot_filter := -1
var _selected := -1
var _chosen_dest := -1
var _compact := false
var _card_open := false
var _overlay := false
var _rows := {}
var _legal := {}
var _legal_slots_now: Array[int] = []
var _listed: Array = []
var _poll := 0
var _destination := -1
# The slot the shown pack item is compared in: the destination, else the slot its kind goes in
# when the member cannot wear it yet.
var _compare_slot := -1
var _pending := {}
var _toast_left := 0.0
var _party_signature := ""
var _needs_refresh := true
var _focus_pending := false
var _mouse_row := false
var _last_viewport := Vector2.ZERO
var _last_unit := 0
var _trigger_left := false
var _trigger_right := false
var _container_was_visible := false
var _icons := {}
var _page_tween: Tween


func setup(w) -> void:
	world = w
	_inventory_open = false
	if world != null:
		world.set_inventory_open(false)
	name = "Items"
	# The container panel is an overlay (design language, type C): a framed card at the right of
	# the view over the world, with the container's name, one list and its actions.
	_container_panel = _make_panel(0.62, 0.96, 0.08, 0.60)
	UI.frame(_container_panel, UI.PANEL, UI.CYAN, 1.2, 0.7, 0.0)
	_container_title = UI.as_role(Label.new(), "", "name")
	var box := _inner(_container_panel)
	box.add_child(_container_title)
	_container_hint = UI.as_role(Label.new(), "", "small")
	box.add_child(_container_hint)
	# One list at a time: what the container holds (a click takes the item), or, behind the
	# "Put in" toggle, the pack (a click puts one in). Putting is rare, so it stays out of sight.
	var scroll := ScrollContainer.new()
	scroll.follow_focus = true
	UI.min_size(scroll, 0.0, 12.0)
	scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	_container_rows = VBoxContainer.new()
	UI.gap(_container_rows, 0.25)
	_container_rows.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	scroll.add_child(_container_rows)
	box.add_child(scroll)
	var buttons := HBoxContainer.new()
	UI.gap(buttons, 0.5)
	_take_all_button = UI.primary("Take all", _on_take_all)
	if UI.pad_node() != null:
		UI.pad_node().device_changed.connect(func(_pad: bool) -> void: _refresh_take_all())
	_put_toggle = UI.tab(PUT_TEXT, func() -> void: pass)
	_put_toggle.toggled.connect(_on_put_toggled)
	var close := UI.button("Close", _on_close_container)
	close.alignment = HORIZONTAL_ALIGNMENT_CENTER
	buttons.add_child(_take_all_button)
	buttons.add_child(_put_toggle)
	buttons.add_child(close)
	box.add_child(buttons)
	add_child(_container_panel)
	UI.adopt(_container_panel)
	_build_inventory()


func _make_panel(left: float, right: float, top: float, bottom: float) -> PanelContainer:
	var panel := PanelContainer.new()
	panel.visible = false
	panel.anchor_left = left
	panel.anchor_right = right
	panel.anchor_top = top
	panel.anchor_bottom = bottom
	return panel


func _inner(panel: PanelContainer) -> VBoxContainer:
	var margin := UI.margin(0.7)
	var box := VBoxContainer.new()
	UI.gap(box, 0.4)
	margin.add_child(box)
	panel.add_child(margin)
	return box


func open_inventory() -> void:
	if not _inventory_open:
		if world != null and world.dialogue_active():
			return
		_inventory_open = true
		if world != null:
			world.set_inventory_open(true)
		_seen_items = -1
		_needs_refresh = true
		_focus_pending = true
		_page = "equip"
		_icons.clear()


func close_inventory() -> void:
	if _inventory_open:
		_inventory_open = false
		_card_open = false
		if world != null:
			world.set_inventory_open(false)
		_seen_items = -1


func toggle_inventory() -> void:
	if _inventory_open:
		close_inventory()
	else:
		open_inventory()


## Whether the inventory screen is open (the flag, not the frame it is drawn).
func is_open() -> bool:
	return _inventory_open


func inventory_visible() -> bool:
	return _root != null and _root.visible


func container_visible() -> bool:
	return _container_panel != null and _container_panel.visible


# The label of an equipment slot: the hands by name, the rest as the core names them.
static func slot_label(slot_name: String) -> String:
	return LOGIC.slot_label(slot_name)


# The left-hand row when no item is equipped in the left-weapon slot, from
# the core's off-hand state (leader_off_hand): "" when an item fills it (the equipment
# rows show it), else a line for the empty hand or for the other end of a double weapon.
static func off_hand_line(state: String) -> String:
	match state:
		"double":
			return "  Left hand: the other end of the double weapon"
		"empty":
			return "  Left hand: (empty)"
	return ""


# ===================================================================== screen ====

# `content` in a vertical scroll that fills its column: it scrolls instead of running past a short window.
func _scrolled(content: Control) -> ScrollContainer:
	var scroll := ScrollContainer.new()
	scroll.follow_focus = true
	scroll.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	scroll.add_child(content)
	return scroll


func _spacer(vertical := false) -> Control:
	var s := Control.new()
	if vertical:
		s.size_flags_vertical = Control.SIZE_EXPAND_FILL
	else:
		s.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	s.mouse_filter = Control.MOUSE_FILTER_IGNORE
	return s


func _build_inventory() -> void:
	var ws := UI.workspace("Inventory", close_inventory)
	_root = ws["root"]
	_root.visible = false
	_workspace = ws["frame"]

	# Top bar: the sibling screens, the party, the credits; the title and Close
	# come with the scaffold.
	var top: HBoxContainer = ws["top"]
	var sibs := HBoxContainer.new()
	UI.gap(sibs, 0.8)
	sibs.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	for s in [["Character", KEYMAP.OPEN_CHARACTER], ["Abilities", KEYMAP.OPEN_ABILITIES],
			["Journal", KEYMAP.OPEN_JOURNAL], ["Map", KEYMAP.OPEN_MAP]]:
		var l := UI.text(s[0], "section", Color(UI.DIM, 0.6))
		l.tooltip_text = "Opens with %s" % KEYMAP.label(s[1])
		sibs.add_child(l)
	top.add_child(sibs)
	top.add_child(_spacer())
	_member_box = HBoxContainer.new()
	UI.gap(_member_box, 0.2)
	top.add_child(_member_box)
	top.add_child(_spacer())
	_credits_label = UI.as_role(Label.new(), "", "name")
	_credits_label.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	top.add_child(_credits_label)

	_body = HBoxContainer.new()
	_body.size_flags_vertical = Control.SIZE_EXPAND_FILL
	UI.gap(_body, 0.8)
	(ws["body"] as Control).add_child(_body)

	# Left stack: weapons and stats (equipment page), the pack list (pack page).
	_left_stack = VBoxContainer.new()
	_left_stack.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.min_size(_left_stack, 16.7)
	_body.add_child(_left_stack)
	_build_equip_left()
	_build_pack_left()

	# Centre: the model.
	_centre = Control.new()
	_centre.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.min_size(_centre, 14.7)
	var frame := Panel.new()
	UI.frame(frame, Color(UI.DEEP, 0.5), Color(UI.LINE, 0.7), 1.2, 1.1, 0.0)
	frame.set_anchors_preset(Control.PRESET_FULL_RECT)
	frame.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_centre.add_child(frame)
	_model = MODEL_VIEW.new()
	_model.set_anchors_preset(Control.PRESET_FULL_RECT)
	_centre.add_child(_model)
	_head_box = VBoxContainer.new()
	_head_box.set_anchors_preset(Control.PRESET_TOP_WIDE)
	_head_box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_name_label = UI.as_role(Label.new(), "", "title")
	_name_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_name_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_level_label = UI.as_role(Label.new(), "", "section")
	_level_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_level_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_head_box.add_child(_name_label)
	_head_box.add_child(_level_label)
	_centre.add_child(_head_box)
	_drag_hint = UI.as_role(Label.new(), "Drag to turn  -  wheel to zoom", "small", Color(UI.DIM, 0.8))
	_drag_hint.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_drag_hint.set_anchors_preset(Control.PRESET_BOTTOM_WIDE)
	_drag_hint.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_centre.add_child(_drag_hint)
	_head_box.resized.connect(_keep_model_clear)
	_drag_hint.resized.connect(_keep_model_clear)
	_body.add_child(_centre)

	# Right stack: gear and quick access (equipment page), the card (pack page).
	_right_stack = VBoxContainer.new()
	_right_stack.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.min_size(_right_stack, 16.7)
	_body.add_child(_right_stack)
	_build_equip_right()
	_build_card()
	_right_stack.add_child(_card)

	# Footer: the key hints and the last message (what the core did, or why it refused).
	_toast = ws["message"]
	_hint_box = ws["hints"]
	add_child(_root)
	# The scaffold places the workspace when the unit changes; the rest of the screen follows it.
	var place: Callable = _root.get_meta("ui_on_unit")
	_root.set_meta("ui_on_unit", func() -> void:
		place.call()
		_on_unit())
	_on_unit()
	_rebuild_tab_labels()
	_sync_tab_marks()
	_apply_page(false)


func _build_equip_left() -> void:
	_equip_left = VBoxContainer.new()
	_equip_left.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_equip_left.size_flags_vertical = Control.SIZE_EXPAND_FILL
	UI.gap(_equip_left, 0.5)
	_equip_left.add_child(UI.section("Weapons"))
	for slot in [LOGIC.RIGHT_WEAPON, LOGIC.LEFT_WEAPON]:
		var t = TILE.new("wide")
		UI.min_size(t, 0.0, TILE_UNITS * 1.3)
		_wire_slot_tile(t, slot)
		_equip_left.add_child(t)
	_equip_left.add_child(UI.section("Stats"))
	_stat_grid = GridContainer.new()
	_stat_grid.columns = 2
	for s in STATS:
		var cell := UI.stat("", s[1])
		cell.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		_stat_grid.add_child(cell)
		_stat_labels[s[0]] = cell.get_node("Value")
	_equip_left.add_child(_stat_grid)
	_equip_left.add_child(_spacer(true))
	_pack_button = UI.primary("", show_pack)
	UI.min_size(_pack_button, 0.0, 3.1)
	_equip_left.add_child(_pack_button)
	_equip_left_view = _scrolled(_equip_left)
	_left_stack.add_child(_equip_left_view)


func _wire_slot_tile(t: Button, slot: int) -> void:
	var sname: String = world.slot_name(slot) if world != null else ""
	t.glyph = sname
	t.caption = LOGIC.slot_title(sname).replace("Left arm", "L arm").replace("Right arm", "R arm")
	t.pressed.connect(_on_slot_pressed.bind(slot))
	t.toggled.connect(func(_on): _sync_slot_marks())
	if slot != LOGIC.RIGHT_WEAPON and slot != LOGIC.LEFT_WEAPON:
		t.mouse_entered.connect(_caption_slot.bind(slot))
		t.focus_entered.connect(_caption_slot.bind(slot))
	_slot_buttons[slot] = t


func _build_equip_right() -> void:
	_equip_right = VBoxContainer.new()
	_equip_right.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_equip_right.size_flags_vertical = Control.SIZE_EXPAND_FILL
	UI.gap(_equip_right, 0.5)
	for g in GEAR_GROUPS:
		var h := UI.section(g[0])
		h.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
		_equip_right.add_child(h)
		var row := HBoxContainer.new()
		row.alignment = BoxContainer.ALIGNMENT_CENTER
		UI.gap(row, 0.5)
		for slot in g[1]:
			var t = TILE.new("tile")
			UI.min_size(t, TILE_UNITS, TILE_UNITS)
			_wire_slot_tile(t, slot)
			row.add_child(t)
		_equip_right.add_child(row)
	_gear_caption = UI.as_role(Label.new(), "", "small")
	_gear_caption.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_gear_caption.clip_text = true
	UI.min_size(_gear_caption, 0.0, 1.3)
	_equip_right.add_child(_gear_caption)
	_equip_right.add_child(_spacer(true))
	var qh := UI.section("Quick access")
	qh.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_equip_right.add_child(qh)
	_quick_box = HFlowContainer.new()
	_quick_box.alignment = FlowContainer.ALIGNMENT_CENTER
	_equip_right.add_child(_quick_box)
	_equip_right_view = _scrolled(_equip_right)
	_right_stack.add_child(_equip_right_view)


func _build_pack_left() -> void:
	_pack_left = VBoxContainer.new()
	_pack_left.size_flags_vertical = Control.SIZE_EXPAND_FILL
	UI.gap(_pack_left, 0.5)
	var head := HBoxContainer.new()
	UI.gap(head, 0.7)
	var back := UI.button("< Equipment", show_equipment)
	head.add_child(back)
	var pack_title := UI.text("Pack", "name", UI.TEXT)
	pack_title.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	head.add_child(pack_title)
	_slot_chip = UI.button("", func() -> void: _on_slot_pressed(_slot_filter))
	_slot_chip.visible = false
	head.add_child(_slot_chip)
	head.add_child(_spacer())
	_density_button = UI.button("Comfortable", _toggle_density)
	head.add_child(_density_button)
	_pack_left.add_child(head)
	_tab_box = HFlowContainer.new()
	for t in LOGIC.TABS:
		var tb := UI.tab("", _set_tab.bind(t[0]))
		tb.toggled.connect(func(_on): _sync_tab_marks())
		_tab_box.add_child(tb)
		_tab_buttons[t[0]] = tb
	_pack_left.add_child(_tab_box)
	var tools := HBoxContainer.new()
	UI.gap(tools, 0.4)
	_search = LineEdit.new()
	_search.placeholder_text = "Search by name"
	_search.clear_button_enabled = true
	_search.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_search.text_changed.connect(_on_search)
	tools.add_child(_search)
	_sort_option = OptionButton.new()
	for s in LOGIC.SORTS:
		_sort_option.add_item("Sort: " + s[1])
	_sort_option.item_selected.connect(_on_sort)
	tools.add_child(_sort_option)
	_reverse_button = UI.tab("Reverse", func() -> void: pass)
	_reverse_button.toggled.connect(_on_reverse)
	tools.add_child(_reverse_button)
	_pack_left.add_child(tools)
	_scroll = ScrollContainer.new()
	_scroll.follow_focus = true
	_scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	_list = VBoxContainer.new()
	_list.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.gap(_list, 0.2)
	_scroll.add_child(_list)
	_pack_left.add_child(_scroll)
	_left_stack.add_child(_pack_left)


# The card of the selected item: its name, kind, the slots it fits, the core's figures, the
# description and the actions (Equip is the one main action).
func _build_card() -> void:
	var made := UI.card()
	_card = made[0]
	UI.frame(_card, Color(UI.PANEL, 0.985), UI.LINE, 1.0, 0.9, 1.1)
	UI.min_size(_card, 18.7)
	_card.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_card.size_flags_vertical = Control.SIZE_EXPAND_FILL
	var card_box: VBoxContainer = made[1]
	UI.gap(card_box, 0.4)
	_card_back = UI.button("Back to the list", _back)
	card_box.add_child(_card_back)
	# Everything above the actions scrolls together, so a long name, list of figures or description
	# never pushes the buttons out of a short window.
	var info_scroll := ScrollContainer.new()
	info_scroll.follow_focus = true
	info_scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	info_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	card_box.add_child(info_scroll)
	var info := VBoxContainer.new()
	info.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.gap(info, 0.4)
	info_scroll.add_child(info)
	var card_head := HBoxContainer.new()
	UI.gap(card_head, 0.7)
	_card_icon = TextureRect.new()
	_card_icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	_card_icon.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	UI.min_size(_card_icon, 4.5, 4.5)
	card_head.add_child(_card_icon)
	_card_title = UI.text("", "name", UI.GOLD, true)
	_card_title.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_card_title.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	card_head.add_child(_card_title)
	info.add_child(card_head)
	_card_type = UI.text("", "section", UI.CYAN, true)
	info.add_child(_card_type)
	_card_slots = UI.text("", "body", UI.TEXT, true)
	info.add_child(_card_slots)
	_card_stats = RichTextLabel.new()
	_card_stats.bbcode_enabled = true
	_card_stats.fit_content = true
	_card_stats.scroll_active = false
	_card_stats.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_card_stats.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_card_stats.visible = false
	info.add_child(_card_stats)
	_card_desc = UI.text("", "body", Color(UI.TEXT, 0.9), true)
	UI.min_size(_card_desc, 14.7)
	_card_desc.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	info.add_child(_card_desc)
	_dest_row = HBoxContainer.new()
	_dest_row.add_child(UI.text("Slot:", "small"))
	_dest_option = OptionButton.new()
	_dest_option.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_dest_option.item_selected.connect(_on_dest_selected)
	_dest_row.add_child(_dest_option)
	card_box.add_child(_dest_row)
	_displaced_label = UI.text("", "body", UI.WARN, true)
	card_box.add_child(_displaced_label)
	_equip_button = UI.primary("Equip", _equip_and_return)
	card_box.add_child(_equip_button)
	_unequip_button = UI.button("Unequip", unequip_selected)
	_unequip_button.alignment = HORIZONTAL_ALIGNMENT_CENTER
	card_box.add_child(_unequip_button)
	_use_button = UI.primary("Use", use_selected)
	_use_button.alignment = HORIZONTAL_ALIGNMENT_CENTER
	card_box.add_child(_use_button)


func _key_text(action: StringName) -> String:
	return KEYMAP.label(action).replace("BracketLeft", "[").replace("BracketRight", "]")


func _hint_pairs() -> Array:
	var shared: Array = [[KEYMAP.NEXT_PARTY_MEMBER, "Member"]]
	if _page == "pack":
		shared.append([[KEYMAP.INVENTORY_PREV_TAB, KEYMAP.INVENTORY_NEXT_TAB], "Tab"])
		shared.append([&"ui_accept", "Equip"])
		shared.append([KEYMAP.CLOSE_PANEL, "Back"])
	else:
		shared.append([&"ui_accept", "Open slot"])
		shared.append([KEYMAP.CLOSE_PANEL, "Back"])
	return shared


func _rebuild_hint() -> void:
	PAD_HUB.hints(_hint_box, _hint_pairs())


func _text_label(text: String) -> Label:
	var l := Label.new()
	l.text = text
	return l


# ---------------------------------------------------------------- layout ----

func _apply_layout() -> void:
	var vp := get_viewport().get_visible_rect().size
	_last_viewport = vp
	_last_unit = UI.u
	var lay := LOGIC.layout(vp)
	var rect: Rect2 = lay["rect"]
	# Offsets, not position and size: a size set by hand keeps whatever a wrapping label once
	# grew it to, while offsets from the root bring it back to the rect.
	_workspace.set_anchors_preset(Control.PRESET_TOP_LEFT)
	_workspace.offset_left = rect.position.x
	_workspace.offset_top = rect.position.y
	_workspace.offset_right = rect.end.x
	_workspace.offset_bottom = rect.end.y
	_overlay = lay["overlay"]
	var want_parent: Node = _root if _overlay else _right_stack
	if _card.get_parent() != want_parent:
		_card.get_parent().remove_child(_card)
		want_parent.add_child(_card)
	if _overlay:
		# The card covers the right part of the workspace, over the list.
		var w := minf(rect.size.x * 0.62, UI.u * 30.7)
		_card.set_anchors_preset(Control.PRESET_TOP_LEFT)
		_card.offset_left = rect.end.x - w - UI.u * 0.93
		_card.offset_top = rect.position.y + UI.u * 4.0
		_card.offset_right = rect.end.x - UI.u * 0.93
		_card.offset_bottom = rect.end.y - UI.u * 2.9
		UI.min_size(_left_stack, 13.3)
	else:
		_card.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		UI.min_size(_left_stack, 16.7)
	_card_back.visible = _overlay
	_apply_page(false)


# The sizes that are not kit sizes (insets, grid gaps, the overlay card) follow the unit.
func _on_unit() -> void:
	var inset := int(UI.u * 0.2)
	_model.offset_left = inset
	_model.offset_top = inset
	_model.offset_right = -inset
	_model.offset_bottom = -inset
	_head_box.offset_top = UI.u * 0.9
	_drag_hint.offset_top = -UI.u * 1.7
	_drag_hint.offset_bottom = -UI.u * 0.5
	_keep_model_clear()
	_stat_grid.add_theme_constant_override("h_separation", int(UI.u * 1.1))
	_stat_grid.add_theme_constant_override("v_separation", int(UI.u * 0.4))
	_tab_box.add_theme_constant_override("h_separation", int(UI.u * 0.25))
	_tab_box.add_theme_constant_override("v_separation", int(UI.u * 0.25))
	_quick_box.add_theme_constant_override("h_separation", int(UI.u * 0.4))
	_quick_box.add_theme_constant_override("v_separation", int(UI.u * 0.4))
	if _last_viewport != Vector2.ZERO and UI.u != _last_unit:
		_apply_layout()


# The figure stands between the name and level above it and the hint below it.
func _keep_model_clear() -> void:
	var top := _head_box.offset_top + maxf(_head_box.size.y, _head_box.get_combined_minimum_size().y)
	_model.set_margins(top - _model.offset_top, -_drag_hint.offset_top + _model.offset_bottom)


# Which parts of the body show on the current page, and how the width is shared.
func _apply_page(animate: bool) -> void:
	var pack := _page == "pack"
	_equip_left_view.visible = not pack
	_equip_right_view.visible = not pack
	_pack_left.visible = pack
	_centre.visible = not (pack and _overlay)
	_right_stack.visible = not (pack and _overlay)
	_card.visible = pack and ((not _overlay) or _card_open)
	_left_stack.size_flags_stretch_ratio = 1.55 if pack else 1.0
	_centre.size_flags_stretch_ratio = 1.0 if pack else 1.5
	_right_stack.size_flags_stretch_ratio = 1.15 if pack else 1.0
	_rebuild_hint()
	if animate and is_inside_tree():
		if _page_tween != null and _page_tween.is_valid():
			_page_tween.kill()
		_left_stack.modulate.a = 0.0
		_right_stack.modulate.a = 0.0
		_page_tween = create_tween().set_parallel(true)
		_page_tween.tween_property(_left_stack, "modulate:a", 1.0, 0.14)
		_page_tween.tween_property(_right_stack, "modulate:a", 1.0, 0.14)
	else:
		_left_stack.modulate.a = 1.0
		_right_stack.modulate.a = 1.0
	_update_model()


func show_pack() -> void:
	if _page == "pack":
		return
	_page = "pack"
	_apply_page(true)
	_rebuild_all()
	_focus_pending = true


func show_equipment() -> void:
	if _page == "equip":
		return
	_page = "equip"
	_card_open = false
	_apply_page(true)
	_rebuild_all()
	_focus_pending = true


func page() -> String:
	return _page


# ------------------------------------------------------------------ data ----

func _refresh_data() -> void:
	_members = world.party_members()
	var signature := _party_actors_signature()
	var actors := _members.map(func(m): return int(m["actor"]))
	if not actors.has(_member):
		_member = -1
		for m in _members:
			if m["leader"]:
				_member = int(m["actor"])
		if _member < 0 and not actors.is_empty():
			_member = actors[0]
	_sheets.clear()
	for m in _members:
		_sheets[int(m["actor"])] = world.character_sheet(int(m["actor"]))
	_pack = LOGIC.with_arrival(world.party_pack())
	if _member >= 0:
		_worn = world.member_equipment(_member)
		_off_hand = world.member_off_hand(_member)
	else:
		_worn = []
		_off_hand = "empty"
	if signature != _party_signature:
		_party_signature = signature
		_rebuild_strip()
	_refresh_selection()


# The selection lives in the pack or the member's worn items; if it left both it is cleared
# (never moved to another item). With nothing selected the first listed row is selected.
func _refresh_selection() -> void:
	var known := _pack + _worn.map(func(r): return r)
	_selected = LOGIC.keep_selection(known, _selected)


func _find_pack_item(item: int) -> Dictionary:
	var i := LOGIC.index_of(_pack, item)
	return _pack[i] if i >= 0 else {}


func _find_worn(item: int) -> Dictionary:
	var i := LOGIC.index_of(_worn, item)
	return _worn[i] if i >= 0 else {}


func _member_row() -> Dictionary:
	for m in _members:
		if int(m["actor"]) == _member:
			return m
	return {}


func _member_text(m: Dictionary) -> String:
	return LOGIC.member_label(m, _sheets.get(int(m["actor"]), {}))


# The item's icon from the adapter (`item_icon`: the path of a cached PNG, "" for none), or null.
func _icon_of(item: Dictionary) -> Texture2D:
	return UI.item_icon(world, item, _icons)


func _credits_text() -> String:
	if world == null or not world.has_method("store_credits"):
		return ""
	var n := str(int(world.store_credits()))
	var out := ""
	while n.length() > 3:
		out = "," + n.substr(n.length() - 3) + out
		n = n.substr(0, n.length() - 3)
	return "CREDITS  " + n + out


# --------------------------------------------------------------- rebuilds ----

func _rebuild_all() -> void:
	_sync_member_marks()
	_rebuild_slots()
	_rebuild_quick()
	_rebuild_tab_labels()
	_sync_tab_marks()
	_rebuild_list()
	if _selected < 0 and not _listed.is_empty() and not _overlay and _page == "pack":
		_selected = LOGIC.first_selection(_listed)
		_mark_rows()
	_rebuild_card()
	_resolve_pending()
	_credits_label.text = _credits_text()
	_pack_button.text = "PACK     %d" % _pack.size()
	_update_model()


func _rebuild_strip() -> void:
	UI.clear(_member_box)
	for m in _members:
		var label := _member_text(m)
		if not m["alive"]:
			label += " (down)"
		var b := UI.tab(label, _set_member.bind(int(m["actor"])))
		b.set_meta("actor", int(m["actor"]))
		UI.with_picture(b, UI.portrait(world, int(m["entity"]), _icons))
		b.toggled.connect(func(_on): _sync_member_marks())
		_member_box.add_child(b)
	_sync_member_marks()


func _sync_member_marks() -> void:
	for b in _member_box.get_children():
		(b as Button).set_pressed_no_signal(int(b.get_meta("actor")) == _member)


func _rebuild_slots() -> void:
	for slot in LOGIC.WORN_SLOTS:
		var b = _slot_buttons[slot]
		var row := _worn_in(slot)
		b.filled = not row.is_empty()
		b.main = LOGIC.item_name(row) if b.filled else ""
		b.sub = LOGIC.type_line(row) if b.filled else ""
		b.icon_tex = _icon_of(row) if b.filled else null
		if not b.filled and slot == LOGIC.LEFT_WEAPON and _off_hand == "double":
			b.sub = "The other end of the double weapon"
		if b.filled:
			b.set_tip(_item_tip.bind(row, "", false), LOGIC.row_text(row))
		else:
			b.set_tip(Callable(), "")
			b.tooltip_text = ""
		b.queue_redraw()
	var sheet: Dictionary = _sheets.get(_member, {})
	var ok: bool = sheet.get("ok", false)
	var vals := {
		"defence": str(int(sheet.get("defence", 0))), "level": str(int(sheet.get("level", 0))),
		"melee": "+%d" % int(sheet.get("melee_attack_bonus", 0)),
		"ranged": "+%d" % int(sheet.get("ranged_attack_bonus", 0)),
		"vitality": "%d/%d" % [int(sheet.get("hit_points", 0)), int(sheet.get("max_hit_points", 0))],
		"force": "%d/%d" % [int(sheet.get("force_points", 0)), int(sheet.get("max_force_points", 0))],
	}
	for k in _stat_labels:
		_stat_labels[k].text = vals[k] if ok else "-"
	var m := _member_row()
	_name_label.text = _member_text(m).to_upper() if not m.is_empty() else ""
	_level_label.text = ("LEVEL %d" % int(sheet.get("level", 0))) if ok else ""
	_sync_slot_marks()


func _rebuild_quick() -> void:
	UI.clear(_quick_box)
	_quick_tiles.clear()
	var usable := _pack.filter(func(i): return i.get("usable", false))
	var shown := 0
	for item in usable:
		if shown >= QUICK_SLOTS:
			break
		var t = TILE.new("quick")
		t.toggle_mode = false
		t.filled = true
		t.main = LOGIC.item_name(item)
		t.icon_tex = _icon_of(item)
		t.initial = "U" if t.icon_tex == null else ""
		t.badge = int(item.get("stack", 1))
		t.charges = int(item.get("charges", 0))
		t.set_tip(_item_tip.bind(item, "Click to use", false), LOGIC.row_text(item) + "\nClick to use")
		UI.min_size(t, TILE_UNITS * 0.85, TILE_UNITS * 0.85)
		t.cut = 0.4
		t.pressed.connect(_on_quick.bind(int(item["item"])))
		_quick_box.add_child(t)
		_quick_tiles.append(t)
		shown += 1
	if usable.size() > shown:
		_quick_box.add_child(UI.text("+%d" % (usable.size() - shown), "body", UI.DIM))
	if usable.is_empty():
		_quick_box.add_child(UI.empty("Nothing usable in the pack"))


# A click on a quick-access tile uses the item (no card, no confirmation). Only the controlled
# character uses items. The screen closes so the clock runs and the use (or its target pick,
# for an item cast at an enemy) happens in the world; the core accepts or refuses it.
func _on_quick(item: int) -> void:
	if not bool(_member_row().get("leader", false)):
		_say_toast("Only the controlled character uses items.", true)
		return
	use_item.emit(item)
	close_inventory()


func _caption_slot(slot: int) -> void:
	var row := _worn_in(slot)
	var title := LOGIC.slot_title(world.slot_name(slot))
	_gear_caption.text = "%s:  %s" % [title.to_upper(), LOGIC.item_name(row) if not row.is_empty() else "empty"]


func _worn_in(slot: int) -> Dictionary:
	for r in _worn:
		if int(r["slot"]) == slot:
			return r
	return {}


# A slot is "lit" (gold) when the selected pack item can go in it for this member.
func _sync_slot_marks() -> void:
	for slot in LOGIC.WORN_SLOTS:
		var b = _slot_buttons[slot]
		b.set_pressed_no_signal(slot == _slot_filter)
		b.lit = _legal_slots_now.has(slot)
		b.queue_redraw()
	_slot_chip.visible = _slot_filter >= 0
	if _slot_filter >= 0:
		_slot_chip.text = "SLOT: %s   x" % LOGIC.slot_title(world.slot_name(_slot_filter)).to_upper()


func _rebuild_tab_labels() -> void:
	var counts := LOGIC.tab_counts(_pack)
	# The slot's tab counts what fits the slot, the number of rows it shows.
	if _slot_filter >= 0:
		counts[_tab] = LOGIC.visible_items(_pack, _tab, "", _slot_filter, "name", false).size()
	for t in LOGIC.TABS:
		(_tab_buttons[t[0]] as Button).text = "%s (%d)" % [t[1], counts[t[0]]]


func _sync_tab_marks() -> void:
	for t in LOGIC.TABS:
		(_tab_buttons[t[0]] as Button).set_pressed_no_signal(t[0] == _tab)


# What the list shows now, in order. In slot-first mode the member's legal items come first.
func _list_items() -> Array:
	var items := LOGIC.visible_items(_pack, _tab, _query, _slot_filter, _sort_key, _reverse)
	if _slot_filter >= 0:
		_legal.clear()
		for item in items:
			var o = world.item_options(_member, int(item["item"]))
			_legal[int(item["item"])] = LOGIC.wearable_for_slot(LOGIC.legal_slots(o), _slot_filter)
		items = LOGIC.legal_first(items, _legal)
	return items


func _rebuild_list() -> void:
	var focused := get_viewport().gui_get_focus_owner()
	var refocus := -1
	for item in _rows:
		if _rows[item] == focused:
			refocus = int(item)
	UI.clear(_list)
	_rows.clear()
	var items := _list_items()
	_listed = items
	var height := ROW_HEIGHT_COMPACT if _compact else ROW_HEIGHT_COMFORTABLE
	if items.is_empty():
		_list.add_child(UI.empty("Nothing here" if _pack.is_empty() else "Nothing matches"))
	for item in items:
		var b = TILE.new("row")
		b.text = LOGIC.row_text(item)
		b.sub = LOGIC.type_line(item)
		b.initial = b.sub.substr(0, 1)
		b.icon_tex = _icon_of(item)
		UI.min_size(b, 0.0, height)
		b.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		var note := ""
		var h := int(item["item"])
		b.focus_entered.connect(_on_row_focus.bind(h))
		b.gui_input.connect(_on_row_input)
		b.pressed.connect(_on_row_pressed.bind(h))
		b.toggled.connect(func(_on): _mark_rows())
		if _slot_filter >= 0 and not _legal.get(h, true):
			b.modulate = Color(Color.WHITE, 0.5)
			note = "This member cannot wear it in that slot."
		b.set_tip(_item_tip.bind(item, note, true), note if note != "" else LOGIC.row_text(item))
		_list.add_child(b)
		_rows[h] = b
	_mark_rows()
	if refocus >= 0 and _rows.has(refocus):
		call_deferred("_focus_row", refocus)


func _mark_rows() -> void:
	for h in _rows:
		(_rows[h] as Button).set_pressed_no_signal(int(h) == _selected)
		(_rows[h] as Button).queue_redraw()


func _rebuild_card() -> void:
	_legal_slots_now = []
	_destination = -1
	_compare_slot = -1
	_dest_row.visible = false
	_equip_button.visible = false
	_unequip_button.visible = false
	_use_button.visible = false
	_displaced_label.text = ""
	_card_slots.text = ""
	_card_stats.visible = false
	_card_stats.text = ""
	var m := _member_row()
	var member_name := _member_text(m) if not m.is_empty() else ""
	var worn := _find_worn(_selected) if _selected >= 0 else {}
	var item := _find_pack_item(_selected) if _selected >= 0 else {}
	if item.is_empty() and worn.is_empty():
		_card_title.text = member_name
		_card_icon.visible = false
		_card_type.text = "NOTHING SELECTED"
		_card_desc.text = "Select an item in the list, or a slot on the equipment page, to see it here."
		_sync_slot_marks()
		_update_model()
		return
	var shown := item if not item.is_empty() else worn
	_card_title.text = LOGIC.row_text(shown)
	_card_icon.texture = _icon_of(shown)
	_card_icon.visible = _card_icon.texture != null
	_card_type.text = LOGIC.type_line(shown).to_upper()
	var desc: String = shown.get("description", "")
	_card_desc.text = desc if desc != "" else "(no description)"
	if not worn.is_empty():
		_card_slots.text = "Worn by %s in: %s" % [member_name, LOGIC.slot_title(world.slot_name(int(worn["slot"])))]
		_unequip_button.visible = true
		_unequip_button.text = "Unequip (returns to the pack)"
	else:
		_rebuild_equip_controls(item, member_name)
	_show_stats(shown, worn.is_empty())
	if shown.get("usable", false):
		_use_button.visible = true
		_use_button.text = "Lay it here" if shown.get("mine", false) else "Use"
		var leader_ok: bool = _member_row().get("leader", false)
		_use_button.disabled = not leader_ok or not worn.is_empty()
		_use_button.tooltip_text = "" if leader_ok else "Only the controlled character uses items."
	_sync_slot_marks()
	_update_model()


# The core's figures for the shown item, with the difference to the item worn in the slot a pack
# item would go to (nothing to compare for a worn item or an empty slot).
func _show_stats(shown: Dictionary, compare: bool) -> void:
	if world == null:
		return
	var worn := {}
	if compare and _compare_slot >= 0:
		worn = _worn_in(_compare_slot)
	var g: Dictionary = TIP.gather(world, shown, worn, _member)
	_card_stats.text = TIP.card_bbcode(g["stats"], g["other"], g["other_name"], g["effects"])
	var blocks := TIP.armour_blocks_bbcode(world, _member, shown)
	if blocks != "":
		_card_stats.text = blocks if _card_stats.text == "" else _card_stats.text + "\n\n" + blocks
	_card_stats.visible = _card_stats.text != ""


# The hover tooltip of an item tile, read when the pointer rests on it: the core's figures, the
# effects when used and the comparison with what the member wears in the slot it would go to
# (pack items only; `compare` is false for worn items and quick tiles).
func _item_tip(item: Dictionary, note: String, compare: bool) -> String:
	if world == null:
		return ""
	var worn := {}
	if compare and int(item.get("equip_slots", 0)) != 0 and _member >= 0:
		worn = LOGIC.compare_target(world.item_options(_member, int(item["item"])), _worn, _slot_filter, _chosen_dest)
	return TIP.tooltip_for(world, item, worn, note, _member)


func _rebuild_equip_controls(item: Dictionary, member_name: String) -> void:
	if int(item.get("equip_slots", 0)) == 0:
		return
	var options = world.item_options(_member, int(item["item"]))
	var legal := LOGIC.legal_slots(options)
	_legal_slots_now = legal
	_equip_button.visible = true
	if legal.is_empty():
		_compare_slot = LOGIC.choose_destination(LOGIC.fitting_slots(options), _slot_filter, _chosen_dest)
		_equip_button.disabled = true
		_equip_button.text = "%s cannot equip this" % member_name
		_card_slots.text = "No legal slot for %s." % member_name
		return
	_destination = LOGIC.choose_destination(legal, _slot_filter, _chosen_dest)
	_compare_slot = _destination
	var names: Array[String] = []
	for s in legal:
		names.append(LOGIC.slot_title(world.slot_name(s)))
	_card_slots.text = "Fits for %s: %s" % [member_name, ", ".join(names)]
	if bool(item.get("two_handed", false)):
		_card_slots.text += "\nUses both hands: the off hand is emptied."
	if world.has_method("member_off_hand_weight"):
		var weight_line := LOGIC.off_hand_weight_text(String(world.member_off_hand_weight(_member, int(item["item"]))))
		if weight_line != "":
			_card_slots.text += "\n" + weight_line
	_dest_row.visible = legal.size() > 1
	_dest_option.clear()
	for s in legal:
		_dest_option.add_item(LOGIC.slot_title(world.slot_name(s)), s)
	_dest_option.select(legal.find(_destination))
	# A slot chosen first on the left wins: the choice is then fixed.
	_dest_option.disabled = _slot_filter >= 0 and legal.has(_slot_filter)
	_equip_button.disabled = false
	_equip_button.text = "Equip to: %s" % LOGIC.slot_title(world.slot_name(_destination))
	_displaced_label.text = LOGIC.displaced_text(LOGIC.displaced(_worn, _destination, _off_hand, bool(item.get("two_handed", false))))


# ------------------------------------------------------------------ model ----

# Shows the selected member's model (while the screen is open and the middle is on screen). A
# pack item that is body armour or headgear is previewed on it when the core can say how.
func _update_model() -> void:
	if _model == null:
		return
	var show := _inventory_open and _centre.visible
	_model.set_active(show)
	if not show:
		return
	var m := _member_row()
	var entity := int(m.get("entity", -1))
	var want_model := ""
	var want_texture := ""
	var own_head := false
	var want_head := ""
	var want_hands := {}
	var preview_item := -1
	if _page == "pack" and _selected >= 0 and world != null:
		var it := _find_pack_item(_selected)
		var mask := int(it.get("equip_slots", 0))
		# Body armour changes the body; a head item hangs on the head. Each by the core's own answer.
		if (mask & (1 << LOGIC.BODY)) != 0 and world.has_method("member_body_preview"):
			var r = world.member_body_preview(_member, _selected)
			if r is Dictionary and r.get("ok", false) and String(r.get("model", "")) != "":
				want_model = String(r["model"])
				want_texture = String(r.get("texture", ""))
				own_head = bool(r.get("headless", false))
				preview_item = _selected
		if (mask & LOGIC.WEAPON_MASK) != 0 and world.has_method("member_held_preview"):
			var held := String(world.member_held_preview(_member, _selected))
			if held != "":
				# In the destination hand; a two-handed weapon clears the other. Presentation only.
				var left := _destination == LOGIC.LEFT_WEAPON or _destination == LOGIC.LEFT_WEAPON_2
				want_hands = {"left" if left else "right": held}
				if bool(it.get("two_handed", false)):
					want_hands["right" if left else "left"] = "-"
				preview_item = _selected
		if (mask & (1 << LOGIC.HEAD)) != 0 and world.has_method("member_head_gear_preview"):
			want_head = String(world.member_head_gear_preview(_member, _selected))
			if want_head != "":
				preview_item = _selected
	_preview = {"item": preview_item, "model": want_model, "texture": want_texture, "head_gear": want_head, "hands": want_hands}
	var host := model_host
	var key := "%d/%d/%d" % [_member, _seen_items, preview_item]
	_model.set_subject(key, func() -> Node3D:
		if host == null or entity < 0 or not host.has_method("build_preview_body"):
			return null
		return host.build_preview_body(entity, want_model, want_texture, want_head, want_hands, own_head))


# --------------------------------------------------------------- handlers ----

func _on_row_focus(item: int) -> void:
	# Controller / keyboard focus is the selection; hover never is.
	_select(item, false)


func _on_row_input(event: InputEvent) -> void:
	if event is InputEventMouseButton:
		_mouse_row = true
		if event.pressed and event.double_click and event.button_index == MOUSE_BUTTON_LEFT:
			_equip_and_return()


# A row was activated: by the mouse (select, and in the overlay open the card) or by Enter /
# the controller's accept (equip in the wide layout; open the card in the overlay).
func _on_row_pressed(item: int) -> void:
	var by_mouse := _mouse_row
	_mouse_row = false
	_select(item, true)
	if by_mouse:
		return
	if _overlay and not _card_open:
		return
	_equip_and_return()


func _select(item: int, open_card: bool) -> void:
	if item != _selected:
		_chosen_dest = -1
	_selected = item
	# Remembered in the wide layout too, so a later switch to the overlay shows the card.
	if open_card:
		_card_open = true
		_card.visible = _page == "pack"
	_mark_rows()
	_rebuild_card()


func select_item(item: int) -> void:
	_select(item, true)


func _on_slot_pressed(slot: int) -> void:
	# Slot first: the list filters to what fits the slot; a worn item is selected for Unequip.
	if _page == "equip":
		_slot_filter = slot
	else:
		_slot_filter = -1 if _slot_filter == slot else slot
	# The tab follows the slot, so the list reads as Weapons, Armour or Gear, not All.
	if _slot_filter >= 0:
		_tab = LOGIC.slot_tab(_slot_filter)
	elif _tab == LOGIC.slot_tab(slot):
		_tab = "all"
	var row := _worn_in(slot)
	if _slot_filter >= 0 and not row.is_empty():
		_selected = int(row["item"])
	_chosen_dest = -1
	if _page == "equip":
		show_pack()
		return
	_rebuild_tab_labels()
	_sync_tab_marks()
	_rebuild_list()
	_rebuild_card()
	_sync_slot_marks()


func _on_dest_selected(index: int) -> void:
	_chosen_dest = _dest_option.get_item_id(index)
	_rebuild_card()


func _set_tab(tab: String) -> void:
	_tab = tab
	# Another tab leaves the slot chosen first: its items would not show under it.
	if _slot_filter >= 0 and tab != LOGIC.slot_tab(_slot_filter):
		_slot_filter = -1
		_chosen_dest = -1
		_sync_slot_marks()
	_rebuild_tab_labels()
	_sync_tab_marks()
	_rebuild_list()
	_rebuild_card()


func _on_search(text: String) -> void:
	_query = text
	_rebuild_list()


func _on_sort(index: int) -> void:
	_sort_key = LOGIC.SORTS[index][0]
	_rebuild_list()


func _on_reverse(on: bool) -> void:
	_reverse = on
	_rebuild_list()


func _toggle_density() -> void:
	_compact = not _compact
	_density_button.text = "Compact" if _compact else "Comfortable"
	_rebuild_list()


func _set_member(actor: int) -> void:
	if actor == _member:
		_sync_member_marks()
		return
	_member = actor
	_worn = world.member_equipment(_member)
	_off_hand = world.member_off_hand(_member)
	_refresh_selection()
	_rebuild_all()


func cycle_member(step: int) -> void:
	if _members.is_empty():
		return
	var actors := _members.map(func(m): return int(m["actor"]))
	_set_member(actors[LOGIC.cycle(actors.size(), actors.find(_member), step)])


func cycle_tab(step: int) -> void:
	if _page != "pack":
		return
	var ids := LOGIC.TABS.map(func(t): return t[0])
	_set_tab(ids[LOGIC.cycle(ids.size(), ids.find(_tab), step)])


func _back() -> void:
	if _overlay and _card_open and _page == "pack":
		_card_open = false
		_card.visible = false
		if _rows.has(_selected):
			call_deferred("_focus_row", _selected)
	elif _page == "pack":
		show_equipment()
	else:
		close_inventory()


# ---------------------------------------------------------------- actions ----

# Every action is a command; the core accepts or refuses it. The screen moves nothing.
func equip_selected() -> bool:
	var item := _find_pack_item(_selected)
	if item.is_empty() or _destination < 0 or _member < 0:
		return false
	var d := LOGIC.displaced(_worn, _destination, _off_hand, bool(item.get("two_handed", false)))
	var returned: Array = []
	for r in d["definite"]:
		returned.append(r)
	var id: int = world.equip_for(_member, _selected, _destination)
	_pending = {"kind": "equip", "member": _member, "item": _selected,
			"label": LOGIC.item_name(item), "returned": returned, "id": id}
	return id >= 0


# Equips the selected item. A list reached from a slot on the equipment page has done its job,
# so the screen goes back there (deferred: this runs inside a row that the page change frees).
func _equip_and_return() -> void:
	if equip_selected() and _slot_filter >= 0:
		show_equipment.call_deferred()


func unequip_selected() -> bool:
	var worn := _find_worn(_selected)
	if worn.is_empty() or _member < 0:
		return false
	_pending = {"kind": "unequip", "member": _member, "item": _selected, "label": LOGIC.item_name(worn)}
	return world.unequip_for(_member, _selected) >= 0


func use_selected() -> void:
	if _selected >= 0 and not _find_pack_item(_selected).is_empty():
		use_item.emit(_selected)


# After the core applied an equip or unequip (item_serial moved), the toast says what really
# happened: the item is now worn (or back in the pack) and which displaced items are in the pack.
func _resolve_pending() -> void:
	if _pending.is_empty() or int(_pending["member"]) != _member:
		return
	var item := int(_pending["item"])
	if _pending["kind"] == "equip" and not _find_worn(item).is_empty():
		var back: Array[String] = []
		for r in _pending["returned"]:
			if LOGIC.index_of(_pack, int(r["item"])) >= 0:
				back.append(LOGIC.item_name(r))
		_say_toast(LOGIC.equipped_toast(_pending["label"], back))
		_pending = {}
	elif _pending["kind"] == "unequip" and LOGIC.index_of(_pack, item) >= 0:
		_say_toast(LOGIC.unequipped_toast(_pending["label"]))
		_pending = {}


# A refused equip moves no item (item_serial stays), so the toast reads the command's outcome:
# the footer says why (body armour in a fight, a limit, a proficiency).
func _check_refused_equip() -> void:
	if _pending.is_empty() or _pending["kind"] != "equip" or int(_pending.get("id", -1)) < 0:
		return
	if not world.has_method("command_outcome"):
		return
	var id := int(_pending["id"])
	if world.command_outcome(id) == "rejected":
		_pending = {}
		_say_toast(LOGIC.equip_refusal_toast(world.command_reject_reason(id)), true)


func _say_toast(text: String, refusal := false) -> void:
	_toast.text = text
	if refusal:
		UI.SOUND.play(UI.SOUND.ERROR)
	_toast.add_theme_color_override("font_color", UI.ERROR if refusal else UI.OK)
	_toast_left = TOAST_SECONDS


# Test and tooling view of the screen's state.
func state() -> Dictionary:
	return {
		"member": _member, "tab": _tab, "query": _query, "sort": _sort_key, "reverse": _reverse,
		"slot_filter": _slot_filter, "selected": _selected, "destination": _destination,
		"overlay": _overlay, "card_visible": _card.visible, "rows": _rows.keys(),
		"toast": _toast.text, "equip_text": _equip_button.text if _equip_button.visible else "",
		"displaced": _displaced_label.text, "compact": _compact, "page": _page,
		"model": _model.has_model() if _model != null else false, "preview": _preview,
	}


# ---------------------------------------------------------------- container ----

# A short name for an item row: the core's name (protocol v20), else its tag,
# else its base item row, with the stack count and the charges left.
func _item_name(item: Dictionary) -> String:
	var label: String = LOGIC.item_name(item)
	if item["stack"] > 1:
		label += " x%d" % item["stack"]
	var charges_text := LOGIC.charges_text(item)
	if charges_text != "":
		label += " (%s)" % charges_text
	return label


# The core's description as the row's tooltip (empty: none).
func _describe(control: Control, item: Dictionary) -> void:
	var text: String = item.get("description", "")
	if text != "":
		control.tooltip_text = text
		control.mouse_filter = Control.MOUSE_FILTER_STOP


func _clear(box: VBoxContainer) -> void:
	for child in box.get_children():
		box.remove_child(child)
		child.queue_free()


func _process(delta: float) -> void:
	if world == null or not world.has_module():
		return
	# Nothing is shown during a conversation (the world input is suspended).
	var talking = world.dialogue_active()
	if talking and _inventory_open:
		close_inventory()
	if world.container_serial() != _seen_container:
		_seen_container = world.container_serial()
		_put_mode = false
		_seen_items = -1
	_container_panel.visible = world.container_open() and not talking
	var show_inventory: bool = _inventory_open and not talking
	_root.visible = show_inventory
	PAD_HUB.hold(self, _container_panel.visible or show_inventory)
	if _container_panel.visible and not _container_was_visible and not show_inventory:
		UI.focus.call_deferred(_take_all_button)
	_container_was_visible = _container_panel.visible
	if not show_inventory and _model != null:
		_model.set_active(false)
	_check_refused_equip()
	if _toast_left > 0.0:
		_toast_left -= delta
		if _toast_left <= 0.0:
			_toast.text = ""
	if show_inventory and _last_viewport != get_viewport().get_visible_rect().size:
		_apply_layout()
	if show_inventory:
		_poll += 1
		if _poll % 30 == 0 and _party_actors_signature() != _party_signature:
			_seen_items = -1
	var items = world.item_serial()
	if items == _seen_items:
		_focus_if_pending(show_inventory)
		return
	_seen_items = items
	if _container_panel.visible:
		_fill_container()
	if show_inventory:
		_apply_layout()
		_refresh_data()
		_rebuild_all()
		_focus_if_pending(true)


# On opening, keyboard / controller focus goes to the selected row, else the first row, else
# the first tab, so the whole screen is reachable without a mouse.
func _focus_if_pending(shown: bool) -> void:
	if not (shown and _focus_pending):
		return
	_focus_pending = false
	if _page == "equip":
		(_slot_buttons[LOGIC.RIGHT_WEAPON] as Button).grab_focus()
		return
	if _rows.has(_selected):
		(_rows[_selected] as Button).grab_focus()
	elif not _rows.is_empty() and _find_worn(_selected).is_empty():
		# Focus on a row selects it, so a worn item (never in the list) keeps the focus off the rows.
		(_rows.values()[0] as Button).grab_focus()
	else:
		(_tab_buttons[_tab] as Button).grab_focus()


## "Take all (R)" on the keyboard, "Take all (X)" with a pad.
func _refresh_take_all() -> void:
	var take_key := KEYMAP.hint(KEYMAP.LOOT_TAKE_ALL)
	_take_all_button.text = "Take all" if take_key == "(unbound)" else "Take all (%s)" % take_key


func _fill_container() -> void:
	_clear(_container_rows)
	_container_title.text = _container_label()
	_take_all_button.visible = not _put_mode
	_refresh_take_all()
	_put_toggle.set_pressed_no_signal(_put_mode)
	_put_toggle.text = PUT_BACK_TEXT if _put_mode else PUT_TEXT
	if _put_mode:
		_container_hint.text = "Click an item of the pack to put one in."
		var shown := 0
		for item in world.party_pack():
			if item.get("plot", false):
				continue
			var put := _container_row(item)
			put.pressed.connect(_on_put.bind(item["item"]))
			_container_rows.add_child(put)
			shown += 1
		if shown == 0:
			_container_rows.add_child(_note("(nothing in the pack can be put in)"))
		return
	var rows = world.container_items()
	_container_hint.text = "Click an item to take it." if not rows.is_empty() else ""
	if rows.is_empty():
		_container_rows.add_child(_note("(empty)"))
	for item in rows:
		var button := _container_row(item)
		button.pressed.connect(_on_take.bind(item["item"]))
		_container_rows.add_child(button)


# The title of the container panel: the container's own name (the core's, localized), else the
# kind of thing it is. Never its tag.
func _container_label() -> String:
	var named := String(world.container_name()) if world.has_method("container_name") else ""
	return named if named != "" else "Container"


func _container_row(item: Dictionary) -> Button:
	var button := Button.new()
	button.text = _item_name(item)
	_describe(button, item)
	button.alignment = HORIZONTAL_ALIGNMENT_LEFT
	return button


func _note(text: String) -> Label:
	var l := Label.new()
	l.text = text
	return l


# Switches the container panel between what it holds and the pack to put from.
func set_put_mode(on: bool) -> void:
	_put_mode = on
	_seen_items = -1


func put_mode() -> bool:
	return _put_mode


func _on_put_toggled(on: bool) -> void:
	set_put_mode(on)


func _on_take(item: int) -> void:
	world.take_item(item)


func _on_put(item: int) -> void:
	world.put_item(item)


func _on_take_all() -> void:
	world.take_all()


func _on_close_container() -> void:
	world.close_container()


# ------------------------------------------------------------------- input ----

# Member and tab cycling run before the GUI (Tab is also the GUI's focus key). Shoulder
# buttons switch members and the triggers switch tabs; a controller's B goes back.
func _input(event: InputEvent) -> void:
	if not inventory_visible():
		return
	if event is InputEventKey and event.pressed and not event.echo:
		if KEYMAP.matches(event, KEYMAP.NEXT_PARTY_MEMBER):
			cycle_member(1)
		elif KEYMAP.matches(event, KEYMAP.INVENTORY_PREV_MEMBER):
			cycle_member(-1)
		elif event.shift_pressed and event.is_action(KEYMAP.NEXT_PARTY_MEMBER, false):
			# Shift with the next-member key goes back.
			cycle_member(-1)
		elif KEYMAP.matches(event, KEYMAP.INVENTORY_NEXT_TAB):
			cycle_tab(1)
		elif KEYMAP.matches(event, KEYMAP.INVENTORY_PREV_TAB):
			cycle_tab(-1)
		else:
			return
		get_viewport().set_input_as_handled()
	elif event is InputEventJoypadButton and event.pressed:
		# Y is the next member: LB / RB belong to the hub.
		if event.button_index == JOY_BUTTON_Y:
			cycle_member(1)
		elif event.button_index == JOY_BUTTON_B:
			_back()
		else:
			return
		get_viewport().set_input_as_handled()
	elif event is InputEventJoypadMotion:
		if event.axis == JOY_AXIS_TRIGGER_LEFT:
			if event.axis_value > 0.6 and not _trigger_left:
				cycle_tab(-1)
			_trigger_left = event.axis_value > 0.6
		elif event.axis == JOY_AXIS_TRIGGER_RIGHT:
			if event.axis_value > 0.6 and not _trigger_right:
				cycle_tab(1)
			_trigger_right = event.axis_value > 0.6
		else:
			return
		# The triggers are this screen's tabs: nothing else (the pad of the world) reacts to them.
		get_viewport().set_input_as_handled()


# Esc goes back (closes the card over the list first, else the screen) or closes the
# container panel (the core closes the container, and its closing script runs). The take-all key (R by default)
# takes everything and closes the container: two commands, applied in
# order at the next step.
# Keys come through `_unhandled_key_input` (the key handler of old, which tests call), the pad through `_unhandled_input`.
func _unhandled_key_input(event: InputEvent) -> void:
	_handle_unhandled(event)


func _unhandled_input(event: InputEvent) -> void:
	if not (event is InputEventKey):
		_handle_unhandled(event)


func _handle_unhandled(event: InputEvent) -> void:
	var pad_x: bool = event is InputEventJoypadButton and event.pressed and event.button_index == JOY_BUTTON_X
	if container_visible() and (pad_x or (event is InputEventKey and event.pressed and not event.echo \
			and KEYMAP.matches(event, KEYMAP.LOOT_TAKE_ALL))):
		world.take_all()
		world.close_container()
		get_viewport().set_input_as_handled()
		return
	if PAD_HUB.cancel(event) or (event is InputEventKey and event.pressed and not event.echo and KEYMAP.matches(event, KEYMAP.CLOSE_PANEL)):
		if inventory_visible():
			_back()
			get_viewport().set_input_as_handled()
		elif container_visible():
			world.close_container()
			get_viewport().set_input_as_handled()


func _party_actors_signature() -> String:
	var signature := ""
	for m in world.party_members():
		signature += "%d;" % int(m["actor"])
	return signature


func _focus_row(item: int) -> void:
	var b: Button = _rows.get(item)
	if b != null and is_instance_valid(b) and b.is_inside_tree() and inventory_visible():
		b.grab_focus()
