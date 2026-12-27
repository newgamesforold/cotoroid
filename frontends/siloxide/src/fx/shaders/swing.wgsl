// SPDX-License-Identifier: GPL-3.0-or-later
//
// The streak that a blade leaves, for the engine's trails: U goes from the hilt to the tip and V from now to the past.
//   fx_color  its colour
//   fx_other  x is how bright it is
render_mode unshaded, cull_disabled, depth_draw_never, blend_premul_alpha, fog_disabled, shadows_disabled;
instance fx_color: vec4f = vec4f(1.0);
instance fx_other: vec4f = vec4f(1.0);

fn surface(in: SurfaceIn, s: ptr<function, Surface>) {
    let fades = pow(1.0 - clamp(in.uv.y, 0.0, 1.0), 3.4);
    let weight = clamp(fades * mix(0.12, 0.8, in.uv.x * in.uv.x), 0.0, 1.0);
    s.albedo = mix(instance.fx_color.rgb, vec3f(1.0), 0.25) * instance.fx_other.x * weight * s.alpha;
    s.alpha = 0.0;
}
