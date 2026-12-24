# SPDX-License-Identifier: GPL-3.0-or-later
#
# Section timers for the main thread's frame. Off unless the frame
# bench turns them on; when off a lap is one static call that reads no clock.
#
#   var t := FRAME_SECTIONS.start()
#   ... work ...
#   t = FRAME_SECTIONS.lap(&"lighting", t)
#
# The bench takes the totals once a frame (`take`), so a section that runs several times in a frame
# is summed. Times are in microseconds.
extends RefCounted

static var on := false
static var _totals := {}


# The clock now, or 0 while the timers are off.
static func start() -> int:
	return Time.get_ticks_usec() if on else 0


# Adds the time since `since` to `name` and returns the clock now (the start of the next section).
static func lap(name: StringName, since: int) -> int:
	if not on:
		return 0
	var now := Time.get_ticks_usec()
	_totals[name] = int(_totals.get(name, 0)) + now - since
	return now


# This frame's totals by section; the next frame starts empty.
static func take() -> Dictionary:
	var out := _totals
	_totals = {}
	return out
