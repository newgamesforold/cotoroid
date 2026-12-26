// SPDX-License-Identifier: GPL-3.0-or-later
//
// Laid over a body: the hold of the Force, a protection, or what a condition does to someone. Its edge glows, a pattern moves
// over it, and ink can darken what is below. Colours are light that is added; only the ink takes light away.
//   tint, high   the colour at the feet and at the head
//   edge         the colour of the very edge; alpha is how far it turns to it
//   heart        the colour of the middle; alpha is how much of it shows
//   accent       the colour of the glints; alpha is how many there are
//   ink          the colour of the dark; alpha is how strong it is
//   form         how far it stands off (m), the strength of the edge, its sharpness, how much the whole surface glows
//   level        how bright all of it is, how torn it is, how fast it flows up (m/s), how strong the pattern is
//   motif        which pattern, how fast it creeps, how often it jumps in a second, cells in a metre
//   belt         half the height of a band (m), its turns in a second, seconds between bands, 1 for ink in threads
//   mask         from where to where it shows (m above the feet), how soft that ends, and from where down there is ink
//   body         the height of the feet in the world, how tall it is, how much is there (0 to 1), 1 if it comes from below
//   clock        seconds, and a flare from 0 to 1
#include "common"
render_mode unshaded, cull_back, depth_draw_never, blend_premul_alpha, fog_disabled, shadows_disabled;
param tint: vec4f = vec4f(0.04, 0.15, 1.0, 1.0);
param high: vec4f = vec4f(0.04, 0.15, 1.0, 1.0);
param edge: vec4f = vec4f(0.21, 0.38, 1.0, 0.8);
param heart: vec4f;
param accent: vec4f;
param ink: vec4f;
param form: vec4f = vec4f(0.015, 1.0, 2.2, 0.0);
param level: vec4f = vec4f(1.0, 0.8, 0.2, 0.0);
param motif: vec4f = vec4f(0.0, 0.0, 8.0, 7.0);
param belt: vec4f = vec4f(0.1, 0.5, 3.0, 0.0);
param mask: vec4f = vec4f(-1000.0, 1000.0, 0.15, 1000.0);
param body: vec4f = vec4f(0.0, 1.8, 1.0, 0.0);
param clock: vec4f;
varying own: vec3f;
varying up: f32;

fn vertex(v: ptr<function, Vertex>) {
    v.own = v.position;
    v.up = (v.model * vec4f(v.position, 1.0)).y - params.body.x;
    // The parts of a body differ in scale, and this is in metres.
    let scale = max(length(v.model[0].xyz), 1e-4);
    v.position += v.normal * params.form.x / scale;
}

fn swirl(q: vec3f) -> f32 {
    return deep_noise(q) * 0.65 + deep_noise(q * 2.1 + 7.3) * 0.35;
}

fn line_at(n: f32, low: f32, middle: f32, top: f32) -> f32 {
    return smoothstep(low, middle, n) * (1.0 - smoothstep(middle, top, n));
}

// How close to the border between two cells a point is, and a number of its cell.
fn facets(p: vec3f) -> vec2f {
    let i = floor(p);
    let f = p - i;
    var near = 8.0;
    var next = 8.0;
    var id = 0.0;
    for (var n = 0; n < 27; n++) {
        let g = vec3f(f32(n % 3), f32((n / 3) % 3), f32(n / 9)) - 1.0;
        let o = vec3f(deep_hash(i + g), deep_hash(i + g + 19.1), deep_hash(i + g + 47.7));
        let d = length(g + o - f);
        if d < near {
            next = near;
            near = d;
            id = deep_hash(i + g + 5.3);
        } else if d < next {
            next = d;
        }
    }
    return vec2f(next - near, id);
}

// How bright the pattern is.
fn motif_at(p: vec3f, up: f32, h: f32, pixel: vec2f, t: f32) -> f32 {
    let creep = params.motif.y;
    let jump = floor(t * params.motif.z);
    switch i32(params.motif.x) {
        // Thin veins.
        case 1: {
            return line_at(swirl(p * 6.0 - vec3f(0.0, t * creep * 6.0, 0.0)), 0.58, 0.72, 0.86);
        }
        // The faces of a crystal, with a band of light that sinks.
        case 2: {
            let cell = facets(p * params.motif.w);
            let gap = 1.0 - smoothstep(0.0, 0.08, cell.x);
            let away = h - 1.0 + fract(t / max(params.belt.z, 0.1));
            return gap * 0.55 + (0.25 + 0.5 * cell.y) * 0.3 + exp(-away * away / 0.0049) * 0.55;
        }
        // Three rings that sink, with sparks between them.
        case 3: {
            var rings = 0.0;
            var close = 0.0;
            for (var n = 0; n < 3; n++) {
                let d = abs(h - fract(-t * 0.6 / max(params.body.y, 0.5) + f32(n) / 3.0));
                rings += exp(-d * d / 0.0009);
                close += exp(-d * d / 0.01);
            }
            let n = swirl(p * 6.0 + jump * vec3f(1.7, 3.1, 2.3));
            let spark = pow(1.0 - abs(n * 2.0 - 1.0), 14.0);
            return rings * 0.9 + spark * close * (0.4 + 0.6 * step(0.35, deep_hash(vec3f(jump, 3.7, 1.3)))) * 1.4;
        }
        // Soft waves.
        case 4: {
            return smoothstep(0.75, 1.0, sin(p.y * 14.0 - t * creep * 20.0) * 0.5 + 0.5) * 0.7;
        }
        // A band round the chest that turns.
        case 5: {
            let away = abs(up - params.mask.w);
            let stripes = sin(atan2(p.x, p.z + 1e-6) * 3.0 - t * params.belt.y * TAU + p.y * 6.0) * 0.5 + 0.5;
            let torn = deep_noise(p * 9.0 - vec3f(0.0, t * 0.3, 0.0));
            return (1.0 - smoothstep(params.belt.x * 0.55, max(params.belt.x, 0.02), away))
                * (0.45 + 0.55 * smoothstep(0.45, 1.0, stripes) * (0.5 + 0.5 * torn));
        }
        // The noise of a broken picture.
        case 6: {
            let spot = deep_hash(vec3f(floor(pixel / 3.0), jump));
            return step(0.72, spot) * (0.6 + 0.4 * deep_hash(vec3f(floor(pixel.y / 2.0), jump, 9.1)));
        }
        // Streaks along the body.
        case 7: {
            let n = swirl(vec3f(p.x * 13.0, p.y * 1.6 - t * creep * 3.0, p.z * 13.0));
            return smoothstep(0.55, 0.75, n) * 1.4;
        }
        default: {
            return 0.0;
        }
    }
}

fn surface(in: SurfaceIn, s: ptr<function, Surface>) {
    let t = params.clock.x;
    let p = in.own;
    let facing = clamp(abs(dot(normalize(in.normal), in.to_camera)), 0.0, 1.0);
    let rim = pow(1.0 - facing, params.form.z);
    let h = clamp(in.up / max(params.body.y, 0.1), 0.0, 1.0);
    let soft = params.mask.z;
    var inside = smoothstep(params.mask.x - soft, params.mask.x, in.up)
        * (1.0 - smoothstep(params.mask.y, params.mask.y + soft, in.up));

    // It comes and goes along the body, with a ragged edge that glows.
    let way = mix(1.0 - h, h, params.body.w);
    let front = params.body.z * 1.5 - 0.25 - way + (deep_noise(p * 8.0) - 0.5) * 0.3;
    let there = smoothstep(0.0, 0.08, front);
    let seam = there * (1.0 - smoothstep(0.08, 0.22, front)) * (1.0 - smoothstep(0.98, 1.0, params.body.z));

    let q = p * 5.0 - vec3f(0.0, t * params.level.z * 5.0, 0.0);
    let torn = deep_noise(q) * 0.65 + deep_noise(q * 2.03 + vec3f(5.2 + t * 0.13, 1.3, 7.1 - t * 0.11)) * 0.35;
    let patches = mix(1.0, smoothstep(0.3, 0.72, torn) * 1.45 + 0.12, params.level.y);
    let flare = params.clock.y;
    if i32(params.motif.x) == 5 {
        inside *= 1.0 - smoothstep(params.belt.x, params.belt.x + 0.05, abs(in.up - params.mask.w));
    }
    let shape = motif_at(p, in.up, h, in.pixel.xy, t);
    let glow = (max(rim * params.form.y, params.form.w) * patches + shape * params.level.w + flare * 0.25)
        * inside * there * params.level.x;

    var color = mix(params.tint.rgb, params.high.rgb, h);
    color = mix(color, params.heart.rgb, clamp(params.heart.a * (1.0 - rim) * facing, 0.0, 1.0));
    color = mix(color, params.edge.rgb, clamp(params.edge.a * rim * rim, 0.0, 1.0));
    var light = color * (glow + seam * 0.55 * inside * (0.4 + rim));

    let glint = pow(smoothstep(0.8, 0.98, deep_noise(p * 21.0 + vec3f(0.0, -t * params.level.z * 10.0, t * 0.7))), 2.0);
    light += params.accent.rgb * glint * params.accent.a * (0.35 + rim) * inside * there * min(params.level.x, 1.5) * 1.6;

    var dark = 0.0;
    if params.ink.a > 0.0 {
        let blots = smoothstep(0.55, 0.78, deep_noise(q * 1.4 + vec3f(3.1, t * 0.2, 9.4))) * (0.3 + rim);
        let threads = line_at(swirl(p * 9.0 - vec3f(0.0, t * params.motif.y * 9.0, 0.0)), 0.42, 0.49, 0.58);
        let below = 1.0 - smoothstep(params.mask.w - 0.1, params.mask.w + 0.2, in.up);
        dark = mix(blots, threads * below, params.belt.w);
        dark = clamp(dark * params.ink.a * inside * there, 0.0, 0.9);
    }
    s.albedo = (light * (1.0 - dark) + params.ink.rgb * dark) * s.alpha;
    s.alpha *= dark;
}
