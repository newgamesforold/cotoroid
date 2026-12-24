# SPDX-License-Identifier: GPL-3.0-or-later
#
# Base of a designed look (one cast, or one script visual with no cast). A family's look extends
# this, overrides the phase callbacks it needs, and builds its parts from the shared modules
# (fx_distortion.gd, fx_gather.gd, fx_ribbon.gd, fx_rings.gd, fx_dust.gd, fx_light_pool.gd).
# The runner (power_fx.gd) sets `look_id`, `kit` (the runner itself) and `cast` before adding the
# node, then calls, in game-clock order (all times are game seconds; nothing runs while the clock
# is held):
#
#   on_gather(gather_s)    CastStarted: gather_s seconds until the core's impact tick
#   on_release()           CastCompleted (the impact tick; the brightest frame)
#   on_victim(entity)      once per creature the cast lands on (its target, its effects' targets,
#                          area victims); before or after on_release, never twice
#   on_hold(entity, s)     an effect of the cast with a length lands on `entity`; s < 0: no end known
#   on_pulse(entity)       a damage tick on a held creature (1.4 rule 2: pulse to 70 % for 0.25 s)
#   on_hold_end(entity)    the core removed the last held effect (or it expired)
#   on_cancel()            the cast failed before release
#   on_visual(entity, at)  a script visual with no cast (make_visual_look): entity -1 is a place
#
# `cast` holds: spell, name (FORCE_POWER_*), caster, target (-1 none), location (Vector3 or null),
# gather_s, player (bool: the player's own cast), side, area, hold_s (see arm_hold_s). Parts added
# with `add_part` are ticked and freed
# here; a part is a Node with `tick(dt) -> bool` (false: done) and optionally `set_held(bool)`.
# A look ends when `finish()` was called and its parts are all done (or `advance` returns false).
# `after(s, callable)` runs a callable s game seconds later (frozen while held).
# A look that draws something round a whole creature (ice, a barrier) says so in `envelops(entity)`;
# the Force aura of other looks (fx_body_aura.gd) hides on that creature meanwhile (brief 10 rule 2).
extends Node3D

var look_id := ""
var kit: Node = null
var cast := {}
## Saves rolled against this cast, by entity ("Failed" / "Succeeded" / "Immune"); see on_save.
var saves := {}
var age := 0.0
var held := false
var released := false
var finished := false
var _parts: Array = []
var _timers: Array = []


## (ADR-0062 V4) A script visual drew this look on its creature (or place) with no caster: draw only
## what lands on the target (`on_release`, `on_victim`, `on_hold`), never a gather, an arm or a bolt from
## a hand. `cast.caster` is then the target itself (or -1 at a place).
func target_only() -> bool:
	return bool(cast.get("target_only", false))


## (ADR-0062 V4) A script beam drew this look from its source to its target, with no cast behind it.
func from_beam() -> bool:
	return bool(cast.get("from_beam", false))


## The power's side from the game data ("light", "dark" or "universal"; brief 1.2a): the accent
## the look adds to its Force blue. See `PALETTE.accent(side)` and `gather_preset()`.
func side() -> String:
	return str(cast.get("side", "universal"))


## The hand-gather preset for this power's side ("light", "dark", or "blue" for universal).
func gather_preset() -> String:
	var s := side()
	return s if s == "light" or s == "dark" else "blue"


## The power's real reach from the core (brief 9.0): radius in metres (or `fallback` for a power
## the core gives no area), and whether it is centred on the caster.
func area_radius(fallback: float) -> float:
	var a: Dictionary = cast.get("area", {})
	return float(a.get("radius", fallback)) if not a.is_empty() else fallback


func area_on_caster(fallback: bool) -> bool:
	var a: Dictionary = cast.get("area", {})
	return bool(a.get("on_caster", fallback)) if not a.is_empty() else fallback


## Seconds from the release (the impact tick) until the caster lowers the arm (brief 11 rule 1): a
## beam or channel from the hand lasts this long, and a thrown saber is back in the hand by then.
## Never shorter than `minimum`.
func arm_hold_s(minimum := 0.25) -> float:
	return maxf(float(cast.get("hold_s", 0.8)), minimum)


## Whether `entity` resisted this cast (a save it made, or immunity; brief 9.0).
func resisted(entity: int) -> bool:
	return str(saves.get(entity, "Failed")) != "Failed"


## A save `entity` rolled against this cast: "Failed", "Succeeded" or "Immune". Already stored in
## `saves` when this is called.
func on_save(_entity: int, _result: String) -> void:
	pass


func on_gather(_gather_s: float) -> void:
	pass


func on_release() -> void:
	released = true


func on_victim(_entity: int) -> void:
	pass


func on_hold(_entity: int, _seconds: float) -> void:
	pass


func on_pulse(_entity: int) -> void:
	pass


func on_hold_end(_entity: int) -> void:
	pass


func on_cancel() -> void:
	finish()


## (resume) The power still holds `entity` after an area change or a restore, `seconds` more (-1:
## until its effect is removed): draw the lasting part only, as if long released, with no gather or
## release burst. False when this look cannot resume (it is then freed and nothing is drawn).
func on_resume(_entity: int, _seconds: float) -> bool:
	return false


func on_visual(_entity: int, _at: Vector3) -> void:
	pass


## An effect of this cast was applied to `entity`: its kind (the event's `kind`, such as "LightsaberThrow")
## and `values` (entities in them are core slots: `kit.slot_entity`). Before `on_victim` for that entity.
func on_effect(_entity: int, _kind: String, _values: Array) -> void:
	pass


## True while this look surrounds `entity` (Stasis ice, a Force barrier): other looks' body auras hide
## on it meanwhile (brief 10 rule 2; power_fx.gd `envelops`). Default: it does not.
func envelops(_entity: int) -> bool:
	return false


## Called every frame with the game seconds since the last (0 while held), after the parts.
func update(_dt: float) -> void:
	pass


func finish() -> void:
	finished = true


func add_part(part: Node) -> Node:
	if part == null:
		return null
	if part.get_parent() == null:
		add_child(part)
	_parts.append(part)
	if part.has_method("set_held"):
		part.set_held(held)
	return part


func part_count() -> int:
	return _parts.size()


func after(seconds: float, what: Callable) -> void:
	_timers.append({"left": seconds, "call": what})


func set_held(h: bool) -> void:
	held = h
	for p in _parts:
		if is_instance_valid(p) and p.has_method("set_held"):
			p.set_held(h)


## One frame; false when the look is over.
func advance(dt: float) -> bool:
	if held:
		dt = 0.0
	age += dt
	for n in range(_timers.size() - 1, -1, -1):
		var t: Dictionary = _timers[n]
		t["left"] = float(t.left) - dt
		if float(t.left) <= 0.0:
			_timers.remove_at(n)
			(t.call as Callable).call()
	update(dt)
	for n in range(_parts.size() - 1, -1, -1):
		var p: Variant = _parts[n]
		if not (is_instance_valid(p) and p is Node):
			_parts.remove_at(n)
			continue
		if not p.tick(dt):
			_parts.remove_at(n)
			(p as Node).queue_free()
	return not (finished and _parts.is_empty() and _timers.is_empty())


## Free everything at once (a reset).
func kill() -> void:
	for p in _parts:
		if is_instance_valid(p):
			(p as Node).queue_free()
	_parts.clear()
	_timers.clear()
	finished = true
