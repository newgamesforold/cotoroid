# SPDX-License-Identifier: GPL-3.0-or-later
#
# A row of effect icons: the lasting effects on a creature, one icon per effect GROUP (a power's
# several effects, a link's, or one effect alone), from `world.active_effects(index)` (the core
# groups and sorts them: shields first, then harms, then buffs). Used on the party frames (6 slots),
# the Character Sheet (10) and, listed in full, by the hold-Alt panel (effects_panel.gd).
# The strip only draws; nothing here decides an outcome. Built with the UI kit (scripts/ui_kit.gd):
# a cut-corner frame per icon, tinted green for a benefit (`good`) and red for a harm; a small
# corner number (the shield points left, or the seconds left once under ten); a see-through
# turning shade over the part of a timed effect's time gone (effect_sweep.gd); a short category
# glyph where the group has no picture; a "?" frame for an effect nothing could name; "+N" for
# groups with no slot (never dropped without a word). The tooltip is rich, in the look of the
# action tooltips (action_tooltip.gd).
#
# The older per-icon list (`world.effect_icons()` rows through `arrange`) still draws: a row with
# no `key` is read as a bare icon.
extends HFlowContainer

const UI := preload("res://scripts/ui_kit.gd")
const AT := preload("res://scripts/action_tooltip.gd")
const TIP := preload("res://scripts/item_tooltip.gd")
const SWEEP := preload("res://scripts/effect_sweep.gd")

const MAX_SLOTS := 10
const SLOT_SIZE := 1.6      # in units (_u)
## Under this many seconds left a temporary effect shows its countdown on the icon.
const COUNTDOWN_SECONDS := 10

## The short mark drawn for a group with no picture, by the core's `glyph` category.
const GLYPHS := {
	"shield": "Sh", "stasis": "St", "stun": "Sn", "sleep": "Zz", "force_held": "Hd", "fear": "Fr",
	"confused": "?!", "poison": "Ps", "rooted": "Rt", "slow": "Sl", "haste": "Hs", "static": "Es",
	"weakened": "Wk", "strengthened": "+", "immune": "Im", "heal": "Hl", "concealed": "Cn", "other": "*",
}


## One icon frame. Its tooltip is the rich panel for `tip` (BBCode); `tooltip_text` stays the plain
## name so the frame is hoverable and a headless test can read it.
class Slot extends PanelContainer:
	var tip := ""

	func _make_custom_tooltip(_for_text: String) -> Object:
		if tip == "":
			return null
		return TIP.make_panel(tip)


var _u := 16.0
var _seen_u := -1
var _max := MAX_SLOTS
var _slots: Array = []       # [Slot, TextureRect, Label (? or glyph), Label (corner number), sweep]
var _more: Label
var _pictures: Dictionary    # shared path -> texture cache (the HUD's)
var shown := 0               # icons drawn at the last update
var overflow := 0            # icons the strip had no slot for
var overflow_flag := false   # more icons than slots
var unresolved := 0          # icons drawn as "?" for want of a table row or a picture


func setup(u: float, pictures: Dictionary, max_slots := MAX_SLOTS) -> void:
	_u = u
	_pictures = pictures
	_max = maxi(max_slots, 1)
	name = "EffectIcons"
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	for n in _max:
		var frame := Slot.new()
		frame.name = "Slot%d" % n
		frame.mouse_filter = Control.MOUSE_FILTER_PASS
		frame.visible = false
		var tex := TextureRect.new()
		tex.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		tex.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
		tex.mouse_filter = Control.MOUSE_FILTER_IGNORE
		frame.add_child(tex)
		var unknown := Label.new()
		unknown.add_theme_color_override("font_color", UI.DIM)
		unknown.text = "?"
		unknown.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
		unknown.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
		unknown.mouse_filter = Control.MOUSE_FILTER_IGNORE
		unknown.visible = false
		frame.add_child(unknown)
		var sweep: Control = SWEEP.new()
		sweep.name = "Sweep"
		sweep.visible = false
		frame.add_child(sweep)
		var badge := Label.new()
		badge.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
		badge.vertical_alignment = VERTICAL_ALIGNMENT_BOTTOM
		badge.mouse_filter = Control.MOUSE_FILTER_IGNORE
		badge.visible = false
		frame.add_child(badge)
		add_child(frame)
		_slots.append([frame, tex, unknown, badge, sweep])
	_more = Label.new()
	_more.add_theme_color_override("font_color", UI.DIM)
	_more.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_more.visible = false
	add_child(_more)
	visible = false
	_restyle()


## Sizes follow the kit's unit: the strip is restyled whenever its theme changes (a new window size or
## Interface scale).
func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED and _more != null and UI.u != _seen_u:
		_restyle()


func _restyle() -> void:
	_seen_u = UI.u
	_u = float(UI.u)
	add_theme_constant_override("h_separation", int(_u * 0.2))
	add_theme_constant_override("v_separation", int(_u * 0.2))
	for slot in _slots:
		(slot[0] as Control).custom_minimum_size = Vector2(_u * SLOT_SIZE, _u * SLOT_SIZE)
		UI.styled(slot[2], maxi(int(_u * 0.8), UI.MIN_TEXT), 600.0, UI.DIM)
		UI.styled(slot[3], maxi(int(_u * 0.6), UI.MIN_TEXT), 700.0, UI.TEXT)
		(slot[3] as Label).add_theme_color_override("font_outline_color", Color(0, 0, 0, 0.95))
		(slot[3] as Label).add_theme_constant_override("outline_size", maxi(int(_u * 0.15), 2))
	UI.styled(_more, maxi(int(_u * 0.65), UI.MIN_TEXT), 500.0, UI.DIM)
	for slot in _slots:
		var line: Color = (slot[0] as Control).get_meta("line", UI.OK)
		(slot[0] as Control).add_theme_stylebox_override("panel", UI.box(Color(0.03, 0.07, 0.11, 0.85), line, 1.0, _u * 0.25, int(_u * 0.08)))


# ---------------------------------------------------------------- pure helpers ----

## The icons of one member from the older per-icon list: the same icon once (an effect that lasts
## longer wins), ascending by priority, ties by icon number. `list` is
## `world.effect_icons()`'s entries for that member.
static func arrange(list: Array) -> Array:
	var best := {}
	for v in list:
		if not v is Dictionary:
			continue
		var icon := int(v.get("icon", -1))
		var left := 1 << 40 if bool(v.get("permanent", false)) else int(v.get("ticks_left", 0))
		if not best.has(icon) or left > int(best[icon].get("_left", 0)):
			var kept: Dictionary = (v as Dictionary).duplicate()
			kept["_left"] = left
			best[icon] = kept
	var out: Array = best.values()
	out.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
		if int(a.get("priority", 0)) != int(b.get("priority", 0)):
			return int(a.get("priority", 0)) < int(b.get("priority", 0))
		return int(a.get("icon", 0)) < int(b.get("icon", 0)))
	return out


## A readable name for an effecticon.2da label: its group prefix off, the words in sentence case.
static func title_of(label: String) -> String:
	var text := label
	for prefix in ["FORCE_POWER_", "ITEM_ABILITY_", "DROID_ITEM_"]:
		if text.begins_with(prefix):
			text = text.substr(prefix.length())
			break
	var words := text.to_lower().split("_", false)
	if words.is_empty():
		return label
	var sentence := " ".join(words)
	return sentence.substr(0, 1).to_upper() + sentence.substr(1)


## True for a row of `world.active_effects()` (it has a `key`), false for an older per-icon row.
static func is_group(v: Dictionary) -> bool:
	return v.has("key")


## The groups to show: `permanent` ones dropped when `with_permanent` is false (party frames).
static func filter_groups(groups: Array, with_permanent: bool) -> Array:
	var out: Array = []
	for v in groups:
		if v is Dictionary and (with_permanent or not bool(v.get("permanent", false))):
			out.append(v)
	return out


## The whole seconds left of a temporary group (rounded up); -1 for a permanent one.
static func seconds_left(v: Dictionary) -> int:
	if bool(v.get("permanent", false)):
		return -1
	return int(ceil(float(int(v.get("ticks_left", 0))) / 60.0))


## The short text for the icon's corner: the shield points left, else the seconds left when under
## ten; "" for neither.
static func badge_text(v: Dictionary) -> String:
	var shield := int(v.get("shield_left", -1))
	if shield >= 0:
		return str(shield)
	var s := seconds_left(v)
	if s >= 0 and int(v.get("ticks_left", 0)) > 0 and s < COUNTDOWN_SECONDS:
		return str(s)
	return ""


## The mark drawn for a group with no picture.
static func glyph_text(glyph: String) -> String:
	return String(GLYPHS.get(glyph, GLYPHS["other"]))


## "Permanent", or the time left ("8 s left", "1 min 5 s left").
static func time_text(v: Dictionary) -> String:
	var s := seconds_left(v)
	if s < 0:
		return "Permanent"
	if s >= 60:
		return "%d min %d s left" % [floori(s / 60.0), s % 60]
	return "%d s left" % s


## The shield line ("18 shield points left", "18 of 30 shield points left"); "" with no shield.
static func shield_text(v: Dictionary) -> String:
	var left := int(v.get("shield_left", -1))
	if left < 0:
		return ""
	var maxv := int(v.get("shield_max", -1))
	if maxv >= 0:
		return "%d of %d shield points left" % [left, maxv]
	return "%d shield points left" % left


## The lines of a group as one text, one per line.
static func lines_text(v: Dictionary) -> String:
	var parts := PackedStringArray()
	for l in v.get("lines", PackedStringArray()):
		parts.append(str(l))
	return "\n".join(parts)


## The tooltip of a group: name, its lines, the time left or Permanent, the shield points.
static func tip_bbcode(v: Dictionary) -> String:
	return AT.bbcode(str(v.get("name", "Effect")), time_text(v), lines_text(v), shield_text(v))


## What changes the strip's drawing: the key, the seconds bucket and the shield of each group.
## Fine seconds under ten, 5-second buckets above, permanent as -1.
static func signature(groups: Array) -> String:
	var parts := PackedStringArray()
	for v in groups:
		if not v is Dictionary:
			continue
		var s := seconds_left(v)
		var bucket := s if s < COUNTDOWN_SECONDS else floori(s / 5.0) + COUNTDOWN_SECONDS
		parts.append("%s:%d:%d" % [str(v.get("key", "")), bucket, int(v.get("shield_left", -1))])
	return ",".join(parts)


# ---------------------------------------------------------------------- drawing ----

## Shows `list`: groups of `world.active_effects()`, or an older per-icon list (see `arrange`).
func show_icons(list: Array) -> void:
	shown = 0
	overflow = 0
	unresolved = 0
	for n in _max:
		var slot: Array = _slots[n]
		var frame: Slot = slot[0]
		if n >= list.size():
			frame.visible = false
			continue
		var v: Dictionary = list[n]
		var group := is_group(v)
		var tex: Texture2D = UI.picture(str(v.get("path", "")), _pictures)
		(slot[1] as TextureRect).texture = tex
		var mark: Label = slot[2]
		var glyph := str(v.get("glyph", "")) if group else ""
		mark.visible = tex == null
		mark.text = glyph_text(glyph) if glyph != "" else "?"
		if tex == null and glyph == "":
			unresolved += 1
		(slot[4] as Control).call("set_gone", SWEEP.gone_of(v) if group else -1.0)
		var badge: Label = slot[3]
		var badge_str := badge_text(v) if group else ""
		badge.text = badge_str
		badge.visible = badge_str != ""
		var good := bool(v.get("good", false))
		var line := UI.OK if good else UI.ERROR
		if not bool(v.get("known", true)):
			line = UI.DIM
		frame.set_meta("line", line)
		frame.add_theme_stylebox_override("panel", UI.box(Color(0.03, 0.07, 0.11, 0.85), line, 1.0, _u * 0.25, int(_u * 0.08)))
		if group:
			frame.tooltip_text = str(v.get("name", "Effect"))
			frame.tip = tip_bbcode(v)
		else:
			frame.tooltip_text = _tip(v)
			frame.tip = ""
		frame.visible = true
		shown += 1
	overflow = maxi(list.size() - _max, 0)
	overflow_flag = overflow > 0
	_more.visible = overflow > 0
	_more.text = "+%d" % overflow
	visible = shown > 0


## Moves each shown icon's time sweep on to `groups` (the list last shown, in the same order: a
## changed list changes the signature, and the caller shows it first). Cheap enough for every frame.
func update_times(groups: Array) -> void:
	for n in mini(shown, groups.size()):
		var v = groups[n]
		if v is Dictionary and is_group(v):
			(_slots[n][4] as Control).call("set_gone", SWEEP.gone_of(v))


func _tip(v: Dictionary) -> String:
	if not bool(v.get("known", true)):
		return "Effect icon %d (not in effecticon.2da)" % int(v.get("icon", -1))
	var text := title_of(str(v.get("label", "")))
	if text == "":
		text = "Effect icon %d" % int(v.get("icon", -1))
	if not bool(v.get("permanent", false)) and int(v.get("ticks_left", 0)) > 0:
		text += "  (%d s)" % int(ceil(float(v.get("ticks_left", 0)) / 60.0))
	return text
