# SPDX-License-Identifier: GPL-3.0-or-later
#
# Parses the GLBs of a module on worker threads before the scene is built, so the build finds
# them ready. The parse (glTF JSON, accessors, clips, images, then the
# node tree) was most of a module load and is independent per file. Each worker runs
# `CREATURE_MODEL.parse`, which touches nothing shared; the results are handed over to
# `CREATURE_MODEL.prefetched` on the main thread, where `load_template` takes them. A model that
# was not prefetched is parsed when the scene asks for it, as before, so a wrong list costs time
# and never changes the picture. Presentation only: nothing here reads or changes core state.
#
# Two uses: a load (the scene waits for it under the loading screen, the worker budget, high priority)
# and the door prefetch in play (`background`: at most BACKGROUND_THREADS workers while the game
# runs, polled with `is_done`; module.gd). The background group is high priority too:
# a parse can wait for the main thread to service the rendering server, and at low priority its
# tasks held every low-priority worker the engine has (0.3 of the pool, 4 of 16), so an engine
# low-priority task the main thread waited for in its frame could never start. The game froze
# with every thread asleep (loading a save onto a new mod set).
# Capped at BACKGROUND_THREADS tasks it still leaves the frames
# their cores.
#
# No start takes every worker, and the starts running at once share one budget (`worker_budget`:
# the pool less RESERVED_WORKERS). A parse waits for the main thread, and the main thread can wait
# for the pool: a shader compiled for the first time (an empty shader cache) is compiled by worker
# tasks the main thread waits for. With the model and the stunt parse holding all twelve workers
# of a 12-thread laptop, the loading screen's shader warm-up waited for a compile no worker could
# start, and every worker waited for the main thread: a new game froze for good under the loading
# screen (fresh install). The warm-up also waits while a parse runs (`any_running`).
#
# The workers run a `Job`, never this object. A script function on a worker holds a reference to its own
# object while it runs, so when the owner dropped a start in the middle of a parse, a worker held the
# last reference: the clean-up below ran on that worker and waited for the group its own task belongs
# to, for good, and the game then hung at exit waiting for the worker (found by the
# smoke under load; the same for a scene freed in the middle of a load). With the job apart, this
# object goes on the thread that drops it, which can wait.
extends RefCounted

const CREATURE_MODEL := preload("res://scripts/creature_model.gd")

## Worker tasks of a background start (a quarter of a 16-thread machine).
const BACKGROUND_THREADS := 4
## Workers no parse may take, for the engine's own tasks the main thread waits for.
const RESERVED_WORKERS := 2

## Worker tasks the starts not yet finished may run at once, summed.
static var _busy := 0

var _job := Job.new()
var _group := -1
## This start's share of `_busy`.
var _cap := 0


## What the workers work on: the files and the results, each task writing its own slot. It must never
## wait for the pool (see the header: it can be freed on a worker).
class Job extends RefCounted:
	var paths := PackedStringArray()
	var copies := {}
	var results: Array = []
	var stunt := false
	# The size of each file, their sum, and how much of it is parsed (under `_lock`), in bytes.
	var sizes := PackedInt64Array()
	var total := 0
	var _parsed := 0.0
	var _lock := Mutex.new()

	func work(i: int) -> void:
		# How much of this file is told already (an array: the lambda changes it).
		var told := [0.0]
		var tell := func(share: float) -> void:
			_add(float(sizes[i]) * (share - float(told[0])))
			told[0] = share
		if stunt:
			results[i] = CREATURE_MODEL.parse_stunt(paths[i], int(copies.get(paths[i], 0)))
		else:
			results[i] = CREATURE_MODEL.parse(paths[i], tell)
		tell.call(1.0)

	func _add(bytes: float) -> void:
		_lock.lock()
		_parsed += bytes
		_lock.unlock()

	func parsed() -> float:
		_lock.lock()
		var bytes := _parsed
		_lock.unlock()
		return bytes


## Worker tasks every parse running at once may use together: the pool (one worker a logical
## processor, the engine's default) less RESERVED_WORKERS, at least one.
static func worker_budget() -> int:
	return maxi(1, OS.get_processor_count() - RESERVED_WORKERS)


## Worker tasks the parses started and not yet finished may use now.
static func busy_workers() -> int:
	return _busy


## Whether a parse is started and not yet finished: the main thread should not start work that
## waits for the pool meanwhile (shader_warmup.gd).
static func any_running() -> bool:
	return _busy > 0


## Starts parsing `paths` (distinct, non-empty), one worker task each, the biggest files first so
## that the last task to start is a small one.
## `stunt`: the files are stunt variants (`CREATURE_MODEL.parse_stunt`, `copies` ({path -> number}) is the
## sets of clips to copy ahead), which `finish` leaves in `CREATURE_MODEL.stunt_prefetched`.
## `background` uses at most BACKGROUND_THREADS workers, so the frames and the render thread
## keep their cores; high priority (see the header: low priority deadlocked the main thread).
func start(paths: PackedStringArray, copies := {}, background := false, stunt := false) -> void:
	_job = Job.new()
	_job.stunt = stunt
	_job.copies = copies
	var sized: Array = []
	for p in paths:
		var f := FileAccess.open(p, FileAccess.READ)
		sized.append([f.get_length() if f != null else 0, p])
	sized.sort_custom(func(a, b): return a[0] > b[0])
	for s in sized:
		_job.paths.append(s[1])
		_job.sizes.append(int(s[0]))
		_job.total += int(s[0])
	_job.results.resize(paths.size())
	_begin(background, "Parsing models ahead" if background else "Parsing models")


func _begin(background: bool, label: String) -> void:
	var tasks := _job.results.size()
	if tasks == 0:
		return
	# What is left of the budget, never less than one task (a start must make progress; the
	# warm-up waits for `any_running` either way).
	var want := mini(tasks, BACKGROUND_THREADS if background else worker_budget())
	_cap = clampi(worker_budget() - _busy, 1, want)
	_busy += _cap
	_group = WorkerThreadPool.add_group_task(_job.work, tasks, _cap, true, label)


## Whether every file is parsed.
func is_done() -> bool:
	return _group < 0 or WorkerThreadPool.is_group_task_completed(_group)


## The size of the files of the last `start`, in bytes.
func bytes_total() -> int:
	return _job.total


## How much of it is parsed (a file counts as it goes through its steps).
func bytes_done() -> float:
	return _job.parsed()


## The files of the last `start`, biggest first.
func paths() -> PackedStringArray:
	return _job.paths


## Waits for the workers (on the main thread, so the rendering server's queue is flushed while it
## waits: a worker's call into it may need that) and gives the results to `load_template`.
func finish() -> void:
	_wait()
	for r in _job.results:
		if r is Dictionary:
			var path: String = r["path"]
			if _job.stunt:
				# Kept for the actors that stage it; a failed parse is not kept (it is tried again).
				if r["ok"] and not CREATURE_MODEL.stunt_prefetched.has(path):
					CREATURE_MODEL.stunt_prefetched[path] = r
				continue
			# A file parsed twice (a door prefetch and a load): keep the first, free the second.
			if CREATURE_MODEL.prefetched.has(path):
				if r["node"] != null:
					(r["node"] as Node).free()
				continue
			CREATURE_MODEL.prefetched[path] = r
	_job.results.clear()


## Waits for the group (servicing the rendering server meanwhile) and gives back its budget.
func _wait() -> void:
	if _group >= 0:
		while not WorkerThreadPool.is_group_task_completed(_group):
			RenderingServer.force_sync()
			OS.delay_usec(500)
		WorkerThreadPool.wait_for_group_task_completion(_group)
		_group = -1
	_busy = maxi(0, _busy - _cap)
	_cap = 0


func _notification(what: int) -> void:
	# A start dropped without `finish` still gives its budget back (and its tasks end first). Inline:
	# a script's own methods cannot be called while it is being deleted.
	if what != NOTIFICATION_PREDELETE:
		return
	if _group >= 0:
		while not WorkerThreadPool.is_group_task_completed(_group):
			RenderingServer.force_sync()
			OS.delay_usec(500)
		WorkerThreadPool.wait_for_group_task_completion(_group)
		_group = -1
	_busy = maxi(0, _busy - _cap)
	_cap = 0
	# What was parsed and never handed over: nodes are not counted, so they are freed here.
	for r in _job.results:
		if r is Dictionary and r.get("node") != null:
			(r["node"] as Node).free()
	_job.results.clear()
