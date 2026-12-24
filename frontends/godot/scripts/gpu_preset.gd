# SPDX-License-Identifier: GPL-3.0-or-later
#
# What graphics card the player has, which graphics preset suits it, and whether it can run the game
# at all (first-run setup, title.gd). Pure helpers: `detect()` reads the engine, the rest take the
# dictionary it returns, so the smoke can feed them made-up adapters.
#
# The game needs Godot's Forward+ renderer, which needs Vulkan or Direct3D 12. Godot falls back to
# its Compatibility renderer (OpenGL 3) when neither works (project.godot pins that fallback so a
# window exists to show the message); the game is not supported there. Godot has no total-VRAM call,
# so VRAM plays no part; the mapping uses the adapter's type and name only. The adapter type is not
# reported under OpenGL (it reads "other"), but that case is unsupported anyway.
#
# `detect()` -> { adapter, vendor, type (RenderingDevice.DeviceType), type_name, method, driver, api, headless }
#
# Mapping of `choose(info)` (first rule that matches wins; the table is APPROXIMATE, by name only):
#   type cpu or virtual (software renderer, VM)     -> low
#   type integrated                                  -> low
#   type other / unknown                             -> medium
#   discrete, name matches an older-generation rule  -> medium
#       NVIDIA GTX 6xx..10xx, GTX 16xx, GT/MX parts; AMD RX 4xx/5xx, RX 5500/5600, R5/R7/R9, Vega, HD
#   discrete, name matches a top-current-card rule   -> ultra (not for laptop parts)
#       NVIDIA RTX 4080/4090/5080/5090; AMD RX 7900, RX 9070 XT
#   any other discrete                               -> high (the game's default)
# `supported(info)`: method is forward_plus (a headless run counts as supported).
extends RefCounted

## [regex, reason] pairs, older discrete generations (medium).
const OLDER := [
	["\\bgtx\\s*(6[5-9]\\d|7\\d\\d|9\\d\\d|10\\d\\d|16\\d\\d)", "This is an older graphics card, so Medium keeps the game smooth."],
	["\\b(gt|mx)\\s*\\d{3}", "This is an entry-level or older graphics card, so Medium keeps the game smooth."],
	["\\brx\\s*(4\\d\\d|5\\d\\d|5[56]00)\\b", "This is an older graphics card, so Medium keeps the game smooth."],
	["\\br[579]\\s*(2|3)\\d\\d\\b|\\bvega\\b|\\bradeon\\s*hd\\b", "This is an older graphics card, so Medium keeps the game smooth."],
]
## [regex, reason] pairs, top current cards (ultra).
const TOP := [
	["\\brtx\\s*(40|50)[89]0", "This is a top graphics card, so Ultra is within reach."],
	["\\brx\\s*(7900|9070\\s*xt)", "This is a top graphics card, so Ultra is within reach."],
]


static func detect() -> Dictionary:
	var type := int(RenderingServer.get_video_adapter_type())
	var type_name := "other"
	match type:
		1:
			type_name = "integrated"
		2:
			type_name = "discrete"
		3:
			type_name = "virtual"
		4:
			type_name = "cpu"
	var driver := String(RenderingServer.get_current_rendering_driver_name())
	var api := driver
	match driver:
		"vulkan":
			api = "Vulkan"
		"d3d12":
			api = "Direct3D 12"
		"opengl3", "opengl3_angle", "opengl3_es":
			api = "OpenGL 3"
		"metal":
			api = "Metal"
	return {
		"adapter": String(RenderingServer.get_video_adapter_name()),
		"vendor": String(RenderingServer.get_video_adapter_vendor()),
		"type": type,
		"type_name": type_name,
		"method": String(RenderingServer.get_current_rendering_method()),
		"driver": driver,
		"api": api,
		"headless": DisplayServer.get_name() == "headless",
	}


static func supported(info: Dictionary) -> bool:
	if bool(info.get("headless", false)):
		return true
	return String(info.get("method", "")) == "forward_plus"


static func _matches(rules: Array, name: String) -> String:
	for rule in rules:
		var re := RegEx.new()
		re.compile(String(rule[0]))
		if re.search(name) != null:
			return String(rule[1])
	return ""


## The preset to suggest and one player-facing sentence for it. Pure.
static func choose(info: Dictionary) -> Dictionary:
	var type_name := String(info.get("type_name", "other"))
	var name := String(info.get("adapter", "")).to_lower()
	if type_name == "cpu" or type_name == "virtual":
		return {"preset": "low", "why": "No real graphics card was found (software or virtual rendering), so Low is the safe choice."}
	if type_name == "integrated":
		return {"preset": "low", "why": "Your graphics are built into the processor, so Low keeps the game smooth."}
	if type_name != "discrete":
		return {"preset": "medium", "why": "Your graphics card could not be identified, so Medium is a cautious choice."}
	var older := _matches(OLDER, name)
	if older != "":
		return {"preset": "medium", "why": older}
	if not name.contains("laptop"):
		var top := _matches(TOP, name)
		if top != "":
			return {"preset": "ultra", "why": top}
	return {"preset": "high", "why": "Your graphics card is a good match for the High preset."}


static func _maker(vendor: String, adapter: String) -> Array:
	var v := (vendor + " " + adapter).to_lower()
	if v.contains("nvidia") or v.contains("geforce"):
		return ["NVIDIA", "nvidia.com/drivers"]
	if v.contains("amd") or v.contains("radeon") or v.contains("ati "):
		return ["AMD", "amd.com/support"]
	if v.contains("intel"):
		return ["Intel", "intel.com/content/www/us/en/download-center"]
	return ["", ""]


## Title, body and steps for the screen shown when the game cannot run here. Pure.
static func problem_text(info: Dictionary, os_name: String = OS.get_name()) -> Dictionary:
	var driver := String(info.get("driver", ""))
	var api := String(info.get("api", driver))
	var adapter := String(info.get("adapter", ""))
	var found := "This computer offered only %s" % (api if api != "" else "no graphics interface")
	if adapter != "":
		found += ", on " + adapter
	else:
		found += ", and the graphics card could not be identified"
	found += "."
	var maker: Array = _maker(String(info.get("vendor", "")), adapter)
	var update := "Update the graphics driver from your graphics card maker (NVIDIA, AMD or Intel)."
	if String(maker[0]) != "":
		update = "Update the graphics driver from %s (%s)." % [maker[0], maker[1]]
	if os_name == "Windows":
		return {
			"title": "This computer's graphics are not supported",
			"body": "Cotoroid needs the Forward+ renderer, which needs Vulkan or Direct3D 12. %s" % found,
			"steps": [
				update,
				"On a laptop, make sure Cotoroid uses the dedicated graphics card (Windows Settings, System, Display, Graphics), not the integrated one.",
				"Minimum: a graphics card with Vulkan 1.0 or Direct3D 12 support and a current driver (roughly a 2014 or newer GPU; this is approximate).",
			],
		}
	return {
		"title": "This computer's graphics are not supported",
		"body": "Cotoroid needs the Forward+ renderer, which needs Vulkan 1.0 or newer. %s" % found,
		"steps": [
			update,
			"On a laptop with hybrid graphics, launch Cotoroid on the dedicated GPU (for example via DRI_PRIME=1 or your desktop launcher's dedicated-GPU option) and ensure Mesa or NVIDIA Vulkan drivers are installed.",
			"Minimum: a graphics card with Vulkan 1.0 support and a current driver (roughly a 2014 or newer GPU; this is approximate).",
		],
	}
