# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the loading screen's wait (scripts/start_veil.gd): a stub world stands in
# for CotoroidWorld.: a movie announced with a module change plays
# over the screen while the core's clock is held, so the screen's real-time cap ran out under
# the movie and the leader showed at the entry point when the movie ended. Checks:
#   * with no movie the screen lifts after the grace ticks, on a content camera, or at the cap;
#   * while a movie is pending it does not lift and does not use up its cap or its grace;
#   * once the movie is done it still waits for its ticks (the content's fade and shot);
#   * the bar shows how much of the load is done (scripts/load_progress.gd): it stands still when
#     nothing is done, never goes back when the rest is planned again, and is full at the lift.
# Prints START_VEIL_OK.
extends Node

const START_VEIL := preload("res://scripts/start_veil.gd")
const LOAD_PROGRESS := preload("res://scripts/load_progress.gd")

var _failures := 0


class StubWorld extends Node:
	var ticks := 0
	var movie := false
	var content := false

	func tick() -> int:
		return ticks

	func movie_pending() -> bool:
		return movie

	func camera_is_content() -> bool:
		return content


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("start_veil FAIL: %s" % what)


func _veil(w: StubWorld, grace: int) -> CanvasLayer:
	var veil: CanvasLayer = START_VEIL.new()
	add_child(veil)
	veil.cover()
	veil.lift_when_ready(w, grace)
	return veil


func _near(a: float, b: float) -> bool:
	return absf(a - b) < 0.001


func _check_progress() -> void:
	var p := LOAD_PROGRESS.new()
	_check(p.value() == 0.0, "nothing is done before a plan")
	p.part(0.5)
	p.enter("rooms")
	_check(p.value() == 0.0, "nothing is done without a plan")
	p.plan([["restore", 100.0], ["build", 300.0]])
	p.part(0.5)
	_check(_near(p.value(), 0.125), "half of the first stage")
	p.part(0.2)
	_check(_near(p.value(), 0.125), "a stage that reports less does not move the bar back")
	p.part(1.0)
	_check(_near(p.value(), 0.25), "the first stage done")
	# The rest is known better: it takes what is left of the bar.
	p.plan([["parse", 100.0], ["rooms", 100.0]])
	_check(_near(p.value(), 0.25), "a new plan does not move the bar")
	p.part(1.0)
	_check(_near(p.value(), 0.625), "half of what was left")
	p.enter("no such stage")
	_check(_near(p.value(), 0.625), "an unknown stage changes nothing")
	p.enter("rooms")
	p.part(7.0)
	_check(_near(p.value(), 1.0), "the last stage done")
	# An area with nothing in it.
	p = LOAD_PROGRESS.new()
	p.plan_build(0, 0, 0.0)
	var last := 0.0
	for stage in ["parse", "rooms", "entities", "panels", "settle"]:
		p.enter(stage)
		p.part(1.0)
		_check(p.value() >= last, "the stage %s does not go back" % stage)
		last = p.value()
	_check(_near(last, 1.0), "an empty area's stages fill the bar")


func _check_bar(w: StubWorld) -> void:
	var v: CanvasLayer = START_VEIL.new()
	add_child(v)
	v.cover()
	for i in 100:
		v._process(0.05)
	_check(v.bar_fraction() == 0.0, "the bar stands still while nothing is done")
	v.progress.plan([["restore", 100.0], ["settle", 100.0]])
	v.progress.part(1.0)
	v._process(0.016)
	var first: float = v.bar_fraction()
	_check(first > 0.0 and first < 0.5, "the bar moves towards what is done")
	for i in 100:
		v._process(0.05)
	_check(_near(v.bar_fraction(), 0.5), "and stops there")
	w.ticks = 0
	v.lift_when_ready(w, 4)
	w.ticks = 2
	for i in 20:
		v._process(0.05)
	_check(_near(v.bar_fraction(), 0.75), "the wait for the first picture is part of it")
	w.ticks = 4
	v._process(0.016)
	_check(not v.is_waiting() and v.bar_fraction() == 1.0, "the bar is full when the screen lifts")
	v.free()
	w.ticks = 0


func _ready() -> void:
	var w := StubWorld.new()
	add_child(w)
	_check_progress()
	_check_bar(w)

	# No movie: waits for its ticks, then lifts.
	var v := _veil(w, 2)
	v._process(0.016)
	_check(v.is_waiting(), "waits with no ticks")
	_check(v.holds_sound(), "holds the world's sound while it covers")
	w.ticks = 2
	v._process(0.016)
	_check(not v.is_waiting(), "lifts after the grace ticks")
	_check(not v.holds_sound(), "lets the world's sound go with the fade")
	v.free()

	# A screen kept hidden for a later load holds nothing until it is shown.
	var hidden: CanvasLayer = START_VEIL.new()
	add_child(hidden)
	hidden.cover_hidden()
	_check(not hidden.holds_sound(), "a hidden screen holds no sound")
	hidden.free()

	# No movie, no ticks: the real-time cap lifts it.
	v = _veil(w, 2)
	w.ticks = 2
	for i in 50:
		v._process(0.05)
	_check(not v.is_waiting(), "lifts at the real-time cap with a held clock")
	v.free()

	# A movie holds the clock: well past the cap, the screen stays.
	w.movie = true
	w.ticks = 100
	v = _veil(w, 2)
	for i in 400:
		v._process(0.05)
	_check(v.is_waiting(), "stays while a movie is pending (20 s)")
	w.content = true
	v._process(0.05)
	_check(v.is_waiting(), "a content camera does not lift it under a movie")

	# The movie ends: the clock runs, the screen waits for the content's ticks.
	w.content = false
	w.movie = false
	v._process(0.05)
	_check(v.is_waiting(), "waits for its ticks after the movie")
	w.ticks += 1
	v._process(0.05)
	_check(v.is_waiting(), "one tick is not the grace")
	w.ticks += 1
	v._process(0.05)
	_check(not v.is_waiting(), "lifts two ticks after the movie")
	v.free()

	# After the movie the cap starts over (a held clock still lifts it).
	w.movie = true
	v = _veil(w, 2)
	for i in 100:
		v._process(0.05)
	w.movie = false
	for i in 10:
		v._process(0.05)
	_check(v.is_waiting(), "the cap did not run under the movie")
	for i in 40:
		v._process(0.05)
	_check(not v.is_waiting(), "the cap runs after the movie")
	v.free()

	# A movie that never ends does not hold the screen for ever.
	w.movie = true
	v = _veil(w, 2)
	for i in 13000:
		v._process(0.05)
	_check(not v.is_waiting(), "the watchdog lifts it")
	v.free()

	if _failures == 0:
		print("START_VEIL_OK")
	get_tree().quit(1 if _failures > 0 else 0)
