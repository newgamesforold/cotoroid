// SPDX-License-Identifier: GPL-3.0-or-later
//
// Stateless particle paths of a script beam (scripts/fx_beam_styles.gd), in the beam's own space
// (the source at the origin, the target at z = -reach). `kind` 0 is the drain: wisps are torn from
// a volume round the target and stream back to the source along separate curved paths (a cubic
// curve per wisp with its own random bends, re-rolled each trip); each wisp is a head with a few
// shrinking followers. `kind` 1 is the ion ray: small energy motes riding thin corkscrews round
// the axis from the source to the target. Everything is a function of `clock` (the beam's own
// clock, which stands still while the game's clock is held) and INDEX, so nothing is stored in
// the particles. Drawn by shaders/fx_beam_particle.gdshader. Presentation only.
shader_type particles;

uniform int kind = 0;
uniform float reach = 5.0;
uniform float clock = 0.0;
uniform vec4 tint : source_color = vec4(1.0, 0.05, 0.08, 1.0);
uniform float fade = 1.0;

float h11(float n) {
	return fract(sin(n * 91.3458) * 47453.5453);
}

vec3 h31(float n) {
	return vec3(h11(n), h11(n + 13.1), h11(n + 37.7));
}

// One point of a wisp's path at parameter e (0 at the victim, 1 at the caster): a cubic curve with a
// small curl (a lateral wobble that dies out at both ends) so no wisp is a plain arc.
vec3 wisp_path(float e, vec3 p0, vec3 p1, vec3 p2, vec3 p3, float cs) {
	float ie = 1.0 - e;
	vec3 b = ie * ie * ie * p0 + 3.0 * ie * ie * e * p1 + 3.0 * ie * e * e * p2 + e * e * e * p3;
	float env = sin(3.14159 * e);
	b += vec3(sin(e * 13.0 + cs), cos(e * 10.0 + cs * 1.7), 0.0) * 0.07 * env;
	return b;
}

void start() {
	TRANSFORM = mat4(1.0);
	ACTIVE = true;
}

void process() {
	float idx = float(INDEX);
	vec3 pos = vec3(0.0);
	float size = 0.0;
	float alpha = 0.0;
	float heat = 0.0;
	if (kind == 0) {
		// Each wisp is `group` overlapping segments of one curved path, the head first and the
		// rest trailing behind it; every segment is a stretched streak along its own stretch of
		// the path (the transform's X column is the chord, the Y column's length the width).
		float group = 7.0;
		float path = floor(idx / group);
		float k = idx - path * group;
		float speed = 0.55 + 0.35 * h11(path + 5.0);
		float u = clock * speed + h11(path * 3.3) - k * 0.04;
		float cyc = floor(u);
		float ph = fract(u);
		float seed = path * 17.0 + cyc * 3.1;
		vec3 r0 = h31(seed) * 2.0 - 1.0;
		r0 = normalize(r0 + vec3(0.0001)) * pow(h11(seed + 4.0), 0.4) * 0.5;
		r0.y *= 1.5;
		vec3 p0 = vec3(0.0, 0.0, -reach) + r0;
		vec3 p3 = vec3(0.04, 0.0, 0.0) + (h31(seed + 9.0) - 0.5) * 0.14;
		vec3 s1 = (h31(seed + 21.0) - 0.5) * vec3(2.0, 2.0, 0.0) * (0.4 + 0.12 * reach);
		vec3 s2 = (h31(seed + 33.0) - 0.5) * vec3(1.5, 1.5, 0.0) * (0.3 + 0.1 * reach);
		vec3 p1 = mix(p0, p3, 0.3) + s1;
		vec3 p2 = mix(p0, p3, 0.7) + s2;
		float cs = h11(seed + 50.0) * 6.28;
		float d = 0.032;
		float ea = pow(clamp(ph - d, 0.0, 1.0), 1.25);
		float eb = pow(clamp(ph + d, 0.0, 1.0), 1.25);
		float em = pow(ph, 1.25);
		vec3 pa = wisp_path(ea, p0, p1, p2, p3, cs);
		vec3 pb = wisp_path(eb, p0, p1, p2, p3, cs);
		pos = wisp_path(em, p0, p1, p2, p3, cs);
		vec3 chord = pb - pa;
		float clen = max(length(chord), 0.0001);
		vec3 dir = chord / clen;
		float len = clen * 1.35;
		float wid = (0.1 + 0.08 * h11(path)) * (0.8 + 0.35 * sin(clock * 2.7 + path * 3.0 + k * 0.7));
		alpha = smoothstep(0.0, 0.12, ph) * (1.0 - smoothstep(0.92, 1.0, ph)) * pow(1.0 - k / (group + 1.0), 1.3);
		heat = ph;
		CUSTOM = vec4(path * 7.31 + k * 2.17 + cyc * 1.9, 0.0, 0.0, 0.0);
		vec3 base = tint.rgb * (0.8 + 0.8 * heat);
		COLOR = vec4(base, alpha * fade);
		TRANSFORM = mat4(vec4(dir * len, 0.0), vec4(0.0, wid, 0.0, 0.0), vec4(0.0, 0.0, wid, 0.0), vec4(pos, 1.0));
		ACTIVE = true;
	} else {
		float lane = mod(idx, 3.0);
		float n = floor(idx / 3.0);
		float speed = 5.5 + 2.0 * h11(idx);
		float u = fract(clock * speed / max(reach, 0.5) + h11(idx * 1.7));
		float ang = u * reach * 3.4 + lane * 2.094 + h11(idx + 2.0) * 0.6;
		float rad = 0.09 + 0.05 * h11(idx + 6.0);
		pos = vec3(cos(ang) * rad, sin(ang) * rad, -u * reach);
		size = 0.045 + 0.04 * h11(idx + 8.0);
		alpha = smoothstep(0.0, 0.05, u) * (0.5 + 0.5 * h11(idx + 9.0 + floor(clock * 9.0)));
		heat = 0.5;
		TRANSFORM = mat4(vec4(size, 0.0, 0.0, 0.0), vec4(0.0, size, 0.0, 0.0), vec4(0.0, 0.0, size, 0.0), vec4(pos, 1.0));
		vec3 base = tint.rgb * (0.8 + 0.8 * heat);
		COLOR = vec4(base, alpha * fade);
		ACTIVE = true;
	}
}
