// SPDX-License-Identifier: GPL-3.0-or-later
// What shows that one can do something with the thing under the mouse.
//
// `RING`: a ring where the thing itself has nothing to see.
// Otherwise it is a glow all over, for doors: a line around one would be hidden by its frame.
#if RING
render_mode unshaded, cull_disabled, depth_draw_never, fog_disabled, shadows_disabled, alpha_blend;
#else
render_mode unshaded, blend_add, depth_draw_never, cull_back, fog_disabled;
#endif

// The highlight of the game that is played.
param color: vec4f = vec4f(1.0, 0.69, 0.033, 1.0);
#if RING
// How many pixels wide it gets at least.
instance least: f32 = 16.0;

// Something a little nearer to the camera.
fn pulled(place: vec3f, by: f32) -> vec3f {
    let away = length(place);
    return place * max(away - by, 0.05) / max(away, 1e-4);
}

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
#if RING
    let r = length(in.uv - 0.5) * 2.0;
    s.alpha *= smoothstep(0.72, 0.8, r) * (1.0 - smoothstep(0.9, 0.98, r));
#else
    let facing = saturate(dot(s.normal, in.to_camera));
    s.albedo *= 0.07 + 0.3 * pow(1.0 - facing, 2.0);
#endif
}
