// SPDX-License-Identifier: GPL-3.0-or-later
// The pictures of emitters: particles, pictures that stay in one place, and bands. They have no light but their own.
//
// `PARTICLES`: each one has its size and turn from its place, its colour, and which picture of the sheet it shows.
// `COPIES`: many that never change, each with its colour, its size and the first picture it shows.
// `BAND`: points that are already where they belong.
// Otherwise it is a single one, which clips may change.
// `CUT`: what is hardly there is not there at all, and the rest hides what is behind it.
// `BEND`: the picture itself is not seen. Its dots bend what is behind them, like hot air.
// Colours come as they are stored, and are made linear here, because they are blended as they are stored.
render_mode unshaded, cull_disabled, shadows_disabled;

param picture: texture(linear, clamp) = white;
// How the picture is turned: 0 to the camera, 1 as the emitter lies, 2 flat on the ground, 3 upright and round to the camera,
// 4 along the way that the emitter throws.
param facing: i32 = 0;
// How many pictures there are across and down.
param grid: vec2f = vec2f(1.0, 1.0);
// Whether the sheet begins again after its last picture.
param repeats: f32 = 0.0;
// How many pictures it goes through, and how many in a second.
param flip: vec2f = vec2f(1.0, 0.0);
param frame: f32 = 0.0;
// 0 if the picture says nothing about how much of it is there.
param own_alpha: f32 = 1.0;
// It fades where something solid is closer behind it than this, in metres.
param soft: f32 = 0.0;
// How much nearer it is drawn, so that the floor it lies on does not hide it.
param lift: f32 = 0.0;

#if !PARTICLES && !COPIES && !BAND
instance tint: vec4f = vec4f(1.0, 1.0, 1.0, 1.0);
instance sprite_size: vec2f = vec2f(1.0, 1.0);
instance phase: f32 = 0.0;
#endif

varying glow: vec4f;

#if BEND
// How far it bends, in metres, and how blurred the dots are that do it.
const BENDS: f32 = 0.15;
const DOTS: f32 = 3.0;

fn dots(uv: vec2f) -> f32 {
    return sample_level(params.picture, uv, DOTS).a;
}
#endif

fn cell(wanted: f32) -> vec2f {
    let all = params.grid.x * params.grid.y;
    var place = floor(wanted + 0.001);
    if params.repeats > 0.5 {
        place = place - all * floor(place / all);
    } else {
        place = clamp(place, 0.0, all - 1.0);
    }
    let row = floor((place + 0.5) / params.grid.x);
    return vec2f(place - row * params.grid.x, row);
}

fn vertex(v: ptr<function, Vertex>) {
#if BAND
    v.glow = vec4f(srgb_to_linear(v.color.rgb), v.color.a);
    v.uv = (cell(params.frame) + v.uv) / params.grid;
#else
    let model = v.model;
    let place = model[3].xyz;
    var size = vec2f(1.0, 1.0);
    var tint = vec4f(1.0, 1.0, 1.0, 1.0);
    var frame = params.frame;
    var angle = 0.0;
    var phase = 0.0;
#if PARTICLES
    size = vec2f(length(model[0].xyz), length(model[1].xyz));
    tint *= v.color;
    angle = v.instance_custom.x;
    frame = v.instance_custom.z * params.grid.x * params.grid.y;
#elif COPIES
    size = v.instance_custom.xy;
    tint *= v.color;
    frame = v.instance_custom.z;
    phase = fract(sin(dot(place, vec3f(12.9898, 78.233, 37.719))) * 43758.5453);
#else
    size = instance.sprite_size;
    tint *= instance.tint;
    phase = instance.phase;
#endif
#if !PARTICLES
    if params.flip.x > 1.0 && params.flip.y > 0.0 {
        let gone = view.time * params.flip.y + phase * params.flip.x;
        frame += floor(gone - params.flip.x * floor(gone / params.flip.x));
    }
#endif
    let eye = view.inverse_view[3].xyz;
    var right = view.inverse_view[0].xyz;
    var up = view.inverse_view[1].xyz;
    if params.facing == 1 {
        right = normalize(model[0].xyz);
        up = -normalize(model[2].xyz);
    } else if params.facing == 2 {
        right = vec3f(1.0, 0.0, 0.0);
        up = vec3f(0.0, 0.0, -1.0);
    } else if params.facing == 3 {
        up = vec3f(0.0, 1.0, 0.0);
        let side = cross(up, eye - place);
        let far = length(side);
        right = select(right, side / max(far, 0.0001), far > 0.0001);
    } else if params.facing == 4 {
        right = normalize(model[0].xyz);
        up = normalize(model[1].xyz);
    }
    let corner = v.position.xy * size;
    let turned = vec2f(
        cos(angle) * corner.x + sin(angle) * corner.y,
        cos(angle) * corner.y - sin(angle) * corner.x,
    );
    let from_eye = place - eye;
    let away = length(from_eye);
    let nearer = max(1.0 - params.lift / max(away, 0.001), 0.0);
    v.position = eye + from_eye * nearer + right * turned.x + up * turned.y;
    v.normal = normalize(cross(right, up));
    v.model = mat4x4f(
        vec4f(1.0, 0.0, 0.0, 0.0),
        vec4f(0.0, 1.0, 0.0, 0.0),
        vec4f(0.0, 0.0, 1.0, 0.0),
        vec4f(0.0, 0.0, 0.0, 1.0),
    );
    v.glow = vec4f(srgb_to_linear(tint.rgb), tint.a);
    v.uv = (cell(frame) + v.uv) / params.grid;
#endif
}

#if BEND
fn surface(in: SurfaceIn, s: ptr<function, Surface>) {
    let step = exp2(DOTS) / vec2f(texture_size(params.picture));
    let slope = vec2f(
        dots(in.uv + vec2f(step.x, 0.0)) - dots(in.uv - vec2f(step.x, 0.0)),
        dots(in.uv + vec2f(0.0, step.y)) - dots(in.uv - vec2f(0.0, step.y)),
    );
    var amount = in.glow.a;
    if params.soft > 0.0 {
        let behind = scene_position(in.screen_uv);
        amount *= smoothstep(behind.z, behind.z + params.soft, in.position.z);
    }
    // So much of the window is a metre at this distance.
    let metre = vec2f(view.projection[0][0], view.projection[1][1]) * 0.5 / max(-in.position.z, 0.5);
    s.albedo = screen_color(in.screen_uv + slope * amount * BENDS * metre, 0.0);
    s.alpha = smoothstep(0.0, 0.02, length(slope) * amount);
}
#else
fn surface(in: SurfaceIn, s: ptr<function, Surface>) {
    let seen = sample(params.picture, in.uv);
    s.albedo = seen.rgb * in.glow.rgb;
    var alpha = mix(1.0, seen.a, params.own_alpha) * in.glow.a;
#if CUT
    s.alpha_scissor = 0.5;
#else
    if params.soft > 0.0 {
        let behind = scene_position(in.screen_uv);
        alpha *= smoothstep(behind.z, behind.z + params.soft, in.position.z);
    }
#endif
    s.alpha *= alpha;
}
#endif
