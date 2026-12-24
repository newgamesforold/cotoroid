// SPDX-License-Identifier: GPL-3.0-or-later
//
// A surface with a material feature of the content (scripts/surface_materials.gd): an environment map, a bump map, a cycling or scrolling texture,
// water, self-illumination or a sky. One shader for the lightmapped surfaces of
// rooms (HAS_LIGHTMAP, the look of room_lightmap.gdshader) and for everything
// else (lit by Godot's own lights and the ambient light like a
// StandardMaterial3D). Materials with none of these features keep their old
// materials; this file is only built for a material that has at least one.
//
// surface_materials.gd builds variants of this file by text: it prepends one
// define per feature the material has (so a plain wall pays for none) and
// rewrites the render_mode line (fog and cull modes, ambient and specular).
// The runtime switches are uniforms: `surf_level` is 0 for off (every feature
// is skipped, the surface is drawn as before), 1 for the classic look (the
// old engine's plain additions only: cycle, scrolling, self-illumination and
// the env map added to the surface), 2 and up for the modern look (fresnel,
// bump on real-time light, Godot's reflections), 3 and up adds refracted
// water, 4 is ultra (screen-space reflections come from the Environment).
//
// ALPHA_IS_MASK (with ALPHA_BLEND): the texture's alpha is an env or bump mask, so the opacity is the
// node alpha (albedo_color.a) alone.
// Defines: HAS_LIGHTMAP LIGHTMAP_UV1 ALPHA_SCISSOR ALPHA_BLEND ALPHA_IS_MASK ADDITIVE
// ENV_CUBE ENV_2D ENV_SKY BUMP CYCLE UVANIM ILLUM WATER WATER_DEPTH WATER_REFRACT FORCEFIELD SKY SPEC DECAL HOLO.
// AMBIENT_DIR (a lit surface with no lightmap: the directional room light and the fill share of a
// probed actor, actor_ambient.gdshaderinc; its light() stands in for Godot's diffuse_lambert).
//
// Water is real water only (a surface that blends normally and has the TXI's water opacity or a
// water texture; surface_materials.gd `is_real_water`). Tier 1: scrolling generated normals on the
// world plane; tier 2 (WATER_DEPTH): depth colour from the scene depth and Fresnel; tier 3
// (WATER_REFRACT): refraction, shore foam and caustics. FORCEFIELD is the content's "water"
// procedure (the distortion of a force field), an additive surface with a Fresnel rim and
// moving bands, not water.
//
// Modern additions (group D, all behind `surf_level` and the global `cot_fx_tier`, so tier 0 is
// the old drawing): CYCLE crossfades between frames; UVANIM adds a two-phase flow-map shimmer;
// WATER swaps the two ripple layers for moving waves at level 2 and up, and with WATER_REFRACT
// (level 3 and up) adds shore foam and soft caustics from the scene depth; DECAL (a blended,
// double-sided surface: the converter writes doubleSided for the TXI decal trait only) softens
// the alpha edge; HOLO (mesh_fx.gd, model_fx.gdshaderinc) is the force-field touch.
shader_type spatial;
render_mode diffuse_lambert;

#ifdef EDGE_CLAMP
// A sky box face (scripts/fx_atmosphere.gd clamp_sky_edges): clamped, so the joins of the box meet.
uniform sampler2D albedo_tex : source_color, filter_linear_mipmap_anisotropic, repeat_disable;
#else
uniform sampler2D albedo_tex : source_color, filter_linear_mipmap_anisotropic, repeat_enable;
#endif
uniform sampler2D lightmap_tex : source_color, filter_linear, repeat_disable;
#include "res://shaders/lightmap_sample.gdshaderinc"
#include "res://shaders/fx_time.gdshaderinc"
#ifdef AMBIENT_DIR
#include "res://shaders/actor_ambient.gdshaderinc"
// The material's SPECULAR, for light() (actor_ambient.gdshaderinc).
varying float amb_spec;
#endif
uniform vec4 albedo_color : source_color = vec4(1.0);
uniform float lightmap_gain = 1.0;
uniform float dynamic_response = 1.0;
uniform float classic = 0.0;
uniform float scissor_threshold = 0.5;

uniform float surf_level = 2.0;
// Light on a surface that has no lightmap, for scaling reflections (the area's ambient).
uniform float env_light = 0.5;
// 1 when the Environment has the area's default env map as its reflection source.
uniform float sky_refl = 0.0;
uniform float env_gain = 1.0;
// Mip level of the own env map in the modern look (a little blur reads as polish).
uniform float env_blur = 1.0;
uniform float roughness_value = 1.0;
uniform float metallic_value = 0.0;
uniform vec3 self_illum = vec3(0.0);
// MDL uv animation: direction per second (x50), and the wobble of the jitter.
uniform vec2 uv_dir = vec2(0.0);
uniform vec2 uv_jitter = vec2(0.0);
// Cycle texture: columns, rows and frames per second.
uniform vec3 cycle = vec3(1.0, 1.0, 0.0);
uniform float bump_strength = 1.0;
uniform float water_alpha = 0.6;

// Swaying and glowing (scripts/mesh_fx.gd): FX is defined for the meshes a
// danglymesh or an animation's mesh track needs; FX_BLEND for the blended twin an
// opaque mesh takes while it is fading.
#if defined(FORCEFIELD) || defined(HOLO)
#include "res://shaders/fx_forcefield.gdshaderinc"
#endif
#ifdef FX
#include "res://shaders/model_fx.gdshaderinc"
#define FX_ALPHA fx_alpha
void vertex() {
	VERTEX = fx_displace(VERTEX, CUSTOM0.x);
}
#else
#define FX_ALPHA 1.0
#endif

#ifdef ENV_CUBE
uniform samplerCube env_cube : source_color, filter_linear_mipmap, repeat_disable;
#endif
#ifdef ENV_2D
uniform sampler2D env_tex : source_color, filter_linear_mipmap, repeat_disable;
#endif
#ifdef BUMP
uniform sampler2D bump_tex : filter_linear_mipmap_anisotropic, repeat_enable;
#endif
#if defined(WATER_DEPTH) || defined(WATER_REFRACT)
uniform sampler2D depth_tex : hint_depth_texture, filter_nearest, repeat_disable;
#endif
#ifdef WATER_REFRACT
uniform sampler2D screen_tex : hint_screen_texture, filter_linear_mipmap, repeat_disable;
#endif
#ifdef WATER
// Two generated, seamless normal maps (surface_materials.gd `water_normal_maps`); the alpha of
// the first is a grey noise for the foam. Nothing of the game's is copied.
uniform sampler2D water_nm_a : filter_linear_mipmap, repeat_enable;
uniform sampler2D water_nm_b : filter_linear_mipmap, repeat_enable;
#endif

vec2 animate_uv(vec2 uv) {
#ifdef UVANIM
	// KotOR.js scrolls at 50x the MDL value per second; the jitter is a slow ripple.
	vec2 o = uv_dir * 50.0 * cot_fx_time;
	vec2 ph = vec2(25.0 * uv.y + 30.0 * uv.x + 1.9, 25.0 * uv.y + 30.0 * uv.x + 4.9) + cot_fx_time * 3.0;
	o += uv_jitter * 0.1 * vec2(sin(ph.x), sin(ph.y));
	return uv + o;
#else
	return uv;
#endif
}

#ifdef CYCLE
vec4 cycle_cell(vec2 uv, float f) {
	vec2 cell = vec2(mod(f, cycle.x), floor(f / cycle.x));
	vec2 size = cycle.xy;
	return textureGrad(albedo_tex, (fract(uv) + cell) / size, dFdx(uv) / size, dFdy(uv) / size);
}
#endif

#ifdef UVANIM
// Flow-map style shimmer for a scrolling texture: two layers pushed along a slow flow field
// and swapped in turn (each is invisible when it restarts), so the pattern drifts and
// breathes instead of sliding rigidly. No flow texture: the field is procedural and rides
// with the texture; the scroll itself is the content's (animate_uv).
vec4 flow_sample(vec2 uv) {
	vec2 flow = 0.5 * vec2(sin(uv.y * 5.0 + cot_fx_time * 0.5), cos(uv.x * 5.0 - cot_fx_time * 0.4));
	if (dot(uv_dir, uv_dir) > 0.0) {
		flow += 0.5 * normalize(uv_dir);
	}
	float p0 = fract(cot_fx_time * 0.33);
	float p1 = fract(cot_fx_time * 0.33 + 0.5);
	float w = 1.0 - abs(1.0 - 2.0 * p0);
	return mix(texture(albedo_tex, uv - flow * 0.05 * p1), texture(albedo_tex, uv - flow * 0.05 * p0), w);
}
#endif

vec4 sample_albedo(vec2 uv) {
#ifdef CYCLE
	if (surf_level >= 1.0) {
		float frames = max(1.0, cycle.x * cycle.y);
		float tt = cot_fx_time * cycle.z;
		float f = mod(floor(tt), frames);
		vec4 a = cycle_cell(uv, f);
		// Modern: fade into the next frame instead of cutting to it.
		if (cot_fx_tier >= 1.0 && cycle.z > 0.0 && frames > 1.0) {
			return mix(a, cycle_cell(uv, mod(f + 1.0, frames)), fract(tt));
		}
		return a;
	}
#endif
#ifdef UVANIM
	if (surf_level >= 1.0 && cot_fx_tier >= 1.0) {
		return flow_sample(uv);
	}
#endif
	return texture(albedo_tex, uv);
}

#ifdef DECAL
// A decal alpha with its edge softened (a small blur of the alpha, the colour as authored),
// so a blast mark sits into the floor instead of cutting out of it. No depth fade: a decal
// lies a hair above the floor it is on, so the depth behind it is the floor and a fade by
// depth would take the whole decal away.
float decal_alpha(vec2 uv, float a) {
	vec2 px = 0.75 / vec2(textureSize(albedo_tex, 0));
	float s = a * 2.0;
	s += texture(albedo_tex, uv + vec2(px.x, 0.0)).a;
	s += texture(albedo_tex, uv - vec2(px.x, 0.0)).a;
	s += texture(albedo_tex, uv + vec2(0.0, px.y)).a;
	s += texture(albedo_tex, uv - vec2(0.0, px.y)).a;
	return s / 6.0;
}
#endif

// The normal `n` (view space) bent by the tangent-space normal `tn` of a map
// laid on `uv`. The tangent frame comes from the screen derivatives, so the
// meshes need no tangents. Green is up in the image (OpenGL convention, as
// Godot's bump_map_to_normal_map writes).
vec3 perturb(vec3 n, vec3 p, vec2 uv, vec3 tn) {
	vec3 dp1 = dFdx(p);
	vec3 dp2 = dFdy(p);
	vec2 duv1 = dFdx(uv);
	vec2 duv2 = dFdy(uv);
	vec3 dp2perp = cross(dp2, n);
	vec3 dp1perp = cross(n, dp1);
	vec3 t = dp2perp * duv1.x + dp1perp * duv2.x;
	vec3 b = dp2perp * duv1.y + dp1perp * duv2.y;
	float invmax = inversesqrt(max(max(dot(t, t), dot(b, b)), 1e-12));
	return normalize(-t * invmax * tn.x + b * invmax * tn.y + n * tn.z);
}

#if defined(ENV_CUBE) || defined(ENV_2D)
// The own environment map in the direction `r` (view space). The KotOR cube maps
// are in the game's Z-up frame; the glTF import maps (x, y, z) to (x, z, -y). A 2D
// map is a sphere map.
vec3 env_sample(vec3 r_view, float lod, mat4 inv_view) {
#ifdef ENV_CUBE
	vec3 rw = (inv_view * vec4(r_view, 0.0)).xyz;
	vec3 rk = vec3(rw.x, -rw.z, rw.y);
	return textureLod(env_cube, rk, lod).rgb;
#else
	// A sphere map (a disc, black corners), seen from the camera: the middle of the
	// disc is the direction back at the viewer.
	float m = 2.0 * sqrt(r_view.x * r_view.x + r_view.y * r_view.y + (r_view.z + 1.0) * (r_view.z + 1.0));
	vec2 suv = vec2(r_view.x / m + 0.5, 0.5 - r_view.y / m);
	return textureLod(env_tex, suv, lod).rgb;
#endif
}
#endif

#ifdef WATER
// Modern water normals: three scrolling layers of generated normal maps laid on the world's
// horizontal plane (not the mesh UVs, so a pool and the next pool agree and nothing stretches),
// of 5 m, 2.4 m and 1 m. The layers drift in different directions so the pattern does not
// repeat in lines. Returns the world-space normal (up is +Y), and in `foam_noise` a grey noise.
vec3 water_world_normal(vec2 p, float strength, out float foam_noise) {
	vec4 a = texture(water_nm_a, p * 0.18 + vec2(0.020, 0.012) * cot_fx_time);
	vec4 b = texture(water_nm_b, p * 0.41 + vec2(-0.016, 0.026) * cot_fx_time);
	vec4 c = texture(water_nm_a, p * 0.93 + vec2(0.030, -0.020) * cot_fx_time);
	vec2 s = (a.xy - 0.5) * 0.9 + (b.xy - 0.5) * 0.5 + (c.xy - 0.5) * 0.22;
	foam_noise = c.a * 0.5 + texture(water_nm_a, p * 0.37 - vec2(0.02, 0.01) * cot_fx_time).a * 0.5;
	return normalize(vec3(s.x * strength, 1.0, s.y * strength));
}

// The water's colour from its own texture, averaged: the content's tint, so each planet's
// water keeps its colour. The deepest mip is the average.
vec3 water_tint() {
	vec3 avg = textureLod(albedo_tex, vec2(0.5), 10.0).rgb * albedo_color.rgb;
	float lum = dot(avg, vec3(0.3333));
	return clamp(mix(vec3(lum), avg, 1.35) * 1.15, vec3(0.02), vec3(1.0));
}

#if defined(WATER_DEPTH) || defined(WATER_REFRACT)
float hash21(vec2 p) {
	p = fract(p * vec2(123.34, 456.21));
	p += dot(p, p + 45.32);
	return fract(p.x * p.y);
}

float value_noise(vec2 p) {
	vec2 i = floor(p);
	vec2 f = fract(p);
	f = f * f * (3.0 - 2.0 * f);
	return mix(mix(hash21(i), hash21(i + vec2(1.0, 0.0)), f.x), mix(hash21(i + vec2(0.0, 1.0)), hash21(i + vec2(1.0, 1.0)), f.x), f.y);
}

// Soft caustics on a bed: crossing ridged waves, bright where they meet.
float caustic(vec2 p, float t) {
	vec2 q = p + vec2(sin(p.y * 1.3 + t * 0.55), cos(p.x * 1.1 - t * 0.47)) * 0.5;
	float a = 1.0 - abs(sin(q.x * 2.0 + sin(q.y * 1.3 + t * 0.6)));
	float b = 1.0 - abs(sin(q.y * 2.3 + sin(q.x * 1.7 - t * 0.5)));
	float c = 1.0 - abs(sin((q.x + q.y) * 1.6 + t * 0.4));
	return smoothstep(0.3, 0.95, (a * b + b * c + c * a) / 3.0);
}

// View-space position of the scene at the screen uv `uv`, from the depth texture.
vec3 scene_position(vec2 uv, mat4 inv_proj) {
	float d = textureLod(depth_tex, uv, 0.0).r;
	vec4 p = inv_proj * vec4(uv * 2.0 - 1.0, d, 1.0);
	return p.xyz / p.w;
}
#endif

vec3 water_normal(vec2 uv) {
	vec2 a = uv * 1.0 + vec2(0.021, 0.013) * cot_fx_time;
	vec2 b = uv * 1.9 + vec2(-0.017, 0.029) * cot_fx_time;
#ifdef BUMP
	vec3 n1 = texture(bump_tex, a).rgb * 2.0 - 1.0;
	vec3 n2 = texture(bump_tex, b).rgb * 2.0 - 1.0;
#else
	// No bump map: the diffuse texture's brightness is the height of the ripples.
	vec2 e = vec2(0.004, 0.0);
	vec3 n1 = vec3(dot(texture(albedo_tex, a - e.xy).rgb - texture(albedo_tex, a + e.xy).rgb, vec3(0.333)),
			dot(texture(albedo_tex, a - e.yx).rgb - texture(albedo_tex, a + e.yx).rgb, vec3(0.333)), 0.0) * 12.0;
	vec3 n2 = vec3(dot(texture(albedo_tex, b - e.xy).rgb - texture(albedo_tex, b + e.xy).rgb, vec3(0.333)),
			dot(texture(albedo_tex, b - e.yx).rgb - texture(albedo_tex, b + e.yx).rgb, vec3(0.333)), 0.0) * 12.0;
	n1.z = 1.0;
	n2.z = 1.0;
#endif
	return normalize(vec3((n1.xy + n2.xy) * 0.5 * bump_strength, 1.0));
}
#endif

void fragment() {
	vec2 uv = animate_uv(UV);
	vec4 tex = sample_albedo(uv);
	vec4 base = tex * albedo_color;
#ifdef ALPHA_IS_MASK
	// The texture's alpha is the env or bump map's mask (read from `tex.a` below), not an opacity.
	base.a = albedo_color.a;
#endif
	float level = surf_level;
#ifdef DECAL
	if (level >= 2.0 && cot_fx_tier >= 1.0) {
		base.a = decal_alpha(uv, tex.a) * albedo_color.a;
	}
#endif

#ifdef SKY
	// Unlit (render_mode; fog as the room says), drawn as the content paints it.
	ALBEDO = base.rgb;
#else
	vec3 baked = vec3(0.0);
#ifdef HAS_LIGHTMAP
#ifdef LIGHTMAP_UV1
	vec3 texel = lightmap_sample(UV);
#else
	vec3 texel = lightmap_sample(UV2);
#endif
	baked = texel * lightmap_gain;
	vec3 surface_light = baked;
#else
	vec3 surface_light = vec3(env_light);
#endif
	vec3 illum = (level >= 1.0) ? self_illum : vec3(0.0);
#ifdef FX
	if (fx_glow.a > 0.5) {
		illum = fx_glow.rgb;
	}
#endif

#ifdef ADDITIVE
	ALBEDO = base.rgb * (vec3(1.0) + illum);
	ALPHA = base.a * FX_ALPHA;
#if defined(FORCEFIELD) || defined(HOLO)
	// A force field (the content's water-procedure surface, or an additive mesh that keys its opacity) (tier 1 and up): the content's texture as the energy, a Fresnel rim that is
	// brightest at the edge of the shape, and bands that travel up the field with a ripple of the
	// texture in them. Additive, so it only ever adds light.
	if (level >= 1.0 && cot_fx_tier >= 1.0) {
		vec4 field = fx_field_look(base, textureLod(albedo_tex, vec2(0.5), 10.0).rgb, VERTEX, NORMAL, VIEW, INV_VIEW_MATRIX);
		ALBEDO = field.rgb;
		ALPHA = field.a * FX_ALPHA;
	}
#endif
#else
	vec3 n_geo = NORMAL;
	float shade = 1.0;
	float lit_amount = dot(surface_light, vec3(0.3333));

#ifdef WATER
	vec3 wn = vec3(0.0, 0.0, 1.0);
	// Modern water (tier 1 and up): generated normals on the world plane. Below that the
	// original's two ripple layers on the mesh UVs.
	bool modern_water = level >= 1.0 && cot_fx_tier >= 1.0;
	vec3 water_world = vec3(0.0, 1.0, 0.0);
	float foam_noise = 0.5;
	vec3 wpos = (INV_VIEW_MATRIX * vec4(VERTEX, 1.0)).xyz;
	if (modern_water) {
		water_world = water_world_normal(wpos.xz, bump_strength, foam_noise);
		if (level >= 2.0) {
			NORMAL = normalize((VIEW_MATRIX * vec4(water_world, 0.0)).xyz);
		}
	} else if (level >= 1.0) {
		wn = water_normal(uv);
		if (level >= 2.0) {
			NORMAL = perturb(NORMAL, VERTEX, uv, wn);
		}
		base = texture(albedo_tex, uv + wn.xy * 0.02) * albedo_color;
	}
#else
#ifdef BUMP
	if (level >= 2.0) {
		vec3 tn = texture(bump_tex, uv).rgb * 2.0 - 1.0;
		tn.xy *= bump_strength;
		NORMAL = perturb(NORMAL, VERTEX, uv, normalize(tn));
		// Relief in the baked light: slopes of the bump map take a little of it away.
		shade = mix(1.0, smoothstep(0.55, 1.0, dot(NORMAL, n_geo)), 0.5);
	}
#endif
#endif

	float ndv = clamp(dot(NORMAL, VIEW), 0.0, 1.0);
	float fresnel = pow(1.0 - ndv, 4.0);

	// Reflection: the texture's alpha is the reflectivity mask (1 - alpha).
	vec3 refl_add = vec3(0.0);
	float spec_amount = 0.0;
#if defined(ENV_CUBE) || defined(ENV_2D)
	if (level >= 1.0) {
		float mask = 1.0 - tex.a;
		vec3 r = reflect(-VIEW, NORMAL);
		if (level >= 2.0) {
			float light = clamp(0.35 + 1.6 * lit_amount, 0.35, 1.0);
			refl_add = env_sample(r, env_blur, INV_VIEW_MATRIX) * mask * env_gain * light * mix(0.45, 1.0, fresnel);
		} else {
			refl_add = env_sample(r, 0.0, INV_VIEW_MATRIX) * mask * env_gain;
		}
	}
#endif
#ifdef ENV_SKY
	if (level >= 2.0) {
		spec_amount = (1.0 - tex.a) * sky_refl;
	}
#endif

#ifdef WATER
	if (level >= 1.0) {
		ROUGHNESS = 0.07;
		METALLIC = 0.0;
		// Schlick with F0 0.02; the engine's own specular uses the same value.
		SPECULAR = (level >= 2.0) ? 0.25 : 0.0;
		ALBEDO = vec3(0.0);
		if (modern_water) {
			float ndw = clamp(dot(NORMAL, VIEW), 0.0, 1.0);
			float F_full = 0.02 + 0.98 * pow(1.0 - ndw, 5.0);
			// At a grazing angle Schlick goes to 1 and a water that only reflects a dark room
			// vanishes (the shore with it). The share that is replaced by reflection stops at
			// 0.5, and the reflection has a floor of its own: the lit surroundings.
			float F = min(F_full, 0.5);
			float lit = clamp(lit_amount * 1.3 + 0.25, 0.25, 1.0);
			vec3 tint = water_tint();
			vec3 shallow = tint * lit * 1.05;
			vec3 deep = tint * lit * 0.55;
			// Tier 1: the ripples only shade the content's colour.
			float ripple = 0.9 + 0.5 * (water_world.x + water_world.z);
			float thick = 3.0;
			float depth_mix = 0.6;
#if defined(WATER_DEPTH) || defined(WATER_REFRACT)
			if (cot_fx_tier >= 2.0) {
				thick = max(-scene_position(SCREEN_UV, INV_PROJECTION_MATRIX).z + VERTEX.z, 0.0);
				depth_mix = 1.0 - exp(-thick * 0.9);
			}
#endif
			vec3 body = mix(shallow, deep, depth_mix) * ripple;
			// What the water reflects: the content's own env map when the material has one.
			vec3 sheen = mix(tint, vec3(1.0), 0.5) * lit * 0.55 * F;
#if defined(ENV_CUBE) || defined(ENV_2D)
			sheen += env_sample(reflect(-VIEW, NORMAL), 2.0, INV_VIEW_MATRIX) * env_gain * F * lit;
#endif
			float opacity = clamp(mix(water_alpha * 0.55, max(water_alpha, 0.92), depth_mix) + F, 0.0, 1.0);
			vec3 under = body;
			float foam_amount = 0.0;
			vec3 foam_colour = vec3(0.0);
#ifdef WATER_REFRACT
			if (cot_fx_tier >= 3.0) {
				float water_dist = -VERTEX.z;
				// The offset fades to nothing where the water is shallow, so what stands in it
				// does not smear; and a pixel that is nearer than the water (a leg in the pool)
				// is not pulled in at all.
				float fade = smoothstep(0.0, 0.5, thick);
				vec2 suv = clamp(SCREEN_UV + (NORMAL.xy - n_geo.xy) * 0.04 * fade, vec2(0.001), vec2(0.999));
				if (-scene_position(suv, INV_PROJECTION_MATRIX).z < water_dist) {
					suv = SCREEN_UV;
				}
				vec3 scene = textureLod(screen_tex, suv, 0.0).rgb;
				if (cot_fx_tier >= 3.0) {
					vec3 bed = scene_position(suv, INV_PROJECTION_MATRIX);
					float under_d = -bed.z - water_dist;
					if (under_d > 0.0) {
						vec3 bed_w = (INV_VIEW_MATRIX * vec4(bed, 1.0)).xyz;
						float reach = exp(-under_d * 0.5) * clamp(lit_amount * 1.5 + 0.3, 0.3, 1.0);
						scene *= 1.0 + caustic(bed_w.xz * 1.4, cot_fx_time) * 0.5 * reach;
					}
				}
				under = mix(scene * mix(vec3(1.0), shallow * 2.0, 0.45), deep * ripple, depth_mix);
				// Shore foam: a soft band where the water is thin, broken up by the noise and
				// lapping in and out, plus a thin contact line. Kept low so it never washes out.
				float lap = 0.5 + 0.5 * sin(thick * 18.0 - cot_fx_time * 1.4 + foam_noise * 6.0);
				float band = 1.0 - smoothstep(0.0, 0.28, thick);
				float foam = band * smoothstep(0.5, 0.85, foam_noise * 0.7 + lap * 0.4) * 0.45;
				foam += (1.0 - smoothstep(0.0, 0.04, thick)) * 0.3;
				vec3 foam_col = mix(tint, vec3(1.0), 0.6) * lit;
				foam_amount = clamp(foam, 0.0, 0.5);
				foam_colour = foam_col;
				// Blended, not opaque: a bank or moss layer that is drawn before the water (the
				// water has the later render priority) is under it and shows through, where the
				// refracted screen texture (opaque things only) could not have it.
				opacity = max(mix(0.5, 1.0, depth_mix), foam_amount);
			}
#endif
#ifdef WATER_REFRACT
			// The foam is laid on after the Fresnel share, so the shore stays visible at any angle.
			EMISSION = mix(under * (1.0 - F) + sheen, foam_colour, foam_amount);
#else
			EMISSION = under * (1.0 - F) + sheen;
#endif
			ALPHA = opacity;
		} else {
			float opacity = clamp(water_alpha + (1.0 - water_alpha) * fresnel, 0.0, 1.0);
#ifdef HAS_LIGHTMAP
			surface_light = baked_light(base.rgb, texel, (INV_VIEW_MATRIX * vec4(n_geo, 0.0)).xyz, FRAGCOORD.xy) * lightmap_gain;
#endif
			vec3 wcol = base.rgb * (surface_light + illum) + refl_add * (0.5 + 0.5 * fresnel);
			SPECULAR = (level >= 2.0) ? 1.0 : 0.0;
#ifdef WATER_REFRACT
			vec2 suv = clamp(SCREEN_UV + NORMAL.xy * 0.035 * (1.0 - fresnel), vec2(0.001), vec2(0.999));
			EMISSION = mix(textureLod(screen_tex, suv, 0.0).rgb * mix(vec3(1.0), base.rgb * 1.4, 0.5), wcol, opacity);
			ALPHA = 1.0;
#else
			EMISSION = wcol;
			ALPHA = opacity;
#endif
		}
		// The node's own alpha (an MDL alpha controller, the material's albedo alpha) scales the
		// water's opacity, as it does any other surface: the Dantooine crystal cave's sheet is 0.25.
		ALPHA *= albedo_color.a;
	} else
#endif
	{
#ifdef HAS_LIGHTMAP
		ALBEDO = base.rgb * dynamic_response * (1.0 - classic);
		surface_light = baked_light(base.rgb, texel, (INV_VIEW_MATRIX * vec4(n_geo, 0.0)).xyz, FRAGCOORD.xy) * lightmap_gain;
		EMISSION = base.rgb * (surface_light * shade + illum) + refl_add;
		ROUGHNESS = 1.0;
#ifdef SPEC
		SPECULAR = spec_amount;
		if (spec_amount > 0.0) {
			ROUGHNESS = 0.3;
		}
#endif
#else
		ALBEDO = base.rgb;
		EMISSION = base.rgb * illum + refl_add;
		ROUGHNESS = roughness_value;
		METALLIC = metallic_value;
#ifdef SPEC
		SPECULAR = mix(0.5, 1.0, spec_amount);
		if (spec_amount > 0.0) {
			ROUGHNESS = 0.3;
		}
#endif
#ifdef AMBIENT_DIR
		// The directional part of the room light round a probed actor (actor_ambient.gdshaderinc).
		EMISSION += base.rgb * (1.0 - METALLIC) * actor_ambient_delta(normalize((INV_VIEW_MATRIX * vec4(NORMAL, 0.0)).xyz));
		amb_spec = 0.5;
#ifdef SPEC
		amb_spec = SPECULAR;
#endif
#endif
#endif
	}
#endif
#endif

#ifdef ALPHA_BLEND
#ifdef WATER
	// (Water sets its own opacity when the surface level is on.)
	if (level < 1.0) {
		ALPHA = base.a * FX_ALPHA;
	}
#else
	ALPHA = base.a * FX_ALPHA;
#endif
#endif
#ifdef ALPHA_SCISSOR
	ALPHA = base.a;
	ALPHA_SCISSOR_THRESHOLD = scissor_threshold;
#ifdef ALPHA_A2C
	ALPHA_ANTIALIASING_EDGE = 0.3;
	ALPHA_TEXTURE_COORDINATE = UV * vec2(textureSize(albedo_tex, 0));
#endif
#endif
#if defined(FX_BLEND) && !defined(ALPHA_BLEND) && !defined(ALPHA_SCISSOR)
	ALPHA = base.a * fx_alpha;
#endif
#ifdef HOLO
	vec2 holo = fx_holo(VERTEX, NORMAL, VIEW, INV_VIEW_MATRIX, cot_fx_tier);
	ALBEDO *= 1.0 + holo.y * 0.8;
	ALPHA = clamp(ALPHA * holo.x * (1.0 + holo.y * 0.6), 0.0, 1.0);
#endif
}

#ifdef AMBIENT_DIR
void light() {
	float share = LIGHT_IS_DIRECTIONAL ? amb_fill : 1.0;
	actor_light(NORMAL, LIGHT, VIEW, LIGHT_COLOR * share, ATTENUATION, ROUGHNESS, METALLIC, ALBEDO,
			SPECULAR_AMOUNT, true, amb_spec, DIFFUSE_LIGHT, SPECULAR_LIGHT);
}
#endif
