# SPDX-License-Identifier: GPL-3.0-or-later
#
# The Audio settings: five volume sliders, the "[audio]" section of
# user://settings.cfg. Frontend state only: nothing here is in a save or a snapshot, and no
# outcome depends on it. settings.gd appends ROWS to its TABLE (so the file round trip is
# one code path) and calls `apply(values)` from its own `apply(world)`.
#
# Buses (default_bus_layout.tres) and what each volume sets:
#   audio/master  -> "Master"       everything (the hard limiter sits here)
#   audio/music   -> "MusicUser"    "Music" (background and battle players) sends here
#   audio/voice   -> "Voice"        the dialogue voice-over player
#   audio/sfx     -> "SFX"          scripted sounds, combat cues, footsteps (2D and 3D players)
#   audio/ambient -> "AmbientUser"  "Ambient" (the area ambient loop) sends here
# The "Music" and "Ambient" buses stay the content's own: audio_frontend.gd sets them from
# the area and the scripts (SetMusicVolume and the like). The player's level is a second
# stage after them, so a script never overrides the player's choice, and vice versa.
#
# Values are whole percents, 0 to 100, in steps of 5 on the page. 100 is the bus at 0 dB,
# anything below is `linear_to_db(percent / 100)`, 0 is silent (-80 dB). The default puts
# the music at 50 % (-6 dB) under the voice at 100 %, so speech is clearly audible.
extends RefCounted

const MASTER := "audio/master"
const MUSIC := "audio/music"
const VOICE := "audio/voice"
const SFX := "audio/sfx"
const AMBIENT := "audio/ambient"

const SECTION_PREFIX := "audio/"

## Each row: key, label, kind ("slider"), default percent, help, bus the percent sets.
const ROWS := [
	[MASTER, "Master volume", "slider", 100, "", "Master"],
	[MUSIC, "Music", "slider", 50, "The background and battle music.", "MusicUser"],
	[VOICE, "Voice / dialogue", "slider", 100, "Spoken lines in conversations.", "Voice"],
	[SFX, "Sound effects", "slider", 100, "Combat, doors, footsteps and other scripted sounds.", "SFX"],
	[AMBIENT, "Ambient", "slider", 100, "The background sound of the area.", "AmbientUser"],
]

const MIN_DB := -80.0


static func is_audio_key(key: String) -> bool:
	return key.begins_with(SECTION_PREFIX)


## Whether `value` is a percent a slider row accepts (any value of another row).
static func allows(key: String, value: Variant) -> bool:
	if not is_audio_key(key):
		return true
	return typeof(value) == TYPE_INT and int(value) >= 0 and int(value) <= 100


static func percent_to_db(percent: int) -> float:
	if percent <= 0:
		return MIN_DB
	return maxf(linear_to_db(float(clampi(percent, 0, 100)) / 100.0), MIN_DB)


## Puts `values` (key -> percent) on the buses. A bus the layout lacks is skipped.
static func apply(values: Dictionary) -> void:
	for row in ROWS:
		var index := AudioServer.get_bus_index(row[5])
		if index >= 0:
			var percent: int = int(values.get(row[0], row[3]))
			AudioServer.set_bus_volume_db(index, percent_to_db(percent))
