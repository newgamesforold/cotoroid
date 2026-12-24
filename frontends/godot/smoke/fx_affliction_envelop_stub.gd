# SPDX-License-Identifier: GPL-3.0-or-later
#
# Stand-in for a shield (fx_affliction_smoke.gd): envelops every point.
extends Node3D


func envelops_point(_at: Vector3) -> bool:
	return true
