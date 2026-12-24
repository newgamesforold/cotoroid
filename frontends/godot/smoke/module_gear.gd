# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of scripts/gear.gd: the head gear on the head
# model's gogglehook and the lit lightsaber blades, on a synthetic module (no
# game content). The creature wears a mask and holds a weapon whose model has
# `powerup` and `powerdown` clips; the Rust test writes the content. The real
# core answers the model names; the state changes (combat, unequip, hidden)
# come from a stand-in for the world's gear queries (`gear.source`), because
# the synthetic module has no rules to start a fight.
extends Node

var _main: Node3D
var _world: CotoroidWorld
var _gear
# Frame time accumulated by this node's _process (the same delta the module sees).
var _t := 0.0
var _checks: Array = []


# Answers the three gear queries from tables that the checks edit; anything
# not in a table comes from the real world.
class Proxy extends RefCounted:
	var real: Object
	var head := {}
	var combat := {}
	var hidden := {}

	func _init(world: Object) -> void:
		real = world

	func entity_head_gear_model(i: int) -> String:
		return head[i] if head.has(i) else real.entity_head_gear_model(i)

	func entity_weapon_ready(i: int) -> bool:
		return combat[i] if combat.has(i) else real.entity_weapon_ready(i)

	func entity_head_gear_hidden(i: int) -> bool:
		return hidden[i] if hidden.has(i) else real.entity_head_gear_hidden(i)


func _ready() -> void:
	_main = load("res://scenes/module.tscn").instantiate()
	add_child(_main)
	_run.call_deferred()


func _process(delta: float) -> void:
	_t += delta


func _frames(n: int) -> void:
	for i in n:
		await get_tree().process_frame


# Waits until `seconds` of frame time have passed.
func _seconds(seconds: float) -> void:
	var until := _t + seconds
	var guard := 0
	while _t < until and guard < 100000:
		await get_tree().process_frame
		guard += 1


func _check(name: String, ok: bool) -> void:
	_checks.append(name)
	print("gear_smoke: %s=%s" % [name, "true" if ok else "false"])


func _entity(tag: String) -> int:
	for i in _world.entity_count():
		if _world.entity_tag(i) == tag:
			return i
	return -1


func _weapon(c: int) -> Node3D:
	return _main.get_entity_weapon_node(c, false)


func _blade(weapon: Node3D) -> Node3D:
	return weapon.find_child("blade", true, false) as Node3D


func _run() -> void:
	await _frames(5)
	if not _main.get("loaded"):
		printerr("gear_smoke: module did not load")
		get_tree().quit(3)
		return
	_world = _main.get_node("World")
	_gear = _main._gear
	var c := _entity("SYN_CREATURE")
	var p: int = _world.leader_index()
	if c < 0 or p < 0:
		printerr("gear_smoke: no creature or player")
		get_tree().quit(3)
		return

	# The real core and adapter: the model names, combat and the stub.
	_check("core_names_the_gear", _world.entity_head_gear_model(c) == "syn_mask_001" and _world.entity_right_weapon_model(c) == "w_syn_blade_001" and _world.entity_head_gear_model(p) == "")
	_check("combat_flag_is_exposed", not _world.entity_in_combat(c) and not _world.entity_in_combat(-1) and not _world.entity_in_combat(9999))
	# Drawn by the player: the leader is ready, a bystander is not, and it is no fight.
	_world.set_weapons_drawn(true)
	_check("weapons_draw_on_the_players_word", _world.entity_weapon_ready(p) and not _world.entity_weapon_ready(c) and not _world.entity_in_combat(p))
	_world.set_weapons_drawn(false)
	_check("and_are_put_away", not _world.entity_weapon_ready(p))
	_check("head_gear_hidden_is_stubbed_false", not _world.entity_head_gear_hidden(c))

	# The mask hangs on the head's gogglehook, in addition to the head.
	var entry: Dictionary = _gear._head_node.get(c, {})
	var mask: Node3D = entry.get("node")
	var head_root: Node = _gear._head_root(_main, c)
	_check("mask_attached", mask != null and _gear.stats["attached"] == 1)
	_check("mask_on_gogglehook", mask != null and mask.get_parent().name.to_lower() == "gogglehook")
	_check("mask_beside_the_head", head_root != null and mask != null and head_root.is_ancestor_of(mask) and head_root.get_parent().name.to_lower() == "headhook")

	# A saber is found by its clips, not by name.
	var weapon := _weapon(c)
	var sp: AnimationPlayer = _gear._saber_player(weapon) if weapon != null else null
	_check("saber_found_by_clips", sp != null and _gear.stats["sabers"] == 1 and "saber" not in String(_main._right_weapon_model[c]) and "lghtsbr" not in String(_main._right_weapon_model[c]))
	_check("mask_is_not_a_saber", mask != null and _gear._saber_player(mask) == null)
	var blade := _blade(weapon)

	# Built out of combat: the end pose of powerdown, dark.
	await _frames(3)
	_check("built_dark", _gear.stats["built_dark"] == 1 and _gear.stats["built_lit"] == 0 and blade.scale.x < 0.1 and sp.assigned_animation == "powerdown" and not sp.is_playing())
	print("gear_smoke: clip_lengths powerup=%.3f powerdown=%.3f powered=%.3f off=%.3f" % [sp.get_animation("powerup").length, sp.get_animation("powerdown").length, sp.get_animation("powered").length if sp.has_animation("powered") else -1.0, sp.get_animation("off").length if sp.has_animation("off") else -1.0])

	var proxy := Proxy.new(_world)
	_gear.source = proxy

	# The rising edge plays powerup; it ends lit.
	proxy.combat[c] = true
	await _seconds(0.1)
	_check("rising_edge_plays_powerup", sp.assigned_animation == "powerup" and sp.is_playing() and blade.scale.x > 0.05 and blade.scale.x < 0.9 and _gear.stats["powerups"] == 1)
	await _seconds(1.0)
	_check("lit_at_the_end_of_powerup", blade.scale.x > 0.95 and not sp.is_playing() and _gear.stats["lit_seen"] == 1)

	# The falling edge plays powerdown; it ends dark.
	proxy.combat[c] = false
	await _seconds(0.1)
	_check("falling_edge_plays_powerdown", sp.assigned_animation == "powerdown" and sp.is_playing() and blade.scale.x > 0.1 and blade.scale.x < 0.95 and _gear.stats["powerdowns"] == 1)
	await _seconds(0.6)
	_check("dark_at_the_end_of_powerdown", blade.scale.x < 0.1 and not sp.is_playing())

	# An edge in mid-transition reverses at the matching fraction: no jump.
	proxy.combat[c] = true
	await _seconds(0.4)
	var before: float = blade.scale.x
	proxy.combat[c] = false
	await _frames(2)
	var after: float = blade.scale.x
	print("gear_smoke: reverse before=%.3f after=%.3f" % [before, after])
	_check("reversal_has_no_jump", absf(after - before) < 0.2 and before > 0.2 and before < 0.8 and sp.assigned_animation == "powerdown" and sp.is_playing())
	await _seconds(0.6)
	_check("reversal_ends_dark", blade.scale.x < 0.1)

	# A held clock freezes the clip where it is; a release goes on from there.
	proxy.combat[c] = true
	await _seconds(0.3)
	_world.set_hold_clock_for_screens(true)
	_world.set_inventory_open(true)
	await _frames(3)
	var frozen_at: float = sp.current_animation_position
	var playing_held := sp.is_playing()
	await _seconds(0.3)
	_check("held_clock_freezes_the_blade", not playing_held and frozen_at > 0.1 and frozen_at < 0.8 and is_equal_approx(frozen_at, sp.current_animation_position))
	_world.set_inventory_open(false)
	_world.set_hold_clock_for_screens(false)
	await _seconds(0.1)
	_check("released_clock_goes_on", sp.current_animation_position > frozen_at or blade.scale.x > 0.95)
	await _seconds(1.0)
	_check("lit_again_after_the_hold", blade.scale.x > 0.95)

	# A weapon built in combat starts lit, without playing powerup.
	var powerups_before: int = _gear.stats["powerups"]
	var old_id := weapon.get_instance_id()
	_main._right_weapon_model[c] = ""
	await _frames(4)
	var weapon2 := _weapon(c)
	var sp2: AnimationPlayer = _gear._saber_player(weapon2) if weapon2 != null else null
	var blade2 := _blade(weapon2) if weapon2 != null else null
	_check("rebuilt_weapon_is_new", weapon2 != null and weapon2.get_instance_id() != old_id and _gear.stats["sabers"] == 2)
	_check("built_lit_starts_at_the_end", sp2 != null and _gear.stats["built_lit"] == 1 and blade2.scale.x > 0.95 and not sp2.is_playing() and _gear.stats["powerups"] == powerups_before)
	# And it goes dark on the falling edge as before.
	proxy.combat[c] = false
	await _seconds(0.6)
	_check("rebuilt_weapon_goes_dark", blade2.scale.x < 0.1)

	# A clip whose animations.2da row hides the held items (syn_work, syn_more) empties the hand
	# until a clip that does not starts; the body here has no clips of its own.
	_main._note_hands_clip(c, "pause1")
	var seen_before := _weapon(c).visible
	_main._note_hands_clip(c, "syn_work")
	await _frames(3)
	_check("a_hiding_clip_empties_the_hand", seen_before and not _weapon(c).visible)
	_main._note_hands_clip(c, "syn_more")
	_check("the_next_hiding_clip_keeps_it_empty", not _weapon(c).visible)
	_main._right_weapon_model[c] = ""
	await _frames(4)
	_check("a_weapon_attached_meanwhile_stays_unseen", _weapon(c) != null and _weapon(c) != weapon2 and not _weapon(c).visible)
	_main._note_hands_clip(c, "pause1")
	_check("the_next_clip_gives_it_back", _weapon(c).visible)
	# A saber throw: the flying blade takes the hand, its loop hides both hands as well.
	_main.set_hand_thrown(c, true)
	_main._note_hands_clip(c, "syn_work")
	_main._note_hands_clip(c, "pause1")
	var flying := _weapon(c).visible
	_main.set_hand_thrown(c, false)
	_check("a_thrown_weapon_waits_for_both", not flying and _weapon(c).visible)

	# Head gear follows the hidden flag, a new name, and an empty slot.
	proxy.hidden[c] = true
	await _frames(2)
	_check("head_gear_hides", mask != null and not mask.visible)
	proxy.hidden[c] = false
	await _frames(2)
	_check("head_gear_shows_again", mask != null and mask.visible)
	proxy.head[c] = "syn_mask_002"
	await _frames(2)
	var mask2: Node3D = _gear._head_node.get(c, {}).get("node")
	var hook: Node = mask2.get_parent() if mask2 != null else null
	_check("rebuilt_on_a_new_name", mask2 != null and mask2 != mask and hook != null and hook.name.to_lower() == "gogglehook" and hook.get_child_count() == 1 and _gear.stats["attached"] == 2)
	proxy.head[c] = ""
	await _frames(2)
	_check("removed_on_unequip", not _gear._head_node.has(c) and hook != null and hook.get_child_count() == 0)

	# Skips are counted: no model in the cache, and a head without the hook.
	proxy.head[c] = "syn_nothing_001"
	await _frames(2)
	_check("missing_model_is_skipped_and_counted", not _gear._head_node.has(c) and _gear.stats["no_glb"] == 1)
	var player_head_root: Node = _gear._head_root(_main, p)
	_check("player_head_has_no_hook", player_head_root != null and _main._find_node_ci(player_head_root, "gogglehook") == null)
	proxy.head[p] = "syn_mask_001"
	# An actor that holds no weapon has its gear looked at every GEAR_FRAMES frames (module.gd).
	await _frames(_main.GEAR_FRAMES + 1)
	_check("head_without_hook_is_skipped_and_counted", not _gear._head_node.has(p) and _gear.stats["no_hook"] == 1)
	# The attempt is not repeated every frame.
	await _frames(5)
	_check("skip_is_counted_once", _gear.stats["no_hook"] == 1 and _gear.stats["no_glb"] == 1)

	# Materials of a node attached later get the additive-glow fix-up.
	var mi := MeshInstance3D.new()
	var box := BoxMesh.new()
	var material := StandardMaterial3D.new()
	material.set_meta("extras", {"kotor": {"blending": "additive"}})
	box.material = material
	mi.mesh = box
	_gear.fix_materials(mi)
	_check("fixups_make_glows_additive", material.blend_mode == BaseMaterial3D.BLEND_MODE_ADD and material.shading_mode == BaseMaterial3D.SHADING_MODE_UNSHADED)
	mi.free()

	print("gear_smoke: stats %s" % str(_gear.stats))
	print("gear_smoke: done checks=%d" % _checks.size())
	get_tree().quit(0)
