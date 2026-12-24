// SPDX-License-Identifier: GPL-3.0-or-later
#include "res://shaders/fx_time.gdshaderinc"
//
// Swaying and glowing: what the model shaders share to sway a
// danglymesh and to glow or fade a mesh that an animation keys. Included by
// room_lightmap.gdshader, surface.gdshader and model_fx.gdshader behind
// `#ifdef FX`; scripts/mesh_fx.gd prepends `#define FX` to the shaders of the
// meshes that need it, so a plain wall pays for none of this.
//
// Every value is an instance uniform, set per MeshInstance3D by scripts/dangly.gd
// and scripts/mesh_fx.gd, so the materials are shared by all creatures that use
// a model. The defaults are "off". The displacement is made in vertex(), so the
// shadow pass sways with the mesh.

// xyz: the offset of the free end, in the mesh's own space (metres); w: 1 when
// the mesh sways at all.
instance uniform vec4 fx_sway = vec4(0.0);
// x: flutter amplitude (metres), y: flutter spatial frequency, z: flutter phase
// (radians, advanced by the script so that it stops with the world's clock).
instance uniform vec4 fx_flutter = vec4(0.0);
// rgb: self-illumination colour, a: 1 when a track sets it (else the material's own).
instance uniform vec4 fx_glow = vec4(0.0);
// Opacity multiplier (the blended variant of the shader only).
instance uniform float fx_alpha = 1.0;

// `weight` is the vertex's freedom (CUSTOM0.x: 0 pinned, 1 fully free). A strand
// bends more toward its free end than a straight shear would: the weight is
// eased toward its square. The flutter is a small travelling wave over the
// strand so that the parts of a mesh do not all move together.
vec3 fx_displace(vec3 v, float weight) {
	if (fx_sway.w < 0.5 || weight <= 0.0) {
		return v;
	}
	float s = weight * mix(1.0, weight, 0.5);
	vec3 d = fx_sway.xyz * s;
	float ph = fx_flutter.z + fx_flutter.y * dot(v, vec3(0.7, 1.0, 0.5));
	d += fx_flutter.x * s * vec3(sin(ph), 0.35 * sin(ph * 0.73 + 1.3), cos(ph * 1.13 + 0.4));
	return v + d;
}

#ifdef HOLO
// Force fields and holograms (modern effects, group D). scripts/mesh_fx.gd defines HOLO for a
// mesh that an animation keys the opacity of (a track) AND whose material is additive or
// translucent: nothing else, so a glowing panel or lamp gets none of it. Three quiet touches
// that leave the authored look as it is: a fresnel edge, scanlines that drift upward and a
// slow shimmer. Returns x: the gain for the opacity (scanlines and shimmer, about 0.8 to 1.06),
// y: the rim (0 facing the viewer, 1 at the edge). `tier` is the global cot_fx_tier; 0 gives
// (1, 0), the original drawing.
vec2 fx_holo(vec3 view_pos, vec3 normal, vec3 view, mat4 inv_view, float tier) {
	if (tier < 1.0) {
		return vec2(1.0, 0.0);
	}
	vec3 wp = (inv_view * vec4(view_pos, 1.0)).xyz;
	float line = 0.5 + 0.5 * sin(wp.y * 60.0 - cot_fx_time * 1.4);
	float scan = 1.0 - 0.2 * (1.0 - line) * (1.0 - line);
	float shimmer = 1.0 + 0.06 * sin(cot_fx_time * 2.3 + wp.x * 3.1 + wp.z * 2.7);
	float rim = pow(1.0 - clamp(abs(dot(normal, view)), 0.0, 1.0), 3.0);
	return vec2(scan * shimmer, rim);
}
#endif
