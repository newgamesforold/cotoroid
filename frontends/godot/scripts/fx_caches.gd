# SPDX-License-Identifier: GPL-3.0-or-later
#
# Lets go of what the effect scripts keep in static variables (textures, shaders, materials, meshes
# of the emitters, particles, lightning, combat effects, explosions, dissolve, mesh effects, the
# pick halo and the sky), so that none of it outlives the renderer when the game quits: a static
# variable is freed after the rendering server has been shut down, which the engine reports as
# leaked resources and instance dependencies. Called from the scenes that quit (title.gd,
# module.gd, the effects gallery). Safe to call twice, and while nothing is loaded. Presentation only.
extends RefCounted

const EMITTERS := preload("res://scripts/emitters.gd")
const FX := preload("res://scripts/fx_particles.gd")
const CHUNKS_FX := preload("res://scripts/fx_particles_chunks.gd")
const LIGHTNING_FX := preload("res://scripts/fx_lightning.gd")
const FX_COMBAT := preload("res://scripts/fx_combat.gd")
const SABER_FX := preload("res://scripts/fx_combat_saber.gd")
const EXPLOSION := preload("res://scripts/explosion_fx.gd")
const BLAST := preload("res://scripts/fx_blast.gd")
const DISSOLVE := preload("res://scripts/fx_surface_dissolve.gd")
const MESH_FX := preload("res://scripts/mesh_fx.gd")
const PICK_HALO := preload("res://scripts/pick_halo.gd")
const ATMOSPHERE := preload("res://scripts/fx_atmosphere.gd")
const RIPPLE := preload("res://scripts/fx_field_ripple.gd")
const SHADER_WARMUP := preload("res://scripts/shader_warmup.gd")
const VIDEO_LOOK := preload("res://scripts/video_look.gd")
const EFFECT_REHEARSAL := preload("res://scripts/effect_rehearsal.gd")
const POWER_REHEARSAL := preload("res://scripts/power_rehearsal.gd")
const CACHE_TEXTURES := preload("res://scripts/cache_textures.gd")
const SMOKE_MAPS := preload("res://scripts/fx_smoke_maps.gd")


static func release() -> void:
	EFFECT_REHEARSAL.release()
	POWER_REHEARSAL.release()
	VIDEO_LOOK.release_caches()
	EMITTERS.release_caches()
	FX.release_caches()
	CHUNKS_FX.release_caches()
	LIGHTNING_FX.release_caches()
	FX_COMBAT.release_caches()
	SABER_FX.release_caches()
	EXPLOSION.release_caches()
	BLAST.release_caches()
	DISSOLVE.release_caches()
	MESH_FX.release_caches()
	PICK_HALO.release_caches()
	ATMOSPHERE.release_caches()
	RIPPLE.reset()
	SMOKE_MAPS.release()
	CACHE_TEXTURES.release()
	SHADER_WARMUP.release()
