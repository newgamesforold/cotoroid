# SPDX-License-Identifier: GPL-3.0-or-later
#
# The Star Forge for the galaxy map (scripts/galaxy_map_panel.gd, ADR-0040 amendment 3): a sphere
# held by three tall fins, spires on top, built here in code. The content has no 3D model of the
# station, only a small icon and a painted backdrop, so the planet table names none. Display only.
extends RefCounted

# One fin's outline from its foot to its top: height, inner radius, outer radius, half thickness.
# The sphere at the origin has radius 1. Two entries at one height make a step.
const FIN: Array[Vector4] = [
	Vector4(-6.10, 0.50, 0.78, 0.07),
	Vector4(-5.80, 0.44, 0.90, 0.13),
	Vector4(-3.50, 0.36, 1.24, 0.23),
	Vector4(-3.50, 0.34, 1.36, 0.27),
	Vector4(-1.75, 0.33, 1.64, 0.31),
	Vector4(-1.75, 0.33, 1.74, 0.34),
	Vector4(-0.06, 0.33, 1.98, 0.36),
	Vector4(-0.06, 0.33, 2.08, 0.41),
	Vector4(0.06, 0.33, 2.08, 0.41),
	Vector4(0.06, 0.33, 1.98, 0.36),
	Vector4(2.00, 0.36, 1.42, 0.27),
	Vector4(2.00, 0.36, 1.08, 0.23),
	Vector4(3.50, 0.42, 0.86, 0.16),
]
# The spires on a fin's shoulder and top: radius out, foot height, tip height.
const SPIRES: Array[Vector3] = [
	Vector3(1.18, 2.0, 2.62), Vector3(1.32, 2.0, 2.85),
	Vector3(0.50, 3.5, 4.00), Vector3(0.64, 3.5, 4.30), Vector3(0.78, 3.5, 3.90),
]
const LOWEST := -6.1
const HIGHEST := 4.3

# Hull plates in light and dark greys, dark towards the spires and pale towards the feet, as the
# station is painted in the game. Plate seams fade out when they are too small to draw.
const HULL := """
shader_type spatial;
varying float height;
float hash(vec2 p) { return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453); }
void vertex() { height = VERTEX.y; }
void fragment() {
	// Bands of uneven height, each cut into a few tall plates of its own.
	float y = UV.y * 0.9 + 0.22 * sin(UV.y * 2.3);
	float band = floor(y);
	float across = UV.x * mix(0.9, 2.4, hash(vec2(band, 4.0))) + hash(vec2(band, 9.0));
	vec2 f = vec2(fract(across), fract(y));
	vec2 w = vec2(fwidth(UV.x) * 2.4, fwidth(UV.y) * 1.4) + 1e-5;
	vec2 edge = min(f, 1.0 - f);
	float seam = 1.0 - min(smoothstep(0.01, 0.01 + w.x * 1.2, edge.x), smoothstep(0.01, 0.01 + w.y * 1.2, edge.y));
	float near = 1.0 - smoothstep(0.08, 0.3, max(w.x, w.y));
	float plate = mix(1.0, mix(0.9, 1.06, hash(vec2(floor(across), band))), near);
	float tone = mix(0.62, 0.10, smoothstep(-5.0, 2.6, height));
	ALBEDO = vec3(0.90, 0.97, 1.0) * tone * plate * (1.0 - 0.35 * seam * near);
	ROUGHNESS = 0.6;
	METALLIC = 0.1;
}
"""


# The station standing upright, centred on the origin, `height` tall, one fin a little off the front (+Z).
static func build(height: float) -> Node3D:
	var st := SurfaceTool.new()
	st.begin(Mesh.PRIMITIVE_TRIANGLES)
	for i in 3:
		_fin(st, Basis(Vector3.UP, TAU * float(i) / 3.0 - 1.4))
	var mesh := st.commit()
	var ball := SphereMesh.new()
	ball.radius = 1.0
	ball.height = 2.0
	var shader := Shader.new()
	shader.code = HULL
	var hull := ShaderMaterial.new()
	hull.shader = shader
	var root := Node3D.new()
	var size := height / (HIGHEST - LOWEST)
	root.scale = Vector3.ONE * size
	for m: Mesh in [mesh, ball]:
		var part := MeshInstance3D.new()
		part.mesh = m
		part.material_override = hull
		part.position.y = -0.5 * (HIGHEST + LOWEST)
		root.add_child(part)
	return root


static func _fin(st: SurfaceTool, turn: Basis) -> void:
	_lid(st, turn, FIN[0], Vector3.DOWN)
	_lid(st, turn, FIN[-1], Vector3.UP)
	for i in range(1, FIN.size()):
		var a := _corners(FIN[i - 1])
		var b := _corners(FIN[i])
		if is_equal_approx(FIN[i - 1].x, FIN[i].x):
			# A step: the wider of the two outlines shows its lid.
			var wider := FIN[i] if FIN[i].z > FIN[i - 1].z else FIN[i - 1]
			_lid(st, turn, wider, Vector3.DOWN if wider == FIN[i] else Vector3.UP)
			continue
		for k in 4:
			var n := (k + 1) % 4
			_quad(st, turn, [a[k], a[n], b[n], b[k]], [Vector3.BACK, Vector3.RIGHT, Vector3.FORWARD, Vector3.LEFT][k])
	for s in SPIRES:
		var foot := _corners(Vector4(s.y, s.x - 0.035, s.x + 0.035, 0.035))
		var tip := _corners(Vector4(s.z, s.x - 0.008, s.x + 0.008, 0.008))
		for k in 4:
			var n := (k + 1) % 4
			_quad(st, turn, [foot[k], foot[n], tip[n], tip[k]], [Vector3.BACK, Vector3.RIGHT, Vector3.FORWARD, Vector3.LEFT][k])


# An outline's four corners, the fin pointing along +X: inner and outer on the +Z side, then back.
static func _corners(o: Vector4) -> Array[Vector3]:
	return [Vector3(o.y, o.x, o.w), Vector3(o.z, o.x, o.w), Vector3(o.z, o.x, -o.w), Vector3(o.y, o.x, -o.w)]


static func _lid(st: SurfaceTool, turn: Basis, o: Vector4, out: Vector3) -> void:
	_quad(st, turn, _corners(o), out)


# A flat quad facing `out` (roughly), before the fin's `turn`.
static func _quad(st: SurfaceTool, turn: Basis, c: Array, out: Vector3) -> void:
	var normal: Vector3 = (c[2] - c[0]).cross(c[3] - c[1]).normalized()
	var order := [0, 2, 1, 0, 3, 2]  # clockwise from outside, Godot's front face
	if normal.dot(out) < 0.0:
		normal = -normal
		order = [0, 1, 2, 0, 2, 3]
	for i in order:
		var v: Vector3 = c[i]
		st.set_normal(turn * normal)
		st.set_uv(Vector2(v.x if absf(out.x) < 0.5 else v.z, v.z if absf(out.y) > 0.5 else v.y))
		st.add_vertex(turn * v)
