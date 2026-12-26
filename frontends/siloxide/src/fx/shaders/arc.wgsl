// SPDX-License-Identifier: GPL-3.0-or-later
//
// A strand of lightning or a beam, for the engine's beams and trails: U goes across it and V along. A white-hot thread in a
// soft glow, or with DARK a strand of ink.
//   color  its colour; its alpha is how strong it is
//   white  how white the thread is, how wide it is as a share, how much the ends fade, how fast light runs along it
#include "common"
#if DARK
render_mode unshaded, cull_disabled, depth_draw_never, blend_mix, fog_disabled, shadows_disabled;
#else
render_mode unshaded, cull_disabled, depth_draw_never, blend_add, fog_disabled, shadows_disabled;
#endif
param color: vec4f = vec4f(1.0);
param white: vec4f = vec4f(1.0, 0.22, 0.1, 0.0);
global fx_time: f32;

fn surface(in: SurfaceIn, s: ptr<function, Surface>) {
    let across = abs(in.uv.x * 2.0 - 1.0);
    let thread = 1.0 - smoothstep(params.white.y * 0.5, params.white.y, across);
    let glow = exp(-across * across * 5.0) * (1.0 - smoothstep(0.7, 1.0, across));
    let ends = smoothstep(0.0, params.white.z + 1e-4, in.uv.y) * smoothstep(0.0, params.white.z + 1e-4, 1.0 - in.uv.y);
    let run = 1.0 + 0.5 * sin((in.uv.y * 3.0 - globals.fx_time * params.white.w) * TAU) * sign(params.white.w);
    let hot = mix(params.color.rgb, vec3f(1.0), params.white.x);
#if DARK
    s.albedo = params.color.rgb;
#else
    s.albedo = (hot * thread * 2.6 + params.color.rgb * glow * 0.9) * run;
#endif
    s.alpha *= clamp((thread + glow * 0.75) * ends * params.color.a * in.color.a, 0.0, 1.0);
}
