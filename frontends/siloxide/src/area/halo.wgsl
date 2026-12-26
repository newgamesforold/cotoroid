// SPDX-License-Identifier: GPL-3.0-or-later
// What shows that one can do something with the thing under the mouse.
//
// `MASK`: leaves a mark where the thing is, and draws nothing.
// `OUTLINE`: a line around that mark.
// `RING`: a ring where there is nothing to draw a line around.
// Otherwise it is a glow all over, for doors: a line around one would be hidden by its frame.
#if MASK
render_mode unshaded, cull_disabled, depth_test_disabled, depth_draw_never, fog_disabled, alpha_blend;
stencil_mode write, compare_always, 1;
#elif OUTLINE
render_mode unshaded, cull_disabled, depth_draw_never, fog_disabled, alpha_blend;
stencil_mode read, compare_not_equal, 1;
#elif RING
render_mode unshaded, cull_disabled, depth_draw_never, fog_disabled, shadows_disabled, alpha_blend;
#else
render_mode unshaded, blend_add, depth_draw_never, cull_back, fog_disabled;
#endif

param color: vec4f = vec4f(1.0, 0.69, 0.033, 1.0);
#if OUTLINE
// How wide the line is on a screen with 1080 lines.
param width: f32 = 3.0;
// The middle of the mesh.
instance halo_center: vec3f = vec3f(0.0);
#endif
#if RING
// How many pixels wide it gets at least.
instance least: f32 = 16.0;
#endif

#if OUTLINE || RING
// Something a little nearer to the camera.
fn pulled(place: vec3f, by: f32) -> vec3f {
    let away = length(place);
    return place * max(away - by, 0.05) / max(away, 1e-4);
}
#endif

#if OUTLINE
fn way(v: vec2f) -> vec2f {
    let size = length(v);
    return select(vec2f(0.0), v / max(size, 1e-9), size > 1e-5);
}

fn vertex(v: ptr<function, Vertex>) {
    let to_view = view.view * v.model;
    let place = pulled((to_view * vec4f(v.position, 1.0)).xyz, 0.25);
    var clip = view.projection * vec4f(place, 1.0);
    let middle = view.projection * (to_view * vec4f(instance.halo_center, 1.0));
    if clip.w > 1e-4 && middle.w > 1e-4 {
        // At the edge of a body the line goes the way its surface looks. What is flat and looks at the camera has no such way: there
        // it goes away from the middle.
        let normal = normalize((to_view * vec4f(v.normal, 0.0)).xyz);
        let along = way((view.projection * vec4f(normal, 0.0)).xy * view.size.xy);
        let outward = way((clip.xy / clip.w - middle.xy / middle.w) * view.size.xy);
        let side = way(mix(outward, along, smoothstep(0.25, 0.6, length(normal.xy))));
        let pixels = params.width * view.size.y / 1080.0;
        clip = vec4f(clip.xy + side * pixels * 2.0 / view.size.xy * clip.w, clip.zw);
    }
    v.clip = clip;
}
#endif

#if RING
fn vertex(v: ptr<function, Vertex>) {
    let middle = (view.view * v.model * vec4f(0.0, 0.0, 0.0, 1.0)).xyz;
    let far = saturate((length(middle) - 5.0) / 25.0);
    let pixels = mix(64.0, instance.least, far);
    let metres = 2.0 * max(-middle.z, 0.05) / (abs(view.projection[1][1]) * view.size.y);
    v.clip = view.projection * vec4f(pulled(middle + vec3f(v.position.xy * pixels * metres, 0.0), 0.8), 1.0);
}
#endif

fn surface(in: SurfaceIn, s: ptr<function, Surface>) {
    s.albedo = params.color.rgb;
#if MASK
    s.alpha = 0.0;
#elif RING
    let r = length(in.uv - 0.5) * 2.0;
    s.alpha *= smoothstep(0.72, 0.8, r) * (1.0 - smoothstep(0.9, 0.98, r));
#elif !OUTLINE
    let facing = saturate(dot(s.normal, in.to_camera));
    s.albedo *= 0.07 + 0.3 * pow(1.0 - facing, 2.0);
#endif
}
