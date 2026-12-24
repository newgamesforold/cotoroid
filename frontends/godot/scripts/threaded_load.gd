# SPDX-License-Identifier: GPL-3.0-or-later
#
# A save loaded from the pause menu or the death screen on a worker thread
# so the core restore no longer freezes the frame: it took up to 1.5 s of frozen frame under the loading
# screen. CotoroidWorld `load_saved_start` restores on a thread; the tree is paused meanwhile, so the
# running world neither steps nor draws new state, and `load_saved_finish` installs the restored
# world on the main thread exactly as `load_saved_mode` would. Only in a windowed run: headless (the
# tests) the load stays synchronous. Bringing a save forward builds every module of it and takes
# the longest, so it runs here too, with the bar of the loading screen showing how far it is.
extends RefCounted

const LOAD_PROGRESS := preload("res://scripts/load_progress.gd")


## Whether `run` may be used for `world` (a windowed run, an adapter that has the threaded load).
static func usable(world: Object) -> bool:
	return DisplayServer.get_name() != "headless" and world != null and world.has_method("load_saved_start")


## Restores the listed save `file` of `profile` in `mode` on a worker and installs it; `progress` is
## told how far it is. Returns whether it loaded (`last_error` has the reason when not).
static func restore(tree: SceneTree, world: Object, profile: String, file: String, mode: String, progress: LOAD_PROGRESS) -> bool:
	if progress != null:
		progress.plan_restore()
	if not world.load_saved_start(profile, file, mode):
		return false
	var planned := false
	while not world.load_saved_done():
		if progress != null:
			var expected: int = world.load_saved_expected_ms()
			if expected > 0 and not planned:
				planned = true
				progress.plan_restore(float(expected))
			progress.part(world.load_saved_progress())
		await tree.process_frame
	return world.load_saved_finish()


## Loads the listed save `file` of `profile` in `mode` on a worker, then calls `done(ok)`. A
## coroutine: the caller does not wait for it. The loading screen that covers the world shows how
## far it is.
static func run(node: Node, world: Object, profile: String, file: String, mode: String, done: Callable) -> void:
	var tree := node.get_tree()
	var progress: LOAD_PROGRESS = null
	for veil in tree.get_nodes_in_group("loading_veil"):
		if veil.covering():
			progress = veil.progress
	var was_paused := tree.paused
	tree.paused = true
	var ok := await restore(tree, world, profile, file, mode, progress)
	tree.paused = was_paused
	done.call(ok)
