// SPDX-License-Identifier: GPL-3.0-or-later
//
// The bolt of a blaster: a ball reshaped into a bar along -Z that is pointed at both ends. The core is a solid bar of the
// weapon's colour with a white-hot line along its middle, bright enough to bloom. With GLOW it is the wider halo around that, in
// a deeper shade, which only shows outside the core.
//   fx_color  the weapon's colour
//   fx_a      length and width in metres, a number that makes each a little different, how much wider the halo is
#include "common"
#if GLOW
render_mode unshaded, cull_back, depth_draw_never, blend_mix, fog_disabled, shadows_disabled;
#else
render_mode unshaded, cull_back, depth_draw_never, blend_mix, fog_disabled, shadows_disabled;
varying flicker: f32;
#endif

fn vertex(v: ptr<function, Vertex>) {
    let long = instance.fx_a.x;
    let seed = instance.fx_a.z;
    let along = clamp(0.5 - v.position.y, 0.0, 1.0);
    let around = sqrt(max(0.25 - v.position.y * v.position.y, 1e-6));
    let out = v.position.xz / around;
    let point = pow(clamp(min(along, 1.0 - along) / 0.15, 0.0, 1.0), 0.65);
    let wobble = 1.0 + 0.035 * sin(along * 23.0 + seed * 6.3) + 0.025 * sin(along * 57.0 + seed * 2.1);
    var radius = instance.fx_a.y * 0.5 * point * wobble;
#if GLOW
    radius *= instance.fx_a.w;
#else
    // From where it is, so that it stands still while the game does.
    v.flicker = 1.0 + 0.07 * sin(dot(v.model[3].xyz, vec3f(37.1, 53.3, 41.7)) + seed * 6.3);
#endif
    v.position = vec3f(out * radius, -v.position.y * long);
    v.normal = normalize(vec3f(out, 1e-4));
}

fn surface(in: SurfaceIn, s: ptr<function, Surface>) {
    let facing = clamp(abs(dot(normalize(in.normal), in.to_camera)), 0.0, 1.0);
    let hue = hue_of(instance.fx_color.rgb);
#if GLOW
    let away = sqrt(max(1.0 - facing * facing, 0.0));
    let inner = 1.0 / instance.fx_a.w;
    let ring = smoothstep(inner - 0.04, inner + 0.12, away) * (1.0 - smoothstep(0.55, 1.0, away));
    s.albedo = hue * 0.85;
    s.alpha *= clamp(ring * 0.9 * instance.fx_color.a, 0.0, 1.0);
#else
    // Tone mapping pales bright colours, so the body is pushed further from grey than the weapon's own colour.
    let body = clamp(mix(vec3f(dot(hue, vec3f(0.2126, 0.7152, 0.0722))), hue, 1.35), vec3f(0.0), vec3f(1.0));
    let hot = mix(body, vec3f(1.0), 0.55) * vec3f(1.0, 0.94, 0.88) * 2.4;
    s.albedo = mix(body * 0.9, hot, smoothstep(0.6, 0.97, facing)) * in.flicker;
    s.alpha *= instance.fx_color.a;
#endif
}
