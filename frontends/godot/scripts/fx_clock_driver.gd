# SPDX-License-Identifier: GPL-3.0-or-later
#
# The node that drives scripts/fx_clock.gd: one per tree, made by `FxClock.ensure_driver`. Each frame
# it reads the world's hold and gives the effects' clock the frame's delta. Presentation only.
extends Node

const CLOCK := preload("res://scripts/fx_clock.gd")


func _process(delta: float) -> void:
	CLOCK.sync(get_tree(), CLOCK.world_held(get_tree()), delta)
