// SPDX-License-Identifier: GPL-3.0-or-later
//
// A surface with a light map. The light map is the look of the area as its artists made it, so the picture and the
// light are multiplied as the numbers in their files, as the original does. Lamps add to that; the ambient light does
// not, because it is in the light map already.
render_mode specular_disabled, diffuse_lambert;

param picture: texture(linear, repeat) = white;
param light_map: texture(linear, clamp) = black;
param tint: vec4f = vec4f(1.0);
// How bright the baked light is shown. 1 is what the file says.
param gain: f32 = 1.1;
param cut: f32 = 0.35;

global sun_ambient: vec3f;
global sun_diffuse: vec3f;
global sun_direction: vec3f;

// Reads a light map with a smoother curve between its texels than the usual straight line, so that they do not show.
fn read_light(uv: vec2f) -> vec3f {
    let size = vec2f(texture_size(params.light_map));
    let at = uv * size + 0.5;
    let whole = floor(at);
    var part = at - whole;
    part = part * part * part * (part * (part * 6.0 - 15.0) + 10.0);
    return sample_level(params.light_map, (whole + part - 0.5) / size, 0.0).rgb;
}

fn surface(in: SurfaceIn, s: ptr<function, Surface>) {
    let base = sample(params.picture, in.uv) * params.tint;
#if LIGHT_ON_FIRST_UV
    let baked = read_light(in.uv);
#else
    let baked = read_light(in.uv2);
#endif
    let facing = max(dot(world_direction(in.normal), globals.sun_direction), 0.0);
    let sun = globals.sun_ambient + globals.sun_diffuse * facing;
    // Fine noise hides the steps between the few levels of a dark light map.
    let noise = fract(52.9829189 * fract(dot(in.pixel.xy, vec2f(0.06711056, 0.00583715)))) - 0.5;
    let light = clamp(linear_to_srgb(baked) + sun + noise / 255.0, vec3f(0.0), vec3f(1.0));
    let color = max(base.rgb, vec3f(1e-5));
    s.albedo = base.rgb;
    s.baked = srgb_to_linear(linear_to_srgb(color) * light) / color * params.gain;
    s.roughness = 1.0;
#if BLEND || CUT
    s.alpha *= base.a;
#endif
#if CUT
    s.alpha_scissor = params.cut;
    s.alpha_edge = 0.3;
#endif
}
