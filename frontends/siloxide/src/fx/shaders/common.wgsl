// SPDX-License-Identifier: GPL-3.0-or-later
//
// What the shaders of the effects share. Each instance brings its own numbers in five values, so that everything that is
// drawn the same way shares one material. What the numbers mean is said at the top of each shader.
instance fx_color: vec4f = vec4f(1.0);
instance fx_other: vec4f = vec4f(1.0);
instance fx_a: vec4f;
instance fx_b: vec4f;
instance fx_c: vec4f;

const TAU: f32 = 6.2831853;

fn flat_hash(p: vec2f) -> f32 {
    return fract(sin(dot(p, vec2f(127.1, 311.7))) * 43758.5453);
}

// Soft noise from 0 to 1.
fn flat_noise(p: vec2f) -> f32 {
    let i = floor(p);
    let f = p - i;
    let u = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(flat_hash(i), flat_hash(i + vec2f(1.0, 0.0)), u.x),
        mix(flat_hash(i + vec2f(0.0, 1.0)), flat_hash(i + vec2f(1.0, 1.0)), u.x),
        u.y,
    );
}

fn deep_hash(at: vec3f) -> f32 {
    let p = fract(at * 0.3183099 + 0.1) * 17.0;
    return fract(p.x * p.y * p.z * (p.x + p.y + p.z));
}

fn deep_noise(x: vec3f) -> f32 {
    let i = floor(x);
    let g = x - i;
    let f = g * g * (3.0 - 2.0 * g);
    return mix(
        mix(
            mix(deep_hash(i), deep_hash(i + vec3f(1.0, 0.0, 0.0)), f.x),
            mix(deep_hash(i + vec3f(0.0, 1.0, 0.0)), deep_hash(i + vec3f(1.0, 1.0, 0.0)), f.x), f.y),
        mix(
            mix(deep_hash(i + vec3f(0.0, 0.0, 1.0)), deep_hash(i + vec3f(1.0, 0.0, 1.0)), f.x),
            mix(deep_hash(i + vec3f(0.0, 1.0, 1.0)), deep_hash(i + vec3f(1.0, 1.0, 1.0)), f.x), f.y),
        f.z);
}

// The colour itself, as bright as it can be.
fn hue_of(color: vec3f) -> vec3f {
    return color / max(max(color.r, color.g), max(color.b, 0.001));
}

// How large the instance makes the mesh along its first two axes.
fn flat_size(model: mat4x4f) -> vec2f {
    return vec2f(length(model[0].xyz), length(model[1].xyz));
}

// The place of a point of an upright square that always faces the camera, turned by an angle around the line of sight.
fn facing_place(model: mat4x4f, corner: vec2f, turn: f32) -> vec3f {
    let right = view.inverse_camera[0].xyz;
    let up = view.inverse_camera[1].xyz;
    let p = corner * flat_size(model);
    let c = cos(turn);
    let s = sin(turn);
    return model[3].xyz + right * (p.x * c - p.y * s) + up * (p.x * s + p.y * c);
}

fn no_turn() -> mat4x4f {
    return mat4x4f(
        vec4f(1.0, 0.0, 0.0, 0.0), vec4f(0.0, 1.0, 0.0, 0.0), vec4f(0.0, 0.0, 1.0, 0.0), vec4f(0.0, 0.0, 0.0, 1.0));
}
