// SPDX-License-Identifier: GPL-3.0-or-later
//
// A body shell whose texture is a flipbook (scripts/prog_fx.gd): the body's own meshes drawn again a
// hair larger, unlit and added, with the texture's frames played in place at the content's rate.
// `t` is the effect's own clock, so it stands still while the game clock is held.
shader_type spatial;
render_mode unshaded, cull_back, depth_draw_never, blend_add, fog_disabled, shadows_disabled;

uniform sampler2D frames_tex : source_color, filter_linear_mipmap, repeat_disable, hint_default_black;
// Columns, rows, frames a second.
uniform vec3 grid = vec3(1.0, 1.0, 0.0);
uniform float grow = 0.01;
uniform float level = 0.85;
uniform float t = 0.0;

void vertex() {
	VERTEX += NORMAL * grow;
}

void fragment() {
	vec2 size = max(grid.xy, vec2(1.0));
	float f = mod(floor(t * grid.z), size.x * size.y);
	vec2 cell = vec2(mod(f, size.x), floor(f / size.x));
	vec4 c = textureGrad(frames_tex, (fract(UV) + cell) / size, dFdx(UV) / size, dFdy(UV) / size);
	ALBEDO = c.rgb;
	ALPHA = c.a * level;
}
