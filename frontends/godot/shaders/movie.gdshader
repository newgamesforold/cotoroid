// SPDX-License-Identifier: GPL-3.0-or-later
//
// A movie picture (scripts/movie_screen.gd). The three planes of the decoder's yuv420p frame are
// L8 textures (Y at the picture's size, U and V at half of it, rounded up). This converts them
// to RGB with BT.601 limited range, the matrix FFmpeg uses for Bink:
//
//   y = (Y - 16/255) * 255/219,  u = (U - 128/255) * 255/224,  v = (V - 128/255) * 255/224
//   r = y + 1.402 v,  g = y - 0.344136 u - 0.714136 v,  b = y + 1.772 u
//
// and scales it to the rectangle it is drawn on. `mode` (the "Movie upscaling" setting):
//   0 Off     the three planes through the hardware's bilinear filter (3 taps); U and V are
//             upsampled by the same filter, so this is a plain bilinear stretch of the RGB.
//   1 Smooth  luma through a Catmull-Rom bicubic filter, chroma bilinear (11 taps).
//   2 Sharp   Smooth, then a light contrast-adaptive sharpen of the luma (15 taps).
// Chroma is half resolution, so a bicubic filter on it would add nothing a viewer could see;
// the detail is in the luma, which is what the bicubic and the sharpen work on. The conversion
// is done on filtered planes, before any other step, so the colour matrix always sees the
// plane values (it is linear, so this equals filtering the RGB, except at the clamp).
//
// The bicubic takes 4x4 texels, but with the hardware's bilinear filter 3x3 fetches are enough:
// the two middle weights of an axis are fetched as one tap placed between the two texels, and
// the two outer weights (the filter's negative lobes) as single taps on texel centres.
// The planes are sampled with clamped edges, so the picture's border is not wrapped.
// Presentation only.
shader_type canvas_item;

uniform sampler2D tex_y : filter_linear, repeat_disable;
uniform sampler2D tex_u : filter_linear, repeat_disable;
uniform sampler2D tex_v : filter_linear, repeat_disable;
uniform int mode = 2;
// The strength of the sharpen (mode 2), 0 to 1.
uniform float sharpness = 0.5;

vec3 to_rgb(float y_raw, float u_raw, float v_raw) {
	float y = (y_raw - 16.0 / 255.0) * (255.0 / 219.0);
	float u = (u_raw - 128.0 / 255.0) * (255.0 / 224.0);
	float v = (v_raw - 128.0 / 255.0) * (255.0 / 224.0);
	return clamp(vec3(y + 1.402 * v, y - 0.344136 * u - 0.714136 * v, y + 1.772 * u), 0.0, 1.0);
}

// Catmull-Rom weights of the four texels around a sample at fraction f (0..1) between the
// two middle ones.
vec4 catmull_rom(float f) {
	float f2 = f * f;
	float f3 = f2 * f;
	return vec4(
		-0.5 * f3 + f2 - 0.5 * f,
		1.5 * f3 - 2.5 * f2 + 1.0,
		-1.5 * f3 + 2.0 * f2 + 0.5 * f,
		0.5 * f3 - 0.5 * f2);
}

// The luma at `uv` through the Catmull-Rom filter, in 9 bilinear fetches.
float luma_bicubic(vec2 uv) {
	vec2 size = vec2(textureSize(tex_y, 0));
	vec2 t = uv * size - 0.5;
	vec2 base = floor(t);
	vec2 f = t - base;
	vec4 wx = catmull_rom(f.x);
	vec4 wy = catmull_rom(f.y);
	// The middle pair as one tap: weight w1 + w2, placed w2 / (w1 + w2) past the first texel.
	float mx = wx.y + wx.z;
	float my = wy.y + wy.z;
	vec2 inv = 1.0 / size;
	float x0 = (base.x - 0.5) * inv.x;
	float x1 = (base.x + 0.5 + wx.z / mx) * inv.x;
	float x2 = (base.x + 2.5) * inv.x;
	float y0 = (base.y - 0.5) * inv.y;
	float y1 = (base.y + 0.5 + wy.z / my) * inv.y;
	float y2 = (base.y + 2.5) * inv.y;
	float row0 = wx.x * texture(tex_y, vec2(x0, y0)).r + mx * texture(tex_y, vec2(x1, y0)).r + wx.w * texture(tex_y, vec2(x2, y0)).r;
	float row1 = wx.x * texture(tex_y, vec2(x0, y1)).r + mx * texture(tex_y, vec2(x1, y1)).r + wx.w * texture(tex_y, vec2(x2, y1)).r;
	float row2 = wx.x * texture(tex_y, vec2(x0, y2)).r + mx * texture(tex_y, vec2(x1, y2)).r + wx.w * texture(tex_y, vec2(x2, y2)).r;
	return wy.x * row0 + my * row1 + wy.w * row2;
}

void fragment() {
	vec2 uv = UV;
	float u_raw = texture(tex_u, uv).r;
	float v_raw = texture(tex_v, uv).r;
	float luma;
	if (mode == 0) {
		luma = texture(tex_y, uv).r;
	} else {
		luma = luma_bicubic(uv);
		if (mode >= 2) {
			// Contrast-adaptive sharpen: the cross of neighbours one output pixel away gives the
			// local range; the flatter or the less saturated against black and white the area
			// is, the more it is sharpened, so edges and noise are not overdriven.
			vec2 px = vec2(length(vec2(dFdx(uv.x), dFdy(uv.x))), length(vec2(dFdx(uv.y), dFdy(uv.y))));
			float n = texture(tex_y, uv + vec2(0.0, -px.y)).r;
			float s = texture(tex_y, uv + vec2(0.0, px.y)).r;
			float w = texture(tex_y, uv + vec2(-px.x, 0.0)).r;
			float e = texture(tex_y, uv + vec2(px.x, 0.0)).r;
			float lo = min(min(min(n, s), min(w, e)), luma);
			float hi = max(max(max(n, s), max(w, e)), luma);
			// Room left below the darkest and above the brightest, in the limited range.
			float lo_n = clamp((lo - 16.0 / 255.0) * (255.0 / 219.0), 0.0, 1.0);
			float hi_n = clamp((hi - 16.0 / 255.0) * (255.0 / 219.0), 0.0, 1.0);
			float room = min(lo_n, 1.0 - hi_n) / max(hi_n, 0.0001);
			float amount = sqrt(clamp(room, 0.0, 1.0)) * sharpness * 0.6;
			// Unsharp: push the centre away from the mean of the four neighbours.
			luma = luma + amount * (luma - 0.25 * (n + s + w + e));
			luma = clamp(luma, lo - 0.02, hi + 0.02);
		}
	}
	COLOR = vec4(to_rgb(luma, u_raw, v_raw), 1.0);
}
