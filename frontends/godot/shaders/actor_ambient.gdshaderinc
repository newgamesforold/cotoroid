// SPDX-License-Identifier: GPL-3.0-or-later
//
// Directional room light on an actor (scripts/lightmap_probes.gd, 2026-11-19).
// The original lights a creature with one flat ambient colour and a light from a
// fixed direction. lightmap_probes.gd samples the room's baked light round each
// of the nearest actors and gives its mean as the actor's ambient (a
// ReflectionProbe's ambient colour). This adds the rest, per MeshInstance3D:
//   - how that light differs by direction, as an ambient cube in world space: the
//     change from the mean for a normal facing +X, -X, +Y, -Y, +Z or -Z, so the
//     side of an actor that faces a lit wall is the lit side;
//   - how much of the actors' directional lights (the fixed fill, area_lighting.gd
//     ActorFill) reaches it, so an actor in a dark corner is not lit by a lamp
//     that is not there.
// Every value is an instance uniform. The defaults (no change, all of the fill)
// draw exactly as without this file, so a prop or a creature with no probe is
// unchanged, and so is effects tier 0 (lightmap_probes.gd sets nothing there).
//
// The light() function stands in for Godot's own diffuse_burley and
// specular_schlick_ggx, written as Godot 4.7 writes them
// (scene_forward_lights_inc.glsl), with the directional lights scaled by
// `amb_fill`. Godot runs no light code of its own once a shader has light().

instance uniform vec4 amb_xp = vec4(0.0);
instance uniform vec4 amb_xn = vec4(0.0);
instance uniform vec4 amb_yp = vec4(0.0);
instance uniform vec4 amb_yn = vec4(0.0);
instance uniform vec4 amb_zp = vec4(0.0);
instance uniform vec4 amb_zn = vec4(0.0);
instance uniform float amb_fill = 1.0;

// The change from the mean ambient for the world-space normal `n`.
vec3 actor_ambient_delta(vec3 n) {
	vec3 n2 = n * n;
	return n2.x * (n.x >= 0.0 ? amb_xp.rgb : amb_xn.rgb)
			+ n2.y * (n.y >= 0.0 ? amb_yp.rgb : amb_yn.rgb)
			+ n2.z * (n.z >= 0.0 ? amb_zp.rgb : amb_zn.rgb);
}

float actor_schlick(float u) {
	float m = 1.0 - u;
	float m2 = m * m;
	return m2 * m2 * m;
}

// Godot's diffuse_burley (or diffuse_lambert) and specular_schlick_ggx for one light, for a
// material whose SPECULAR is `spec` (Godot's default 0.5).
void actor_light(vec3 n, vec3 l, vec3 v, vec3 colour, float attenuation, float roughness,
		float metallic, vec3 albedo, float specular_amount, bool lambert, float spec,
		inout vec3 diffuse, inout vec3 specular) {
	float ndotl = min(dot(n, l), 1.0);
	float cndotl = max(ndotl, 0.0);
	float cndotv = max(dot(n, v), 1e-4);
	vec3 h = normalize(v + l);
	float cldoth = clamp(dot(l, h), 0.0, 1.0);
	if (lambert) {
		diffuse += colour * ((1.0 / PI) * cndotl) * attenuation;
	} else {
		float fd90_minus_1 = 2.0 * cldoth * cldoth * roughness - 0.5;
		float fdv = 1.0 + fd90_minus_1 * actor_schlick(cndotv);
		float fdl = 1.0 + fd90_minus_1 * actor_schlick(cndotl);
		diffuse += colour * ((1.0 / PI) * fdv * fdl * cndotl) * attenuation;
	}
	if (roughness > 0.0 && specular_amount > 0.0) {
		float cndoth = clamp(dot(n, h), 0.0, 1.0);
		float a = roughness * roughness;
		float am = cndoth * a;
		float k = a / (1.0 - cndoth * cndoth + am * am);
		float d = k * k * (1.0 / PI);
		float g = 0.5 / mix(2.0 * cndotl * cndotv, cndotl + cndotv, a);
		vec3 f0 = mix(vec3(0.16 * spec * spec), albedo, metallic);
		float f90 = clamp(dot(f0, vec3(50.0 * 0.33)), metallic, 1.0);
		vec3 f = f0 + (f90 - f0) * actor_schlick(cldoth);
		specular += cndotl * d * f * g * colour * attenuation * specular_amount;
	}
}
