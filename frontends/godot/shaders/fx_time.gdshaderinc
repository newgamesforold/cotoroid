// SPDX-License-Identifier: GPL-3.0-or-later
//
// The effects' clock for shaders: `cot_fx_time`, in seconds, advanced by scripts/fx_clock.gd only
// while the world's clock runs. Effect shaders read it where they would read TIME, so smoke, steam,
// flipbooks, flicker, force fields and fog drift hold when the game is paused and carry on from the
// same place when it is not. Declared in project.godot ([shader_globals]) like `cot_fx_tier`.
// Included by the shaders that need it; the guard lets one shader include it through two files.
#ifndef COT_FX_TIME_DECLARED
#define COT_FX_TIME_DECLARED
global uniform float cot_fx_time;
#endif
