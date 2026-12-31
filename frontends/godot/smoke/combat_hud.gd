# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the combat HUD (ADR-0047, scripts/combat_hud.gd and its helpers): a stub
# world stands in for CotoroidWorld with synthetic data and records the commands. It checks
# that the HUD loads and draws a frame for each party member, updates from the data, hides when
# V, B, G, H quick slots by group (healing, stims, grenades, shields), defaults, hover row; # no party member is in combat and during a conversation or with a panel open, that keys route
# to the right command (bar keys act on a hovered or selected hostile as orders, or arm the
# slot and the next click is the target; Shift appends an attack; Backspace and Shift+Backspace
# clear orders; V, B and G use quick items, friendly ones free), that the bar never reshuffles
# in a fight, that a refused free item says why, that auto-next sends an ordinary attack only
# when its setting is on and only at a hostile in the leader's line of sight, that the Takes an action
# item setting makes friendly items orders in a fight, and that no key clashes in either key preset. Prints COMBAT_HUD_OK.
extends Node

const UI := preload("res://scripts/ui_kit.gd")
const HUD := preload("res://scripts/combat_hud.gd")
const MARKERS := preload("res://scripts/combat_markers.gd")
const ACTIONS_PANEL := preload("res://scripts/actions_panel.gd")
const KEYMAP := preload("res://scripts/keymap.gd")
const SETTINGS := preload("res://scripts/settings.gd")
const TARGETS := preload("res://scripts/combat_targets.gd")
const CONTROL_STYLE := preload("res://scripts/control_style.gd")

# The bar's stored layouts go to a scratch file, never the real one.
const TEMP_BARS := "user://combat_hud_smoke_bars.cfg"

var _failures := 0


class StubWorld extends Node:
	var paused := false
	var weapons_drawn := false
	var area_asked := 0
	var rows: Array = []
	var faces := {}
	var modes: Array = []
	var powers: Array = []
	var quick: Array = []
	var droid_leader := false
	var pack: Array = []
	var hostiles :={3: true, 4: true, 5: true}
	var dead := {}
	var calls: Array = []
	var next_id := 1
	var outcomes := {}
	var reasons := {}
	var notices: Array = []
	var talking := false
	var preview := {}
	## The combat hint the stub answers with (ADR-0047 am. 4), in the adapter's shape.
	var hint := {"ok": true, "verdict": "full", "text": "", "reasons": [], "better": {}}
	var tick_now := 100
	## Entities the leader has no line of sight to (the core's answer in the real world).
	var unseen := {}
	## Hostiles that have not joined the fight (`in_combat` false in `hp_bars`).
	var calm := {}

	func set_weapons_drawn(drawn: bool) -> void:
		weapons_drawn = drawn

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
				out.append({"index": i, "hp": 10, "max_hp": 20, "in_combat": not calm.get(i, false), "shows": true})
		return out

	func attack_modes() -> Array:
		return modes

	## Synthetic descriptions for the bar's hover text (action_tooltip.gd).
	func feat_description(row: int) -> String:
		return "Feat text %d" % row

	func power_description(spell: int) -> String:
		return "Power text %d" % spell

	func leader_powers() -> Array:
		return powers

	func leader_weapon_icon() -> String:
		return ""

	## The effects with a SetEffectIcon number (C8), as the adapter lists them.
	var icons: Array = []

	## The effect groups of `world.active_effects` (already sorted by the core), by creature.
	var groups: Dictionary = {}

	func active_effects(index: int) -> Array:
		return groups.get(index, [])

	func effect_icons() -> Array:
		return icons

	func member_portrait(entity: int) -> Variant:
		return faces.get(entity, "")

	func power_icon(_spell: int) -> String:
		return ""

	func item_icon(_item: int) -> String:
		return ""

	func in_line_of_sight(index: int) -> bool:
		return not unseen.get(index, false)

	func quickbar() -> Array:
		return quick

	var in_pack: Array = []
	var laid: Array = []

	func mines() -> Array:
		return in_pack

	func lay_mine(item: int) -> int:
		laid.append(item)
		return 900 + laid.size()

	func leader_is_droid() -> bool:
		return droid_leader

	# The adapter's serial moves when anything held changes: here, when the test edits the
	# quickbar or the pack.
	func item_serial() -> int:
		return hash(str(quick) + str(pack))

	func leader_index() -> int:
		return 0

	func party_pack() -> Array:
		return pack

	func item_stats(_item: int) -> Dictionary:
		return {"ok": true, "kind": "item", "properties": ["Dexterity: +4"]}

	func attack_preview(target: int, mode: String) -> Dictionary:
		calls.append(["preview", target, mode])
		return preview

	func attack_effectiveness(target: int, use: Dictionary) -> Dictionary:
		calls.append(["hint", target, use.duplicate()])
		return hint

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
		return paused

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

	func use_item_at_queued(item: int, point: Vector3, queue: String) -> int:
		return _record(["use_item_at_queued", item, point, queue])

	func pick(_origin: Vector3, _direction: Vector3) -> Variant:
		return Vector3(1, 0, 2)

	func power_area(_power: int) -> Dictionary:
		area_asked += 1
		return {"radius": 4.0, "on_caster": false}

	## Whom a throw would hit (world.struck_at), and what it was last asked.
	var struck: Array = []
	var struck_asked: Array = []

	func struck_at(power: int, point: Vector3, radius: float) -> PackedInt32Array:
		struck_asked = [power, point, radius]
		return PackedInt32Array(struck)

	func clear_orders(actor: int, action: int) -> int:
		return _record(["clear_orders", actor, action])

	## The leader's stealth toggle (world.leader_stealth); {} plays an adapter without it.
	var stealth := {}

	func leader_stealth() -> Dictionary:
		return stealth

	func use_skill(skill: int, target: int) -> int:
		return _record(["use_skill", skill, target])

	func skill_icon(_skill: int) -> String:
		return ""


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("combat_hud FAIL: %s" % what)


func _key(code: Key, shift := false) -> InputEventKey:
	var ev := InputEventKey.new()
	ev.keycode = code
	ev.pressed = true
	ev.shift_pressed = shift
	return ev


func _member(entity: int, leader: bool, tag: String, hp: int, in_combat: bool) -> Dictionary:
	return {"entity": entity, "leader": leader, "player": entity == 0, "alive": hp > 0, "tag": tag, "hp": hp,
		"max_hp": 40, "fp": 12, "max_fp": 20, "in_combat": in_combat, "current": {}, "has_round": false,
		"round_start": 0, "round_hit": 0, "round_visual_end": -1, "round_end": 0, "orders": [], "next_free_item": -1, "tick": 100}


func _action(id: int, kind: String, target: int, mode := "", power := -1, item := -1) -> Dictionary:
	return {"action": id, "kind": kind, "target": target, "power": power, "mode": mode, "item": item}


func _ready() -> void:
	KEYMAP.install()
	_check(bool(SETTINGS.defaults()[SETTINGS.COMBAT_AUTO_NEXT]), "auto-next is on by default")
	SETTINGS.set_value(SETTINGS.COMBAT_AUTO_NEXT, false)
	var world := StubWorld.new()
	add_child(world)
	world.rows = [_member(0, true, "", 30, false), _member(1, false, "ally_a", 25, false), _member(2, false, "ally_b", 40, false)]
	world.modes = [
		{"mode": "flurry", "rank": 1, "fits": true, "ranged": false, "feat": 11},
		{"mode": "rapid-shot", "rank": 1, "fits": false, "ranged": true, "feat": 30},
	]
	world.powers = [
		{"spell": 20, "label": "Stun", "cost": 5, "range_mm": 10000, "hostile": true, "affordable": true},
		{"spell": 11, "label": "Heal", "cost": 4, "range_mm": -1, "hostile": false, "affordable": true},
	]
	world.quick = [
		{"base_item": 1, "power": 3, "count": 4, "item": 41, "hostile": false, "thrown": false, "group": "healing", "name": "Pack A", "icon": ""},
		{"base_item": 2, "power": 4, "count": 2, "item": 42, "hostile": false, "thrown": false, "group": "stims", "name": "Pack B", "icon": ""},
		{"base_item": 3, "power": 5, "count": 3, "item": 143, "hostile": true, "thrown": true, "group": "grenades", "name": "Bang", "icon": ""},
	]
	world.preview = {"ok": true, "hit_percent": 78, "damage_min": 6, "damage_max": 14, "attacks": 2, "critical_percent": 5,
		"terms": [{"kind": "attack", "source": "Base attack bonus", "value": 5}, {"kind": "defence", "source": "Armour", "value": 12}]}

	var camera := Camera3D.new()
	add_child(camera)
	camera.position = Vector3(0, 2, 5)
	camera.current = true
	var holders := {}
	for pair in [[3, Vector3(0, 0, 0)], [4, Vector3(0, 0, -3)], [5, Vector3(0, 0, 40)]]:
		var node := Node3D.new()
		add_child(node)
		node.position = pair[1]
		holders[pair[0]] = node

	var actions: Node = ACTIONS_PANEL.new()
	add_child(actions)
	actions.setup(world)
	var hud: CanvasLayer = HUD.new()
	add_child(hud)
	hud.setup(world)
	hud.bar.path = TEMP_BARS
	hud.camera = camera
	hud.actions = actions
	var state := {"hover": -1, "blocked": false}
	hud.node_of = func(i: int) -> Node3D: return holders.get(i)
	hud.hovered_of = func() -> int: return state["hover"]
	hud.blocked_of = func() -> bool: return state["blocked"]
	actions.commands.notice = Callable(hud, "show_notice")

	# Loads and draws a frame for each member; out of combat the bar, strip and panel are hidden.
	hud.update(0.1)
	_check(hud.hud_visible(), "the HUD shows in play")
	_check(hud.frame_names() == ["Player", "ally_a", "ally_b"], "a frame for each member: %s" % [hud.frame_names()])
	_check(not hud.bar_visible(), "the bar is faded out of combat")
	_check(hud._quick_buttons.size() == 3, "the quick items show out of combat: %d" % hud._quick_buttons.size())

	# Updates with the data: health, orders and the current action on the leader's frame.
	world.rows[0]["hp"] = 21
	world.rows[0]["in_combat"] = true
	world.rows[0]["current"] = _action(7, "attack", 3)
	world.rows[0]["orders"] = [_action(8, "attack", 3, "flurry"), _action(9, "cast", 4, "", 20)]
	world.rows[0]["has_round"] = true
	world.rows[0]["round_start"] = 90
	world.rows[0]["round_end"] = 109
	hud.update(0.5)
	hud.update(0.5)
	_check(hud.bar_visible(), "the bar shows in combat")
	_check(hud._frames[0]["panel"].find_child("Portrait", true, false) == null, "a member with no portrait has no picture")
	var face := ImageTexture.create_from_image(Image.create(4, 4, false, Image.FORMAT_RGBA8))
	world.faces[int(world.rows[0]["entity"])] = face
	hud._build_frames()
	_check(hud._frames[0]["panel"].find_child("Portrait", true, false) != null, "a member with a portrait shows it")
	world.faces.clear()
	hud._build_frames()
	hud.update(0.5)
	var tab := UI.with_picture(UI.tab("Name", func() -> void: pass), face)
	add_child(tab)
	_check(tab.custom_minimum_size.x > tab.get_combined_minimum_size().x * 0.5, "a tab with a picture makes room for it")
	tab.queue_free()
	_check(hud._frames[0]["hp"].text == "21/40", "the frame shows health: %s" % hud._frames[0]["hp"].text)
	_check(hud._frames[0]["fp"].text == "Force 12/20", "and Force points")
	_check(hud._frames[0]["act"].text == "Attack on foe3", "and the current action: %s" % hud._frames[0]["act"].text)
	_check(hud._frames[0]["chips"][0].text.begins_with("2 Flurry") and hud._frames[0]["chips"][1].text.begins_with("3 Stun"), "and the queued orders")
	_check(hud._frames[0]["chips"][2].visible == false, "an unused chip stays hidden")
	_check(hud._frames[0]["chips"][0].get_theme_stylebox("normal").get_minimum_size() == Vector2.ZERO, "a chip keeps no margin, so its picture has room")
	# The strip is drawn on the Character Sheet and, under the setting, the party frames;
	# the older per-icon list still draws (scripts/effect_icon_strip.gd): ascending priority
	# The same icon once, a picture or a "?" frame, at most ten with an overflow flag.
	_check(hud._frames[0].has("effects") and not hud._frames[0]["effects"].visible, "a party frame has an effect strip, empty while nothing is on the member")
	var lead := int(world.rows[0]["entity"])
	var pic_path := ProjectSettings.globalize_path("user://combat_hud_smoke_icon.png")
	var pic := Image.create_empty(4, 4, false, Image.FORMAT_RGBA8)
	pic.fill(Color(1, 0, 0, 1))
	pic.save_png(pic_path)
	world.icons = [
		{"index": lead, "icon": 12, "effect": 1, "permanent": true, "ticks_left": 0, "known": true, "label": "FORCE_POWER_FORCE_SHIELD", "path": pic_path, "good": true, "priority": 192},
		{"index": lead, "icon": 3, "effect": 2, "permanent": false, "ticks_left": 120, "known": true, "label": "FORCE_POWER_CHOKE", "path": "", "good": false, "priority": 31},
		{"index": lead, "icon": 12, "effect": 3, "permanent": false, "ticks_left": 60, "known": true, "label": "FORCE_POWER_FORCE_SHIELD", "path": pic_path, "good": true, "priority": 192},
		{"index": lead, "icon": 999, "effect": 4, "permanent": true, "ticks_left": 0, "known": false, "label": "", "path": "", "good": false, "priority": 0},
	]
	var strip0: Node = preload("res://scripts/effect_icon_strip.gd").new()
	strip0.setup(16.0, {})
	add_child(strip0)
	var by_member: Array = world.icons.filter(func(v: Dictionary) -> bool: return int(v["index"]) == lead)
	strip0.show_icons(strip0.get_script().arrange(by_member))
	_check(strip0.visible and strip0.shown == 3, "three distinct icons drawn, the repeat once (%d)" % strip0.shown)
	var slots: Array = strip0.get_children().filter(func(c: Node) -> bool: return c is PanelContainer and c.visible)
	_check(slots[0].tooltip_text.contains("999"), "the lowest priority number first, an icon the table lacks says so: %s" % slots[0].tooltip_text)
	_check((slots[2].get_child(0) as TextureRect).texture != null, "the highest priority number last, with its picture")
	_check(slots[2].tooltip_text == "Force shield", "named from the table label: %s" % slots[2].tooltip_text)
	_check((slots[1].get_child(1) as Label).visible and slots[1].tooltip_text.begins_with("Choke"), "an icon with no picture is a ? frame with its name: %s" % slots[1].tooltip_text)
	_check(strip0.unresolved == 2, "the two without a picture are counted (%d)" % strip0.unresolved)
	var crowd: Array = []
	for n in 9:
		crowd.append({"index": lead, "icon": 10 + n, "effect": 10 + n, "permanent": true, "ticks_left": 0, "known": true, "label": "FORCE_POWER_X", "path": pic_path, "good": true, "priority": n})
	world.icons = crowd
	strip0.show_icons(strip0.get_script().arrange(world.icons))
	_check(strip0.shown == 9 and strip0.overflow == 0 and not strip0.overflow_flag, "nine icons all fit")
	crowd.append({"index": lead, "icon": 40, "effect": 40, "permanent": true, "ticks_left": 0, "known": true, "label": "FORCE_POWER_X", "path": pic_path, "good": true, "priority": 40})
	crowd.append({"index": lead, "icon": 41, "effect": 41, "permanent": true, "ticks_left": 0, "known": true, "label": "FORCE_POWER_X", "path": pic_path, "good": true, "priority": 41})
	strip0.show_icons(strip0.get_script().arrange(crowd))
	_check(strip0.shown == 10 and strip0.overflow == 1 and strip0.overflow_flag and strip0._more.text == "+1", "more than ten: the rest is counted, flagged and shown as +1")
	strip0.show_icons([])
	_check(not strip0.visible, "and the strip goes when the effects do")
	strip0.queue_free()
	world.icons = []
	# Active effect groups (world.active_effects): the pure helpers, a strip of six, and the party frame.
	var strip_cls = preload("res://scripts/effect_icon_strip.gd")
	var shield_g := {"key": "s:7", "spell_id": 7, "name": "Energy shield", "glyph": "shield", "path": "", "good": true, "permanent": false, "ticks_left": 1800, "shield_left": 18, "shield_max": 30, "lines": PackedStringArray(["Absorbs 18 more damage"])}
	var poison_g := {"key": "e:5", "spell_id": -1, "name": "Poisoned", "glyph": "poison", "path": "", "good": false, "permanent": false, "ticks_left": 301, "shield_left": -1, "shield_max": -1, "lines": PackedStringArray(["Poisoned"])}
	var perm_g := {"key": "e:9", "spell_id": -1, "name": "Strength +2", "glyph": "strengthened", "path": "", "good": true, "permanent": true, "ticks_left": 0, "shield_left": -1, "shield_max": -1, "lines": PackedStringArray(["+2 Strength"])}
	_check(strip_cls.badge_text(shield_g) == "18", "a shield shows its points in the corner")
	poison_g["ticks_left"] = 1800
	_check(strip_cls.badge_text(poison_g) == "", "ten seconds or more left shows no countdown")
	poison_g["ticks_left"] = 541
	_check(strip_cls.badge_text(poison_g) == "", "ten seconds is the edge")
	poison_g["ticks_left"] = 539
	_check(strip_cls.badge_text(poison_g) == "9", "under ten seconds shows the seconds left, rounded up: %s" % strip_cls.badge_text(poison_g))
	_check(strip_cls.badge_text(perm_g) == "", "a permanent effect has no number")
	_check(strip_cls.time_text(perm_g) == "Permanent" and strip_cls.time_text(poison_g) == "9 s left", "time text")
	_check(strip_cls.shield_text(shield_g) == "18 of 30 shield points left", "shield text with its start: %s" % strip_cls.shield_text(shield_g))
	shield_g["shield_max"] = -1
	_check(strip_cls.shield_text(shield_g) == "18 shield points left" and strip_cls.shield_text(perm_g) == "", "shield text without a start, none without a shield")
	_check(strip_cls.filter_groups([shield_g, perm_g], false).size() == 1 and strip_cls.filter_groups([shield_g, perm_g], true).size() == 2, "the party frame drops permanent groups, the sheet keeps them")
	var sig_a: String = strip_cls.signature([shield_g, poison_g])
	poison_g["ticks_left"] = 470
	_check(strip_cls.signature([shield_g, poison_g]) != sig_a, "a second ticking under ten changes the signature")
	var long_g := poison_g.duplicate()
	long_g["ticks_left"] = 3000
	var sig_b: String = strip_cls.signature([long_g])
	long_g["ticks_left"] = 2990
	_check(strip_cls.signature([long_g]) == sig_b, "a few ticks over ten seconds do not")
	shield_g["shield_left"] = 12
	_check(strip_cls.signature([shield_g]) != strip_cls.signature([shield_g.merged({"shield_left": 13}, true)]), "a shield change does")
	_check(strip_cls.glyph_text("poison") != "" and strip_cls.glyph_text("nonsense") == strip_cls.glyph_text("other"), "an unknown category falls back to the generic glyph")
	_check(strip_cls.tip_bbcode(perm_g).contains("Strength +2") and strip_cls.tip_bbcode(perm_g).contains("PERMANENT"), "the tooltip carries the name and Permanent")
	var strip6: Node = strip_cls.new()
	strip6.setup(16.0, {}, 6)
	add_child(strip6)
	var many_groups: Array = []
	for n in 8:
		many_groups.append(perm_g.merged({"key": "e:%d" % n}, true))
	strip6.show_icons(many_groups)
	_check(strip6.shown == 6 and strip6.overflow == 2 and strip6._more.text == "+2", "a strip of six shows six and +2")
	var first_slot: Control = strip6.get_child(0)
	_check(first_slot.tooltip_text == "Strength +2" and first_slot.tip.contains("Strength +2"), "a group's slot has a plain name and a rich tip")
	_check((first_slot.get_child(1) as Label).visible and (first_slot.get_child(1) as Label).text == strip_cls.glyph_text("strengthened"), "no picture: the category glyph")
	_check(strip6.unresolved == 0, "a glyph is not an unresolved icon")
	# The time sweep: a turning shade over the time gone of a timed effect.
	var sweep_cls = preload("res://scripts/effect_sweep.gd")
	var timed_g := poison_g.merged({"key": "e:77", "ticks_left": 900, "ticks_total": 1200}, true)
	_check(is_equal_approx(sweep_cls.gone_of(timed_g), 0.25), "a quarter of the time gone: %s" % sweep_cls.gone_of(timed_g))
	_check(sweep_cls.gone_of(perm_g) < 0.0 and sweep_cls.gone_of(poison_g.merged({"ticks_total": 0}, true)) < 0.0, "no sweep for a permanent group or one with no known length")
	var top: Vector2 = sweep_cls.edge_point(Vector2(10, 10), Vector2(10, 10), 0.0)
	var right: Vector2 = sweep_cls.edge_point(Vector2(10, 10), Vector2(10, 10), 90.0)
	_check(top.is_equal_approx(Vector2(10, 0)) and right.is_equal_approx(Vector2(20, 10)), "the hand starts at twelve and turns clockwise: %s %s" % [top, right])
	var quarter: PackedVector2Array = sweep_cls.shade_points(Vector2(20, 20), 0.25)
	_check(quarter.size() >= 3 and quarter[0] == Vector2(10, 10) and quarter[quarter.size() - 1].is_equal_approx(Vector2(20, 10)), "a quarter shade runs from the centre round to three o'clock")
	strip6.show_icons([timed_g, perm_g])
	var timed_sweep: Control = strip6.get_child(0).get_node("Sweep")
	var perm_sweep: Control = strip6.get_child(1).get_node("Sweep")
	_check(timed_sweep.visible and is_equal_approx(timed_sweep.gone, 0.25) and not perm_sweep.visible, "the timed icon sweeps, the permanent one does not")
	strip6.update_times([timed_g.merged({"ticks_left": 300}, true), perm_g])
	_check(is_equal_approx(timed_sweep.gone, 0.75), "the sweep turns on without a rebuild: %s" % timed_sweep.gone)
	strip6.queue_free()
	var panel_cls = preload("res://scripts/effects_panel.gd")
	_check(panel_cls.wanted(3, true, false) and not panel_cls.wanted(-1, true, false) and not panel_cls.wanted(3, false, false) and not panel_cls.wanted(3, true, true), "the effects panel needs a hovered creature, the key and no screen in the way")
	var spot: Vector2 = panel_cls.place(Vector2(500, 300), Vector2(200, 100), Vector2(1280, 720), Rect2())
	_check(spot.x > 500.0, "the panel sits right of the creature")
	var clear: Vector2 = panel_cls.place(Vector2(500, 300), Vector2(200, 100), Vector2(1280, 720), Rect2(520, 240, 300, 200))
	_check(not Rect2(clear, Vector2(200, 100)).intersects(Rect2(520, 240, 300, 200)), "and keeps clear of the target panel")
	var party_groups := [shield_g, perm_g, poison_g]
	world.groups = {lead: party_groups}
	SETTINGS.set_value(SETTINGS.PARTY_EFFECTS, true)
	hud.update(0.1)
	_check(hud._frames[0]["effects"].visible and hud._frames[0]["effects"].shown == 2, "the party frame shows the two groups that wear off, not the permanent one (%d)" % hud._frames[0]["effects"].shown)
	SETTINGS.set_value(SETTINGS.PARTY_EFFECTS, false)
	hud.update(0.1)
	_check(not hud._frames[0]["effects"].visible, "the setting hides the party strips")
	SETTINGS.set_value(SETTINGS.PARTY_EFFECTS, true)
	world.groups = {}
	hud.update(0.1)
	_check(not hud._frames[0]["effects"].visible, "and they go with the effects")
	var order_buttons: Array = hud._strip.find_children("order_*", "Button", true, false)
	_check(order_buttons.size() == 2, "the strip shows the two orders as buttons: %d" % order_buttons.size())
	_check(abs(hud._clock.value - 0.5) < 0.01, "the round clock is half through: %s" % hud._clock.value)

	# A click on an order removes that order; on a frame, takes control.
	order_buttons[1].pressed.emit()
	_check(world.calls.back() == ["clear_orders", -1, 9], "clicking an order clears it: %s" % [world.calls.back()])
	hud.click_frame(2)
	_check(world.calls.back() == ["set_leader", 2], "clicking a frame takes control")

	# The slots: Attack, the attack modes, the powers; keys 1..; never reshuffled in a fight.
	var ids: Array = hud.bar.slots(world, 0, true).map(func(s: Dictionary) -> String: return s["id"])
	_check(ids == ["attack", "mode:flurry", "mode:rapid-shot", "power:20", "power:11"], "slot order: %s" % [ids])
	world.powers = [world.powers[1], world.powers[0]]
	var frozen: Array = hud.bar.slots(world, 0, true).map(func(s: Dictionary) -> String: return s["id"])
	_check(frozen == ids, "the layout holds in a fight")
	var rebuilt: Array = hud.bar.slots(world, 0, false).map(func(s: Dictionary) -> String: return s["id"])
	_check(rebuilt[3] == "power:11", "and is rebuilt between fights: %s" % [rebuilt])
	world.powers = [world.powers[1], world.powers[0]]
	hud.bar.slots(world, 0, false)

	# Icons and small text; a character who knows no power has no Force slots and no Force button.
	var known_powers: Array = world.powers
	var known_modes: Array = world.modes
	world.modes = [{"mode": "flurry", "rank": 1, "fits": true, "ranged": false, "icon": "res://no-such.png"}]
	world.powers = []
	var no_force: Array = hud.bar.slots(world, 0, false)
	_check(no_force.map(func(s: Dictionary) -> String: return s["kind"]) == ["attack", "mode"], "no Force slots without a power")
	_check(no_force[1]["icon"] == "res://no-such.png", "a slot carries its icon")
	hud.update(0.016)
	_check(hud._bar_box.get_node_or_null("slot_edit") != null, "the Edit button is always there, for a character with no power too")
	_check(hud._bar_box.get_node_or_null("slot_more") == null, "and the old Force button is gone")
	var caption := hud._slot_buttons[0].get_node("Face/Caption") as Label
	_check(caption.text == "Attack", "the text sits under the picture: %s" % caption.text)
	var many: Array = []
	for n in 12:
		many.append({"spell": 100 + n, "label": "P%d" % n, "cost": 1, "range_mm": -1, "hostile": true, "affordable": true})
	world.powers = many
	var full: Array = hud.bar.slots(world, 0, false)
	_check(full.size() == hud.bar.MAX_KEYED and full[2]["kind"] == "power", "powers fill the bar like attacks: %d" % full.size())
	world.modes = known_modes
	world.powers = known_powers
	hud.bar.slots(world, 0, false)
	hud.update(0.016)
	# Every slot says on hover what it does: Attack a line of its own, a mode its feat's text (and a
	# note when the weapon in hand does not fit), a power its text and cost.
	var tips: Array = []
	for b in hud._slot_buttons:
		tips.append(String(b._tip.call()) if b._tip.is_valid() else "")
	_check(tips[0].contains("weapon in hand"), "Attack says what it does: %s" % tips[0])
	_check(tips[1].contains("Feat text 11") and tips[1].contains("RANK 1 · MELEE"), "a mode's tip is its feat's text: %s" % tips[1])
	_check(tips[2].contains("Feat text 30") and tips[2].contains("Needs a ranged weapon"), "a mode that does not fit says why: %s" % tips[2])
	var power_tips := tips.filter(func(t: String) -> bool: return t.contains("Power text"))
	_check(power_tips.size() == 2 and power_tips[0].contains("FP"), "a power's tip is its text and cost: %s" % [power_tips])
	_check(hud._slot_buttons[0].tooltip_text != "", "a slot with a tip stays hoverable")

	# Bar keys with a hovered hostile act on it at once: a feat replaces, a power is an order.
	state["hover"] = 3
	world.calls.clear()
	_check(hud.handle_key(_key(KEY_1)), "key 1 is the bar's")
	_check(world.calls.back() == ["interact", 3], "Attack: an ordinary attack on the target: %s" % [world.calls.back()])
	hud.handle_key(_key(KEY_1, true))
	_check(world.calls.back() == ["attack_queued", 3, "order"], "Shift+1: the attack is queued")
	hud.handle_key(_key(KEY_2))
	_check(world.calls.back() == ["mode_attack", "flurry", 3], "a feat key replaces the attack that has not started: %s" % [world.calls.back()])
	hud.handle_key(_key(KEY_2, true))
	_check(world.calls.back() == ["mode_attack_queued", "flurry", 3, "order"], "Shift+feat key sends an order: %s" % [world.calls.back()])
	hud.handle_key(_key(KEY_4))
	_check(world.calls.back() == ["cast_power_queued", 20, 3, "order"], "a power key sends an order")
	hud.handle_key(_key(KEY_5))
	_check(world.calls.back() == ["cast_power_queued", 11, -1, "order"], "a help power is cast on the leader as an order")
	var sent := world.calls.size()
	hud.handle_key(_key(KEY_3))
	_check(world.calls.size() == sent, "a slot the weapon does not fit sends nothing")
	_check(hud.selected == 3, "the hovered hostile an action key was pressed on becomes the selected target: %s" % hud.selected)

	# With no target the key arms the slot; the next click is the target; Esc cancels.
	state["hover"] = -1
	hud.selected = -1
	var leader_current: Dictionary = world.rows[0]["current"]
	world.rows[0]["current"] = {}
	hud.update(0.016)
	hud.handle_key(_key(KEY_2))
	_check(actions.armed(), "no target: the slot is armed")
	var before := world.calls.size()
	_check(actions.on_click(4), "the next click is used")
	_check(world.calls.size() == before + 1 and world.calls.back() == ["mode_attack", "flurry", 4], "and sends the feat: %s" % [world.calls.back()])
	hud.handle_key(_key(KEY_4))
	_check(actions.armed(), "a power key with no target arms too")
	var esc := _key(KEY_ESCAPE)
	actions._unhandled_key_input(esc)
	_check(not actions.armed(), "Esc cancels the arming")
	_check(world.calls.size() == before + 1, "and sends nothing")

	# Shift+click on a feat or power order, a plain click on a power armed from the K panel replaces.
	actions.arm("power", 20, "Stun")
	actions.on_click(4, false, true)
	_check(world.calls.back() == ["cast_power_queued", 20, 4, "order"], "Shift+click makes it an order")
	actions.arm("power", 20, "Stun")
	actions.on_click(4)
	_check(world.calls.back() == ["cast_power", 20, 4], "a plain click keeps the K panel's replace")

	# (the current target of the leader counts as a target for the keys, so it is put back later)
	# Targets: F nearest first among the visible, Shift+F back, Enter attacks it; none behind the camera.
	var order: Array = TARGETS.visible_hostiles(world, camera, hud.node_of)
	_check(order == [3, 4], "the visible hostiles, nearest first: %s" % [order])
	hud.handle_key(_key(KEY_F))
	_check(hud.selected == 3, "F selects the nearest: %d" % hud.selected)
	hud.handle_key(_key(KEY_F))
	_check(hud.selected == 4, "F again takes the next")
	hud.handle_key(_key(KEY_F, true))
	_check(hud.selected == 3, "Shift+F goes back")
	# Sight: a hostile the leader has no line of sight to (the next room) is no target for F.
	world.unseen[4] = true
	order = TARGETS.visible_hostiles(world, camera, hud.node_of)
	_check(order == [3], "an unseen hostile is left out: %s" % [order])
	hud.selected = -1
	hud.handle_key(_key(KEY_F))
	_check(hud.selected == 3, "F skips the unseen one")
	hud.handle_key(_key(KEY_F))
	_check(hud.selected == 3, "and wraps to the only one seen")
	world.unseen.erase(4)
	hud.selected = 3
	world.calls.clear()
	hud.handle_key(_key(KEY_ENTER))
	_check(world.calls.back() == ["interact", 3], "Enter attacks the selected target")
	hud.selected = 3

	world.rows[0]["current"] = leader_current
	# Orders: Backspace removes the last, Shift+Backspace all.
	hud.update(0.1)
	hud.handle_key(_key(KEY_BACKSPACE))
	_check(world.calls.back() == ["clear_orders", -1, 9], "Backspace removes the last order")
	hud.handle_key(_key(KEY_BACKSPACE, true))
	_check(world.calls.back() == ["clear_orders", -1, -1], "Shift+Backspace clears them all")

	# Quick items: V and B friendly and free; G aims a thrown item, and G again throws it.
	hud.handle_key(_key(KEY_V))
	_check(world.calls.back() == ["use_item_queued", 41, -1, "free"], "V: the first friendly item, free: %s" % [world.calls.back()])
	hud.handle_key(_key(KEY_B))
	_check(world.calls.back() == ["use_item_queued", 42, -1, "free"], "B: the next friendly item")
	var calls_before: int = world.calls.size()
	hud.handle_key(_key(KEY_G))
	_check(actions.armed() and actions.armed_for_floor(), "G aims the thrown item first")
	_check(world.calls.filter(func(c: Array) -> bool: return c[0] == "use_item_queued").size() == world.calls.slice(0, calls_before).filter(func(c: Array) -> bool: return c[0] == "use_item_queued").size(), "and throws nothing yet")
	hud.update(0.016)
	_check(hud._area.shown_radius() == 4.0, "its reach shows: %s" % hud._area.shown_radius())
	# Those it would hit there are marked.
	_check(world.struck_asked.size() == 3 and world.struck_asked[1] == Vector3(1, 0, 2) and world.struck_asked[2] == 4.0, "asked for the place the throw goes to: %s" % [world.struck_asked])
	_check(hud._area.struck_places() == [], "nobody would be hit, nobody is marked")
	world.struck = [3, 4]
	hud.update(0.016)
	_check(hud._area.struck_places().size() == 2 and hud._area.struck_places()[0].is_equal_approx(hud.node_of.call(3).global_position), "a mark at the feet of each who would be hit: %s" % [hud._area.struck_places()])
	world.struck = [3]
	hud.update(0.016)
	_check(hud._area.struck_places().size() == 1, "and none under someone who no longer would")
	var asked: int = world.area_asked
	hud.update(0.016)
	_check(world.area_asked == asked, "asked once for each power")
	_check(hud.aims_at_floor(), "a thrown item always aims at the floor")
	hud.handle_key(_key(KEY_G))
	_check(world.calls.back() == ["use_item_at_queued", 143, Vector3(1, 0, 2), "order"], "G again: thrown at the floor under the pointer, not the selected target, as an order: %s" % [world.calls.back()])
	_check(not actions.armed(), "and no longer aimed")
	hud.update(0.016)
	_check(hud._area.shown_radius() == 0.0, "and its reach has gone")
	_check(hud._area.struck_places() == [], "with the marks of those it would hit")
	# A place on the floor.
	hud.handle_key(_key(KEY_G))
	_check(actions.on_floor_click(Vector3(1, 0, 2)), "a click on the floor takes the throw")
	_check(world.calls.back() == ["use_item_at_queued", 143, Vector3(1, 0, 2), "order"], "and sends the place: %s" % [world.calls.back()])
	_check(not actions.on_floor_click(Vector3.ZERO), "with nothing aimed the floor is only the floor")
	# A hovered creature does not take the throw either: the floor under the pointer does.
	hud.handle_key(_key(KEY_G))
	state["hover"] = 3
	_check(hud.confirm_aim(), "a throw with a creature hovered still fires")
	_check(world.calls.back() == ["use_item_at_queued", 143, Vector3(1, 0, 2), "order"], "at the floor, not the creature: %s" % [world.calls.back()])
	_check(not hud.aims_at_floor(), "nothing aimed: nothing at the floor")
	state["hover"] = -1
	# Shift+V waits for a party member: a frame click gives it.
	hud.handle_key(_key(KEY_V, true))
	_check(actions.armed(), "Shift+V arms a friendly item for a member")
	hud.click_frame(1)
	_check(world.calls.back() == ["use_item_queued", 41, 1, "free"], "the portrait click hands it over: %s" % [world.calls.back()])
	_check(not actions.armed(), "and disarms")
	# The inventory's Use button.
	actions.begin_use(7)
	_check(world.calls.back() == ["use_item_queued", 7, -1, "free"], "the Use button of a friendly item sends Free")
	actions.begin_use(100)
	_check(actions.armed(), "a hostile item waits for a target")
	actions.on_click(4)
	_check(world.calls.back() == ["use_item_queued", 100, 4, "order"], "and is thrown as an order")

	# The setting "Takes an action": in a fight a friendly item is an order, at every place an item
	# is used; out of a fight, and for a thrown item, nothing changes.
	var leader_was_in_combat: bool = world.rows[0]["in_combat"]
	world.rows[0]["in_combat"] = true
	SETTINGS.set_value(SETTINGS.COMBAT_ITEM_MODE, "action")
	hud.handle_key(_key(KEY_V))
	_check(world.calls.back() == ["use_item_queued", 41, -1, "order"], "action mode, V: an order: %s" % [world.calls.back()])
	hud.handle_key(_key(KEY_B))
	_check(world.calls.back() == ["use_item_queued", 42, -1, "order"], "action mode, B: an order")
	hud.handle_key(_key(KEY_V, true))
	hud.click_frame(1)
	_check(world.calls.back() == ["use_item_queued", 41, 1, "order"], "action mode, handed to a member: an order: %s" % [world.calls.back()])
	actions.begin_use(7)
	_check(world.calls.back() == ["use_item_queued", 7, -1, "order"], "action mode, the Use button: an order")
	actions.begin_use(100)
	actions.on_click(4)
	_check(world.calls.back() == ["use_item_queued", 100, 4, "order"], "action mode: a thrown item is still an order")
	world.rows[0]["in_combat"] = false
	actions.begin_use(7)
	_check(world.calls.back() == ["use_item_queued", 7, -1, "free"], "action mode, out of a fight: still free")
	hud.handle_key(_key(KEY_V))
	_check(world.calls.back() == ["use_item_queued", 41, -1, "free"], "action mode, V out of a fight: still free")
	SETTINGS.set_value(SETTINGS.COMBAT_ITEM_MODE, "free")
	world.rows[0]["in_combat"] = true
	actions.begin_use(7)
	_check(world.calls.back() == ["use_item_queued", 7, -1, "free"], "back to the default: free")
	world.rows[0]["in_combat"] = leader_was_in_combat

	# A refused free item says why, briefly.
	var id: int = world.next_id + 1
	world.reasons[id] = "CannotUse(ItemThisRound)"
	world.outcomes[id] = "rejected"
	hud.handle_key(_key(KEY_V))
	hud.update(0.016)
	_check(hud._notice_label.text == "One item each round", "the refusal shows: '%s'" % hud._notice_label.text)

	# Hovering a quick slot shows the item's whole tooltip, with the group's total as its count.
	world.pack = [{"item": 42, "base_item": 2, "stack": 1, "tag": "pack_b", "equip_slots": 0, "usable": true, "name": "Pack B",
		"description": "Closes wounds. It [stings] a little."}]
	var hovered_quick = hud._quick_buttons[1]
	_check(hovered_quick.tooltip_text == "Pack B", "the plain tooltip keeps the slot hoverable: %s" % hovered_quick.tooltip_text)
	var quick_tip = hovered_quick._make_custom_tooltip(hovered_quick.tooltip_text)
	_check(quick_tip is PanelContainer, "the slot shows the styled item tooltip")
	var quick_tip_text: String = (quick_tip.get_child(0) as RichTextLabel).text
	_check(quick_tip_text.contains("Closes wounds. It [lb]stings] a little."), "with the whole description: %s" % quick_tip_text)
	_check(quick_tip_text.contains("Pack B  x2"), "the group's count: %s" % quick_tip_text)
	_check(quick_tip_text.contains("Dexterity: +4"), "and the core's figures: %s" % quick_tip_text)
	quick_tip.free()
	var gone_tip = hud._quick_buttons[0]._make_custom_tooltip("Pack A")
	_check((gone_tip.get_child(0) as RichTextLabel).text == "Pack A", "an item no longer in the packs falls back to its name")
	gone_tip.free()

	# Quick slots hold their place when an entry runs out.
	world.quick.remove_at(0)
	hud.update(0.1)
	var items: Array = hud.bar.quick_items(world)
	_check(items.size() == 3 and items[0]["count"] == 0 and items[0]["item"] == 41, "a used-up item stays, greyed, in place")
	_check(items[1]["key_index"] == 2, "the keys stay with their slots")
	_check(hud._quick_buttons[0].disabled, "and its button is disabled")

	# The target panel: odds from the preview, the reasons only while asked for.
	state["hover"] = 3
	hud.update(0.1)
	_check(hud._target_panel.visible, "the panel shows the hovered target")
	_check(hud._target_odds.text.begins_with("78% to hit") and hud._target_odds.text.contains("6-14 damage"), "odds: %s" % hud._target_odds.text)
	_check(not hud._target_terms.visible, "the reasons are hidden by default")
	Input.action_press(KEYMAP.SHOW_HIT_TERMS)
	hud.update(0.1)
	_check(hud._target_terms.visible and hud._target_terms.text.contains("Base attack bonus"), "the breakdown shows while its key is held")
	Input.action_release(KEYMAP.SHOW_HIT_TERMS)
	SETTINGS.set_value(SETTINGS.COMBAT_SHOW_ODDS, false)
	hud.update(0.1)
	_check(not hud._target_odds.visible, "the odds can be turned off")
	SETTINGS.set_value(SETTINGS.COMBAT_SHOW_ODDS, true)
	actions.arm("item", 143, "Bang", "", "order")
	hud.update(0.1)
	_check(not hud._target_odds.visible, "an aimed item hides the attack's odds")
	actions.disarm()
	# The combat hint: a line under the odds when the weapon, power or item would be wasted; it
	# does not need the odds, and the setting turns it off. (A stub answer stands in for a shielded
	# target; the core's verdicts are tested in cotoroid-core.)
	_check(not hud._target_hint.visible, "a full verdict shows no hint")
	world.hint = {"ok": true, "verdict": "wasted", "text": "Energy shield absorbs blaster damage - try Vibroblade", "reasons": [{"kind": "shield", "damage_type_name": "blaster"}], "better": {"kind": "weapon", "id": 9, "name": "Vibroblade"}}
	hud.update(0.1)
	_check(hud._target_hint.visible and hud._target_hint.text.contains("try Vibroblade"), "a wasted attack shows its hint")
	_check(hud._target_hint.get_theme_color("font_color") == HUD.BAD, "a wasted hint is red")
	SETTINGS.set_value(SETTINGS.COMBAT_SHOW_ODDS, false)
	hud.update(0.1)
	_check(not hud._target_odds.visible and hud._target_hint.visible, "the hint does not depend on the odds")
	SETTINGS.set_value(SETTINGS.COMBAT_SHOW_ODDS, true)
	actions.arm("power", 21, "Stun", "", "order")
	hud.update(0.1)
	_check(hud._target_hint.visible and world.calls.back()[0] == "hint" and world.calls.back()[2]["kind"] == "power" and int(world.calls.back()[2]["id"]) == 21, "an aimed power asks about itself")
	actions.disarm()
	actions.arm("friend_item", 143, "Medpac", "", "order")
	hud.update(0.1)
	_check(not hud._target_hint.visible, "a friendly item shows no hint")
	actions.disarm()
	world.hint["verdict"] = "reduced"
	world.hint["text"] = "Resists most ion damage"
	for _i in 20:
		hud.update(0.1)
	_check(hud._target_hint.visible and hud._target_hint.get_theme_color("font_color") == UI.GOLD, "a reduced hint is gold")
	world.hint = {"ok": false, "refusal": "unavailable", "verdict": "full", "text": "", "reasons": [], "better": {}}
	for _i in 20:
		hud.update(0.1)
	_check(not hud._target_hint.visible, "a refusal shows no hint")
	world.hint = {"ok": true, "verdict": "wasted", "text": "Immune to ion damage", "reasons": [], "better": {}}
	SETTINGS.set_value(SETTINGS.COMBAT_HINTS, false)
	hud.update(0.1)
	_check(not hud._target_hint.visible, "the hint can be turned off")
	world.notices = [{"kind": "hint", "actor": 0, "reason": "Energy shield absorbs blaster damage", "encounter_start": false}]
	hud.update(0.016)
	_check(not hud._notice_label.text.contains("Energy shield"), "a companion hint stays quiet when hints are off")
	SETTINGS.set_value(SETTINGS.COMBAT_HINTS, true)
	world.notices = [{"kind": "hint", "actor": 0, "reason": "Energy shield absorbs blaster damage", "encounter_start": false}]
	hud.update(0.016)
	_check(hud._notice_label.text.begins_with("foe0: Energy shield"), "a companion hint is shown with the member's name: %s" % hud._notice_label.text)
	world.hint = {"ok": true, "verdict": "full", "text": "", "reasons": [], "better": {}}
	SETTINGS.set_value(SETTINGS.COMBAT_SHOW_ODDS, true)
	_check(HUD.odds_text({"ok": false, "refusal": "dead"}) == "Cannot attack: dead", "a refusal reads as words")

	# A failed order flashes red with its reason.
	world.notices = [{"kind": "order_failed", "reason": "not_enough_force_points", "encounter_start": false}]
	hud.update(0.016)
	var red := false
	for c in hud._strip.get_children():
		if c is PanelContainer and c.get_child(0) is Label and (c.get_child(0) as Label).text.contains("not enough force points"):
			red = true
	_check(red, "a failed order shows a red chip with its reason")

	# Hidden in a conversation, with a panel open, and fading out when the fight is over.
	state["blocked"] = true
	hud.update(0.016)
	_check(not hud.hud_visible(), "the HUD hides with a panel or menu open")
	state["blocked"] = false
	world.talking = true
	state["blocked"] = true
	hud.update(0.016)
	_check(not hud.hud_visible(), "and in a conversation")
	state["blocked"] = false
	world.talking = false
	world.rows[0]["in_combat"] = false
	for _i in 20:
		hud.update(0.5)
	_check(hud.hud_visible() and not hud.bar_visible(), "the bar fades out when no member is in combat")
	_check(hud._quick_buttons.size() == 3 and hud._frames.size() == 3, "while the frames and quick items stay")

	# The pin key (X) keeps the bar up out of combat until pressed again.
	_check(KEYMAP.pressed(_key(KEY_X), KEYMAP.PIN_ACTION_BAR) and KEYMAP.row_of(KEYMAP.PIN_ACTION_BAR)[1] == "combat", "the pin key is a rebindable action in the combat group, default X")
	for preset in ["modern", "classic"]:
		KEYMAP.use_preset(preset)
		_check(KEYMAP.all_conflicts().is_empty() and KEYMAP.label(KEYMAP.PIN_ACTION_BAR) == "X", "%s: the pin key clashes with nothing: %s" % [preset, KEYMAP.all_conflicts()])
	KEYMAP.use_preset("modern")
	_check(hud.handle_key(_key(KEY_X)) and hud.is_pinned(), "X pins the bar")
	for _i in 20:
		hud.update(0.5)
	_check(hud.bar_visible(), "a pinned bar stays up out of combat")
	_check(world.weapons_drawn, "and the party draws its weapons")
	_check(hud.handle_key(_key(KEY_X)) and not hud.is_pinned(), "X again unpins it")
	for _i in 20:
		hud.update(0.5)
	_check(not hud.bar_visible(), "an unpinned bar fades out again")
	_check(not world.weapons_drawn, "and the weapons are put away")

	# An alignment shift made in a conversation waits for the HUD, then shows on its own label
	# even with the bar faded out, and a hint does not replace it (placeholder).
	world.notices = [{"kind": "alignment_changed", "reason": "dark", "encounter_start": false}]
	state["blocked"] = true
	for _i in 10:
		hud.update(0.5)
	_check(not hud._cue_label.visible, "an alignment line waits while the HUD is hidden")
	state["blocked"] = false
	hud.update(0.016)
	_check(not hud.bar_visible() and hud._cue_label.is_visible_in_tree() and hud._cue_label.text == "You moved closer to the dark side of the Force", "the alignment line shows with the bar faded out: '%s'" % hud._cue_label.text)
	world.notices = [{"kind": "hint", "actor": 0, "reason": "Energy shield absorbs blaster damage", "encounter_start": false}]
	hud.update(0.016)
	_check(hud._cue_label.text.contains("dark side"), "a hint does not replace the alignment line")
	for _i in 10:
		hud.update(0.5)
	_check(not hud._cue_label.visible, "and it goes after a few seconds")

	# The fight is over although the core still counts everyone in combat for 8 seconds: the
	# bar goes within two seconds once nobody has anything to do and every enemy is dead.
	world.rows[0]["in_combat"] = true
	world.rows[0]["current"] = _action(30, "attack", 3)
	world.rows[0]["orders"] = []
	for _i in 4:
		hud.update(0.25)
	_check(hud.bar_visible(), "the bar is up during the fight")
	world.rows[0]["current"] = {}
	for _i in 4:
		hud.update(0.25)
	_check(hud.bar_visible(), "and while an enemy is still engaged")
	world.dead = {3: true, 4: true, 5: true}
	for _i in 8:
		hud.update(0.25)
	_check(not hud.bar_visible(), "it goes within two seconds of the last enemy")
	world.dead = {}
	world.rows[0]["in_combat"] = false
	# An auto-pause brings the bar up before any blow, and it stays while the pause holds.
	world.paused = true
	hud.pause._holding = true
	for _i in 20:
		hud.update(0.25)
	_check(hud.bar_visible(), "an auto-pause brings the bar up")
	world.paused = false
	for _i in 8:
		hud.update(0.25)
	_check(not hud.bar_visible(), "and it goes after the player resumes out of combat")

	# Mouse-look planning opens the usual HUD and keeps the selected enemy as the cursor moves.
	var controls := CONTROL_STYLE.new()
	add_child(controls)
	hud.controls = controls
	hud.selected = 3
	state["hover"] = 4
	world.paused = true
	controls.update(true, 0.5, world.tactical_pause())
	hud.update(0.5)
	_check(hud.bar_visible(), "planning brings up the bar out of combat")
	_check(hud.target_for_panel() == 3, "planning keeps the target panel on the selected enemy")
	_check(hud._control_hint.visible and hud._control_hint.text.contains("Hover for details")
		and hud._control_hint.text.contains("Click an attack to queue it"), "planning explains hover and queuing")
	var feat_button = hud._slot_buttons[1]
	var tooltip: Control = feat_button._make_custom_tooltip(feat_button.tooltip_text)
	var description := tooltip.get_child(0) as RichTextLabel
	_check(not feat_button.tooltip_text.is_empty() and description.get_parsed_text().contains("Feat text 11"),
		"the planning bar's feat tooltip shows its description")
	tooltip.free()
	world.calls.clear()
	hud._slot_buttons[0].pressed.emit()
	feat_button.pressed.emit()
	feat_button.pressed.emit()
	_check(world.calls == [["attack_queued", 3, "order"], ["mode_attack_queued", "flurry", 3, "order"],
		["mode_attack_queued", "flurry", 3, "order"]] and hud.selected == 3,
		"planning appends each plain click for the selected enemy: %s" % [world.calls])
	# A key press does not move the pointer: it takes the highlighted enemy.
	world.calls.clear()
	hud.handle_key(_key(KEY_1))
	_check(world.calls == [["attack_queued", 4, "order"]] and hud.selected == 4,
		"planning: a bar key acts on and selects the hovered enemy: %s" % [world.calls])
	world.calls.clear()
	hud.selected = 3
	hud.handle_key(_key(KEY_ENTER))
	_check(world.calls == [["attack_queued", 4, "order"]] and hud.selected == 4,
		"planning: Enter attacks the hovered enemy too: %s" % [world.calls])
	hud.selected = 3

	hud.selected = -1
	state["hover"] = -1
	world.calls.clear()
	hud._slot_buttons[0].pressed.emit()
	_check(actions.armed() and actions.on_click(3), "attack can pick a target after arming")
	_check(world.calls == [["attack_queued", 3, "order"]],
		"choosing the armed attack's target still appends it: %s" % [world.calls])
	hud.selected = 3
	state["hover"] = 4

	world.paused = false
	controls.update(true, 0.016, world.tactical_pause())
	hud.update(0.016)
	_check(hud.target_for_panel() == 4, "resuming restores hover priority in the target panel")
	_check(hud._control_hint.text.contains("%s  Plan attacks" % KEYMAP.label(KEYMAP.TACTICAL_PAUSE)),
		"resuming shows the planning key again")
	# The hint line stays up for five seconds, fades, and stays away until a fight ends.
	for _i in 7:
		hud.update(1.0)
	_check(not hud._control_hint.visible and hud.hint_done("look"), "the Mouse look hint fades after five seconds")
	world.paused = true
	controls.update(true, 0.016, world.tactical_pause())
	hud.update(0.016)
	_check(hud._control_hint.visible and hud._control_hint.text.contains("Hover for details"),
		"planning still shows its own hint the first time")
	for _i in 7:
		hud.update(1.0)
	_check(not hud._control_hint.visible and hud.hint_done("plan"), "the planning hint fades after five seconds")
	world.paused = false
	controls.update(true, 0.016, world.tactical_pause())
	hud.update(0.016)
	_check(not hud._control_hint.visible, "the Mouse look hint stays away after planning")
	world.rows[0]["in_combat"] = true
	hud.update(0.016)
	world.rows[0]["in_combat"] = false
	hud.update(0.016)
	_check(hud._control_hint.visible and not hud.hint_done("look") and not hud.hint_done("plan"),
		"the hints come back once a fight ends")
	world.calls.clear()
	hud._slot_buttons[1].pressed.emit()
	_check(world.calls == [["mode_attack", "flurry", 4]] and hud.selected == 4,
		"an ordinary click after resume acts on the hovered enemy: %s" % [world.calls])
	hud.controls = null
	controls.free()

	# A bar slot clicked with a target there queues on it; with none it waits for a click.
	world.rows[0]["in_combat"] = true
	hud.update(0.016)
	state["hover"] = -1
	hud.selected = 3
	hud._on_slot_pressed(1)
	_check(not actions.armed() and world.calls.back() == ["mode_attack", "flurry", 3], "a click on a slot acts on the selected target: %s" % [world.calls.back()])
	hud.selected = -1
	world.rows[0]["current"] = {}
	hud.update(0.016)
	hud._on_slot_pressed(1)
	_check(actions.armed(), "a click on a slot with no target arms it")
	actions.disarm()
	world.rows[0]["in_combat"] = false

	# Auto-next: only with its setting on, an ordinary attack on the nearest hostile already in the
	# fight, nearest to the leader (not the camera), never one that has not joined in.
	var lead_node := Node3D.new()
	add_child(lead_node)
	lead_node.position = Vector3(0, 0, 30)
	holders[0] = lead_node
	world.rows[0]["in_combat"] = true
	world.rows[0]["current"] = _action(20, "attack", 3)
	hud.update(0.016)
	world.rows[0]["current"] = {}
	world.rows[0]["orders"] = []
	world.dead[3] = true
	world.calls.clear()
	hud.update(0.016)
	_check(world.calls.is_empty(), "auto-next off: nothing is sent: %s" % [world.calls])
	# Nothing engaged in sight: the character waits, and nothing is sent.
	world.unseen[4] = true
	world.calm[5] = true
	SETTINGS.set_value(SETTINGS.COMBAT_AUTO_NEXT, true)
	hud._auto_next_for = -1
	hud.update(0.016)
	_check(world.calls.is_empty(), "on, the engaged one out of sight and the near one not fighting: nothing is sent: %s" % [world.calls])
	# The one in the next room comes into view a moment later: it is still picked for this kill.
	world.unseen.erase(4)
	hud.update(0.016)
	_check(world.calls.size() == 1 and world.calls[0] == ["interact", 4],
		"on: an ordinary attack on the engaged hostile, not the nearer one that has not joined in (or is off screen): %s" % [world.calls])
	hud.update(0.016)
	_check(world.calls.size() == 1, "and only once per kill")
	# Both fighting: the one nearest the leader (5, off screen behind the camera) is chosen.
	world.calm.erase(5)
	world.rows[0]["current"] = _action(21, "attack", 4)
	hud.update(0.016)
	world.rows[0]["current"] = {}
	world.dead[4] = true
	world.calls.clear()
	hud.update(0.016)
	_check(world.calls.size() == 1 and world.calls[0] == ["interact", 5], "the nearest to the leader, not the camera: %s" % [world.calls])
	# Out of combat: nothing.
	world.dead.erase(4)
	world.rows[0]["current"] = _action(22, "attack", 4)
	hud.update(0.016)
	world.rows[0]["current"] = {}
	world.rows[0]["in_combat"] = false
	world.dead[4] = true
	world.calls.clear()
	hud.update(0.016)
	_check(world.calls.is_empty(), "the leader out of combat: nothing is sent: %s" % [world.calls])
	world.dead.erase(4)
	holders.erase(0)
	lead_node.queue_free()
	SETTINGS.set_value(SETTINGS.COMBAT_AUTO_NEXT, false)

	# No key clashes in either preset (Shift+F and F, Backspace, the quick keys, Classic's B for walking).
	for preset in ["modern", "classic"]:
		KEYMAP.use_preset(preset)
		_check(KEYMAP.all_conflicts().is_empty(), "%s: no key clashes: %s" % [preset, KEYMAP.all_conflicts()])
		for row in KEYMAP.table():
			if String(row[0]).begins_with("action_bar_"):
				_check(not String(row[4]).contains("reserved"), "the bar keys are no longer reserved")
	KEYMAP.use_preset("modern")
	_check(KEYMAP.bar_slot(_key(KEY_1)) == 1 and KEYMAP.bar_slot(_key(KEY_0)) == 10, "digits are the bar slots")
	var ctrl := _key(KEY_1)
	ctrl.ctrl_pressed = true
	_check(KEYMAP.bar_slot(ctrl) == 0, "Ctrl+1 stays a debug toggle")
	_check(KEYMAP.reply_number(_key(KEY_1)) == 1, "and 1 is still reply 1 in a conversation")

	_check_quick_groups()
	_check_quick_bodies()
	await _check_markers()
	_check_stealth()

	if _failures == 0:
		print("COMBAT_HUD_OK")
	get_tree().quit(1 if _failures > 0 else 0)


# The numbers follow what will really happen: a plain attack order comes after the attack before
# it has ended, and leaves nothing to go back to.
func _check_sequence() -> void:
	var numbered := func(row: Dictionary) -> Array:
		return MARKERS.sequence(row)["steps"].map(func(s: Dictionary) -> Array: return [s["number"], s["action"]["action"], s["order"]])
	var now := _action(7, "attack", 3)
	var flurry := _action(8, "attack", 3, "flurry")
	var plain := _action(9, "attack", 4)
	var plain_order := plain.duplicate()
	plain_order["order"] = true
	var zap := _action(10, "cast", 5, "", 20)
	var back := _action(6, "attack", 5)

	var seq: Dictionary = MARKERS.sequence({"current": now, "orders": [flurry, zap], "resumes": {}})
	_check(numbered.call({"current": now, "orders": [flurry, zap], "resumes": {}}) == [[1, 7, false], [2, 8, true], [3, 10, true]], "orders that hand back follow in turn")
	_check(seq["then"] == now and seq["next"] == 4, "and the attack comes back after them: %s" % [seq])
	var alone := {"current": now, "orders": [plain], "resumes": {}}
	_check(numbered.call(alone) == [[1, 7, false], [2, 9, true]], "a plain order follows the attack directly")
	_check(MARKERS.sequence(alone)["then"].is_empty(), "with nothing to go back to")
	var mixed := {"current": now, "orders": [flurry, plain, zap], "resumes": {}}
	_check(numbered.call(mixed) == [[1, 7, false], [2, 8, true], [3, 7, false], [4, 9, true], [5, 10, true]], "a feat, then the attack again, then the plain order: %s" % [numbered.call(mixed)])
	var behind := {"current": flurry, "orders": [plain], "resumes": back}
	_check(numbered.call(behind) == [[1, 8, false], [2, 6, false], [3, 9, true]], "the attack behind a running order comes before a plain one")
	var running := {"current": plain_order, "orders": [zap], "resumes": {}}
	_check(numbered.call(running) == [[1, 9, false], [2, 10, true]], "a plain order that is running is no attack to go back to")
	_check(MARKERS.sequence(running)["then"].is_empty(), "so nothing follows it")
	var feat_then_back := {"current": flurry, "orders": [], "resumes": back}
	_check(MARKERS.sequence(feat_then_back)["then"] == back, "an attack behind the current order still comes back")
	_check(MARKERS.sequence({"current": now, "orders": [], "resumes": {}})["then"].is_empty(), "an attack with no orders has nothing after it")


# Rings say who, icons say what: a solid ring on the current target, blue on one only orders aim
# at, dim on the attack returned to; one numbered icon per order; nothing on the leader; gone
# when the HUD is hidden or the plan moves on.
func _check_markers() -> void:
	var row := {
		"entity": 0,
		"current": _action(7, "attack", 3),
		"orders": [_action(8, "attack", 3, "flurry"), _action(9, "cast", 4, "", 20), _action(10, "cast", 0, "", 11)],
		"resumes": _action(6, "attack", 5),
	}
	var found := func(index: int) -> Dictionary:
		for t in MARKERS.plan(row):
			if t["index"] == index:
				return t
		return {}
	var numbers := func(index: int) -> Array:
		return found.call(index)["orders"].map(func(o: Dictionary) -> int: return o["number"])
	_check(found.call(3)["ring"] == "now" and numbers.call(3) == [1, 2], "the current action is 1 and its order follows: %s" % [found.call(3)])
	_check(found.call(4)["ring"] == "order" and numbers.call(4) == [3], "an order on another target")
	_check(found.call(5)["ring"] == "back" and numbers.call(5) == [], "the attack returned to has a ring and no icon")
	_check(found.call(0).is_empty(), "no marker on the leader")
	var thrown := _action(12, "item", -1, "", 90, 143)
	thrown["point"] = Vector3(3, 0, 4)
	var spots: Array = MARKERS.floor_plan({"current": _action(7, "attack", 3), "orders": [thrown], "resumes": {}})
	_check(spots.size() == 1 and spots[0]["number"] == 2 and spots[0]["point"] == Vector3(3, 0, 4), "a throw at the floor has a place and a number: %s" % [spots])
	_check_sequence()
	var camera := Camera3D.new()
	add_child(camera)
	camera.position = Vector3(0, 2, 8)
	var nodes: Array = []
	for i in 6:
		var holder := Node3D.new()
		add_child(holder)
		nodes.append(holder)
	var marks = MARKERS.new(self)
	var picture := ImageTexture.create_from_image(Image.create(4, 4, false, Image.FORMAT_RGBA8))
	marks.icon_of = func(a: Dictionary) -> Texture2D: return picture if a.get("mode", "") == "flurry" else null
	marks.update(row, camera, nodes, true, 20.0)
	_check(marks._marks[3]["box"].visible and marks._marks[3]["ring"].visible, "a target shows its order and a ring")
	var now_chip: Control = marks._marks[3]["box"].get_child(0)
	_check(now_chip.get_node("Number/Text").text == "1", "the current action is number 1")
	_check(now_chip.get_node("Number").get_theme_stylebox("panel").bg_color != marks._marks[3]["box"].get_child(1).get_node("Number").get_theme_stylebox("panel").bg_color, "in another colour from what is queued")
	var chip: Control = marks._marks[3]["box"].get_child(1)
	_check(chip.get_node("Icon").texture == picture and chip.get_node("Number/Text").text == "2", "the order shows its icon and number")
	_check(marks._marks[4]["box"].get_child(0).get_node_or_null("Icon") == null, "an action with no picture keeps its number")
	_check(not marks._marks[5]["box"].visible and marks._marks[5]["ring"].visible, "the attack returned to has only its ring")
	_check(marks._marks[5]["ring"].material_override.albedo_color.a < 1.0, "and it is dim")
	_check(marks._marks[3]["ring"].material_override.albedo_color.a == 1.0, "while the current target's is solid")
	_check(not marks._marks.has(0), "and the leader has none")
	await get_tree().process_frame
	marks.update(row, camera, nodes, true, 20.0)
	var first: Control = marks._marks[3]["box"]
	var second: Control = marks._marks[4]["box"]
	_check(not Rect2(first.position, first.size).intersects(Rect2(second.position, second.size)), "targets in line do not overlap on screen")
	row["orders"] = []
	row["resumes"] = {}
	marks.update(row, camera, nodes, true, 20.0)
	_check(not marks._marks[4]["box"].visible and not marks._marks[4]["ring"].visible, "a finished order's marker goes")
	_check(marks._marks[3]["box"].get_child_count() == 1 and marks._marks[3]["ring"].visible, "the current target keeps its ring and its 1")
	marks.update(row, camera, nodes, false, 20.0)
	_check(not marks._marks[3]["ring"].visible, "hidden with the HUD")


## The gamepad buttons that the badge of a slot shows, none for a key.
func _glyphs(b: Control) -> Array:
	var cap := b.get_node_or_null("Key") if b != null else null
	if cap == null:
		return []
	var chips: Array = [cap] + cap.get_children()
	return chips.filter(func(c: Node) -> bool: return c.has_meta("pad_glyph")).map(func(c: Node) -> String: return c.get_meta("pad_glyph"))


# ---- quick items by group ----

const GROUP_PATH := "user://combat_hud_smoke_quick_groups.cfg"
const BAR := preload("res://scripts/combat_bar.gd")


func _quick_entry(base: int, power: int, count: int, item: int, group: String, hostile := false, thrown := false) -> Dictionary:
	return {"base_item": base, "power": power, "count": count, "item": item, "hostile": hostile, "thrown": thrown,
		"name": "Item %d" % item, "icon": "", "group": group, "healing": group == "healing"}


# The slots offer only what the leader's body can use: a droid gets the repair kits on V and a
# greyed stims slot, the living the medpacs; a pick is kept per body, a pick of an item for anyone
# is shared.
func _check_quick_bodies() -> void:
	DirAccess.remove_absolute(ProjectSettings.globalize_path(GROUP_PATH))
	var world := StubWorld.new()
	add_child(world)
	world.rows = [_member(0, true, "", 30, false)]
	var e := func(base: int, power: int, count: int, item: int, group: String, body: String) -> Dictionary:
		var d := _quick_entry(base, power, count, item, group)
		d["body"] = body
		return d
	world.quick = [
		e.call(53, 69, 2, 60, "stims", "living"),
		e.call(55, 64, 5, 61, "healing", "living"),
		e.call(55, 65, 1, 62, "healing", "living"),
		e.call(56, 84, 3, 63, "healing", "droid"),
		e.call(56, 127, 1, 64, "healing", "droid"),
		e.call(59, 99, 1, 65, "shields", ""),
		e.call(75, 98, 1, 66, "shields", "droid"),
	]
	var bar = BAR.new()
	bar.path = GROUP_PATH
	var slots: Array = bar.quick_items(world)
	_check(slots[0]["item"] == 61 and slots[0]["total"] == 6 and slots[0]["members"].size() == 2, "the living get the medpacs on V")
	_check(slots[1]["fits"] and slots[1]["count"] == 2, "and their stims")
	_check(slots[2]["members"].size() == 1 and slots[2]["item"] == 65, "and only the shields made for anyone")
	world.droid_leader = true
	slots = bar.quick_items(world)
	_check(slots[0]["item"] == 63 and slots[0]["total"] == 4 and slots[0]["members"].map(func(m: Dictionary) -> int: return m["item"]) == [63, 64], "a droid gets the repair kits on V")
	_check(slots.map(func(s: Dictionary) -> String: return s["group"]) == ["healing", "stims", "shields"], "the slots keep their places")
	_check(not slots[1]["fits"] and slots[1]["count"] == 0 and slots[1]["members"].is_empty(), "a droid's stims slot is greyed")
	_check(slots[2]["members"].size() == 2, "a droid has both shields")
	_check(bar.activate_quick(slots[1], null) == "", "a slot that does not fit does nothing")

	# Picks per body: the droid picks the advanced kit, the living keep their own pick.
	bar.set_quick_default("healing", "56:127")
	_check(bar.quick_items(world)[0]["item"] == 64 and bar.quick_default_key("healing") == "56:127", "a droid's pick")
	world.droid_leader = false
	_check(bar.quick_items(world)[0]["item"] == 61, "does not change the living's slot")
	bar.set_quick_default("healing", "55:65")
	_check(bar.quick_items(world)[0]["item"] == 62, "the living's pick")
	world.droid_leader = true
	_check(bar.quick_items(world)[0]["item"] == 64, "and the droid's stays")
	var cfg := ConfigFile.new()
	_check(cfg.load(GROUP_PATH) == OK and cfg.get_value("quick", "healing/droid", "") == "56:127" and cfg.get_value("quick", "healing/living", "") == "55:65", "stored per body")
	var again = BAR.new()
	again.path = GROUP_PATH
	_check(again.quick_items(world)[0]["item"] == 64, "and read back by a new bar")

	# A droid's pick of its own shield wins for it; a pick of a shield for anyone replaces it.
	bar.set_quick_default("shields", "75:98")
	_check(bar.quick_items(world)[2]["item"] == 66, "a droid picks its droid shield")
	world.droid_leader = false
	_check(bar.quick_items(world)[2]["item"] == 65, "the living keep the shield for anyone")
	world.droid_leader = true
	bar.quick_items(world)
	bar.set_quick_default("shields", "59:99")
	_check(bar.quick_items(world)[2]["item"] == 65, "a pick for anyone replaces the droid's own")
	DirAccess.remove_absolute(ProjectSettings.globalize_path(GROUP_PATH))
	world.queue_free()


# One slot per group in the fixed order, a default per group (the first in data order, or the
# chosen one, stored per party and read back by a new bar), falling to the next when the chosen
# one runs out and returning when it is restocked, and the hover row that chooses without using.
func _check_quick_groups() -> void:
	DirAccess.remove_absolute(ProjectSettings.globalize_path(GROUP_PATH))
	var world := StubWorld.new()
	add_child(world)
	world.rows = [_member(0, true, "", 30, false)]
	# Data order: other, shield, grenade, stim, medpac, grenade, medpac.
	world.quick = [
		_quick_entry(7, 9, 1, 47, "other"),
		_quick_entry(4, 6, 1, 44, "shields"),
		_quick_entry(5, 7, 3, 45, "grenades", true, true),
		_quick_entry(3, 5, 5, 43, "stims"),
		_quick_entry(1, 3, 4, 41, "healing"),
		_quick_entry(6, 8, 2, 46, "grenades", true, true),
		_quick_entry(2, 4, 2, 42, "healing"),
	]
	var bar = BAR.new()
	bar.path = GROUP_PATH
	var slots: Array = bar.quick_items(world)
	_check(slots.map(func(s: Dictionary) -> String: return s["group"]) == ["healing", "stims", "grenades", "shields", "other"], "the slots are in the fixed group order: %s" % [slots.map(func(s: Dictionary) -> String: return s["group"])])
	_check(slots.map(func(s: Dictionary) -> int: return s["key_index"]) == [1, 2, 3, 4, 0], "key indices 1 2 3 4 and none")
	_check(slots[0]["members"].size() == 2 and slots[2]["members"].size() == 2 and slots[1]["members"].size() == 1, "members grouped")
	_check(slots[0]["item"] == 41 and slots[2]["item"] == 45, "the default is the first in data order")
	_check(slots[0]["total"] == 6 and slots[0]["count"] == 4 and slots[2]["total"] == 5, "totals sum the members")
	_check(slots[2]["hostile"] and slots[2]["thrown"] and not slots[0]["hostile"], "the default's flags are copied flat")
	_check(bar.quick_for_key(world, 4)["item"] == 44 and bar.quick_for_key(world, 1)["item"] == 41 and bar.quick_for_key(world, 5).is_empty(), "quick_for_key reaches 1 to 4")

	bar.set_quick_default("healing", "2:4")
	_check(bar.quick_items(world)[0]["item"] == 42, "set_quick_default changes the slot's item")
	var again = BAR.new()
	again.path = GROUP_PATH
	_check(again.quick_items(world)[0]["item"] == 42, "a new bar on the same file reads the choice")
	again.reset()
	again.reset_character("player")
	_check(again.quick_items(world)[0]["item"] == 42, "forgetting layouts keeps the choice")
	var cfg := ConfigFile.new()
	_check(cfg.load(GROUP_PATH) == OK and cfg.get_value("quick", "healing", "") == "2:4", "stored in the quick section")

	# The chosen one runs out: the slot falls to the next in stock; restocked, it comes back.
	world.quick[6]["count"] = 0
	var s: Dictionary = bar.quick_items(world)[0]
	_check(s["item"] == 41 and s["count"] == 4 and s["members"].size() == 2, "a chosen item that ran out falls to the next in stock")
	world.quick[6]["count"] = 3
	_check(bar.quick_items(world)[0]["item"] == 42, "and returns when it is restocked")
	world.quick[6]["count"] = 0
	world.quick[4]["count"] = 0
	s = bar.quick_items(world)[0]
	_check(s["count"] == 0 and s["total"] == 0 and s["item"] == 42, "all out: the chosen one, greyed")
	world.quick.remove_at(6)
	world.quick.remove_at(4)
	s = bar.quick_items(world)[0]
	_check(s["count"] == 0 and s["members"].size() == 2, "members that left the query stay, at 0")
	world.quick.append(_quick_entry(1, 3, 4, 41, "healing"))
	world.quick.append(_quick_entry(2, 4, 2, 42, "healing"))

	# The mines of the pack have a slot of their own, one line for each type, and are laid.
	world.in_pack = [
		{"item": 71, "trap_type": 0, "count": 2, "name": "Small Mine", "icon": ""},
		{"item": 72, "trap_type": 4, "count": 1, "name": "Big Mine", "icon": ""},
	]
	var with_mines: Array = bar.quick_items(world)
	_check(with_mines.map(func(q: Dictionary) -> String: return q["group"]) == ["healing", "stims", "grenades", "shields", "mines", "other"], "the mines come after the shields")
	var mines: Dictionary = with_mines[4]
	_check(mines["item"] == 71 and mines["total"] == 3 and mines["members"].size() == 2 and int(mines["key_index"]) == 0, "both types, and no key of their own")
	var sender = load("res://scripts/combat_commands.gd").new(world)
	_check(bar.activate_quick(mines, sender) == "sent" and world.laid == [71], "pressing the slot lays one")
	bar.set_quick_default("mines", "-1:4")
	_check(bar.quick_items(world)[4]["item"] == 72, "another type can be chosen")
	world.in_pack = []

	# A corrupt file is no choice.
	var bad := FileAccess.open(GROUP_PATH, FileAccess.WRITE)
	bad.store_string("[quick\nhealing = ")
	bad.close()
	var broken = BAR.new()
	broken.path = GROUP_PATH
	_check(broken.quick_items(world)[0]["item"] == 41, "a corrupt file is ignored")
	DirAccess.remove_absolute(ProjectSettings.globalize_path(GROUP_PATH))

	# A stand-in entry with no group falls back on its flags.
	_check(BAR.quick_group_of({"healing": true}) == "healing" and BAR.quick_group_of({"hostile": true, "thrown": true}) == "grenades" and BAR.quick_group_of({}) == "other", "a missing group is guessed from the flags")

	# The HUD: a button per group, the count with the total, H, and the hover row.
	var camera := Camera3D.new()
	add_child(camera)
	camera.current = true
	var hud: CanvasLayer = HUD.new()
	add_child(hud)
	hud.setup(world)
	hud.bar.path = GROUP_PATH
	hud.camera = camera
	hud.update(0.1)
	hud.update(0.1)
	_check(hud._quick_buttons.size() == 5, "a button per group: %d" % hud._quick_buttons.size())
	_check((hud._quick_buttons[0].get_node("Count") as Label).text == "x4 / 6", "the count shows the total when it differs: %s" % (hud._quick_buttons[0].get_node("Count") as Label).text)
	_check((hud._quick_buttons[1].get_node("Count") as Label).text == "x5", "and not when it does not")
	hud.handle_key(_key(KEY_H))
	_check(world.calls.back() == ["use_item_queued", 44, -1, "free"], "H uses the shield: %s" % [world.calls.back()])
	hud.open_quick_row(1)
	_check(hud._quick_row == null or not hud._quick_row.visible, "a group of one has no hover row")
	hud.open_quick_row(0)
	_check(hud._quick_row != null and hud._quick_row.visible and hud._quick_row_buttons.size() == 2, "a group of two shows a row of two")
	var before: int = world.calls.size()
	hud._quick_row_buttons[1].pressed.emit()
	_check(world.calls.size() == before, "choosing a member sends no command: %s" % [world.calls.slice(before)])
	_check(hud.bar.quick_items(world)[0]["item"] == 42 and hud.bar.quick_default_key("healing") == "2:4", "it makes that member the default")
	_check(hud._quick_row.visible and hud._quick_row_buttons.size() == 2, "and the row stays open")
	# A HUD button never takes keyboard focus, or Tab and Space after a click would move and press
	# buttons instead of switching the leader and pausing.
	var focusable: Array = hud.find_children("*", "BaseButton", true, false) \
			.filter(func(b: BaseButton) -> bool: return b.focus_mode != Control.FOCUS_NONE) \
			.map(func(b: BaseButton) -> String: return str(hud.get_path_to(b)))
	_check(not hud._slot_buttons.is_empty() and focusable.is_empty(), "no HUD button can take focus: %s" % [focusable])
	hud.handle_key(_key(KEY_V))
	_check(world.calls.back() == ["use_item_queued", 42, -1, "free"], "V then uses the chosen item: %s" % [world.calls.back()])
	hud.close_quick_row()
	_check(not hud._quick_row.visible, "the row closes")
	DirAccess.remove_absolute(ProjectSettings.globalize_path(GROUP_PATH))
	hud.queue_free()
	camera.queue_free()
	world.queue_free()


# The Stealth button at the left of the quick items and its key (Z): absent without a stealth
# field generator, greyed with the reason when the core would refuse, gold-framed while on; a
# press sends the Stealth skill on the leader, or says why not without sending.
func _check_stealth() -> void:
	var world := StubWorld.new()
	add_child(world)
	world.rows = [_member(0, true, "", 30, false)]
	var hud: CanvasLayer = HUD.new()
	add_child(hud)
	hud.setup(world)
	hud.bar.path = TEMP_BARS
	var notes: Array = []
	hud.commands.notice = func(text: String, _bad: bool) -> void: notes.append(text)
	hud.update(0.1)
	_check(hud._stealth_button == null, "no Stealth button without an adapter answer")
	world.stealth = {"stealthed": false, "generator": false, "refusal": "not_allowed"}
	hud.update(0.1)
	_check(hud._stealth_button == null, "no Stealth button without a generator")
	world.stealth = {"stealthed": false, "generator": true, "refusal": ""}
	hud.update(0.1)
	var b: Button = hud._stealth_button
	_check(b != null and b.get_parent() == hud._quick_box and b.get_index() == 0, "a generator shows the button first in the quick dock")
	_check(b != null and not b.disabled, "and it can be pressed")
	_check(b != null and b.find_child("Key", false, false) != null, "it carries its key cap")
	_check(_glyphs(b) == [], "a key, with the keyboard")
	PadInput.force_pad(true)
	hud.update(0.3)
	b = hud._stealth_button
	_check(_glyphs(b) == ["LT"], "with a gamepad the trigger of its wheel: %s" % [_glyphs(b)])
	PadInput.force_pad(false)
	hud.update(0.3)
	b = hud._stealth_button
	_check(_glyphs(b) == [] and b.has_node("Key"), "and the key again")
	var before := world.calls.size()
	b.pressed.emit()
	_check(world.calls.size() == before + 1 and world.calls.back() == ["use_skill", 2, -1], "a press sends the Stealth skill on the leader: %s" % [world.calls.back()])
	_check(hud.handle_key(_key(KEY_Z)), "Z is the Stealth key")
	_check(world.calls.back() == ["use_skill", 2, -1] and world.calls.size() == before + 2, "and sends it too")
	world.stealth = {"stealthed": true, "generator": true, "refusal": ""}
	hud.update(0.1)
	_check(hud._stealth_button == b, "the same button stays while it changes state")
	_check(str((b.get_node("Face/Caption") as Label).text) == "Stealth on", "on: the caption says so")
	_check(b.has_theme_stylebox_override("normal"), "on: gold-framed")
	world.stealth = {"stealthed": false, "generator": true, "refusal": "in_combat"}
	hud.update(0.1)
	_check(b.disabled and not b.has_theme_stylebox_override("normal"), "refused: greyed, frame gone")
	_check(hud._stealth_tip().contains("Not in combat"), "the tooltip says why: %s" % hud._stealth_tip())
	before = world.calls.size()
	hud.handle_key(_key(KEY_Z))
	_check(world.calls.size() == before and notes.size() == 0, "a refused toggle sends nothing")
	_check(hud._notice_label.text == "Not in combat", "and shows the reason: %s" % hud._notice_label.text)
	# Left stealth and took the generator off: the button goes; the quick items stay.
	world.stealth = {"stealthed": false, "generator": false, "refusal": "not_allowed"}
	hud.update(0.1)
	_check(hud._stealth_button == null and hud._quick_buttons.size() == world.quick.size(), "without a generator the button goes, the quick items stay")
	_check(HUD.stealth_refusal_text("not_allowed") == "Needs ranks in Stealth and a stealth field generator", "the no-ranks reason")
	world.queue_free()
	hud.queue_free()
