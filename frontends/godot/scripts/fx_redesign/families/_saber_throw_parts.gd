# SPDX-License-Identifier: GPL-3.0-or-later
#
# Parts of the saber throw (saber_throw.gd; M4): the
# blade in flight and its motion-blur disc. Not a family (the leading "_" keeps the scan off it).
#
#   PARTS.blade(look, colour) -> Blade     a spinning blade (a white-hot core in a coloured glow,
#       0.9 m long) turning about its centre, with a disc under it: the annulus its tips sweep, in
#       the blade's colour, bright at the head and falling to nothing behind (alpha 0.5 to 0)
#       blade.place(world_position, a)     put it there (a: 0..1 overall alpha)
#       blade.set_held, blade.tick(dt)     the look's part contract; blade.stop() ends it
#   BLADE_LENGTH, SPIN_HZ (2.5 turns a second: a lazy turn)
# The disc is one quad with a small shader built here from a code string (no content, no import);\n# it measures the angle in world x/z, so the trail runs behind the tip whatever the quad's uv.
extends RefCounted

const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")

const BLADE_LENGTH := 0.9
const SPIN_HZ := 2.5
const DISC_SHADER := """
shader_type spatial;
render_mode unshaded, blend_add, depth_draw_never, cull_disabled, shadows_disabled;
uniform vec4 color : source_color = vec4(0.3, 0.55, 1.0, 1.0);
uniform float phase = 0.0;
uniform float alpha = 0.5;
uniform float radius = 0.45;
varying vec3 wpos;
void vertex() {
	wpos = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
}
void fragment() {
	// Measured in world x/z from the node, so the uv orientation of the quad does not matter.
	vec2 p = (wpos.xz - NODE_POSITION_WORLD.xz) / radius;
	float r = length(p);
	if (r > 1.0) { discard; }
	float ang = atan(p.y, p.x);
	// Both tips sweep: the head is at `phase` and at phase + PI; the blur falls behind each.
	float behind = mod(ang - phase, 3.14159265) / 3.14159265;
	float trail = pow(1.0 - behind, 1.6);
	float ring = smoothstep(0.62, 0.9, r) * (1.0 - smoothstep(0.93, 1.0, r));
	float fill = 0.12 * smoothstep(0.0, 1.0, r);
	ALBEDO = color.rgb * 1.6;
	ALPHA = clamp(alpha * trail * (ring + fill), 0.0, 1.0);
}
"""

static func blade(look: Node, colour: Color) -> Node3D:
	var b := Blade.new()
	look.add_part(b)
	b.setup(colour)
	return b


class Blade extends Node3D:
	static var _shader: Shader = null
	var colour := Color(0.3, 0.55, 1.0)
	var held := false
	var spin := 0.0
	var alpha := 1.0
	var stopped := false
	var _spin_node: Node3D
	var _disc: MeshInstance3D
	var _disc_mat: ShaderMaterial
	var _core_mat: StandardMaterial3D
	var _glow_mat: StandardMaterial3D

	static func _disc_shader() -> Shader:
		if _shader == null:
			_shader = Shader.new()
			_shader.code = DISC_SHADER
		return _shader

	func setup(c: Color) -> void:
		colour = c
		top_level = true
		_spin_node = Node3D.new()
		add_child(_spin_node)
		_core_mat = _material(Color(2.0, 2.0, 2.0, 1.0))
		_glow_mat = _material(Color(c.r * 1.6, c.g * 1.6, c.b * 1.6, 0.55))
		_spin_node.add_child(_capsule(0.018, BLADE_LENGTH, _core_mat))
		_spin_node.add_child(_capsule(0.055, BLADE_LENGTH + 0.05, _glow_mat))
		var quad := QuadMesh.new()
		quad.orientation = PlaneMesh.FACE_Y
		quad.size = Vector2(BLADE_LENGTH, BLADE_LENGTH)
		_disc = MeshInstance3D.new()
		_disc.mesh = quad
		_disc_mat = ShaderMaterial.new()
		_disc_mat.shader = _disc_shader()
		_disc_mat.set_shader_parameter("color", c)
		_disc.material_override = _disc_mat
		_disc.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		add_child(_disc)

	func _material(c: Color) -> StandardMaterial3D:
		var m := StandardMaterial3D.new()
		m.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
		m.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
		m.blend_mode = BaseMaterial3D.BLEND_MODE_ADD
		m.albedo_color = c
		return m

	# A capsule lying along x (the blade), the node turns about y.
	func _capsule(radius: float, length: float, m: Material) -> MeshInstance3D:
		var cap := CapsuleMesh.new()
		cap.radius = radius
		cap.height = length
		cap.radial_segments = 10
		cap.rings = 4
		var mi := MeshInstance3D.new()
		mi.mesh = cap
		mi.material_override = m
		mi.rotation = Vector3(0.0, 0.0, PI * 0.5)
		mi.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		return mi

	func place(at: Vector3, a: float) -> void:
		global_position = at
		alpha = a
		visible = a > 0.01

	func stop() -> void:
		stopped = true

	func set_held(h: bool) -> void:
		held = h

	func tick(dt: float) -> bool:
		if held:
			dt = 0.0
		if stopped:
			return false
		spin += dt * SPIN_HZ * TAU
		_spin_node.rotation.y = spin
		# The blade's tip is at (cos, 0, -sin) of the spin; the disc's uv angle of that tip is -spin.
		_disc_mat.set_shader_parameter("phase", -spin)
		_disc_mat.set_shader_parameter("alpha", 0.5 * alpha)
		_core_mat.albedo_color = Color(2.0, 2.0, 2.0, alpha)
		_glow_mat.albedo_color = Color(colour.r * 1.6, colour.g * 1.6, colour.b * 1.6, 0.55 * alpha)
		return true
