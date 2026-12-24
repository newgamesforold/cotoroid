# SPDX-License-Identifier: GPL-3.0-or-later
#
# Opt-in timing of a module load. Off unless `enable` is called
# (smoke/load_profile.gd does); when off, `begin` and `end` cost one comparison. `begin` hands
# back a start time in microseconds and `end` adds the time since to the named phase, so phases
# that nest are inclusive: the table printed by `report` marks them. Presentation only: nothing
# here reads or changes core state.
extends RefCounted

static var on := false
static var _usec := {}
static var _count := {}
## [resref, KiB, append ms, generate ms, copies] per template loaded, when on.
static var models: Array = []


static func enable() -> void:
	on = true
	_usec.clear()
	_count.clear()
	models.clear()


static func begin() -> int:
	return Time.get_ticks_usec() if on else 0


static func end(phase: String, started: int) -> void:
	if not on:
		return
	_usec[phase] = int(_usec.get(phase, 0)) + Time.get_ticks_usec() - started
	_count[phase] = int(_count.get(phase, 0)) + 1


static func add_count(phase: String, n: int) -> void:
	if on:
		_count[phase] = int(_count.get(phase, 0)) + n


## Adds `usec` to `phase` (a time measured elsewhere).
static func add(usec: int, phase: String) -> void:
	if on:
		_usec[phase] = int(_usec.get(phase, 0)) + usec
		_count[phase] = int(_count.get(phase, 0)) + 1


static func ms(phase: String) -> float:
	return float(_usec.get(phase, 0)) / 1000.0


static func count(phase: String) -> int:
	return int(_count.get(phase, 0))


## One line per phase: "load_profile: <phase>=<ms> n=<count>", in the order given.
static func report(phases: Array) -> void:
	for p in phases:
		print("load_profile: %s=%.1f n=%d" % [p, ms(p), count(p)])
