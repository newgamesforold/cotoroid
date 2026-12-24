// SPDX-License-Identifier: GPL-3.0-or-later
//
// The area's default environment map as a Sky (scripts/surface_materials.gd), so
// Godot's own reflections (water, shiny floors, SSR at ultra) have something to
// reflect. The environment's background stays the fog colour; this sky is only
// the reflection source. Prepended with ENV_CUBE or ENV_2D.
shader_type sky;

#ifdef ENV_CUBE
uniform samplerCube env_cube : source_color, filter_linear_mipmap, repeat_disable;
#endif
#ifdef ENV_2D
uniform sampler2D env_tex : source_color, filter_linear_mipmap, repeat_enable;
#endif

void sky() {
	vec3 d = EYEDIR;
#ifdef ENV_CUBE
	// KotOR's Z-up frame.
	COLOR = textureLod(env_cube, vec3(d.x, -d.z, d.y), 0.0).rgb;
#else
	COLOR = textureLod(env_tex, vec2(0.5 + atan(d.x, -d.z) / 6.28318530718, 0.5 - asin(clamp(d.y, -1.0, 1.0)) / 3.14159265359), 0.0).rgb;
#endif
}
