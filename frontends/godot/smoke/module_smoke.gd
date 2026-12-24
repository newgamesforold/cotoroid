# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless module smoke test. Loads a module into the core, issues a fixed
# command script, runs exactly N ticks and prints
#     player_mm=<x>,<y>,<z>
#     ticks=<n> hash=<hex>
# then quits. The hash must equal a pure-Rust run of the same commands
# (`cotoroid-cli module run`, or the Rust test for synthetic content).
#
# User args (after `--`):
#   --profile=<p> --module=<m>                 content profile, or
#   --content=<dir> --cache=<dir> --module=<m> loose (synthetic) content
#   --ticks=N --seed=S
#   --pc-class=<ROW|LABEL[:LEVEL]> (repeatable, at most 3), --pc-gender=<male|female|N>,
#   --pc-appearance=<ROW>, --pc-abilities=S,D,C,I,W,CH  the player, the same text
#                    as `cotoroid-cli module run --pc-class ...` (ADR-0019). The
#                    run header line `run header: player spec {...}` is printed
#                    as the CLI prints it; a bad value exits 3 with the error.
#   --pc-power=<ROW> (repeatable), --pc-force-points=N, --pc-skill=ROW:RANKS
#                    (repeatable): the player's Force powers and points and skill
#                    ranks, the text of `cotoroid-cli module run --pc-power`,
#                    `--pc-force-points`, `--pc-skill` (ADR-0028, ADR-0030).
#   --load-script=<name>, --run-script=T:SCRIPT[:INDEX]  **Test-only.** Load a
#                    content script besides the module's own, and run it at
#                    core tick T with entity INDEX (the player when absent) as
#                    OBJECT_SELF (repeatable; `--load-script` and `--run-script`
#                    of `cotoroid-cli module run`). Reaches, for example, a
#                    script that calls `CreateObject`: the run then ends with
#                    `entities_at_end` above the `entities` of the start.
#   --move=T:x,y,z   player move to core millimetres at core tick T (repeatable)
#   --click=x,z      click-to-move: pick the walkmesh straight below Godot
#                    (x, 1000, z) and move the player there (before tick 1)
#   --steer=T:FACING:GAIT  steer the player at core tick T along the core
#                    facing FACING (0..65535) with GAIT in {stop,walk,run}
#                    (repeatable). Command ids are 1, 2, ... in the order the
#                    clicks, moves and steers are given.
#   Entity words: where a word below says TARGET or ACTOR, `N` is a
#                    frontend entity index that must exist at load, and `#N` is the
#                    entity handle with index N and generation 0, for an entity a script
#                    makes later (a party member, a created creature) as the CLI uses
#                    `--set-leader 7950:#261` and `--interact 8050:#32@#261`. The core
#                    refuses a handle that names nothing at its tick.
#   --interact=T:TARGET[:append][@ACTOR]  Interact of the leader (or of ACTOR) with
#                    entity TARGET (the `#N` of `cotoroid-cli`, as an index) at
#                    core tick T (repeatable; the `interact words` that
#                    `cotoroid-cli module run --interact` prints). Scheduled
#                    after the steers and before the replies, in the order
#                    given (the CLI numbers them the same way).
#   --attack=T:TARGET[:append]  Attack of the leader on entity TARGET at core
#                    tick T (repeatable; the `attack words` that
#                    `cotoroid-cli module run --attack` prints; ADR-0022).
#                    Scheduled after the interactions and before the replies.
#   --use-item=T:ACTOR:ITEM:TARGET  UseItem of ACTOR (the leader) with the item id ITEM
#                    on entity TARGET at core tick T (repeatable; the `action
#                    words` of `cotoroid-cli module run --use-item`; ADR-0030).
#                    Scheduled after the attacks and before the takes.
#   --lock=INDEX     **Test-only.** Lock the door or container with entity INDEX
#                    before the run (repeatable; `--lock` of `cotoroid-cli module run`).
#   --security=T:INDEX[:append], --bash=T:INDEX[:append]  Security or Bash of the
#                    leader on the locked entity INDEX at core tick T (repeatable;
#                    the `action words` of `--security` and `--bash`).
#   --cast=T:ACTOR:POWER:TARGET  CastPower of the leader (ACTOR an entity index,
#                    POWER a `spells.2da` row) at core tick T (repeatable; the
#                    `action words` of `--cast`).
#   --mode-attack=T:ACTOR:TARGET:MODE  ModeAttack of the leader on entity TARGET at
#                    core tick T (MODE a word such as `power-attack`; repeatable; the
#                    `action words` of `--mode-attack`; ADR-0022 amendment 12).
#   --use-skill=T:ACTOR:SKILL:TARGET[:ITEM]  UseSkill of the leader (SKILL a
#                    `skills.2da` row, ITEM an item id, none: the core picks) at core
#                    tick T (repeatable; the `action words` of `--use-skill`; ADR-0042).
#   --take=T:INDEX[:ITEM|all]  TakeItem (ITEM an item id) or TakeAll of the leader
#                    from the container with entity INDEX at core tick T
#                    (repeatable; the `take words` of `cotoroid-cli module run
#                    --take`; ADR-0025 amendment 1). Scheduled after the attacks.
#   --equip=T:ITEM:SLOT  Equip of the leader (ITEM an item id, SLOT a slot
#                    number) at core tick T (repeatable; the `equip words` of
#                    `cotoroid-cli module run --equip`). Scheduled after the
#                    takes and before the set-leaders and the replies.
#   --set-leader=T:TARGET  SetLeader for entity TARGET (a descriptor index, the
#                    `#N` of `cotoroid-cli`) at core tick T (repeatable; the
#                    `set-leader words` that `cotoroid-cli module run
#                    --set-leader` prints; ADR-0027). Scheduled after the
#                    equips and before the replies.
#   --level-up=auto  the automatic level-up policy (`--level-up auto` of the CLI):
#                    every pending level of the player is taken at the end of its tick.
#   --buy=T:STORE:ITEM[:COUNT], --sell=T:STORE:ITEM[:COUNT], --close-store=T  Buy,
#                    Sell and CloseStore of the leader at core tick T (repeatable;
#                    the CLI words of the same names, STORE a frontend entity index,
#                    ITEM an item id; protocol v19, ADR-0037). Scheduled after the
#                    equips and before the set-leaders.
#   --party-select=T:SLOTS  ChooseParty at core tick T with the NPC ids SLOTS
#                    (comma separated, empty = none; repeatable; the
#                    `party-select words` that `cotoroid-cli module run
#                    --party-select` prints; ADR-0027 amendment 1). Scheduled
#                    after the set-leaders and before the replies. A headless
#                    run never holds the clock for the screen.
#   --galaxy-pick=T:PLANET, --galaxy-pick=T:cancel  ChoosePlanet (PLANET a row of
#                    the planet table) or CancelGalaxyMap at core tick T (repeatable;
#                    the `galaxy-pick words` of the CLI; protocol v25, ADR-0040).
#                    Scheduled after the party-selects and before the replies. A
#                    headless run never holds the clock for the map. Prints
#                    `galaxy-pick=... id=N`.
#   --reply=T:NODE:IDX  answer the conversation node NODE (a DialogueNodeId
#                    number) with offered-reply index IDX at core tick T
#                    (repeatable; the words `cotoroid-cli module run` prints
#                    for the replies it generated). Scheduled after the moves
#                    and steers, in the order given; ids continue after them.
#                    Prints `reply=... id=N`, never any dialogue text.
extends Node

var _ticks := 600
var _world: CotoroidWorld
var _frames := 0
var _start_entities := 0


func _ready() -> void:
	var profile := ""
	var module := ""
	var content := ""
	var cache := ""
	var seed := 0
	var moves: Array[String] = []
	var clicks: Array[String] = []
	var steers: Array[String] = []
	var replies: Array[String] = []
	var interacts: Array[String] = []
	var attacks: Array[String] = []
	var set_leaders: Array[String] = []
	var locks: Array[String] = []
	var use_items: Array[String] = []
	var securities: Array[String] = []
	var bashes: Array[String] = []
	var casts: Array[String] = []
	var mode_attacks: Array[String] = []
	var use_skills: Array[String] = []
	var party_selects: Array[String] = []
	var galaxy_picks: Array[String] = []
	var takes: Array[String] = []
	var equips: Array[String] = []
	var buys: Array[String] = []
	var sells: Array[String] = []
	var close_stores: Array[String] = []
	var level_up_auto := false
	var pc_classes := PackedStringArray()
	var pc_gender := ""
	var pc_appearance := ""
	var pc_abilities := ""
	var pc_powers := PackedStringArray()
	var pc_force_points := ""
	var pc_skills := PackedStringArray()
	var load_scripts := PackedStringArray()
	var run_scripts: Array[String] = []
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--profile="):
			profile = arg.get_slice("=", 1)
		elif arg.begins_with("--module="):
			module = arg.get_slice("=", 1)
		elif arg.begins_with("--content="):
			content = arg.substr(10)
		elif arg.begins_with("--cache="):
			cache = arg.substr(8)
		elif arg.begins_with("--ticks="):
			_ticks = arg.get_slice("=", 1).to_int()
		elif arg.begins_with("--seed="):
			seed = arg.get_slice("=", 1).to_int()
		elif arg.begins_with("--move="):
			moves.append(arg.substr(7))
		elif arg.begins_with("--click="):
			clicks.append(arg.substr(8))
		elif arg.begins_with("--steer="):
			steers.append(arg.substr(8))
		elif arg.begins_with("--interact="):
			interacts.append(arg.substr(11))
		elif arg.begins_with("--attack="):
			attacks.append(arg.substr(9))
		elif arg.begins_with("--lock="):
			locks.append(arg.substr(7))
		elif arg.begins_with("--use-item="):
			use_items.append(arg.substr(11))
		elif arg.begins_with("--security="):
			securities.append(arg.substr(11))
		elif arg.begins_with("--bash="):
			bashes.append(arg.substr(7))
		elif arg.begins_with("--cast="):
			casts.append(arg.substr(7))
		elif arg.begins_with("--mode-attack="):
			mode_attacks.append(arg.substr(14))
		elif arg.begins_with("--use-skill="):
			use_skills.append(arg.substr(12))
		elif arg.begins_with("--set-leader="):
			set_leaders.append(arg.substr(13))
		elif arg.begins_with("--party-select="):
			party_selects.append(arg.substr(15))
		elif arg.begins_with("--galaxy-pick="):
			galaxy_picks.append(arg.substr(14))
		elif arg.begins_with("--take="):
			takes.append(arg.substr(7))
		elif arg.begins_with("--equip="):
			equips.append(arg.substr(8))
		elif arg.begins_with("--buy="):
			buys.append(arg.substr(6))
		elif arg.begins_with("--sell="):
			sells.append(arg.substr(7))
		elif arg.begins_with("--close-store="):
			close_stores.append(arg.substr(14))
		elif arg == "--level-up=auto":
			level_up_auto = true
		elif arg.begins_with("--reply="):
			replies.append(arg.substr(8))
		elif arg.begins_with("--pc-class="):
			pc_classes.append(arg.substr(11))
		elif arg.begins_with("--pc-gender="):
			pc_gender = arg.substr(12)
		elif arg.begins_with("--pc-appearance="):
			pc_appearance = arg.substr(16)
		elif arg.begins_with("--pc-abilities="):
			pc_abilities = arg.substr(15)
		elif arg.begins_with("--pc-power="):
			pc_powers.append(arg.substr(11))
		elif arg.begins_with("--pc-force-points="):
			pc_force_points = arg.substr(18)
		elif arg.begins_with("--pc-skill="):
			pc_skills.append(arg.substr(11))
		elif arg.begins_with("--load-script="):
			load_scripts.append(arg.substr(14))
		elif arg.begins_with("--run-script="):
			run_scripts.append(arg.substr(13))
	_world = CotoroidWorld.new()
	_world.seed = seed
	_world.record = true
	_world.tick_limit = _ticks
	_world.pc_class = pc_classes
	_world.pc_gender = pc_gender
	_world.pc_appearance = pc_appearance
	_world.pc_abilities = pc_abilities
	_world.pc_power = pc_powers
	_world.pc_force_points = pc_force_points
	_world.pc_skill = pc_skills
	_world.test_scripts = load_scripts
	add_child(_world)
	var ok := false
	if content != "":
		ok = _world.load_module_dir(content, cache, module)
	else:
		ok = _world.load_module(profile, module)
	if not ok:
		printerr("module_smoke: load failed: %s" % _world.last_error())
		get_tree().quit(3)
		return
	_world.set_level_up_auto(level_up_auto)
	var player := _world.player_index()
	for rs in run_scripts:
		var parts := rs.split(":")
		if parts.size() < 2 or parts.size() > 3:
			printerr("module_smoke: bad --run-script=%s (want T:SCRIPT[:INDEX])" % rs)
			get_tree().quit(5)
			return
		var target: int = parts[2].to_int() if parts.size() == 3 else -1
		if not _world.force_script(parts[0].to_int(), parts[1], target):
			printerr("module_smoke: --run-script=%s was refused (add --load-script=%s)" % [rs, parts[1]])
			get_tree().quit(5)
			return
		print("run-script=%s" % rs)
	for c in clicks:
		var parts := c.split(",")
		var hit: Variant = _world.pick(Vector3(parts[0].to_float(), 1000.0, parts[1].to_float()), Vector3(0.0, -1.0, 0.0))
		if hit == null:
			printerr("module_smoke: click %s hit no walkmesh" % c)
			get_tree().quit(4)
			return
		_world.move_to(player, hit)
		print("click=%s" % [hit])
	for m in moves:
		var tick := m.get_slice(":", 0).to_int()
		var xyz := m.get_slice(":", 1).split(",")
		_world.schedule_move_mm(tick, player, xyz[0].to_int(), xyz[1].to_int(), xyz[2].to_int())
	for s in steers:
		var parts := s.split(":")
		if parts.size() != 3:
			printerr("module_smoke: bad --steer=%s (want T:FACING:GAIT)" % s)
			get_tree().quit(5)
			return
		var id := _world.schedule_steer_facing(parts[0].to_int(), player, parts[1].to_int(), parts[2])
		if id < 0:
			printerr("module_smoke: --steer=%s was refused" % s)
			get_tree().quit(5)
			return
		print("steer=%s id=%d" % [s, id])
	for it in interacts:
		# T:TARGET[:append][@ACTOR]; TARGET and ACTOR are N (a frontend index) or #N (a handle).
		var actor := it.get_slice("@", 1) if "@" in it else ""
		var parts := it.get_slice("@", 0).split(":")
		if parts.size() < 2 or parts.size() > 3:
			printerr("module_smoke: bad --interact=%s (want T:INDEX[:append])" % it)
			get_tree().quit(5)
			return
		var append := parts.size() == 3 and parts[2] == "append"
		var id := _world.schedule_interact_word(parts[0].to_int(), parts[1], append, actor)
		if id < 0:
			printerr("module_smoke: --interact=%s was refused" % it)
			get_tree().quit(5)
			return
		print("interact=%s id=%d" % [it, id])
	for at in attacks:
		var parts := at.split(":")
		if parts.size() < 2 or parts.size() > 3:
			printerr("module_smoke: bad --attack=%s (want T:INDEX[:append])" % at)
			get_tree().quit(5)
			return
		var append := parts.size() == 3 and parts[2] == "append"
		var id := _world.schedule_attack_word(parts[0].to_int(), parts[1], append)
		if id < 0:
			printerr("module_smoke: --attack=%s was refused" % at)
			get_tree().quit(5)
			return
		print("attack=%s id=%d" % [at, id])
	for l in locks:
		if not _world.lock_object(l.to_int()):
			printerr("module_smoke: --lock=%s cannot be locked" % l)
			get_tree().quit(5)
			return
	for u in use_items:
		var parts := u.split(":")
		if parts.size() != 4:
			printerr("module_smoke: bad --use-item=%s (want T:ACTOR:ITEM:TARGET)" % u)
			get_tree().quit(5)
			return
		var id := _world.schedule_use_item(parts[0].to_int(), parts[1].to_int(), parts[2].to_int(), parts[3].to_int())
		if id < 0:
			printerr("module_smoke: --use-item=%s was refused" % u)
			get_tree().quit(5)
			return
		print("use-item=%s id=%d" % [u, id])
	if not _schedule_lock_words(securities, false, "security"):
		return
	if not _schedule_lock_words(bashes, true, "bash"):
		return
	for c in casts:
		var parts := c.split(":")
		if parts.size() != 4:
			printerr("module_smoke: bad --cast=%s (want T:ACTOR:POWER:TARGET)" % c)
			get_tree().quit(5)
			return
		var id := _world.schedule_cast(parts[0].to_int(), parts[1].to_int(), parts[2].to_int(), parts[3].to_int())
		if id < 0:
			printerr("module_smoke: --cast=%s was refused" % c)
			get_tree().quit(5)
			return
		print("cast=%s id=%d" % [c, id])
	for m in mode_attacks:
		var parts := m.split(":")
		if parts.size() != 4:
			printerr("module_smoke: bad --mode-attack=%s (want T:ACTOR:TARGET:MODE)" % m)
			get_tree().quit(5)
			return
		var id := _world.schedule_mode_attack(parts[0].to_int(), parts[1].to_int(), parts[2].to_int(), parts[3])
		if id < 0:
			printerr("module_smoke: --mode-attack=%s was refused" % m)
			get_tree().quit(5)
			return
		print("mode-attack=%s id=%d" % [m, id])
	for sk in use_skills:
		var parts := sk.split(":")
		if parts.size() < 4 or parts.size() > 5:
			printerr("module_smoke: bad --use-skill=%s (want T:ACTOR:SKILL:TARGET[:ITEM])" % sk)
			get_tree().quit(5)
			return
		var item := parts[4].to_int() if parts.size() == 5 else -1
		var id := _world.schedule_use_skill(parts[0].to_int(), parts[1].to_int(), parts[2].to_int(), parts[3].to_int(), item)
		if id < 0:
			printerr("module_smoke: --use-skill=%s was refused" % sk)
			get_tree().quit(5)
			return
		print("use-skill=%s id=%d" % [sk, id])
	for tk in takes:
		var parts := tk.split(":")
		if parts.size() != 3:
			printerr("module_smoke: bad --take=%s (want T:INDEX:ITEM|all)" % tk)
			get_tree().quit(5)
			return
		var item := -1 if parts[2] == "all" else parts[2].to_int()
		var id := _world.schedule_take(parts[0].to_int(), parts[1].to_int(), item)
		if id < 0:
			printerr("module_smoke: --take=%s was refused" % tk)
			get_tree().quit(5)
			return
		print("take=%s id=%d" % [tk, id])
	for eq in equips:
		var parts := eq.split(":")
		if parts.size() != 3:
			printerr("module_smoke: bad --equip=%s (want T:ITEM:SLOT)" % eq)
			get_tree().quit(5)
			return
		var id := _world.schedule_equip(parts[0].to_int(), parts[1].to_int(), parts[2].to_int())
		if id < 0:
			printerr("module_smoke: --equip=%s was refused" % eq)
			get_tree().quit(5)
			return
		print("equip=%s id=%d" % [eq, id])
	if not _schedule_store_words(buys, sells, close_stores):
		return
	for sl in set_leaders:
		var parts := sl.split(":")
		if parts.size() != 2:
			printerr("module_smoke: bad --set-leader=%s (want T:INDEX)" % sl)
			get_tree().quit(5)
			return
		var id := _world.schedule_set_leader_word(parts[0].to_int(), parts[1])
		if id < 0:
			printerr("module_smoke: --set-leader=%s was refused" % sl)
			get_tree().quit(5)
			return
		print("set-leader=%s id=%d" % [sl, id])
	for ps in party_selects:
		var parts := ps.split(":")
		if parts.size() != 2:
			printerr("module_smoke: bad --party-select=%s (want T:SLOTS)" % ps)
			get_tree().quit(5)
			return
		var members := PackedInt32Array()
		for slot in parts[1].split(",", false):
			members.append(slot.to_int())
		var id := _world.schedule_choose_party(parts[0].to_int(), members)
		if id < 0:
			printerr("module_smoke: --party-select=%s was refused" % ps)
			get_tree().quit(5)
			return
		print("party-select=%s id=%d" % [ps, id])
	for gp in galaxy_picks:
		var parts := gp.split(":")
		if parts.size() != 2 or not parts[0].is_valid_int() or not (parts[1] == "cancel" or parts[1].is_valid_int()):
			printerr("module_smoke: bad --galaxy-pick=%s (want T:PLANET or T:cancel)" % gp)
			get_tree().quit(5)
			return
		var id := _world.schedule_galaxy_cancel(parts[0].to_int()) if parts[1] == "cancel" else _world.schedule_galaxy_pick(parts[0].to_int(), parts[1].to_int())
		if id < 0:
			printerr("module_smoke: --galaxy-pick=%s was refused" % gp)
			get_tree().quit(5)
			return
		print("galaxy-pick=%s id=%d" % [gp, id])
	for r in replies:
		var parts := r.split(":")
		if parts.size() != 3:
			printerr("module_smoke: bad --reply=%s (want T:NODE:IDX)" % r)
			get_tree().quit(5)
			return
		var id := _world.schedule_reply_leader(parts[0].to_int(), parts[1].to_int(), parts[2].to_int())
		if id < 0:
			printerr("module_smoke: --reply=%s was refused" % r)
			get_tree().quit(5)
			return
		print("reply=%s id=%d" % [r, id])
	_start_entities = _world.entity_count()
	print("module_smoke: rooms=%d entities=%d player=%d" % [_world.room_count(), _world.entity_count(), player])
	_world.tick_batch.connect(_on_tick_batch)


# Schedules the store words of the CLI (`--buy`, `--sell`, `--close-store`), in that
# order, after the equips; false after printing the error and quitting.
func _schedule_store_words(buys: Array[String], sells: Array[String], closes: Array[String]) -> bool:
	for kind in ["buy", "sell"]:
		for w in (buys if kind == "buy" else sells):
			var parts := w.split(":")
			if parts.size() < 3 or parts.size() > 4:
				printerr("module_smoke: bad --%s=%s (want T:STORE:ITEM[:COUNT])" % [kind, w])
				get_tree().quit(5)
				return false
			var count: int = parts[3].to_int() if parts.size() == 4 else 1
			var id: int
			if kind == "buy":
				id = _world.schedule_buy(parts[0].to_int(), parts[1].to_int(), parts[2].to_int(), count)
			else:
				id = _world.schedule_sell(parts[0].to_int(), parts[1].to_int(), parts[2].to_int(), count)
			if id < 0:
				printerr("module_smoke: --%s=%s was refused" % [kind, w])
				get_tree().quit(5)
				return false
			print("%s=%s id=%d" % [kind, w, id])
	for c in closes:
		var id := _world.schedule_close_store(c.to_int())
		if id < 0:
			printerr("module_smoke: --close-store=%s was refused" % c)
			get_tree().quit(5)
			return false
		print("close-store=%s id=%d" % [c, id])
	return true


# Schedules the `--security` (bash false) or `--bash` words of the leader;
# false after printing the error and quitting.
func _schedule_lock_words(words: Array[String], bash: bool, option: String) -> bool:
	for w in words:
		var parts := w.split(":")
		if parts.size() < 2 or parts.size() > 3:
			printerr("module_smoke: bad --%s=%s (want T:INDEX[:append])" % [option, w])
			get_tree().quit(5)
			return false
		var append: bool = parts.size() == 3 and parts[2] == "append"
		var id: int = _world.schedule_lock_action(parts[0].to_int(), parts[1].to_int(), bash, append)
		if id < 0:
			printerr("module_smoke: --%s=%s was refused" % [option, w])
			get_tree().quit(5)
			return false
		print("%s=%s id=%d" % [option, w, id])
	return true


func _on_tick_batch(tick: int, _ticks_run: int, _moved: int, _reached: int, _rejected: int) -> void:
	if tick >= _ticks:
		var p := _world.position_mm(_world.player_index())
		print("player_mm=%d,%d,%d" % [p[0], p[1], p[2]])
		print("presentation: %s" % _world.presentation_text())
		# Entities the core added at run time (a party NPC made from its template)
		# have an index at the end of the table.
		print("module_smoke: entities_at_end=%d" % _world.entity_count())
		# What the scene reads to build a node for each of them.
		for i in range(_start_entities, _world.entity_count()):
			print("module_smoke: new entity %d kind=%s tag=%s model=%s alive=%s" % [i, _world.entity_kind(i), _world.entity_tag(i), _world.entity_model(i), _world.entity_alive(i)])
		print("module=%s" % _world.module_name())
		print("ticks=%d hash=%s" % [_world.tick(), _world.determinism_hash()])
		get_tree().quit(0)


func _physics_process(_delta: float) -> void:
	_frames += 1
	if _frames > _ticks * 10 + 600:
		printerr("module_smoke: timed out at tick %d of %d" % [_world.tick(), _ticks])
		get_tree().quit(2)
