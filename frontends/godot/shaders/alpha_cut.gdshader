// SPDX-License-Identifier: GPL-3.0-or-later
//
// A texture drawn with the original's alpha test (scripts/title.gd, the logo): pixels whose
// alpha is below `threshold` are cut, the rest are opaque, with a narrow soft band around the
// threshold so a scaled, filtered edge does not stair-step. Presentation only.
shader_type canvas_item;

uniform float threshold = 0.5;
uniform float band = 0.06;

void fragment() {
	vec4 c = texture(TEXTURE, UV);
	COLOR = vec4(c.rgb, smoothstep(threshold - band, threshold + band, c.a)) * COLOR;
}
