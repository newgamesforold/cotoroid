// SPDX-License-Identifier: GPL-3.0-or-later
//
// A spark: a thin streak along the way it flies, white-hot at birth. The particle's colour is what it cools to, and its alpha
// how much of its life is left.
#include "common"
render_mode unshaded, cull_disabled, depth_draw_never, blend_add, fog_disabled, shadows_disabled;

fn vertex(v: ptr<function, Vertex>) {
    let size = flat_size(v.model);
    let along = normalize(v.model[1].xyz + vec3f(0.0, 1e-6, 0.0));
    let at = v.model[3].xyz;
    let across = cross(along, view.inverse_camera[3].xyz - at);
    let wide = length(across);
    let side = select(view.inverse_camera[0].xyz, across / wide, wide > 1e-4);
    v.position = at + side * v.position.x * size.x + along * v.position.y * size.y;
    v.normal = view.inverse_camera[2].xyz;
    v.model = no_turn();
}

fn surface(in: SurfaceIn, s: ptr<function, Surface>) {
    let across = 1.0 - abs(in.uv.x * 2.0 - 1.0);
    // The head is the bright end.
    let shape = pow(across, 1.5) * pow(1.0 - in.uv.y, 0.8);
    s.albedo = mix(in.color.rgb, vec3f(1.0, 0.95, 0.85), smoothstep(0.6, 1.0, in.color.a)) * 2.4;
    s.alpha *= clamp(shape * in.color.a, 0.0, 1.0);
}
