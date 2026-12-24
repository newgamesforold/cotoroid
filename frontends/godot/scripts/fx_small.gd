# SPDX-License-Identifier: GPL-3.0-or-later
#
# A small host for the redesign's building blocks (fx_redesign/fx_rings.gd, fx_dust.gd,
# fx_distortion.gd, fx_ribbon.gd) where there is no cast: typed hits, beams and grenades, the
# retunes. It plays the part of the
# "kit" those modules ask for (distortion slots) and runs short looks of its own.
#
#   var kit = SMALL.new()               add it as a child of a node in the tree
#   var look = kit.look()               a SmallLook (an fx_look.gd): hand it to RINGS / DUST /
#                                       DISTORT / RIBBON as the `look`; null when too many are live
#   look.drive(callable)                callable(age, dt) -> bool, run each tick; false removes it
#   kit.tick(dt, held)                  advance every look (dt is 0 while held); call once a frame
#   kit.clear()                         free every look now
#   kit.counts                          made, refused (looks over MAX_LOOKS), distortion_fallback
#
# A look ends by itself once its parts are done (`finish` is called when it is made). Every cap
# that refuses something counts it and warns once. Presentation only.
extends Node

const MODERN_FX := preload("res://scripts/modern_fx.gd")

const MAX_LOOKS := 24
## Screen-texture reads one small look may hold (the brief's 8.3: two per cast; a hit takes one).
const MAX_SCREEN_READS := 1

var looks: Array = []
var counts := {"made": 0, "refused": 0, "distortion_fallback": 0}
var _warned := false


class SmallLook extends "res://scripts/fx_redesign/fx_look.gd":
	var _drivers: Array = []

	func drive(c: Callable) -> void:
		_drivers.append(c)

	func update(dt: float) -> void:
		for n in range(_drivers.size() - 1, -1, -1):
			if not (_drivers[n] as Callable).call(age, dt):
				_drivers.remove_at(n)


func look() -> Node3D:
	if looks.size() >= MAX_LOOKS:
		counts["refused"] = int(counts["refused"]) + 1
		if not _warned:
			_warned = true
			push_warning("fx_small: more than %d small looks live (the rest are skipped, counted as refused)" % MAX_LOOKS)
		return null
	var l := SmallLook.new()
	l.kit = self
	l.cast = {"player": false, "name": "", "gather_s": 0.0}
	add_child(l)
	l.finish()
	looks.append(l)
	counts["made"] = int(counts["made"]) + 1
	return l


func tick(dt: float, held: bool) -> void:
	for n in range(looks.size() - 1, -1, -1):
		var l: Node3D = looks[n]
		if not is_instance_valid(l):
			looks.remove_at(n)
			continue
		l.set_held(held)
		if not l.advance(dt):
			looks.remove_at(n)
			l.queue_free()


func clear() -> void:
	for l in looks:
		if is_instance_valid(l):
			l.kill()
			(l as Node).queue_free()
	looks.clear()


# ---- what fx_distortion.gd asks of a kit ----

func grant_distortion(l: Node) -> bool:
	if l == null or MODERN_FX.tier < MODERN_FX.FULL:
		return false
	var used := int(l.get_meta("fx_screen_reads", 0))
	if used >= MAX_SCREEN_READS:
		counts["distortion_fallback"] = int(counts["distortion_fallback"]) + 1
		return false
	l.set_meta("fx_screen_reads", used + 1)
	return true


func return_distortion(l: Node) -> void:
	if l != null and is_instance_valid(l):
		l.set_meta("fx_screen_reads", maxi(int(l.get_meta("fx_screen_reads", 0)) - 1, 0))


## Whole-screen effects belong to the casts; a small look has none.
func grant_screen_effect(_l: Node, _at: Vector3) -> bool:
	return false
