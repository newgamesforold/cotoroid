# SPDX-License-Identifier: GPL-3.0-or-later
#
# The clock of the force-field hit ripples (scripts/fx_field_ripple.gd): one node in the tree that
# advances the ripples' ages each frame (a loop over nothing when none is left). Presentation only.
extends Node

const RIPPLE := preload("res://scripts/fx_field_ripple.gd")
const CLOCK := preload("res://scripts/fx_clock.gd")


func _process(delta: float) -> void:
	RIPPLE.advance(CLOCK.step(delta))
