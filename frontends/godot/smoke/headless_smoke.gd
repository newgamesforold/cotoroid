# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless determinism smoke test. Runs the core for exactly N ticks with the
# synthetic command script (same as `cotoroid-cli simulate`) and prints
#     ticks=<n> hash=<hex>
# then quits. User args (after `--`): --ticks=N --seed=S
extends Node

var _target_ticks := 600
var _seed := 42
var _world: CotoroidWorld
var _frames := 0


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--ticks="):
			_target_ticks = arg.get_slice("=", 1).to_int()
		elif arg.begins_with("--seed="):
			_seed = arg.get_slice("=", 1).to_int()
	_world = CotoroidWorld.new()
	_world.seed = _seed
	_world.scripted = true
	_world.tick_limit = _target_ticks
	add_child(_world)
	_world.tick_batch.connect(_on_tick_batch)


func _on_tick_batch(tick: int, _ticks: int, _moved: int, _reached: int, _rejected: int) -> void:
	if tick >= _target_ticks:
		print("ticks=%d hash=%s" % [_world.tick(), _world.determinism_hash()])
		get_tree().quit(0)


func _physics_process(_delta: float) -> void:
	# Safety net: the run should take about one physics frame per tick.
	_frames += 1
	if _frames > _target_ticks * 10 + 600:
		printerr("smoke: timed out at tick %d of %d" % [_world.tick(), _target_ticks])
		get_tree().quit(2)
