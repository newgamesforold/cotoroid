// SPDX-License-Identifier: GPL-3.0-or-later
// A tuft of grass: a few pictures that cross each other. Its copy says which quarter of the picture it shows and when it sways, and
// its colour is the baked light of the floor below it, unless the grass of the area has a colour of its own.
render_mode cull_disabled, specular_disabled, ambient_light_disabled, diffuse_lambert, shadows_disabled;

param picture: texture(linear, clamp) = white;
param sway: f32 = 0.0;
// The colour that the area gives its grass, as it is stored. Black if it gives none.
param own: vec3f = vec3f(0.0);
// Where it begins to get shorter, and where nothing is left of it, in metres from the camera.
param fades: vec2f = vec2f(36.0, 54.0);
// Whoever walks through it: where, and how far around them it leans away.
param walkers: array<vec4f, 4>;

global sun_ambient: vec3f;
global sun_diffuse: vec3f;
global sun_direction: vec3f;
global light_gain: f32 = 1.1;

varying height: f32;
varying light: vec3f;

const WIND: vec2f = vec2f(0.8, 0.6);

fn vertex(v: ptr<function, Vertex>) {
    let quarter = floor(v.instance_custom.x + 0.5);
    let h = 1.0 - v.uv.y;
    v.uv = v.uv * 0.5 + vec2f(0.5 * (quarter % 2.0), 0.5 * floor(quarter * 0.5));
    v.height = h;
    v.light = v.color.rgb;

    let foot = v.model[3].xyz;
    var place = (v.model * vec4f(v.position, 1.0)).xyz;
    let rise = place.y - foot.y;
    // A gust that goes over the floor, a slow swell, and each tuft for itself.
    let front = sin(dot(foot.xz, WIND) * 0.45 - view.time * 2.5);
    let swell = sin(dot(foot.xz, vec2f(-WIND.y, WIND.x)) * 0.21 + view.time * 0.7);
    let flutter = sin(view.time * 4.3 + v.instance_custom.y * 6.2831);
    let bend = (0.55 * front + 0.3 * swell + 0.15 * flutter + 0.35) * params.sway * h * h;
    var aside = WIND * bend * rise;
    var down = 0.0;
    for (var i = 0; i < 4; i++) {
        let walker = params.walkers[i];
        if walker.w > 0.0 {
            let away = foot.xz - walker.xz;
            let far = length(away);
            var near = saturate(1.0 - far / walker.w);
            near *= near;
            aside += away / max(far, 0.05) * near * h * h * rise * 0.9;
            down += near * h * h * rise * 0.35;
        }
    }
    let grown = 1.0 - smoothstep(params.fades.x, params.fades.y, length(foot - view.inverse_camera[3].xyz));
    place = vec3f(place.x + aside.x, foot.y + (rise - down) * grown, place.z + aside.y);
    v.position = place;
    v.normal = vec3f(0.0, 1.0, 0.0);
    v.model = mat4x4f(
        vec4f(1.0, 0.0, 0.0, 0.0), vec4f(0.0, 1.0, 0.0, 0.0), vec4f(0.0, 0.0, 1.0, 0.0), vec4f(0.0, 0.0, 0.0, 1.0));
}

fn surface(in: SurfaceIn, s: ptr<function, Surface>) {
    let texel = sample(params.picture, in.uv);
    // The blades are a pixel or two wide. Cut out, the far ones would vanish; this way as much of them stays.
    s.alpha = texel.a;
    s.alpha_hash_scale = 1.0;
    let color = max(texel.rgb * mix(0.55, 1.0, smoothstep(0.0, 0.7, in.height)), vec3f(1e-5));
    let sun = globals.sun_ambient + globals.sun_diffuse * max(globals.sun_direction.y, 0.0);
    var light = clamp(linear_to_srgb(in.light) + sun, vec3f(0.0), vec3f(1.0));
    if any(params.own > vec3f(0.0)) { light = params.own; }
    s.albedo = color;
    s.baked = srgb_to_linear(linear_to_srgb(color) * light) / color * globals.light_gain;
    s.normal = (view.view * vec4f(0.0, 1.0, 0.0, 0.0)).xyz;
}
