// SPDX-License-Identifier: GPL-3.0-or-later
//
// A surface of the original with what its files ask for: a light map, a picture of the surroundings that it reflects, relief,
// moving and changing pictures, water, force fields, decals, glow and skies. `surfaces.rs` says which of it a surface has, and
// each is a define, so that a plain wall pays for none.
//
// The light map is the look of the area as its artists made it, so the picture and the light are multiplied as the numbers in
// their files, as the original does. Lamps add to that; the ambient light does not, because it is in the light map already.
//
// Defines: LIGHT_MAP LIGHT_ON_FIRST_UV CUT BLEND MASK GLOW SKY CLAMP ENV_CUBE ENV_BALL ENV_SKY RELIEF CYCLE SCROLL WATER DECAL FIELD KEYED FLUTTER SOFT.
render_mode diffuse_lambert;

#if CLAMP
param picture: texture(linear, clamp) = white;
#else
param picture: texture(linear, repeat) = white;
#endif
param light_map: texture(linear, clamp) = black;
param tint: vec4f = vec4f(1.0);
param cut: f32 = 0.35;
param roughness: f32 = 1.0;
param metallic: f32 = 0.0;
param surroundings: texture(linear, clamp) = black;
param relief: texture(linear, repeat) = normal;
// Columns, rows and pictures per second.
param cycle: vec3f = vec3f(1.0, 1.0, 0.0);
param water_alpha: f32 = 0.6;
param waves_a: texture(linear, repeat) = normal;
param waves_b: texture(linear, repeat) = normal;

// What it glows with, as a share of its picture.
instance illum: vec3f = vec3f(0.0);
// How far the picture moves in a second, and how it wobbles.
instance scroll: vec4f = vec4f(0.0);

global sun_ambient: vec3f;
global sun_diffuse: vec3f;
global sun_direction: vec3f;
// How bright the baked light is shown. 1 is what the file says.
global light_gain: f32 = 1.1;
// 0 none of all this, 1 as plainly as the original, from 2 on as today's graphics allow.
global surface_level: f32 = 3.0;
// 0 off to 4 ultra.
global effects_level: f32 = 3.0;
// The light on surfaces without a light map, for what they reflect.
global around_light: f32 = 0.5;
// Whether the sky of the area can be reflected.
global has_sky: f32 = 0.0;

#if FLUTTER
// How far it flutters while it swings, in metres, and how far that has gone on.
instance flutter: vec2f = vec2f(0.0);

// A small wave that goes along what hangs loose, so that not all of it moves as one.
fn vertex(v: ptr<function, Vertex>) {
    let free = saturate(v.custom0.x);
    let wave = instance.flutter.y + 9.0 * dot(v.position, vec3f(0.7, 1.0, 0.5));
    let way = vec3f(sin(wave), 0.35 * sin(wave * 0.73 + 1.3), cos(wave * 1.13 + 0.4));
    v.position += instance.flutter.x * free * (1.0 + free) * 0.5 * way;
}
#endif

fn modulo(a: f32, b: f32) -> f32 {
    return a - b * floor(a / b);
}

#if LIGHT_MAP
// Reads a light map with a smoother curve between its texels than the usual straight line, so that they do not show.
fn read_light(uv: vec2f) -> vec3f {
    let size = vec2f(texture_size(params.light_map));
    let at = uv * size + 0.5;
    let whole = floor(at);
    var part = at - whole;
    part = part * part * part * (part * (part * 6.0 - 15.0) + 10.0);
    return sample_level(params.light_map, (whole + part - 0.5) / size, 0.0).rgb;
}
#endif

#if CYCLE
fn cell(uv: vec2f, index: f32) -> vec4f {
    let size = params.cycle.xy;
    let at = vec2f(modulo(index, size.x), floor(index / size.x));
    return sample_grad(params.picture, (fract(uv) + at) / size, dpdx(uv) / size, dpdy(uv) / size);
}
#endif

#if SCROLL
fn moved(uv: vec2f) -> vec2f {
    let phase = 25.0 * uv.y + 30.0 * uv.x + vec2f(1.9, 4.9) + view.time * 3.0;
    return uv + instance.scroll.xy * 50.0 * view.time + instance.scroll.zw * 0.1 * sin(phase);
}

// Two layers that are pushed along a slow flow in turn, each unseen when it starts anew. So the pattern breathes instead of
// sliding stiffly.
fn flowing(uv: vec2f) -> vec4f {
    var flow = 0.5 * vec2f(sin(uv.y * 5.0 + view.time * 0.5), cos(uv.x * 5.0 - view.time * 0.4));
    let way = instance.scroll.xy;
    if dot(way, way) > 0.0 {
        flow += 0.5 * normalize(way);
    }
    let first = fract(view.time * 0.33);
    let second = fract(view.time * 0.33 + 0.5);
    let weight = 1.0 - abs(1.0 - 2.0 * first);
    return mix(sample(params.picture, uv - flow * 0.05 * second), sample(params.picture, uv - flow * 0.05 * first), weight);
}
#endif

fn read_picture(uv: vec2f) -> vec4f {
    let still = sample(params.picture, uv);
#if CYCLE
    let count = max(params.cycle.x * params.cycle.y, 1.0);
    let time = view.time * params.cycle.z;
    let index = modulo(floor(time), count);
    let now = cell(uv, index);
    let next = cell(uv, modulo(index + 1.0, count));
    // The original jumps from one to the next.
    let part = select(0.0, fract(time), globals.effects_level >= 1.0);
    return select(still, mix(now, next, part), globals.surface_level >= 1.0);
#elif SCROLL
    return select(still, flowing(uv), globals.surface_level >= 1.0 && globals.effects_level >= 1.0);
#else
    return still;
#endif
}

#if ENV_CUBE || ENV_BALL
fn reflected(way: vec3f, level: f32) -> vec3f {
#if ENV_CUBE
    let there = world_direction(way);
    // In the files, up is z.
    return sample_cube(params.surroundings, vec3f(there.x, -there.z, there.y), level).rgb;
#else
    // The picture of a shiny ball. Its middle reflects whoever looks.
    let size = 2.0 * length(way + vec3f(0.0, 0.0, 1.0));
    let uv = vec2f(way.x, -way.y) / max(size, 1e-4) + 0.5;
    return sample_level(params.surroundings, uv, level).rgb;
#endif
}
#endif

#if GLOW && FIELD || GLOW && KEYED
// Where a shot struck it (xyz) and how long ago (w; negative: not at all). `ripples.rs` sets them.
instance hit_a: vec4f = vec4f(0.0, 0.0, 0.0, -1.0);
instance hit_b: vec4f = vec4f(0.0, 0.0, 0.0, -1.0);

// A ring 6 cm wide that runs out from the spot, with a flash where it was struck.
fn field_ripple(place: vec3f, hit: vec4f) -> f32 {
    if hit.w < 0.0 || hit.w > 1.6 {
        return 0.0;
    }
    let far = distance(place, hit.xyz);
    let front = (far - hit.w * 3.2) / 0.06;
    let flash = exp(-far * far / 0.08) * exp(-hit.w * 7.0);
    return (0.9 * exp(-front * front) + flash) * (1.0 - smoothstep(0.6, 1.6, hit.w));
}

// A force field: its own colour in bands that go up, brightest at the edge of its shape.
fn field(base: vec4f, in: SurfaceIn) -> vec4f {
    let average = sample_level(params.picture, vec2f(0.5), 10.0).rgb;
    let place = world_position(in);
    let facing = saturate(abs(dot(in.normal, in.to_camera)));
    let rim = (1.0 - facing) * (1.0 - facing);
    let peak = max(max(average.r, average.g), max(average.b, 0.02));
    let chroma = average - min(min(average.r, average.g), average.b);
    let most = max(max(chroma.r, chroma.g), max(chroma.b, 0.001));
    // A pale picture has no colour to keep.
    let glow = mix(vec3f(0.15, 0.6, 1.0), chroma / most, saturate(most / peak * 3.0)) * 0.9;
    let travel = place.y * 5.0 - view.time * 1.6 + 0.6 * sin(place.x * 2.0 + place.z * 2.0 + view.time * 0.5);
    let band = pow(0.5 + 0.5 * sin(travel), 4.0);
    let thin = pow(0.5 + 0.5 * sin(place.y * 24.0 - view.time * 4.0), 8.0) * 0.5;
    let lift = 0.8 + 0.4 * saturate(dot(base.rgb, vec3f(0.3333)));
    var core = glow * (0.12 + 0.75 * band + thin) * lift;
    let edge = mix(glow, vec3f(1.0), 0.2) * rim * 1.2;
    let hit = clamp(field_ripple(place, instance.hit_a) + field_ripple(place, instance.hit_b), 0.0, 1.5);
    core += mix(glow, vec3f(1.0), 0.45) * hit * 1.8;
    return vec4f(core + edge, saturate(0.08 + 0.5 * band + 0.2 * thin + rim * 0.9 + 0.8 * hit));
}
#endif

#if SKY
fn chance(p: vec2f) -> f32 {
    var q = fract(p.xyx * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

fn chance_in(p: vec3f) -> f32 {
    var q = fract(p * 0.1031);
    q += dot(q, q.zyx + 31.32);
    return fract((q.x + q.y) * q.z);
}

fn lumps(at: vec2f) -> f32 {
    var p = at;
    var part = 0.5;
    var sum = 0.0;
    for (var layer = 0; layer < 4; layer++) {
        let whole = floor(p);
        var f = p - whole;
        f = f * f * (3.0 - 2.0 * f);
        let below = mix(chance(whole), chance(whole + vec2f(1.0, 0.0)), f.x);
        let above = mix(chance(whole + vec2f(0.0, 1.0)), chance(whole + vec2f(1.0, 1.0)), f.x);
        sum += part * mix(below, above, f.y);
        p = p * 2.03 + 11.7;
        part *= 0.5;
    }
    return sum;
}

// A flat layer of clouds high above, which slides against the sky as the camera moves.
fn clouds(way: vec3f, eye: vec3f, height: f32, size: f32, speed: f32) -> f32 {
    let there = eye.xz + way.xz * (height / max(way.y, 0.05));
    return smoothstep(0.46, 0.8, lumps(there / size + vec2f(14.0, 6.0) * speed * view.time / size));
}

fn stars(way: vec3f) -> f32 {
    let p = way * 70.0;
    let cell = floor(p);
    let own = chance_in(cell);
    if own < 0.55 {
        return 0.0;
    }
    let middle = (vec3f(chance_in(cell + 3.1), chance_in(cell + 7.7), chance_in(cell + 11.3)) - 0.5) * 0.6;
    let radius = 0.09 + 0.07 * chance_in(cell + 5.5);
    let point = 1.0 - smoothstep(0.0, radius, length(p - cell - 0.5 - middle));
    let twinkle = 0.55 + 0.45 * sin(view.time * (1.5 + 3.0 * chance_in(cell + 1.3)) + own * 40.0);
    return point * point * twinkle * (0.4 + 0.6 * own);
}

// Soft clouds over the bright parts of a painted sky, and stars over its black ones.
fn over_sky(base: vec4f, in: SurfaceIn) -> vec3f {
    let eye = view.inverse_camera[3].xyz;
    let way = normalize(world_position(in) - eye);
    let light = dot(base.rgb, vec3f(0.299, 0.587, 0.114));
    var cloud = clouds(way, eye, 1500.0, 900.0, 1.0);
    if globals.effects_level >= 3.0 {
        cloud = max(cloud, 0.75 * clouds(way, eye, 3600.0, 2000.0, 0.6));
    }
    let bright = smoothstep(0.1, 0.4, light) * smoothstep(0.02, 0.35, way.y);
    let dark = (1.0 - smoothstep(0.02, 0.07, light)) * smoothstep(0.0, 0.2, way.y);
    let more = base.rgb * cloud * 0.6 * bright * (1.0 - 0.4 * light);
    return (more + vec3f(0.85, 0.92, 1.0) * stars(way) * 2.2 * dark) * base.a;
}
#endif

#if WATER
// Three layers of waves on the level plane of the world, so that one pool goes on in the next. In `w` is noise for the foam.
fn waves(at: vec2f) -> vec4f {
    let a = sample(params.waves_a, at * 0.18 + vec2f(0.020, 0.012) * view.time);
    let b = sample(params.waves_b, at * 0.41 + vec2f(-0.016, 0.026) * view.time);
    let c = sample(params.waves_a, at * 0.93 + vec2f(0.030, -0.020) * view.time);
    let slope = (a.xy - 0.5) * 0.9 + (b.xy - 0.5) * 0.5 + (c.xy - 0.5) * 0.22;
    let foam = c.a * 0.5 + sample(params.waves_a, at * 0.37 - vec2f(0.02, 0.01) * view.time).a * 0.5;
    return vec4f(normalize(vec3f(slope.x, 1.0, slope.y)), foam);
}

// The original's two layers of ripples, from how bright the picture is.
fn ripples(uv: vec2f) -> vec3f {
    let e = 0.004;
    var slope = vec2f(0.0);
    for (var layer = 0; layer < 2; layer++) {
        let first = layer == 0;
        let at = select(uv * 1.9 + vec2f(-0.017, 0.029) * view.time, uv + vec2f(0.021, 0.013) * view.time, first);
        let across = sample_level(params.picture, at - vec2f(e, 0.0), 0.0) - sample_level(params.picture, at + vec2f(e, 0.0), 0.0);
        let along = sample_level(params.picture, at - vec2f(0.0, e), 0.0) - sample_level(params.picture, at + vec2f(0.0, e), 0.0);
        slope += vec2f(dot(across.rgb, vec3f(0.333)), dot(along.rgb, vec3f(0.333))) * 12.0;
    }
    return normalize(vec3f(slope * 0.5, 1.0));
}

// Light on the ground of a pool: ridges that cross, bright where they meet.
fn caustic(at: vec2f, time: f32) -> f32 {
    let q = at + vec2f(sin(at.y * 1.3 + time * 0.55), cos(at.x * 1.1 - time * 0.47)) * 0.5;
    let a = 1.0 - abs(sin(q.x * 2.0 + sin(q.y * 1.3 + time * 0.6)));
    let b = 1.0 - abs(sin(q.y * 2.3 + sin(q.x * 1.7 - time * 0.5)));
    let c = 1.0 - abs(sin((q.x + q.y) * 1.6 + time * 0.4));
    return smoothstep(0.3, 0.95, (a * b + b * c + c * a) / 3.0);
}

fn water(in: SurfaceIn, s: ptr<function, Surface>, base: vec4f, baked: vec3f, lit_amount: f32) {
    s.roughness = 0.07;
    s.metallic = 0.0;
    s.albedo = vec3f(0.0);
    s.specular = select(0.0, 0.25, globals.surface_level >= 2.0);
    if globals.effects_level < 1.0 {
        let own = ripples(in.uv);
        if globals.surface_level >= 2.0 {
            s.normal = normal_from_map(in.normal, in.position, in.uv, own * 0.5 + 0.5, 1.0);
        }
        let color = sample(params.picture, in.uv + own.xy * 0.02).rgb * params.tint.rgb;
        let rim = pow(1.0 - saturate(dot(s.normal, in.to_camera)), 4.0);
        s.emission = color * (baked + instance.illum);
        s.alpha *= saturate(mix(params.water_alpha, 1.0, rim)) * params.tint.a;
        return;
    }
    let place = world_position(in);
    let wave = waves(place.xz);
    if globals.surface_level >= 2.0 {
        s.normal = normalize((view.view * vec4f(wave.xyz, 0.0)).xyz);
    }
    let facing = saturate(dot(s.normal, in.to_camera));
    // Seen from the side, water only mirrors. What it mirrors here is dark, so some of its own colour stays.
    let mirror = min(0.02 + 0.98 * pow(1.0 - facing, 5.0), 0.5);
    let lit = clamp(lit_amount * 1.3 + 0.25, 0.25, 1.0);
    // The colour of the water of this world: that of its picture as a whole.
    let average = sample_level(params.picture, vec2f(0.5), 10.0).rgb * params.tint.rgb;
    let grey = dot(average, vec3f(0.3333));
    let color = clamp(mix(vec3f(grey), average, 1.35) * 1.15, vec3f(0.02), vec3f(1.0));
    let shallow = color * lit * 1.05;
    let deep = color * lit * 0.55;
    let ripple = 0.9 + 0.5 * (wave.x + wave.z);
    var thick = 3.0;
    var depth = 0.6;
    if globals.effects_level >= 2.0 {
        thick = max(in.position.z - scene_position(in.screen_uv).z, 0.0);
        depth = 1.0 - exp(-thick * 0.9);
    }
    var under = mix(shallow, deep, depth) * ripple;
    var sheen = mix(color, vec3f(1.0), 0.5) * lit * 0.55 * mirror;
#if ENV_CUBE || ENV_BALL
    sheen += reflected(reflect(-in.to_camera, s.normal), 2.0) * mirror * lit * select(1.0, 1.6, globals.surface_level >= 2.0);
#endif
    var alpha = saturate(mix(params.water_alpha * 0.55, max(params.water_alpha, 0.92), depth) + mirror);
    var foam = 0.0;
    var foam_color = vec3f(0.0);
    if globals.effects_level >= 3.0 && globals.surface_level >= 3.0 {
        let away = -in.position.z;
        // What stands in shallow water is not smeared, and what is before the water is not seen in it.
        let fade = smoothstep(0.0, 0.5, thick);
        var uv = clamp(in.screen_uv + (s.normal.xy - in.normal.xy) * 0.04 * fade, vec2f(0.001), vec2f(0.999));
        if -scene_position(uv).z < away {
            uv = in.screen_uv;
        }
        var ground = screen_color(uv, 0.0).rgb;
        let bed = scene_position(uv);
        let below = -bed.z - away;
        if below > 0.0 {
            let there = (view.inverse_view * vec4f(bed, 1.0)).xyz;
            let reach = exp(-below * 0.5) * clamp(lit_amount * 1.5 + 0.3, 0.3, 1.0);
            ground *= 1.0 + caustic(there.xz * 1.4, view.time) * 0.5 * reach;
        }
        under = mix(ground * mix(vec3f(1.0), shallow * 2.0, 0.45), deep * ripple, depth);
        let lap = 0.5 + 0.5 * sin(thick * 18.0 - view.time * 1.4 + wave.w * 6.0);
        let band = 1.0 - smoothstep(0.0, 0.28, thick);
        foam = band * smoothstep(0.5, 0.85, wave.w * 0.7 + lap * 0.4) * 0.45;
        foam = clamp(foam + (1.0 - smoothstep(0.0, 0.04, thick)) * 0.3, 0.0, 0.5);
        foam_color = mix(color, vec3f(1.0), 0.6) * lit;
        alpha = max(mix(0.5, 1.0, depth), foam);
    }
    s.emission = mix(under * (1.0 - mirror) + sheen, foam_color, foam);
    s.alpha *= alpha * params.tint.a;
}
#endif

#if DECAL
// Softens the edge of a mark, so that it lies in the floor instead of on it.
fn soft_alpha(uv: vec2f, own: f32) -> f32 {
    let step = 0.75 / texture_size(params.picture);
    var sum = own * 2.0;
    sum += sample(params.picture, uv + vec2f(step.x, 0.0)).a;
    sum += sample(params.picture, uv - vec2f(step.x, 0.0)).a;
    sum += sample(params.picture, uv + vec2f(0.0, step.y)).a;
    sum += sample(params.picture, uv - vec2f(0.0, step.y)).a;
    return sum / 6.0;
}
#endif

fn surface(in: SurfaceIn, s: ptr<function, Surface>) {
    var uv = in.uv;
#if SCROLL
    uv = moved(uv);
#endif
    let level = globals.surface_level;
    let texel = read_picture(uv);
    var base = texel * params.tint;
#if MASK
    // The picture's alpha says how much is reflected, not how much is seen through.
    base.a = params.tint.a;
#endif
#if DECAL
    let soft = soft_alpha(uv, texel.a) * params.tint.a;
    base.a = select(base.a, soft, level >= 2.0 && globals.effects_level >= 1.0);
#endif
    let illum = select(vec3f(0.0), instance.illum, level >= 1.0);
#if SKY
    s.albedo = base.rgb;
    if globals.effects_level >= 2.0 {
        s.albedo += over_sky(base, in);
    }
#elif GLOW
    s.albedo = base.rgb * (1.0 + illum);
    var alpha = base.a;
#if FIELD || KEYED
    if level >= 1.0 && globals.effects_level >= 1.0 {
        let own = field(base, in);
        s.albedo = own.rgb;
        alpha = own.a;
    }
#endif
#if SOFT
    if globals.effects_level >= 1.0 {
        // Gone where something solid is right behind, and whole from 90 cm in front of it on.
        alpha *= smoothstep(0.0, 0.9, in.position.z - scene_position(in.screen_uv).z);
    }
#endif
    s.alpha *= alpha;
#else
    s.roughness = params.roughness;
    s.metallic = params.metallic;
#if LIGHT_MAP
    s.specular = 0.0;
#else
    // Only seen where the material has highlights at all.
    s.specular = 0.5;
#endif
    var baked = vec3f(0.0);
    var lit_amount = globals.around_light;
#if LIGHT_MAP
#if LIGHT_ON_FIRST_UV
    let stored = read_light(in.uv);
#else
    let stored = read_light(in.uv2);
#endif
    let facing = max(dot(world_direction(in.normal), globals.sun_direction), 0.0);
    let sun = globals.sun_ambient + globals.sun_diffuse * facing;
    // Fine noise hides the steps between the few levels of a dark light map.
    let noise = fract(52.9829189 * fract(dot(in.pixel.xy, vec2f(0.06711056, 0.00583715)))) - 0.5;
    let light = clamp(linear_to_srgb(stored) + sun + noise / 255.0, vec3f(0.0), vec3f(1.0));
    let color = max(base.rgb, vec3f(1e-5));
    baked = srgb_to_linear(linear_to_srgb(color) * light) / color * globals.light_gain;
    lit_amount = dot(stored, vec3f(0.3333)) * globals.light_gain;
    s.roughness = 1.0;
#endif
#if WATER
    if level >= 1.0 {
        water(in, s, base, select(vec3f(globals.around_light), baked, lit_amount != globals.around_light), lit_amount);
        return;
    }
#endif
    var shade = 1.0;
#if RELIEF && !WATER
    if level >= 2.0 {
        s.normal = normal_from_map(in.normal, in.position, uv, sample(params.relief, uv).rgb, 1.0);
        // The slopes take a little of the baked light away.
        shade = mix(1.0, smoothstep(0.55, 1.0, dot(s.normal, in.normal)), 0.5);
    }
#endif
    s.albedo = base.rgb;
#if LIGHT_MAP
    s.baked = baked * shade;
#endif
    s.emission = base.rgb * illum;
#if ENV_CUBE || ENV_BALL
    if level >= 1.0 {
        let way = reflect(-in.to_camera, s.normal);
        let share = 1.0 - texel.a;
        if level >= 2.0 {
            let rim = pow(1.0 - saturate(dot(s.normal, in.to_camera)), 4.0);
            let light = clamp(0.35 + 1.6 * lit_amount, 0.35, 1.0);
            s.emission += reflected(way, 1.0) * share * 1.6 * light * mix(0.45, 1.0, rim);
        } else {
            s.emission += reflected(way, 0.0) * share;
        }
    }
#endif
#if ENV_SKY
    let shine = select(0.0, (1.0 - texel.a) * globals.has_sky, level >= 2.0);
#if LIGHT_MAP
    s.specular = shine;
#else
    s.specular = mix(0.5, 1.0, shine);
#endif
    if shine > 0.0 {
        s.roughness = 0.3;
    }
#endif
#if KEYED && BLEND
    // A picture made of light, such as a hologram.
    if globals.effects_level >= 1.0 {
        let place = world_position(in);
        let line = 0.5 + 0.5 * sin(place.y * 60.0 - view.time * 1.4);
        let scan = 1.0 - 0.2 * (1.0 - line) * (1.0 - line);
        let shimmer = 1.0 + 0.06 * sin(view.time * 2.3 + place.x * 3.1 + place.z * 2.7);
        let rim = pow(1.0 - saturate(abs(dot(in.normal, in.to_camera))), 3.0);
        s.albedo *= 1.0 + rim * 0.8;
        base.a = saturate(base.a * scan * shimmer * (1.0 + rim * 0.6));
    }
#endif
#if BLEND || CUT
    s.alpha *= base.a;
#endif
#if CUT
    s.alpha_scissor = params.cut;
    s.alpha_edge = 0.3;
#endif
#endif
}
