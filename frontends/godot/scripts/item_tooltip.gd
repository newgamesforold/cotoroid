# SPDX-License-Identifier: GPL-3.0-or-later
#
# The item hover tooltip and the shared lines of the item cards (inventory and store). Pure text
# builders (dictionaries in, BBCode out: the figures are the core's, nothing is decided here) and
# one styled panel the tiles show as their custom tooltip, in the interface kit's look instead of
# the default grey box. The adapter calls are guarded: `item_stats` gives the figures and property
# lines, `item_effects` (`{ok, lines}`) the "Effects when used" block, skipped when absent or not ok.
# The block is off for now (`SHOW_USE_EFFECTS`): the tooltip shows the whole
# description instead, and the world is not cloned on a hover (10-30 ms on real saves).
extends RefCounted

const UI := preload("res://scripts/ui_kit.gd")
const LOGIC := preload("res://scripts/inventory_logic.gd")

## The simulated "Effects when used" block (`item_effects`); off until the owner asks for it back.
const SHOW_USE_EFFECTS := false
## The main weapon slot: where a weapon is judged when nothing says otherwise.
const RIGHT_HAND := 4
const GOLD_HEX := "#ffcc5c"
const CYAN_HEX := "#66dbff"
const DIM_HEX := "#809cb8"
const WARN_HEX := "#ffb84d"


## BBCode-safe text (a "[" in game text must not open a tag).
static func escape(text: String) -> String:
	return text.replace("[", "[lb]")


## The whole description, tidied: no carriage returns or blank-line runs, no outer space.
static func full_description(text: String) -> String:
	var t := text.strip_edges().replace("\r", "")
	while t.contains("\n\n\n"):
		t = t.replace("\n\n\n", "\n\n")
	return t


## The "Effects when used" block (empty text for no lines).
static func effects_bbcode(lines: Array) -> String:
	if lines.is_empty():
		return ""
	var out: Array[String] = ["[color=%s]EFFECTS WHEN USED[/color]" % CYAN_HEX]
	for l in lines:
		out.append("[color=%s]-[/color] %s" % [DIM_HEX, escape(String(l))])
	return "\n".join(out)


## The card's figure block: the stat rows against `other` (the worn item; {} for none), the
## property lines and the effect lines. Empty when the core gave nothing.
static func card_bbcode(stats: Dictionary, other: Dictionary, other_name: String, effect_lines: Array) -> String:
	var parts: Array[String] = []
	if bool(stats.get("ok", false)):
		var block := LOGIC.stats_bbcode(LOGIC.stat_rows(stats, other), stats.get("properties", []), other_name,
				other.get("properties", []) if other_name != "" else null,
				stats.get("property_signs", []), other.get("property_signs", []))
		if block != "":
			parts.append(block)
	var fx := effects_bbcode(effect_lines)
	if fx != "":
		parts.append(fx)
	return "\n\n".join(parts)


## The warning line of a body item for member `actor`: the Force powers it knows that the item's
## armour would block (the core decides which; empty for robes and everything else). "" for none.
static func armour_blocks_bbcode(world, actor: int, entry: Dictionary) -> String:
	if world == null or actor < 0 or not world.has_method("powers_blocked_by_armour"):
		return ""
	var names: PackedStringArray = world.powers_blocked_by_armour(actor, int(entry.get("base_item", -1)))
	if names.is_empty():
		return ""
	var text := "Blocks Force powers: %s" % ", ".join(names)
	if text.length() > 70:
		text = "Blocks %d Force powers" % names.size()
	return "[color=%s]%s[/color]" % [WARN_HEX, escape(text)]


## The whole tooltip: name, type line, figures, effects, the description and a note.
## `entry` is the item row (name, tag, stack, description ...).
static func tooltip_bbcode(entry: Dictionary, stats: Dictionary, other: Dictionary, other_name: String,
		effect_lines: Array, note := "") -> String:
	var parts: Array[String] = []
	parts.append("[b][color=%s]%s[/color][/b]\n[color=%s]%s[/color]" % [
			GOLD_HEX, escape(LOGIC.row_text(entry)), CYAN_HEX, escape(LOGIC.type_line(entry).to_upper())])
	var figures := card_bbcode(stats, other, other_name, effect_lines)
	if figures != "":
		parts.append(figures)
	var desc := full_description(String(entry.get("description", "")))
	if desc != "":
		parts.append("[color=#c8d8e8]%s[/color]" % escape(desc))
	if note != "":
		parts.append("[color=%s]%s[/color]" % [WARN_HEX, escape(note)])
	return "\n\n".join(parts)


# ------------------------------------------------------------- adapter reads ----

## The effect lines of an item from the adapter (empty while the block is off, or when the call is
## missing or not ok).
static func effect_lines(world, item: int) -> Array:
	if not SHOW_USE_EFFECTS or world == null or not world.has_method("item_effects"):
		return []
	var r: Dictionary = world.item_effects(item)
	if not bool(r.get("ok", false)):
		return []
	return Array(r.get("lines", []))


## Everything a card or tooltip needs for `entry`, compared with `worn` (the item row worn in the
## slot it would go to; {} for none): {stats, other, other_name, effects}. With a member `actor` a
## weapon's figures carry its whole damage in that member's hand (`stats["total"]`).
static func gather(world, entry: Dictionary, worn: Dictionary = {}, actor := -1) -> Dictionary:
	var out := {"stats": {}, "other": {}, "other_name": "", "effects": []}
	if world == null or entry.is_empty():
		return out
	var item := int(entry["item"])
	if world.has_method("item_stats"):
		out["stats"] = world.item_stats(item)
		_add_total(world, out["stats"], actor, item, int(entry.get("slot", worn.get("slot", RIGHT_HAND))))
	out["effects"] = effect_lines(world, item)
	var stats: Dictionary = out["stats"]
	if bool(stats.get("ok", false)) and not worn.is_empty() and int(worn["item"]) != item and world.has_method("item_stats"):
		var other: Dictionary = world.item_stats(int(worn["item"]))
		_add_total(world, other, actor, int(worn["item"]), int(worn.get("slot", RIGHT_HAND)))
		out["other"] = other
		if String(other.get("kind", "")) == String(stats.get("kind", "item")):
			out["other_name"] = LOGIC.item_name(worn)
	return out


static func _add_total(world, stats: Dictionary, actor: int, item: int, slot: int) -> void:
	if actor >= 0 and String(stats.get("kind", "")) == "weapon" and world.has_method("weapon_total"):
		stats["total"] = world.weapon_total(actor, item, slot)


## The tooltip text of `entry` read from the adapter now.
static func tooltip_for(world, entry: Dictionary, worn: Dictionary = {}, note := "", actor := -1) -> String:
	var g := gather(world, entry, worn, actor)
	return tooltip_bbcode(entry, g["stats"], g["other"], g["other_name"], g["effects"], note)


# ------------------------------------------------------------------- panel ----

## What a control's `_make_custom_tooltip` returns: the panel for the text `tip` builds, or for
## `for_text` (the plain fallback) when it builds none. Null without a builder: the default tooltip.
static func panel_for(tip: Callable, for_text: String) -> Control:
	if not tip.is_valid():
		return null
	var bb := String(tip.call())
	if bb == "":
		bb = escape(for_text)
	return make_panel(bb)


## The styled tooltip control for `bbcode`.
static func make_panel(bbcode: String) -> Control:
	var panel := PanelContainer.new()
	UI.frame(panel, Color(UI.PANEL, 0.97), UI.CYAN, 1.0, 0.5, 0.8)
	var label := RichTextLabel.new()
	label.bbcode_enabled = true
	label.fit_content = true
	label.scroll_active = false
	label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	# 22 units wide, never wider than the window less a margin (the popup itself is kept on screen).
	var wide := UI.u * 22.0
	var tree := Engine.get_main_loop() as SceneTree
	if tree != null and tree.root != null:
		wide = minf(wide, maxf(tree.root.get_visible_rect().size.x - UI.u * 4.0, UI.u * 8.0))
	label.custom_minimum_size = Vector2(wide, 0.0)
	var px := maxi(int(UI.u * 0.95), UI.MIN_TEXT)
	label.add_theme_font_override("normal_font", UI.font(500.0))
	label.add_theme_font_override("bold_font", UI.font(700.0))
	label.add_theme_font_size_override("normal_font_size", px)
	label.add_theme_font_size_override("bold_font_size", px)
	label.add_theme_color_override("default_color", UI.TEXT)
	label.text = bbcode
	panel.add_child(label)
	return panel
