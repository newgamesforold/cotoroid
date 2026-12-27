// SPDX-License-Identifier: GPL-3.0-or-later
//
// The fire and the smoke of an explosion, or with DUST the dust that it throws up from the floor. It has depth: the shader goes
// along the line of sight through a ball and adds up what is there, as far as the next solid thing.
//   fx_color  where the middle of the fire is, over the place of the explosion on the floor, and its radius
//   fx_other  the same for the smoke
//   fx_a      how dense the fire and the smoke are, how strong the hot core is, and its radius
//   fx_b      the colour of the smoke and a number that makes each different
//   fx_c      its age in seconds, how far the smoke has worn away, and how high the middle of the ball is over the floor
// With DUST:
//   fx_color  its colour and how much light of the fire falls on it
//   fx_a      the radius of the ring, half its width, its height and how much there is
//   fx_b      half the size of the ball along each axis and a number that makes each different
//   fx_c.x    its age
#include "common"
render_mode unshaded, cull_front, depth_test_disabled, depth_draw_never, blend_premul_alpha, fog_disabled, shadows_disabled;
varying flat middle: vec3f;

#if CHEAP
#if DUST
const STEPS: i32 = 12;
#else
const STEPS: i32 = 16;
#endif
#else
#if DUST
const STEPS: i32 = 24;
#else
const STEPS: i32 = 48;
#endif
#endif
// Over how many metres it goes into a surface that it meets.
const SOFT: f32 = 0.45;

fn point_hash(at: vec3f) -> f32 {
    var p = fract(at * 0.1031);
    p += dot(p, p.zyx + 31.32);
    return fract((p.x + p.y) * p.z);
}

fn cloud_noise(p: vec3f) -> f32 {
    let i = floor(p);
    var f = p - i;
    f = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    return mix(
        mix(
            mix(point_hash(i), point_hash(i + vec3f(1.0, 0.0, 0.0)), f.x),
            mix(point_hash(i + vec3f(0.0, 1.0, 0.0)), point_hash(i + vec3f(1.0, 1.0, 0.0)), f.x), f.y),
        mix(
            mix(point_hash(i + vec3f(0.0, 0.0, 1.0)), point_hash(i + vec3f(1.0, 0.0, 1.0)), f.x),
            mix(point_hash(i + vec3f(0.0, 1.0, 1.0)), point_hash(i + vec3f(1.0, 1.0, 1.0)), f.x), f.y),
        f.z);
}

// Several sizes of noise on top of each other, each turned against the last.
fn billows(at: vec3f) -> f32 {
    let turn = mat3x3f(vec3f(0.0, 0.8, 0.6), vec3f(-0.8, 0.36, -0.48), vec3f(-0.6, -0.48, 0.64));
    let q = turn * at * 2.03 + vec3f(17.1, 3.7, 9.2);
#if CHEAP
    return (cloud_noise(at) * 0.5 + cloud_noise(q) * 0.25) / 0.75;
#else
    let r = turn * q * 2.03 + vec3f(17.1, 3.7, 9.2);
    return (cloud_noise(at) * 0.5 + cloud_noise(q) * 0.25 + cloud_noise(r) * 0.125) / 0.875;
#endif
}

fn stretched(n: f32) -> f32 {
    return clamp((n - 0.5) * 2.5 + 0.5, 0.0, 1.0);
}

fn heat_color(t: f32) -> vec3f {
#if PLASMA
    var c = mix(vec3f(0.010, 0.010, 0.030), vec3f(0.060, 0.020, 0.30), smoothstep(0.06, 0.30, t));
    c = mix(c, vec3f(0.35, 0.10, 1.30), smoothstep(0.26, 0.52, t));
    c = mix(c, vec3f(0.55, 0.40, 2.60), smoothstep(0.48, 0.78, t));
    c = mix(c, vec3f(1.40, 1.30, 3.40), smoothstep(0.76, 1.05, t));
    return mix(c, vec3f(4.20, 4.40, 5.60), smoothstep(1.02, 1.35, t));
#else
    var c = mix(vec3f(0.020, 0.018, 0.016), vec3f(0.34, 0.032, 0.005), smoothstep(0.06, 0.30, t));
    c = mix(c, vec3f(1.60, 0.22, 0.02), smoothstep(0.26, 0.52, t));
    c = mix(c, vec3f(2.50, 0.80, 0.07), smoothstep(0.48, 0.78, t));
    c = mix(c, vec3f(2.90, 1.65, 0.30), smoothstep(0.76, 1.05, t));
    return mix(c, vec3f(5.20, 4.30, 2.60), smoothstep(1.02, 1.35, t));
#endif
}

// Where a line of sight goes into a ball and comes out. The other way round if it misses it.
fn ball_span(start: vec3f, way: vec3f, middle: vec3f, radius: f32) -> vec2f {
    let to = start - middle;
    let b = dot(to, way);
    let h = b * b - (dot(to, to) - radius * radius);
    if (h < 0.0 || radius <= 0.0) {
        return vec2f(1e6, -1e6);
    }
    return vec2f(-b - sqrt(h), -b + sqrt(h));
}

fn vertex(v: ptr<function, Vertex>) {
    v.middle = v.model[3].xyz;
}

// Light in rgb, and in a how much is left of what is behind it.
struct Seen { light: vec3f, left: f32 }

fn add(seen: Seen, color: vec3f, dense: f32, step: f32) -> Seen {
    let covers = 1.0 - exp(-dense * step);
    return Seen(seen.light + seen.left * covers * color, seen.left * (1.0 - covers));
}

fn surface(in: SurfaceIn, s: ptr<function, Surface>) {
    let eye = view.inverse_view[3].xyz;
    let way = normalize(world_position(in) - eye);
    let seed = instance.fx_b.w;
    let age = instance.fx_c.x;
    var wall = 1e6;
    if (scene_depth(in.screen_uv) > 0.0) {
        wall = dot((view.inverse_view * vec4f(scene_position(in.screen_uv), 1.0)).xyz - eye, way);
    }
    let shake = fract(52.9829189 * fract(dot(in.pixel.xy, vec2f(0.06711056, 0.00583715))));
    var seen = Seen(vec3f(0.0), 1.0);
#if DUST
    let start = eye - in.middle;
    let o = start / instance.fx_b.xyz;
    let d = way / instance.fx_b.xyz;
    let square = dot(d, d);
    let b = dot(o, d);
    let h = b * b - square * (dot(o, o) - 1.0);
    if (h < 0.0 || instance.fx_a.w < 0.001) {
        discard;
    }
    let near = max((-b - sqrt(max(h, 0.0))) / square, 0.0);
    let far = min((-b + sqrt(max(h, 0.0))) / square, wall);
#else
    let start = eye - in.middle + vec3f(0.0, instance.fx_c.z, 0.0);
    let fire = instance.fx_color;
    let smoke = instance.fx_other;
    let amount = instance.fx_a;
    let burns = amount.x > 0.001;
    let smokes = amount.y > 0.001 && smoke.w > 0.001;
    let one = ball_span(start, way, fire.xyz, select(0.0, fire.w, burns));
    let two = ball_span(start, way, smoke.xyz, select(0.0, smoke.w, smokes));
    let near = max(min(one.x, two.x), 0.0);
    let far = min(max(one.y, two.y), wall);
#endif
    if (far <= near) {
        discard;
    }
    let step = (far - near) / f32(STEPS);
    let gone = clamp(age / 0.95, 0.0, 1.0);
    for (var n = 0; n < STEPS; n++) {
        if (seen.left < 0.02) {
            break;
        }
        let t = near + (f32(n) + shake) * step;
        let p = start + way * t;
#if DUST
        let radius = max(instance.fx_a.x, 0.05);
        let off = (length(p.xz) - radius) / max(instance.fx_a.y, 0.05);
        let ring = exp(-off * off);
        let up = p.y / instance.fx_a.z;
        let high = smoothstep(-0.05, 0.12, up) * (1.0 - smoothstep(0.1, 1.0, up));
        if (ring * high < 0.01) {
            continue;
        }
        let q = vec3f(p.x / radius, up * 0.55, p.z / radius) * 2.2 + vec3f(seed, seed * 0.3 - age * 0.15, seed * 0.7);
        let n3 = billows(q * 2.0);
        let dense = ring * high * smoothstep(0.42, 0.80, n3 + 0.2 * ring) * instance.fx_a.w * 3.2 / instance.fx_a.z;
        var color = instance.fx_color.rgb * (0.55 + 0.6 * n3 + 0.25 * up);
        color += vec3f(0.7, 0.28, 0.06) * instance.fx_color.a * ring * 0.04;
        seen = add(seen, color, dense, step);
#else
        let touch = smoothstep(0.0, 1.0, clamp((wall - t) / SOFT, 0.0, 1.0));
        var hot = 0.0;
        var heat = 0.0;
        if (burns && length(p - fire.xyz) < fire.w) {
            let d = (p - fire.xyz) / (fire.w * 0.84);
            let q = d * 2.1 + vec3f(seed, seed * 0.37 - age * 0.45, seed * 0.71);
            let push = vec3f(cloud_noise(q * 0.55 + 1.7), cloud_noise(q * 0.55 + 5.3), cloud_noise(q * 0.55 + 8.9)) - 0.5;
            let r = length(d + push * 0.7);
            let n3 = stretched(billows(q + (cloud_noise(q * 0.7 + 4.0) - 0.5) * 0.9));
            var dense = smoothstep(0.10, 0.55, 1.0 - smoothstep(0.30, 1.0, r) + (n3 - 0.5) * 0.95);
            dense *= smoothstep(-0.05, 0.30, p.y / fire.w) * (1.0 - smoothstep(0.7, 1.0, r));
            hot = dense * 4.2 * amount.x * touch / fire.w;
            let uneven = mix(stretched(cloud_noise(q * 0.5 + 11.0)), n3, 0.3);
            heat = 0.88 - gone - 0.7 * pow(r, 1.4) * (0.25 + gone) + (uneven - 0.5) * 1.9 * (0.3 + gone);
            heat += 1.1 * amount.z * (1.0 - smoothstep(0.0, max(amount.w / fire.w, 0.05), r));
        }
        var dull = 0.0;
        let e = (p - smoke.xyz) / (max(smoke.w, 0.001) * 0.84 * vec3f(1.0, 1.15, 1.0));
        if (smokes && length(p - smoke.xyz) < smoke.w) {
            let q = e * 2.6 + vec3f(seed * 0.53, seed * 0.19 - age * 0.22, seed);
            let push = vec3f(cloud_noise(q * 0.5 + 2.1), cloud_noise(q * 0.5 + 6.7), cloud_noise(q * 0.5 + 3.3)) - 0.5;
            let r = length(e + push * 0.8);
            let n3 = stretched(billows(q + (cloud_noise(q * 0.6 + 9.0) - 0.5) * 1.1));
            let worn = instance.fx_c.y;
            var dense = smoothstep(0.10 + 0.5 * worn, 0.42 + 0.3 * worn, 1.0 - smoothstep(0.25, 1.0, r) + (n3 - 0.5) * 1.1);
            dense *= smoothstep(-0.05, 0.25, p.y / smoke.w) * (1.0 - smoothstep(0.65, 1.0, r));
            dull = dense * 2.6 * amount.y * touch / smoke.w;
        }
        let dense = hot + dull;
        if (dense < 0.0005) {
            continue;
        }
        var grey = instance.fx_b.rgb * (0.45 + 0.75 * smoothstep(-0.9, 1.0, e.y));
        let lit = (1.0 - smoothstep(0.5, 1.9, length(p - fire.xyz) / max(fire.w, 0.01))) * max(0.0, 1.0 - age * 1.1);
#if PLASMA
        grey += vec3f(0.10, 0.08, 0.50) * lit * 0.2;
#else
        grey += vec3f(0.55, 0.14, 0.02) * lit * 0.2;
#endif
        seen = add(seen, mix(grey, heat_color(heat), hot / dense), dense, step);
#endif
    }
    s.albedo = seen.light * s.alpha;
    s.alpha *= clamp(1.0 - seen.left, 0.0, 1.0);
}
