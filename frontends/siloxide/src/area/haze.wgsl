// SPDX-License-Identifier: GPL-3.0-or-later
//
// The air in which the puffs of a corridor full of smoke billow (`fx_particle_fog.gdshader`). It should look like haze that one
// stands in, and never like a shape. So it has no detail finer than two metres, it moves on its own in several directions at once,
// it fades towards all sides of its box, and it is a little denser near the floor.
param noise: texture(linear, repeat) = white;
param density: f32 = 0.1;
param color: vec3f = vec3f(0.7, 0.7, 0.72);
// How fast the smoke itself rises, in metres a second.
param rise: f32 = 0.1;

const SCALE: f32 = 0.142857;
const OWN_LIGHT: f32 = 0.14;

fn fog(in: FogIn, f: ptr<function, Fog>) {
    let time = view.time;
    let bent = (in.position - vec3f(0.13, 0.02, 0.07) * time) * SCALE * 0.7;
    let bend = vec3f(
        sample_volume(params.noise, bent).r,
        sample_volume(params.noise, bent + vec3f(0.37, 0.11, 0.71)).r,
        sample_volume(params.noise, bent + vec3f(0.83, 0.52, 0.19)).r) - 0.5;
    let first = (in.position - vec3f(0.04, params.rise, 0.03) * time) * SCALE + bend * 0.9;
    let second = (in.position - vec3f(-0.09, 0.05, -0.16) * time) * SCALE * 1.6 + vec3f(0.2, 0.6, 0.4) + bend.zxy * 0.54;
    let whole = sample_volume(params.noise, first).r * 0.65 + sample_volume(params.noise, second).r * 0.35;
    let body = mix(0.25, 1.0, smoothstep(0.3, 0.7, whole));
    let inside = 1.0 - abs(in.uvw * 2.0 - 1.0);
    let sides = smoothstep(0.0, 0.5, inside.x) * smoothstep(0.0, 0.5, inside.z);
    let ends = smoothstep(0.0, 0.12, in.uvw.y) * smoothstep(0.0, 0.6, 1.0 - in.uvw.y);
    f.density = params.density * body * sides * ends * mix(1.35, 0.55, in.uvw.y);
    f.albedo = params.color;
    f.emission = params.color * OWN_LIGHT;
}
