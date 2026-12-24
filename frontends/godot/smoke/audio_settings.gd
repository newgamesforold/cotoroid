# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the Audio settings (scripts/settings_audio.gd and the audio
# rows of settings.gd), no module and no content: the defaults (music under the voice), the
# file round trip, refused values, the percent-to-dB mapping, the buses (the layout has
# them, Music and Ambient send through the player-level buses), that `apply` sets them, and
# the Audio page's sliders. One `audio_settings: name=value` line per observation; the test
# reads them. Prints AUDIO_SETTINGS_OK when no check failed.
#   godot --headless --path frontends/godot res://smoke/audio_settings.tscn
extends Node

const SETTINGS := preload("res://scripts/settings.gd")
const AUDIO := preload("res://scripts/settings_audio.gd")
const SETTINGS_SCREEN := preload("res://scripts/settings_screen.gd")

var _failures := 0


func _say(name: String, value: Variant) -> void:
	print("audio_settings: %s=%s" % [name, value])


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("audio_settings FAIL: %s" % what)


func _ready() -> void:
	_run.call_deferred()


func _db(bus: String) -> float:
	return AudioServer.get_bus_volume_db(AudioServer.get_bus_index(bus))


func _send(bus: String) -> String:
	return String(AudioServer.get_bus_send(AudioServer.get_bus_index(bus)))


func _run() -> void:
	var file := OS.get_user_data_dir().path_join("audio_settings_smoke.cfg")
	SETTINGS.path = file
	DirAccess.remove_absolute(file)
	_check(not SETTINGS.load_file(), "no file: defaults")
	var d := []
	for row in AUDIO.ROWS:
		d.append("%s=%d" % [row[0], SETTINGS.get_value(row[0])])
	_say("defaults", ",".join(d))
	_check(SETTINGS.get_value(AUDIO.MUSIC) < SETTINGS.get_value(AUDIO.VOICE), "music defaults under the voice")
	SETTINGS.save_file()
	_check(not FileAccess.get_file_as_string(file).contains("[audio]"), "defaults write no [audio] section")

	_say("music_default_db", "%.2f" % AUDIO.percent_to_db(50))
	_say("db_ends", "%.1f,%.1f" % [AUDIO.percent_to_db(100), AUDIO.percent_to_db(0)])
	_say("bad_value", [SETTINGS.set_value(AUDIO.MUSIC, 101) != "", SETTINGS.set_value(AUDIO.MUSIC, -5) != "",
			SETTINGS.set_value(AUDIO.MUSIC, 0.5) != "", SETTINGS.get_value(AUDIO.MUSIC) == 50])

	# The buses and their routing.
	var routing := []
	for bus in ["Master", "Music", "Voice", "SFX", "Ambient", "MusicUser", "AmbientUser"]:
		_check(AudioServer.get_bus_index(bus) >= 0, "bus %s exists" % bus)
		if bus != "Master":
			routing.append("%s>%s" % [bus, _send(bus)])
	_say("routing", ",".join(routing))

	SETTINGS.apply_audio()
	_say("applied_defaults", "music=%.2f voice=%.2f master=%.2f" % [_db("MusicUser"), _db("Voice"), _db("Master")])
	_check(is_equal_approx(_db("MusicUser"), AUDIO.percent_to_db(50)) and is_equal_approx(_db("Voice"), 0.0), "defaults reach the buses")
	# The content's own bus levels are not the player's.
	AudioServer.set_bus_volume_db(AudioServer.get_bus_index("Music"), -10.0)
	SETTINGS.apply_audio()
	_check(is_equal_approx(_db("Music"), -10.0), "apply leaves the Music bus to the content")

	_say("set", [SETTINGS.set_value(AUDIO.MASTER, 80), SETTINGS.set_value(AUDIO.VOICE, 90),
			SETTINGS.set_value(AUDIO.SFX, 0), SETTINGS.set_value(AUDIO.AMBIENT, 25), SETTINGS.set_value(AUDIO.MUSIC, 30)])
	SETTINGS.apply_audio()
	_say("applied_set", "master=%.2f sfx=%.1f ambient=%.2f" % [_db("Master"), _db("SFX"), _db("AmbientUser")])
	_check(is_equal_approx(_db("SFX"), -80.0) and is_equal_approx(_db("AmbientUser"), AUDIO.percent_to_db(25)), "set values reach the buses")
	_check(FileAccess.get_file_as_string(file).contains("[audio]"), "a changed value writes the [audio] section")
	_check(SETTINGS.load_file(), "the file reads back")
	_say("round_trip", "%d,%d,%d,%d,%d" % [SETTINGS.get_value(AUDIO.MASTER), SETTINGS.get_value(AUDIO.MUSIC),
			SETTINGS.get_value(AUDIO.VOICE), SETTINGS.get_value(AUDIO.SFX), SETTINGS.get_value(AUDIO.AMBIENT)])

	# The page: five sliders, a change is reported as an int percent.
	var body := VBoxContainer.new()
	add_child(body)
	var changes := []
	SETTINGS_SCREEN.fill_audio(body, SETTINGS.table(), Callable(SETTINGS, "get_value"),
			func(key: String, value: Variant) -> void: changes.append([key, value]), func() -> void: pass)
	var sliders := body.find_children("*", "HSlider", true, false)
	_say("page", "sliders=%d music=%d" % [sliders.size(), (body.find_child("audio_music", true, false) as HSlider).value])
	(body.find_child("audio_music", true, false) as HSlider).value = 60.0
	_say("page_change", "%s %s" % [changes, (body.find_child("audio_music_value", true, false) as Label).text])
	# The main Settings page keeps no audio rows.
	var main_body := VBoxContainer.new()
	add_child(main_body)
	SETTINGS_SCREEN.fill(main_body, SETTINGS.table(), Callable(SETTINGS, "get_value"),
			func(_k, _v) -> void: pass, func() -> void: pass, func() -> void: pass, Callable(), func() -> void: pass)
	_say("main_page", "checkboxes=%d sliders=%d audio_button=%s" % [
			main_body.find_children("*", "CheckBox", true, false).size(),
			main_body.find_children("*", "HSlider", true, false).size(),
			main_body.find_child("audio_button", true, false) != null])
	DirAccess.remove_absolute(file)
	if _failures == 0:
		print("AUDIO_SETTINGS_OK")
	get_tree().quit(1 if _failures > 0 else 0)
