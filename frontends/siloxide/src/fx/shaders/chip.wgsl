// SPDX-License-Identifier: GPL-3.0-or-later
//
// A small particle with sharp corners, such as a splinter of ice, in the particle's colour. It tumbles.
#include "common"
render_mode unshaded, cull_disabled, depth_draw_never, blend_mix, shadows_disabled;

fn vertex(v: ptr<function, Vertex>) {
    v.position = facing_place(v.model, v.position.xy, v.instance_custom.x + v.instance_custom.y * 5.0);
    v.normal = view.inverse_camera[2].xyz;
    v.model = no_turn();
}

fn surface(in: SurfaceIn, s: ptr<function, Surface>) {
    let p = abs(in.uv * 2.0 - 1.0);
    let inside = 1.0 - smoothstep(0.9, 1.0, p.x * 1.8 + p.y);
    // One of its sides catches the light.
    let side = select(0.75, 1.5, in.uv.x > 0.5);
    s.albedo = in.color.rgb * side;
    s.alpha *= inside * in.color.a;
}
