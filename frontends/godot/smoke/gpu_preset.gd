# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of scripts/gpu_preset.gd over synthetic adapters. One `gpu_preset: name=value`
# line per observation; GPU_PRESET_OK only if every expectation holds.
#   godot --headless --path frontends/godot res://smoke/gpu_preset.tscn
extends Node

const GPU_PRESET := preload("res://scripts/gpu_preset.gd")

var _fail := 0


func _info(adapter: String, type_name: String, method := "forward_plus", vendor := "") -> Dictionary:
	return {"adapter": adapter, "vendor": vendor, "type": 0, "type_name": type_name, "method": method,
		"driver": "vulkan" if method == "forward_plus" else "opengl3",
		"api": "Vulkan" if method == "forward_plus" else "OpenGL 3", "headless": false}


func _expect(label: String, actual: Variant, wanted: Variant) -> void:
	var ok: bool = actual == wanted
	print("gpu_preset: %s=%s%s" % [label, actual, "" if ok else " (WANTED %s)" % wanted])
	if not ok:
		_fail += 1


func _ready() -> void:
	var table := [
		["intel_integrated", _info("Intel(R) UHD Graphics 630", "integrated"), "low"],
		["gtx_1060", _info("NVIDIA GeForce GTX 1060 6GB", "discrete"), "medium"],
		["gtx_1660_super", _info("NVIDIA GeForce GTX 1660 SUPER", "discrete"), "medium"],
		["rx_580", _info("AMD Radeon RX 580 Series", "discrete"), "medium"],
		["rtx_3060", _info("NVIDIA GeForce RTX 3060", "discrete"), "high"],
		["rx_6700_xt", _info("AMD Radeon RX 6700 XT", "discrete"), "high"],
		["rtx_4090", _info("NVIDIA GeForce RTX 4090", "discrete"), "ultra"],
		["rx_7900_xtx", _info("AMD Radeon RX 7900 XTX", "discrete"), "ultra"],
		["rtx_4080_laptop", _info("NVIDIA GeForce RTX 4080 Laptop GPU", "discrete"), "high"],
		["cpu", _info("llvmpipe", "cpu"), "low"],
		["virtual", _info("Virtio GPU", "virtual"), "low"],
		["unknown", _info("", "other"), "medium"],
	]
	for row in table:
		var c: Dictionary = GPU_PRESET.choose(row[1])
		_expect("choose_" + String(row[0]), c["preset"], row[2])
		var why := String(c["why"])
		_expect("why_" + String(row[0]) + "_is_sentence", why != "" and why.ends_with("."), true)
	_expect("supported_forward_plus", GPU_PRESET.supported(_info("x", "discrete")), true)
	var gl := _info("Some GPU", "other", "gl_compatibility", "NVIDIA")
	_expect("supported_gl_compatibility", GPU_PRESET.supported(gl), false)
	var headless := gl.duplicate()
	headless["headless"] = true
	_expect("supported_headless", GPU_PRESET.supported(headless), true)
	var p_win: Dictionary = GPU_PRESET.problem_text(gl, "Windows")
	_expect("problem_title", String(p_win["title"]) != "", true)
	var body_win := String(p_win["body"])
	_expect("problem_names_forward_plus", body_win.contains("Forward+"), true)
	_expect("problem_names_vulkan_d3d12", body_win.contains("Vulkan") and body_win.contains("Direct3D 12"), true)
	_expect("problem_names_found_api", body_win.contains("OpenGL 3"), true)
	_expect("problem_names_adapter", body_win.contains("Some GPU"), true)
	_expect("problem_steps", p_win["steps"].size(), 3)
	_expect("problem_vendor_nvidia", String(p_win["steps"][0]).contains("NVIDIA"), true)
	_expect("problem_mentions_laptop", String(p_win["steps"][1]).contains("laptop"), true)
	_expect("problem_minimum_approximate", String(p_win["steps"][2]).contains("approximate"), true)
	var p_lin: Dictionary = GPU_PRESET.problem_text(gl, "Linux")
	_expect("problem_linux_names_vulkan", String(p_lin["body"]).contains("Vulkan"), true)
	_expect("problem_linux_omits_d3d12", not String(p_lin["body"]).contains("Direct3D 12"), true)
	_expect("problem_linux_steps", p_lin["steps"].size(), 3)
	var d: Dictionary = GPU_PRESET.detect()
	_expect("detect_headless", d["headless"], true)
	_expect("detect_supported", GPU_PRESET.supported(d), true)
	print("gpu_preset: failures=%d" % _fail)
	if _fail == 0:
		print("GPU_PRESET_OK")
	get_tree().quit(0 if _fail == 0 else 1)
