// SPDX-License-Identifier: GPL-3.0-or-later
// One picture of the flare of a lamp: on the lamp itself, or on the line from there to the middle of the picture. How much of the
// lamp is seen past walls and people says how strong it is.
render_mode unshaded, cull_disabled, depth_draw_never, depth_test_disabled, blend_add, fog_disabled, shadows_disabled;

param picture: texture(linear, clamp) = white;
param tint: vec3f = vec3f(1.0);
// How large it is at the lamp, in metres.
param size: f32 = 0.9;
// 1 at the lamp, 0 in the middle of the picture, and below that on the other side.
param along: f32 = 1.0;
instance strength: f32 = 0.0;

varying seen: f32;

// The most of the picture's height that it covers.
const MOST: f32 = 0.8;

fn vertex(v: ptr<function, Vertex>) {
    let lamp = v.model[3].xyz;
    let place = view.view * vec4f(lamp, 1.0);
    let far = -place.z;
    let clip = view.projection * place;
    if far <= 0.0 {
        v.clip = vec4f(2.0, 2.0, 0.0, 1.0);
        return;
    }
    let at = clip.xy / clip.w;
    var size = vec2f(view.projection[0][0], abs(view.projection[1][1])) * params.size / max(far, 0.05);
    size *= min(1.0, 2.0 * MOST / max(size.y, 1e-4));
    // It goes softly where the lamp leaves the picture.
    let edge = 0.5 - 0.5 * max(abs(at.x), abs(at.y));
    v.seen = point_seen(lamp, 0.15) * smoothstep(0.0, 0.06, edge);
    v.clip = vec4f(at * params.along + v.position.xy * vec2f(1.0, -1.0) * size, 0.5, 1.0);
}

fn surface(in: SurfaceIn, s: ptr<function, Surface>) {
    let texel = sample(params.picture, in.uv);
    s.albedo = texel.rgb * params.tint * instance.strength * in.seen;
    s.alpha *= saturate(max(texel.a, max(texel.r, max(texel.g, texel.b))));
}
