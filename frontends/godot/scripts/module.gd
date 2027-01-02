# SPDX-License-Identifier: GPL-3.0-or-later
#
# Presentation of a module loaded into the core. The Rust core (behind the
# CotoroidWorld node) owns every outcome: where entities are, which way they
# face, whether a click is a legal target and how to get there. This script
# draws the converted room and object models from the asset cache (ADR-0004),
# with their fountain particle emitters (scripts/emitters.gd), at the
# positions the core reports, turns held keys into Steer commands (the
# bindings and the run/walk mapping live in Rust, crates/cotoroid-godot/src/
# input.rs; this script only reports key state and the camera yaw), and draws
# debug overlays. No gameplay decision comes from Godot nodes or physics.
#
# Content comes from user args after `--` (or the exported properties):
#   --profile=k1-vanilla|k1-patched --module=<name>          content profile + module
#   --content=<dir> --cache=<dir> --module=<name>   loose (synthetic) content
# Player options, the same text as `cotoroid-cli module run` (ADR-0019):
#   --pc-class=<ROW|LABEL[:LEVEL]> (repeatable, at most 3) --pc-gender=<male|female|N>
#   --pc-appearance=<ROW>   --pc-abilities=S,D,C,I,W,CH
#   --pc-name=First[:Last]   --pc-portrait=<ROW>   --pc-feat=<ROW> (repeatable; ADR-0044)
# A New Game from the character creator (title scene) hands the same values over in the
# launch request (`player`, launch.gd); a `--pc-*` option on the command line wins over it.
# With none of them the player is a female human scout with its character-creation body.
# A bad value leaves the scene empty with the error in the HUD (and the log).
#
# Controls (the Modern defaults of scripts/keymap.gd, the one key map; relative to the
# camera's yaw): W/S = forward/back, A/D = strafe left/right, Q/E = rotate the camera,
# Shift held = walk (run is the default); right drag = orbit; wheel = zoom; Tab = take
# control of the next party member (SetLeader, ADR-0027; the camera and the held keys
# follow the leader the core names, and the core refuses a dead or absent member);
# Space = tactical pause (outside a conversation; the clock stands still and queued
# commands are applied without time; a headless run never pauses),
# I = inventory, C = character sheet, J = journal, K = the power list, L = the message
# log, F5 = quick-save, F9 = quick-load, Esc = closes the open panel, else the pause
# menu. M opens the map; P opens the party screen (stances; manage mode, party_panel.gd); 1 to 0 are the action bar (combat_hud.gd). The debug toggles
# are on F-keys and Ctrl+digits: Ctrl+1 = walkmesh, Ctrl+2 = trigger polygons,
# Ctrl+3 = entity labels, Ctrl+4 = current path, Ctrl+5 = debug click-to-move (off by
# default), Ctrl+6 = entity markers, Ctrl+7 = floating damage numbers on/off
# (`--no-damage-numbers` starts them off), Ctrl+8 = the sprites of `single` particle
# emitters on/off (`--no-model-sprites` starts them off), F1 = this text,
# F2 = glow/fade/light tracks, F3 = danglymeshes, F6 = the fade drawing, F7 = the
# area lighting modern/classic (`--lighting=modern|classic`), F8 = its effects
# level off/fast/full/ultra (`--lighting-fx=`; scripts/area_lighting.gd, session
# 48), F10 = surface materials on/off (`--surfaces=0`; env maps, bump,
# water, glow; scripts/surface_materials.gd). The original's keys are the
# future Classic preset (README, "Keys"). The original has no click-to-move,
# so a floor click does nothing unless Ctrl+5 turned it on.
# Left click on a creature, door or placeable = Interact (ADR-0020): the leader
# walks up and acts; on an entity whose default action in the core's
# affordances is an attack (a hostile) the click sends Attack instead
# (ADR-0022): the leader approaches and fights rounds until it dies. Which
# entity is under the cursor is picked here, the core validates. A hover ring is drawn only on entities in the core's affordance
# set (CotoroidWorld.is_affordance).
#
# Conversations: while the core says a conversation is active the world input
# context is suspended (no steering, no clicks, the debug toggles are off)
# and a small dialogue panel shows the speaker, the entry text and the numbered
# replies. Keys 1-9 answer (select_reply, 0-based in Rust), Enter or Space skip
# the spoken line (skip_node), or continue when only one reply is offered. The
# panel only presents what the core reports; the core validates every command.
# While the core says content owns the camera, the player's own camera input
# (A/D, right drag, wheel) is ignored.
#
# Items (protocol v9, ADR-0025 amendment 1): opening a container shows its
# contents in a panel with take and take all (scripts/inventory_panel.gd); I
# shows the leader's pack and equipment with equip and unequip. Presentation
# only: every button is a command and the core accepts or refuses it.
#
# Party selection (protocol v11, ADR-0027 amendment 1): while the core's play
# context is the party selection screen, scripts/party_panel.gd lists the
# slots and sends ChooseParty or CancelPartySelection. The windowed scene holds
# the core's clock while the screen is open (CotoroidWorld.set_hold_clock_for_
# screens; a headless run does not), no world key or click is used, and
# entities the core adds at run time (a party NPC made from its template) get
# their node in _sync_new_entities.
#
# Galaxy map (protocol v25, ADR-0040): while the core's play context is the galaxy
# map (a script opened it; there is no key), scripts/galaxy_map_panel.gd draws the
# planets the content made available on a star chart (their models, from instance_model),
# locks the ones that are not selectable, marks the one the party is at, and sends
# ChoosePlanet or CancelGalaxyMap. The windowed
# scene holds the core's clock while it is open, like the party selection screen.
#
# Pazaak (protocol v30, ADR-0043): while the core's play context is a Pazaak match (a
# script's PlayPazaak; there is no key), scripts/pazaak_panel.gd draws both tables, the
# hand, the stake picker and a side-deck chooser, and sends the Pazaak* commands. The
# clock is never held: the opponent plays inside the core's step.
#
# Stores (protocol v19, ADR-0037): while a script has opened a store the core
# reports, scripts/store_panel.gd lists its stock with the core's prices, the
# leader's pack with what the store pays, and the credits, and sends Buy, Sell
# and CloseStore (Esc closes). The windowed scene holds the core's clock while a
# store is shown, as for the inventory; no world click or debug key is used.
#
# Upgrade screen (protocol v30, ADR-0030 amendment 5): while the core's play context
# is the upgrade screen (a script's ShowUpgradeScreen), scripts/upgrade_panel.gd
# lists the party's upgradeable items, the selected one's slots with what they
# hold and the pack items that fit, and sends InstallUpgrade, RemoveUpgrade and
# CloseUpgradeScreen (Esc closes). The windowed scene holds the core's clock while
# it is open; no world click or debug key is used.
#
# KotOR II screens (protocol v46, ADR-0066): while the core's play context is the swoop
# upgrade screen (ShowSwoopUpgradeScreen), scripts/swoop_upgrade_panel.gd lists the three
# slots' parts and sends EquipSwoopPart and CloseSwoopUpgradeScreen (Esc closes); it is
# treated like the upgrade screen everywhere above. The leader's Force form chip in the
# party frames (combat_hud.gd) opens scripts/form_picker.gd, which sends SetForm. A
# companion's influence change is an item notice line (item_notices.gd).
#
# The pause menu, the death screen and the message log:
# scripts/pause_menu.gd opens on Esc when no panel took the key (an open panel
# closes first) with Resume, Save, Load and Quit; saves are named, not placed
# (a bare name, the tooling chooses the folder), Load lists the saves newest
# first from their headers and greys the ones this build would refuse.
# scripts/death_screen.gd shows while the player character is dead and only
# offers Load last save, Load... and Quit. scripts/message_log.gd (L) is the
# scrollable log of what the adapter gathers (the HUD's combat text extended).
# While any of them is open the core's clock is held (set_inventory_open, the
# hold of the inventory and store panels) and no world key or click is used.
# `--level-up=auto` turns the core's automatic level-up policy on (the CLI's
# `--level-up auto`): every pending level is then taken at the end of its tick and
# the level-up screen has nothing to offer.
#
# The player screens (protocol v21, ADR-0038): scripts/character_sheet.gd
# (key C) is the core's derived sheet with a member
# selector, a Level up button and a "Level up available" mark in the play view;
# scripts/level_up_screen.gd is the level-up wizard it opens (class, ability point,
# skills, feats, powers, summary, "Auto-fill the rest", Confirm sends
# CoreCommand::LevelUp and a refusal is shown with the core's words);
# scripts/journal_panel.gd (key J) is the core's journal with the quests' names and
# entry texts. Each holds the core's clock while open, like the other panels, opens
# only when nothing else is open and no conversation is going, and closes on its
# key or Esc. The wizard works for party members as well as the player.
# `--force-xp=TICK:AMOUNT` (test-only) gives the player experience at that tick, so a
# level is pending without a fight; leave `--level-up=auto` off to take it by hand.
#
# Module changes (ADR-0023): when the core changes module (a door or trigger
# that leads elsewhere, or a script) the scene is rebuilt from the new module's
# view and snapshot (_follow_module_change); the player keeps leading.
extends Node3D

@export var profile := ""
@export var module_name := ""
@export var content_dir := ""
@export var cache_dir := ""
@export var config_path := ""
# The player options (see the header); parsed by Rust at load.
@export var pc_class := PackedStringArray()
@export var pc_gender := ""
@export var pc_appearance := ""
@export var pc_abilities := ""
@export var pc_power := PackedStringArray()
@export var pc_force_points := ""
@export var pc_skill := PackedStringArray()
@export var pc_name := ""
@export var pc_portrait := ""
@export var pc_feat := PackedStringArray()
## The spec comes from the character creator: the core checks it (`check_creation`) and
## refuses an illegal one (ADR-0044). Set only by a launch request.
var pc_creation := false

const WALKMESH_COLOURS := [
	Color(0.2, 0.9, 0.3, 0.35),  # walkable
	Color(0.95, 0.2, 0.2, 0.35),  # non-walkable
	Color(1.0, 0.9, 0.1, 0.8),  # degenerate
]
const KIND_COLOURS := {
	"player": Color(0.2, 0.5, 1.0),
	"creature": Color(0.9, 0.4, 0.2),
	"door": Color(0.6, 0.4, 0.2),
	"placeable": Color(0.7, 0.7, 0.3),
	"waypoint": Color(0.3, 0.9, 0.9),
	"trigger": Color(0.9, 0.3, 0.9),
	"sound": Color(0.5, 0.5, 1.0),
	"encounter": Color(1.0, 0.2, 0.5),
	"store": Color(0.3, 1.0, 0.5),
	"camera": Color(0.6, 0.6, 0.6),
}

@onready var world: CotoroidWorld = $World
@onready var camera: Camera3D = $Camera3D
@onready var label: Label = $HUD/Label

var loaded := false
var _nodes: Array[Node3D] = []
var _body_players: Array[AnimationPlayer] = []
# entity index -> the body model node added to its holder (for a body that has no player of its own).
var _body_models: Dictionary = {}
# AnimationPlayer instance id -> the serial of the finished cue it was put on the last frame of (see _drive_player).
var _cue_parked := {}
# Room culling (scripts/room_culling.gd): the layout rooms in order (null where none was
# built), and the entities whose players it stopped.
var _culling = ROOM_CULLING.new()
var _room_nodes: Array = []
var _culled := {}
# What the per-frame loop owes entity i (ROLE_*): set once when its node is built, as an index keeps its kind.
var _roles := PackedByteArray()
var _head_players: Array[AnimationPlayer] = []
var _playing_body_clip: Array[String] = []
var _playing_head_clip: Array[String] = []
var _playing_serial := PackedInt64Array()
var _playing_loop: Array[bool] = []
var _anim_serial := PackedInt64Array()
# Each entity's animation state this frame (CotoroidWorld.entity_anim_frame, read once in
# _update_entity_animation; detonation.gd reads it too), and the clips its players took from the
# core's candidate lists, kept by key until the lists, the turn clip or the players change.
var _anim_frame: Array[PackedFloat64Array] = []
var _clip_picks := {}
# Whether the previous body clip was a walk or run loop (A5), and whether this
# entity's loops were paused by the clock hold (A3).
var _playing_locomotion: Array[bool] = []
var _held_applied: Array[bool] = []
# Turning. The drawn yaw of each entity, index ->
# radians, which turns toward the core's facing at the original rate and never
# snaps except on a spawn, a load, a module entry, a teleport and for a
# staged actor; an entity without an entry snaps on its next frame (spawn, load, module entry, a staged actor and its release).
var _turn_yaw := {}
# Entity index -> the yaw its drawn body aims for this frame (the core's facing, unless the head covers).
var _turn_aim := {}
# The position of each entity last frame, index -> Vector3 (teleport detection).
var _turn_pos := {}
# The side of the turn clip each standing entity plays, index -> 1 (left) or
# -1 (right); absent when none plays.
var _turn_side := {}
# The tilt target retained last frame, index -> Quaternion. The displayed
# tilt blends halfway from it to the new target; the target, not the displayed
# tilt, is kept.
var _tilt_prev := {}
# The turn clips an entity that stands still plays (provisional).
const TURN_CLIP_LEFT := "turnleft"
const TURN_CLIP_RIGHT := "turnright"
# The bounds of the stride rate derived from `walkdist` or `rundist`.
const STRIDE_RATE_MIN := 0.1
const STRIDE_RATE_MAX := 4.0
# A move between two frames beyond the teleport distance plus this much per
# second of frame time is a teleport (metres per second; the fastest run with
# haste is below it): the drawn facing snaps.
const TELEPORT_RUN_MPS := 12.0
# {model -> {animation name -> MDL transition seconds}}, read from the glTF.
var _transitions := {}
var _right_weapon_model: Array[String] = []
var _left_weapon_model: Array[String] = []
var _right_weapon_node: Array[Node3D] = []
var _left_weapon_node: Array[Node3D] = []
# {entity -> count}: the main-hand weapon is out of the hand (a thrown saber in flight,
# scripts/fx_redesign/families/saber_throw.gd), so its node is hidden until it comes back.
var _thrown_hands := {}
# {entity -> clip} its body plays, and {entity -> true} while that clip hides the held items
# (`_note_hands_clip`).
var _hands_clip := {}
var _clip_hides_hands := {}
# The head gear on each head and the blades of held sabers.
var _gear := GEAR.new()
# The body model and texture the armour gives each creature.
var _bodies := ARMOUR_BODIES.new()
# The fade of a creature the leader walks through (scripts/pass_fade.gd).
var _pass_fade := PASS_FADE.new()
var _corpse_fade := CORPSE_FADE.new()
# Swaying danglymeshes (scripts/dangly.gd): `--dangly=0|1`, F3. The glow, fade
# and light tracks of the clips (scripts/mesh_fx.gd): `--tracks=0|1`, F2.
var _dangly := DANGLY.new()
var _labels: Array[Label3D] = []
var _templates := {}
var _walkmesh_node: MeshInstance3D
var _grass: Node3D
var _polygon_node: MeshInstance3D
var _path_node: MeshInstance3D
var _path_mesh := ImmediateMesh.new()
# The orbit camera starts as the agreed low over-the-shoulder view (BEHIND_PITCH, BEHIND_DISTANCE);
# _ready turns the yaw to the leader's facing. Restoring after a conversation
# therefore gives that view too, unless the player chose another.
var _yaw := 0.8
var _pitch := -0.3
var _distance := 3.0
var _orbiting := false
# A floor click sends a MoveIntent only while this is on (Ctrl+5). It is a
# debug tool, not a player gesture: the original has no click-to-move.
var debug_click_move := false
# The entity under the cursor (-1: none) and the holder that carries the halo
# (scripts/pick_halo.gd) while it is in the affordance set.
var _hovered := -1
# When the hover was last picked, and the camera and pointer it was picked for (`_hover_due`).
var _hover_picked_msec := -1000000
var _hover_camera := Transform3D()
var _hover_mouse := Vector2(-1.0, -1.0)
# Each entity's kind, by index (an index keeps its kind): the picking code asks it several times an
# entity and frame.
var _kinds: Array[String] = []
# The actors whose armour body, weapons and gear were looked at once (`GEAR_FRAMES`).
var _geared := {}
var _content_was := false
# The entities whose drawn yaw reached the core's facing this frame (`_drawn_yaw`).
var _turn_settled := {}
var _gear_rush := 0
# Asked once a frame (`_process`) and once a run (`_drawn_yaw`).
var _clock_held_now := false
var _turn_snap_m := -1.0
# 1 for each marker entity (corpse_fade.gd skips them).
var _marker_flags := PackedByteArray()
var _halo_holder: Node3D = null
# Set by hover_entity: the hover stays on that entity, whatever the real cursor does
# (a screenshot run); the next mouse motion lets go.
var _hover_pinned := false
# The click boxes of the frame they were made in (entity index -> AABB in the
# holder's space): mouse motion can arrive many times a frame.
var _pick_boxes := {}
# Per entity, the boxes of the meshes it adopted (empty for one with its own meshes).
var _pick_parts := {}
var _pick_boxes_frame := -1
# How fast A/D rotate the orbit camera, radians per second.
const CAMERA_ROTATE_RATE := 1.8
# The control system (Mouse look or Cursor; control_style.gd) and the gamepad (gamepad.gd), made on the
# first frame. While the soft target is on, the hover is the soft target and a click acts on it.
const CLIP_SHARE := preload("res://scripts/clip_share.gd")
const CONTROL_STYLE := preload("res://scripts/control_style.gd")
const GAME_ASSETS := preload("res://scripts/game_assets.gd")
const GAMEPAD := preload("res://scripts/gamepad.gd")
const PAD_HUB := preload("res://scripts/pad_hub.gd")
const POINTER := preload("res://scripts/pointer.gd")
var _control: Node = null
var _gamepad: Node = null
# The shoulder framing of Mouse look: the camera aims this far right of and above the
# leader's head (metres), so the screen centre looks past the leader.
const SHOULDER_SIDE := 0.6
const SHOULDER_UP := 0.3
# With the soft target the camera may tilt this far up (radians; Classic stops at -0.1).
const SOFT_PITCH_UP := 0.2
# The shared model loader (templates, clip copies, head and hook attachment).
const CREATURE_MODEL := preload("res://scripts/creature_model.gd")
const CAMERA_STYLE := preload("res://scripts/camera_style.gd")
const CLOCK_HOLD := preload("res://scripts/clock_hold.gd")
# A placeable's step between one-frame pose loops slides, not cuts.
const POSE_SLIDE := preload("res://scripts/pose_slide.gd")
# Animation resource metadata that carries a clip's MDL transition time.
const TRANSITION_META := CREATURE_MODEL.TRANSITION_META
# The blend into a clip whose cache carries no transition time (provisional;
# it was the flat resting blend before), and the longest blend.
const DEFAULT_BLEND := 0.15
const MAX_BLEND := 2.0
## The longest blend out of a walk or run. The body stands still at once then, and the standing clip
## of most people blends over a whole second.
const HALT_BLEND := 0.25
var _status := ""
# Creature heads (model building only): how many the core asked for and how
# they ended. Read by the headless checks.
var head_stats := {"wanted": 0, "attached": 0, "no_glb": 0, "no_hook": 0}
# Particle emitters of the converted models (scripts/emitters.gd), counted
# once per model: found, drawn, and skipped (kinds not drawn yet).
var emitter_stats := {"emitters": 0, "drawn": 0, "skipped": 0}
# Models with emitters that a clip keys, driven every frame by EMITTERS.drive:
# [{root, player, loops}]. `loops` (rooms with looping clips only) are the AnimationPlayers
# of the room's `animloop*` clips, all driven by EMITTERS.drive_loops / MESH_FX.drive_loops.
# `_emitter_clock` is the presentation clock of models no AnimationPlayer drives (their
# `default` clip loops on it); it stops while the core's clock is held, like the players
# do. `_model_sprites` is the setting.
var _emitter_roots: Array = []
var _emitter_clock := 0.0
var _model_sprites := true
# Room models' looping clips (scripts/room_loops.gd): the players that play them
# (frozen while the core's clock is held) and `--room-loops=0|1`.
var _room_loops: Array = []
# The room nodes by model name (lowercase), and the script loop (PlayRoomAnimation) applied to each
# model name: scripts/room_loops.gd, `_sync_room_animations`.
var _rooms_by_model: Dictionary = {}
var _room_anim_applied: Dictionary = {}
var _room_loops_on := true
# Area lighting, fog and tonemapping (scripts/area_lighting.gd).
# `--lighting=modern|classic` (F7), `--lighting-fx=off|fast|full|ultra` (F8).
var lighting: Node3D
## Lens flares of lamps (scripts/lens_flares.gd).
var flares: Node
# (v15, ADR-0033) Tracking of staged actor state for presentation ownership.
var _was_staged: Dictionary = {}
var _stunt_libs_loaded: Dictionary = {}
# entity -> [[Node3D, Transform3D], ...]: the transforms of its body's and head's nodes before a
# stunt clip first drove them. A stunt clip keys nodes (the root among them) that the entity's own
# clips may never key, so when the staging lets it go they go back, or the body stays where the
# stunt left it, far from the entity (the player after the Dantooine training montage).
#
var _stunt_rest: Dictionary = {}
# AnimationPlayers (by instance id) whose next clip cuts instead of blending:
# a stunt clip is in area space with the actor's node at the origin, an
# ordinary clip is in the entity's own space, so a crossfade across staging
# would drag the actor between the two places.
var _cut_next: Dictionary = {}
# When the walk or run of an entity is no longer blended with what played before it, on
# `_stride_clock`, the seconds of all frames so far (`_halt_stride`).
var _stride_shown_at: Dictionary = {}
var _stride_clock := 0.0
# Whether content placed the camera last frame (its release turns the orbit
# camera behind the leader).
var _content_camera_was_active := false
# The orbit camera as it was when content took it (yaw, pitch, distance, the leader and
# its place in metres, x/y), given back unchanged when the leader has not moved by more
# than the core's facing-restore radius.
var _orbit_saved := {}
# Seconds left in which the core may still turn the leader back after a conversation
# (world.facing_handover_seconds); the behind-the-leader camera follows the leader's
# facing meanwhile. _behind_yaw is the yaw it set last (a different _yaw means the
# player or a script turned the camera: stop), _behind_at the leader's place then.
var _behind_left := 0.0
var _behind_yaw := 0.0
var _behind_at := Vector2.ZERO
# Whether each entity's node is in area space (a stunt clip drives it).
var _in_area_space: Dictionary = {}
# The orbit camera behind the leader (provisional): pitch in
# radians (the default orbit is -0.75) and the farthest distance in metres.
const BEHIND_PITCH := -0.3
const BEHIND_DISTANCE := 3.0
# The area's camera style as the default framing (camera_style.gd,
# provisional). The BEHIND_ constants above are the framing of an area
# whose ARE names no usable row. What the last two area entries did, for the smokes.
var _default_pitch := BEHIND_PITCH
var _default_distance := BEHIND_DISTANCE
var _default_fov := CAMERA_STYLE.DEFAULT_FOV
var _lowest_pitch := CAMERA_STYLE.lowest_pitch({}, BEHIND_PITCH)
var _camera_style_stats := {"styled": 0, "fallback": 0, "clamped": 0}
# Camera collision (provisional): room geometry and closed doors
# pull the orbit camera in toward its target. Their own physics layers (20 and
# 21), and only a query of this module uses them: no body has a mask, nothing
# else collides, and the Rust walkmesh picking is untouched. An open door's
# layer is switched off.
const CAMERA_LAYER_ROOM := 1 << 19
const CAMERA_LAYER_DOOR := 1 << 20
# A door still swinging open: it no longer blocks the camera, but it still hides what is
# behind it from the hit-point bars. About the length of a door's open clip.
const CAMERA_LAYER_SWINGING := 1 << 21
# The additive surfaces of rooms: glows, and the glass of windows, which is drawn the same way. Only
# the orbit camera stops at them, and only where it would go through a wall (_camera_mask).
const CAMERA_LAYER_GLOW := 1 << 22
const DOOR_SWING_MSEC := 1000
# Metres kept between the camera and the surface that pulled it in, and the
# nearest it comes to its target (nearer still when the surface itself is).
const CAMERA_MARGIN := 0.2
const CAMERA_MIN_DISTANCE := 0.4
# Seconds the camera takes to come back out after the obstruction cleared.
const CAMERA_EASE_OUT := 0.3
# Extra rays around the centre one (metres at the camera, in its plane), so a
# wall corner beside the line of sight does not cut into the view.
const CAMERA_RAY_OFFSETS: Array[Vector2] = [
	Vector2(0.0, 0.0), Vector2(0.2, 0.0), Vector2(-0.2, 0.0), Vector2(0.0, 0.2), Vector2(0.0, -0.2)
]
# Door entity index -> the StaticBody3D of its model.
var _door_bodies := {}
# When each open door was first seen open (Time.get_ticks_msec), by entity index.
var _door_opened_at := {}
# The farthest the camera may sit from its target because of an obstruction
# (INF: none). The player's wanted distance (`_distance`) is never changed.
var _camera_limit := INF
# Trimesh shapes by mesh resource: instances of one model share their meshes.
var _shape_cache := {}
var _labels_visible: bool = false
# The debug dots of entities without a model (waypoints, triggers, sounds,
# stores...): hidden by default, key 6 shows them.
var _markers_visible: bool = false
# The debug text at the top left (F1, `--hud=1`); off by default since the party frames sit
# there (ADR-0047). The game panels stay.
var _hud_text_visible: bool = false
# "PAUSED" while the tactical pause is on, whatever the debug text does.
var _paused_label: Label
var _paused_chip: PanelContainer
var _paused_layer: CanvasLayer
var _save_at_tick := -1
var _save_at_path := ""
var _save_at_done := false
var _tick_limit := -1

# The conversation screens (built once a module is loaded): the cinematic panel and the
# computer terminal, each showing itself for its kind of conversation (dialogue_panel.gd,
# terminal_panel.gd). `_dlg_panel` is the frame of whichever is showing (a smoke reads it).
var _dialogue: CanvasLayer
var _terminal: CanvasLayer
var _dlg_panel: Control:
	get:
		var screen := _conversation_screen()
		return screen.panel if screen != null else (_dialogue.panel if _dialogue != null else null)

const UI := preload("res://scripts/ui_kit.gd")
const DIALOGUE_PANEL := preload("res://scripts/dialogue_panel.gd")
const TERMINAL_PANEL := preload("res://scripts/terminal_panel.gd")

const EMITTERS := preload("res://scripts/emitters.gd")
const AREA_LIGHTING := preload("res://scripts/area_lighting.gd")
const LIGHTMAP_PROBES := preload("res://scripts/lightmap_probes.gd")
const LENS_FLARES := preload("res://scripts/lens_flares.gd")
const INVENTORY_PANEL := preload("res://scripts/inventory_panel.gd")
const PRESENTATION := preload("res://scripts/presentation.gd")
const START_VEIL := preload("res://scripts/start_veil.gd")
const LOAD_PROGRESS := preload("res://scripts/load_progress.gd")
const THREADED_LOAD := preload("res://scripts/threaded_load.gd")
# The loading screen while a load blocks (start_veil.gd), null when none is up, and the one
# kept ready for the load of a save in the running scene.
var _loading_cover: CanvasLayer
var _spare_cover: CanvasLayer
const ACTIONS_PANEL := preload("res://scripts/actions_panel.gd")
const TRAP_MARKERS := preload("res://scripts/trap_markers.gd")
const PARTY_PANEL := preload("res://scripts/party_panel.gd")
const GALAXY_MAP_PANEL := preload("res://scripts/galaxy_map_panel.gd")
const AUTOSAVE_POLICY := preload("res://scripts/autosave.gd")
const STORE_PANEL := preload("res://scripts/store_panel.gd")
const UPGRADE_PANEL := preload("res://scripts/upgrade_panel.gd")
const SWOOP_UPGRADE_PANEL := preload("res://scripts/swoop_upgrade_panel.gd")
const FORM_PICKER := preload("res://scripts/form_picker.gd")
const PAZAAK_PANEL := preload("res://scripts/pazaak_panel.gd")
const MINIGAME_VIEW := preload("res://scripts/minigame_view.gd")
const CONTENT_CAMERA := preload("res://scripts/content_camera.gd")
const SAVE_LOAD := preload("res://scripts/save_load.gd")
const LAUNCH := preload("res://scripts/launch.gd")
const SAVE_FORWARD := preload("res://scripts/save_forward.gd")
const SAVE_CHECK := preload("res://scripts/save_check.gd")
const KEYMAP := preload("res://scripts/keymap.gd")
const PAUSE_MENU := preload("res://scripts/pause_menu.gd")
const SETTINGS := preload("res://scripts/settings.gd")
const HP_BARS := preload("res://scripts/hp_bars.gd")
var _hp_bars
const COMBAT_HUD := preload("res://scripts/combat_hud.gd")
const ITEM_NOTICES := preload("res://scripts/item_notices.gd")
const HOVER_NAME := preload("res://scripts/hover_name.gd")
const EFFECTS_PANEL := preload("res://scripts/effects_panel.gd")
## The combat HUD (party frames, target panel, queue strip, action bar, quick items; ADR-0047).
var _combat_hud
# Named lines for what the party gained or lost (item_notices.gd).
var _item_notices
var _hover_name
var _effects_panel
const COMBAT_MARKERS := preload("res://scripts/combat_markers.gd")
## Rings and badges on whoever the leader's plan is aimed at.
var _combat_markers
const CUTSCENE_SKIP := preload("res://scripts/cutscene_skip.gd")
const DEATH_SCREEN := preload("res://scripts/death_screen.gd")
const ENDING_SCREEN := preload("res://scripts/ending_screen.gd")
const MOVIE_SCREEN := preload("res://scripts/movie_screen.gd")
const MESSAGE_LOG := preload("res://scripts/message_log.gd")
const BAR_PICKER := preload("res://scripts/bar_picker.gd")
const CHARACTER_SHEET := preload("res://scripts/character_sheet.gd")
const LEVEL_UP_SCREEN := preload("res://scripts/level_up_screen.gd")
const JOURNAL_PANEL := preload("res://scripts/journal_panel.gd")
const MAP_PANEL := preload("res://scripts/map_panel.gd")
const MINI_MAP := preload("res://scripts/mini_map.gd")
const TRANSITION_PANEL := preload("res://scripts/transition_panel.gd")
var _saves := SAVE_LOAD.new()
# (ADR-0031 amendment 34) The run has ended over a failed build of the kept modules.
var _kept_failure_handled := false
const AUDIO_FRONTEND := preload("res://scripts/audio_frontend.gd")
const MOUTH_SYNC := preload("res://scripts/mouth_sync.gd")
const HEAD_TURN := preload("res://scripts/head_turn.gd")
const STUNT_REACH := preload("res://scripts/stunt_reach.gd")
const COMBAT_FX := preload("res://scripts/combat_fx.gd")
const EFFECT_REHEARSAL := preload("res://scripts/effect_rehearsal.gd")
const POWER_REHEARSAL := preload("res://scripts/power_rehearsal.gd")
const FRAME_SECTIONS := preload("res://scripts/frame_sections.gd")
const VISUAL_FX := preload("res://scripts/visual_fx.gd")
const POWER_FX := preload("res://scripts/fx_redesign/power_fx.gd")
const POWER_REGISTRY := preload("res://scripts/fx_redesign/fx_registry.gd")
const STATUS_LOOKS := preload("res://scripts/status_looks.gd")
const COMBAT_SOUND := preload("res://scripts/combat_sound.gd")
const UI_SOUND := preload("res://scripts/ui_sound.gd")
# Head gear and lit saber blades.
const GEAR := preload("res://scripts/gear.gd")
# Armour bodies: the body model and texture a creature's armour gives.
const ARMOUR_BODIES := preload("res://scripts/armour_bodies.gd")
const DANGLY := preload("res://scripts/dangly.gd")
const MESH_FX := preload("res://scripts/mesh_fx.gd")
const ROOM_LOOPS := preload("res://scripts/room_loops.gd")
const ROOM_CULLING := preload("res://scripts/room_culling.gd")
const ROOM_COPLANAR := preload("res://scripts/room_coplanar.gd")
const GRASS := preload("res://scripts/grass.gd")
const PASS_FADE := preload("res://scripts/pass_fade.gd")
const CORPSE_FADE := preload("res://scripts/corpse_fade.gd")
const PICK_HALO := preload("res://scripts/pick_halo.gd")
const FOOTSTEPS := preload("res://scripts/footsteps.gd")
const DETONATION := preload("res://scripts/detonation.gd")
const FX_CACHES := preload("res://scripts/fx_caches.gd")
const LOAD_PROFILE := preload("res://scripts/load_profile.gd")
const MODEL_PREFETCH := preload("res://scripts/model_prefetch.gd")

# The item panels, and the module serial the scene was built for.
var _inventory: CanvasLayer
var _module_serial := 0
# The node that holds one node per entity index, and the party selection panel
# (protocol v11, ADR-0027 amendment 1).
var _entities_root: Node3D
var _party: CanvasLayer
# The galaxy map panel (protocol v25, ADR-0040).
var _galaxy: CanvasLayer
# The autosave policy (autosave.gd, ADR-0057): made once, kept through loads.
var _autosave: Node
# The store panel (protocol v19, ADR-0037).
var _store: CanvasLayer
var _upgrade: CanvasLayer
# The swoop upgrade screen (protocol v46, ADR-0066) and the Force form picker (KotOR II).
var _swoop: CanvasLayer
var _form_picker: CanvasLayer
# The Pazaak panel (protocol v30, ADR-0043).
var _pazaak: CanvasLayer
var _minigame: Node3D
# Hold the core's clock while the party selection screen is open (the windowed
# scene only: a headless run has nobody to answer it). `--hold-clock=0|1`
# overrides.
var _hold_clock_wanted := DisplayServer.get_name() != "headless"
# The fade overlay and camera orders (protocol v10, ADR-0029).
var _presentation: CanvasLayer
# The powers list, the Use button's target and the locked-object choices
# (protocol v11, ADR-0030).
var _actions: CanvasLayer
var _traps
# Conversation and flyby cameras from content (protocol v11, ADR-0029 amendment 1).
var _content_camera: CanvasLayer
var _audio: Node
var _mouth_sync: Node
# Heads turn toward the speaker in a conversation (head_turn.gd, provisional).
var _head_turn: RefCounted
# Hands that meet in an animated cutscene on bodies of other proportions (scripts/stunt_reach.gd),
# and the actors a stunt clip drove this frame, for it.
var _stunt_reach: RefCounted
var _reach_actors: Array = []
# Combat feedback (hit, miss, critical, bolt, damage numbers).
# `--no-damage-numbers` turns the floating numbers off, N toggles them.
var _combat_fx: Node
var _visual_fx: Node
# The redesigned power looks (fx-redesign; draws only under MODERN_FX.redesign()), fed by _visual_fx.
var _power_fx: Node
var _status_looks: Node
# Combat sounds: the cues of `_combat_fx` played through `_audio`.
var _combat_sound: Node
var _ui_sound: Node
# Footsteps from the walk and run clips' events.
var _footsteps: Node
# Explosion emitters fired by the clips' detonate events.
var _detonation: RefCounted
var _damage_numbers := true
# Models parsed on worker threads before the scene is built (model_prefetch.gd). On in a window;
# off when headless, where the dummy renderer's resource tables are not safe to fill from several
# threads (4 of 12 loads crashed). `--prefetch=1` and `--prefetch=0` set it either way.
var _prefetch := DisplayServer.get_name() != "headless"
# A module change in play (a door, a trigger, the galaxy map, a script, load-times.md).
# Windowed with the prefetch on, the scene rebuilds under the loading screen with the tree paused,
# so the core's clock stops with it (the world node's physics frames are paused) and nothing reads
# the half-built scene; `_module_rebuilding` is true until the build is done. `--change-veil=0`
# rebuilds in one blocking frame as before (always so headless).
var _module_rebuilding := false
var _change_veil := true
# Door prefetch: when the leader nears (or the pointer is on) a door or trigger whose link leaves
# the module, the destination's models are parsed on a few worker threads at low priority, so the
# change has less to do. `_exits` is [entity index, module] per such exit of the module shown;
# `_door_target` the destination prepared or being prepared; `_door_peek` the Rust thread asking
# the content which models it needs (ModulePeek, module_peek_api.rs); `_door_parse` the parse;
# `_door_paths` what it parsed and nothing took yet. One destination at a time. Read-only
# towards the core: the core alone decides when, and whether, the change happens.
# `--door-prefetch=0` turns it off; it is never on without `_prefetch`.
const DOOR_PREFETCH_METRES := 20.0
const DOOR_FORGET_METRES := 45.0
const DOOR_PREFETCH_PERIOD := 0.25
var _door_prefetch := true
var _exits: Array = []
var _door_target := ""
var _door_peek: ModulePeek
var _door_parse: RefCounted
var _door_paths := PackedStringArray()
var _door_check := 0.0
var _door_started_us := 0
# Templates are kept for the modules shown last (KEEP_MODULES, the current one included), so going
# back through a door finds its models; older ones are freed at a module change. `_template_used`
# is the module each model was last instanced in.
const KEEP_MODULES := 2
# A build slice under the loading screen (module change in play).
const BUILD_SLICE_USEC := 12000
# A slice of freeing the old module, while models are read and when nothing else is left to wait for.
const FREE_SLICE_USEC := 8000
const FREE_ALONE_USEC := 30000
var _template_used := {}
# The effects' models read ahead with the first module (effect_rehearsal.gd): not freed at a module change.
var _kept_models := {}
# The file each model was read from (a restore onto other content has another one).
var _template_file := {}
var _recent_modules: Array = []
var _shown_module := ""
var _mute_audio := false
# The pause menu (Esc), the death screen and the message log (L).
var _pause: CanvasLayer
# Esc twice skips a cutscene (scripts/cutscene_skip.gd).
var _skip
var _death: CanvasLayer
# The ending screen: the credits of the campaign's end (ADR-0050).
var _ending: CanvasLayer
# The movie layer (movie_screen.gd): shows the movies the core announced, over everything (layer 95), with
# the world held by the stepper while one is pending. Headless runs have nobody to watch: the pending
# movies are dropped at once (`--movies=1` shows them there; `--movies=0` drops them in a window).
var _movies: CanvasLayer
var _movies_shown := DisplayServer.get_name() != "headless"
# The movie layer is playing one (its started/finished signals); the sound hold follows it.
var _movie_on := false
var _log: CanvasLayer
# The character sheet (P), the level-up wizard it opens and the journal (L).
var _sheet: CanvasLayer
var _levelup: CanvasLayer
var _journal: CanvasLayer
var _map_panel: CanvasLayer
var _mini_map: CanvasLayer
# The area-transition panel (scripts/transition_panel.gd).
var _transition_panel = null
var _picker: CanvasLayer
# The controller's hub (Start): a tab strip over the player screens (pad_hub.gd). `_hub_last` is the tab it opens on.
var _hub: CanvasLayer
var _hub_last := 0
# `--level-up=auto`: the core's automatic level-up policy. A restored world has a
# new stepper, so it is applied again in _after_restore.
var _level_up_auto := false
# `--force-xp=TICK:AMOUNT` (test-only, repeatable): the player is given AMOUNT experience
# at core tick TICK, as the CLI's `--force-xp`, so a level is pending without a fight
# (to try the level-up screen). Applied at the load only.
var _force_xp: Array[String] = []
## `--game=` (k1 or k2), resolved to `profile` in _ready (game_assets.gd).
var _game_arg := ""


func _ready() -> void:
	_parse_args()
	if _game_arg != "" and not LAUNCH.has_request():
		# `--game=k1|k2` names the game's profile (KotOR II only while it is switched on).
		var made: Dictionary = GAME_ASSETS.resolve_arg(_game_arg, profile, GAME_ASSETS.new_setup(config_path))
		if made.has("error"):
			printerr("cotoroid: ", made["error"])
			get_tree().quit(2)
			return
		profile = String(made["profile"])
	# The settings file first, and the key bindings it holds before anything reads the key
	# map; with no file the map is the Modern defaults.
	SETTINGS.parse_args(OS.get_cmdline_user_args())
	SETTINGS.load_file()
	SETTINGS.apply_keys()
	# The window mode and the rest of the graphics, also when no module loads (never headless).
	SETTINGS.apply_graphics()
	# The "Paused" chip: a small framed line at the top centre, in the section role.
	var paused_root := Control.new()
	paused_root.name = "PausedRoot"
	paused_root.set_anchors_preset(Control.PRESET_FULL_RECT)
	paused_root.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_paused_layer = CanvasLayer.new()
	_paused_layer.name = "PausedLayer"
	_paused_layer.add_child(paused_root)
	add_child(_paused_layer)
	var paused_margin := UI.margin(0.6)
	paused_margin.set_anchors_preset(Control.PRESET_FULL_RECT)
	paused_margin.mouse_filter = Control.MOUSE_FILTER_IGNORE
	paused_root.add_child(paused_margin)
	_paused_chip = PanelContainer.new()
	_paused_chip.name = "PausedChip"
	_paused_chip.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_paused_chip.size_flags_horizontal = Control.SIZE_SHRINK_CENTER
	_paused_chip.size_flags_vertical = Control.SIZE_SHRINK_BEGIN
	UI.frame(_paused_chip, UI.DEEP, UI.LINE, 1.0, 0.45, 0.5)
	paused_margin.add_child(_paused_chip)
	_paused_label = UI.as_role(Label.new(), "Paused  (%s)" % KEYMAP.hint(KEYMAP.TACTICAL_PAUSE), "section", UI.WARN)
	_paused_label.name = "PausedLabel"
	_paused_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_paused_label.visible = false
	_paused_chip.visible = false
	_paused_chip.add_child(_paused_label)
	UI.adopt(paused_root)
	label.visible = _hud_text_visible
	lighting = AREA_LIGHTING.new()
	lighting.name = "AreaLighting"
	add_child(lighting)
	for bad in lighting.parse_args(OS.get_cmdline_user_args()):
		printerr("unknown lighting option: %s" % bad)
	_dangly.parse_args(OS.get_cmdline_user_args())
	MESH_FX.parse_args(OS.get_cmdline_user_args())
	MESH_FX.lighting = lighting
	lighting.setup(world, camera, $WorldEnvironment)
	flares = LENS_FLARES.new()
	flares.setup(camera, Callable(world, "effect_texture_path"))
	add_child(flares)
	var probes := LIGHTMAP_PROBES.new()
	probes.name = "LightmapProbes"
	lighting.attach_probes(probes)
	probes.setup(Callable(self, "_probe_actors"), camera, lighting, CAMERA_LAYER_ROOM)
	lighting.set_actor_source(Callable(self, "_probe_actors"))
	lighting.set_leader_source(Callable(self, "_leader_node"))
	# Static: it is the setting of every model built from here on.
	EMITTERS.sprites_visible = _model_sprites
	_emitter_roots.clear()
	_emitter_clock = 0.0
	_room_loops.clear()
	_rooms_by_model.clear()
	_room_nodes = []
	_culled.clear()
	_culling.clear()
	_room_anim_applied.clear()
	_saves.parse_args()
	# A start from the title scene (launch.gd), only when the command line names no start.
	var launched := {}
	if not _saves.has_start() and module_name == "" and content_dir == "":
		launched = LAUNCH.take_request()
	_take_player(launched.get("player", {}))
	world.pc_class = pc_class
	world.pc_gender = pc_gender
	world.pc_appearance = pc_appearance
	world.pc_abilities = pc_abilities
	world.pc_power = pc_power
	world.pc_force_points = pc_force_points
	world.pc_skill = pc_skill
	world.pc_name = pc_name
	world.pc_portrait = pc_portrait
	world.pc_feat = pc_feat
	if "pc_creation" in world:
		world.set("pc_creation", pc_creation)
	world.config_file = config_path
	var ok := false
	# The loading screen, on screen before the load blocks: a new control draws only in a
	# frame, so a windowed start waits for frames here. A headless one never does.
	_cover_loading(launched)
	if _loading_cover != null:
		for i in 3:
			await get_tree().process_frame
	var t_core := LOAD_PROFILE.begin()
	if not launched.is_empty():
		profile = String(launched["profile"])
		if launched["kind"] == "new":
			module_name = String(launched["module"])
			if _loading_cover != null:
				_loading_cover.progress.plan([["core", LOAD_PROGRESS.NEW_GAME_MS], ["build", LOAD_PROGRESS.AFTER_RESTORE_MS]])
			ok = world.load_module(profile, module_name)
			_load_stage("build")
		else:
			var mode := String(launched.get("mode", ""))
			if _loading_cover != null and world.has_method("load_saved_start"):
				# Under the loading screen the core restores on a worker, so the screen keeps moving.
				ok = await THREADED_LOAD.restore(get_tree(), world, profile, String(launched["file"]), mode, _loading_cover.progress)
			elif mode != "" and mode != "exact" and world.has_method("load_saved_mode"):
				ok = world.load_saved_mode(profile, String(launched["file"]), mode)
			else:
				ok = world.load_saved(profile, String(launched["file"]))
			if ok:
				_follow_running_profile()
		if not ok:
			# The load's own words: a check that answers clears them.
			var reason := String(world.last_error())
			# A save whose content differs goes back to the title with the choice to make
			# (save_forward.gd, ADR-0031 amendment 26): the exact restore was the first try.
			if launched["kind"] == "load" and String(launched.get("mode", "")) in ["", "exact"] and world.has_method("check_saved"):
				var c: Dictionary = await SAVE_CHECK.under(_loading_cover, get_tree(), world, profile, String(launched["file"]))
				if SAVE_FORWARD.needs_choice(c):
					LAUNCH.set_choice(String(launched["file"]), c)
			# Back to the menu with the core's words.
			LAUNCH.set_notice("%s failed: %s" % ["Load" if launched["kind"] == "load" else "New game", reason])
			LAUNCH.back_to_title(get_tree())
			label.text = "returning to the main menu: %s" % reason
			return
	elif _saves.has_start():
		if not pc_class.is_empty() or pc_gender != "" or pc_appearance != "" or pc_abilities != "":
			_status = "--pc-* cannot be combined with a save start: the save supplies the player"
		elif module_name != "" or content_dir != "":
			_status = "a save start cannot be combined with --module or --content"
		else:
			ok = _saves.start(world, profile)
			_status = _saves.error
	elif content_dir != "":
		ok = world.load_module_dir(content_dir, cache_dir, module_name)
	elif module_name != "":
		ok = world.load_module(profile, module_name)
	else:
		_status = "no module: pass --profile=<p> --module=<m> after --"
	if not ok:
		_drop_loading_cover()
		if _status == "":
			_status = "load failed: %s" % world.last_error()
		label.text = _status
		return
	LOAD_PROFILE.end("core_load", t_core)
	_shown_module = String(world.module_name())
	# Under the loading screen the build is spread over frames, as a module change in play is
	# (`_follow_module_change`): the tree is paused meanwhile, so neither the world clock nor the
	# scene runs on a half-built area, and only the loading screen moves.
	var sliced := _loading_cover != null
	var was_paused := get_tree().paused
	if sliced:
		_module_rebuilding = true
		_loading_cover.process_mode = Node.PROCESS_MODE_ALWAYS
		get_tree().paused = true
		await get_tree().process_frame
	await _prefetch_models()
	loaded = true
	var t_s := LOAD_PROFILE.begin()
	lighting.refresh_area()
	LOAD_PROFILE.end("refresh_area", t_s)
	t_s = LOAD_PROFILE.begin()
	if sliced:
		await _build_rooms(true)
	else:
		_build_rooms()
	LOAD_PROFILE.end("build_rooms", t_s)
	_build_grass()
	t_s = LOAD_PROFILE.begin()
	if sliced:
		await get_tree().process_frame
		await _build_entities(true)
	else:
		_build_entities()
	LOAD_PROFILE.end("build_entities", t_s)
	if sliced:
		await get_tree().process_frame
	t_s = LOAD_PROFILE.begin()
	_build_overlays()
	load("res://scripts/material_fixups.gd").apply(self)
	LOAD_PROFILE.end("overlays_fixups", t_s)
	if sliced:
		await get_tree().process_frame
	t_s = LOAD_PROFILE.begin()
	_build_dialogue_panel()
	_inventory = INVENTORY_PANEL.new()
	_inventory.setup(world)
	_inventory.model_host = self
	add_child(_inventory)
	_actions = ACTIONS_PANEL.new()
	_actions.setup(world)
	add_child(_actions)
	_show_content_note()
	_inventory.use_item.connect(_actions.begin_use)
	_party = PARTY_PANEL.new()
	_party.setup(world)
	add_child(_party)
	_galaxy = GALAXY_MAP_PANEL.new()
	_galaxy.setup(world)
	_galaxy.model_loader = instance_model
	add_child(_galaxy)
	_autosave = AUTOSAVE_POLICY.new()
	_autosave.setup(world, self)
	add_child(_autosave)
	_store = STORE_PANEL.new()
	_store.setup(world)
	add_child(_store)
	_upgrade = UPGRADE_PANEL.new()
	_upgrade.setup(world)
	add_child(_upgrade)
	_swoop = SWOOP_UPGRADE_PANEL.new()
	_swoop.setup(world)
	add_child(_swoop)
	_pazaak = PAZAAK_PANEL.new()
	_pazaak.setup(world)
	add_child(_pazaak)
	_minigame = MINIGAME_VIEW.new()
	_minigame.setup(world, camera, Callable(self, "_minigame_instance"), self)
	add_child(_minigame)
	if sliced:
		_load_part(0.4)
		await get_tree().process_frame
	# A person answers the party selection screen: hold the clock while it is
	# open (a headless run has nobody to answer and must not pause).
	world.set_hold_clock_for_screens(_hold_clock_wanted)
	# The world waits while a movie shows, only where this scene shows movies.
	world.set_movie_hold(_movies_shown and _hold_clock_wanted)
	world.set_level_up_auto(_level_up_auto)
	SETTINGS.apply(world)
	for spec in _force_xp:
		world.schedule_force_experience(spec.get_slice(":", 0).to_int(), spec.get_slice(":", 1).to_int())
	_build_menus()
	if sliced:
		_load_part(0.7)
		await get_tree().process_frame
	_content_camera = CONTENT_CAMERA.new()
	_content_camera.setup(world, camera, self, _nodes, Callable(self, "_instance"))
	add_child(_content_camera)
	_audio = AUDIO_FRONTEND.new()
	add_child(_audio)
	# Before the setup, which starts the area's music and sounds: under the loading screen they wait.
	_sync_sound_hold()
	_audio.setup(world)
	if _dialogue != null:
		_dialogue.audio = _audio
	if _movies == null:
		_movies = MOVIE_SCREEN.new()
		_movies.started.connect(_on_movie_started)
		_movies.finished.connect(_on_movie_finished)
		add_child(_movies)
	_mouth_sync = MOUTH_SYNC.new()
	add_child(_mouth_sync)
	_mouth_sync.enhanced_setting = func() -> bool: return String(SETTINGS.get_value(SETTINGS.DIALOGUE_LIP_SYNC)) == "enhanced"
	_mouth_sync.setup(world, _audio, self)
	_head_turn = HEAD_TURN.new()
	_head_turn.setup(world, self)
	if _stunt_reach == null:
		_stunt_reach = STUNT_REACH.new()
		_stunt_reach.setup(self, func(model: String) -> Node3D: return _instance(model, false, true))
	_combat_fx = COMBAT_FX.new()
	add_child(_combat_fx)
	_combat_fx.setup(world, self)
	_combat_fx.set_damage_numbers(_damage_numbers)
	_visual_fx = VISUAL_FX.new()
	add_child(_visual_fx)
	_visual_fx.setup(world, self)
	_power_fx = POWER_FX.new()
	add_child(_power_fx)
	_power_fx.setup(world, self)
	_visual_fx.designed = _power_fx
	_status_looks = STATUS_LOOKS.new()
	add_child(_status_looks)
	_status_looks.setup(world, self)
	_corpse_fade.setup(world)
	if sliced:
		# The effect families are ready before play, not at the first power cast (loaded ahead by a worker).
		POWER_REGISTRY.families()
		# Into the templates, from what the workers parsed.
		for model in _kept_models:
			var ahead := instance_model(model)
			if ahead != null:
				ahead.free()
		_load_part(0.75)
		await get_tree().process_frame
		# The first hit, bolt or explosion in play then compiles nothing.
		await EFFECT_REHEARSAL.run(self, _combat_fx, world, _rehearsal_bodies(),
			func(done: float) -> void: _load_part(0.75 + 0.15 * done))
		await _rehearse_powers(func(done: float) -> void: _load_part(0.9 + 0.1 * done))
	_combat_sound = COMBAT_SOUND.new()
	add_child(_combat_sound)
	_combat_sound.setup(_combat_fx, _audio)
	# The click, hover and panel sounds of the game's screens.
	_ui_sound = UI_SOUND.new()
	add_child(_ui_sound)
	_ui_sound.setup(world)
	_footsteps = FOOTSTEPS.new()
	add_child(_footsteps)
	_footsteps.setup(world, self, _audio)
	_detonation = DETONATION.new()
	_detonation.setup(world, self)
	if _mute_audio:
		for bus in ["Music", "Voice", "SFX", "Ambient"]:
			_audio.set_muted(bus, true)
	_presentation = PRESENTATION.new()
	_presentation.setup(world)
	_wire_bark()
	add_child(_presentation)
	# The lasting looks the world already holds (a save loaded at start: from the title or `--load=`),
	# drawn as after an in-game load (_after_restore). A new game holds none, so nothing is drawn.
	_power_fx.resync()
	_visual_fx.resync()
	_status_looks.resync()
	_module_serial = world.module_serial()
	# The orbit camera starts behind the leader (see _yaw above).
	_yaw = world.entity_yaw(_focus())
	_behind_yaw = _yaw
	_apply_area_camera_style()
	if sliced:
		get_tree().paused = was_paused
		_module_rebuilding = false
	# The loading screen stays until the opening shot is up (start_veil.gd).
	if _loading_cover != null:
		var new_game: bool = launched.get("kind", "") == "new"
		_loading_cover.lift_when_ready(world, START_VEIL.GRACE_TICKS if new_game else START_VEIL.GRACE_TICKS_RESTORED)
		_loading_cover = null
	LOAD_PROFILE.add_count("prefetch_unused", CREATURE_MODEL.drop_prefetched())
	LOAD_PROFILE.end("panels_and_rest", t_s)
	_make_spare_cover()
	_note_shown_module()
	_collect_exits()
	_status = "module %s: %d rooms, %d entities" % [module_name, world.room_count(), world.entity_count()]
	_update_camera()


# The bodies the outline is rehearsed on: the leader and the first other actor with a body.
func _rehearsal_bodies() -> Array:
	var out: Array = []
	for i in [_focus()] + range(_nodes.size()):
		if out.size() >= 2:
			break
		if i < 0 or i >= _nodes.size() or _roles[i] != ROLE_ACTOR or out.has(_nodes[i]):
			continue
		if not PICK_HALO.surface_meshes(_nodes[i]).is_empty():
			out.append(_nodes[i])
	return out


# Under a loading screen, the area built: casts the powers its creatures and the party know, and
# lights a lightsaber someone has, once each in a session (power_rehearsal.gd).
func _rehearse_powers(told := Callable()) -> void:
	var powers: Array = POWER_REHEARSAL.wanted(world)
	var saber := String(world.lightsaber_model_present()) if POWER_REHEARSAL.wants_saber() else ""
	if powers.is_empty() and saber == "":
		return
	var actor := _focus()
	if actor < 0 or actor >= world.entity_count():
		return
	var model := String(world.entity_body_model(actor))
	if model == "" or String(world.model_path(model)) == "":
		model = String(world.entity_model(actor))
	var bodies: Array = [instance_model(model), instance_model(model)]
	if bodies.has(null):
		for body in bodies:
			if body != null:
				body.free()
		return
	await POWER_REHEARSAL.run(self, world, powers, bodies, instance_model(saber) if saber != "" else null, told)


# Parses the module's GLBs on worker threads (model_prefetch.gd) before the scene is built.
# With the loading screen up the frames go on while the workers run, so the screen moves; with
# none (a headless or tooling start) this returns at once, having waited.
func _prefetch_models(may_wait := true, doomed: Array = []) -> void:
	if not _prefetch:
		_free_doomed(doomed, false)
		return
	var started := LOAD_PROFILE.begin()
	var seen := {}
	var paths := PackedStringArray()
	# The models the build will ask for.
	var wanted: Array = []
	for i in world.room_count():
		wanted.append(String(world.room_model(i)))
	for i in world.entity_count():
		if not world.entity_alive(i):
			continue  # Destroyed on an earlier visit: `_build_entity` builds nothing for it.
		var base := String(world.entity_model(i))
		var body := String(world.entity_body_model(i))
		var head := String(world.entity_head(i))
		var right := String(world.entity_right_weapon_model(i))
		var left := String(world.entity_left_weapon_model(i))
		# The descriptor's model only when no armour body replaces it (or the cache lacks that body):
		# parsing it besides cost up to 0.7 s a module change for a model nothing placed.
		if body == "" or String(world.model_path(body)) == "":
			wanted.append(base)
		wanted.append_array([body, head, right, left])
	if EFFECT_REHEARSAL.wanted() and _loading_cover != null:
		for model in EFFECT_REHEARSAL.models(world):
			_kept_models[model] = true
			wanted.append(model)
	for model in wanted:
		var m := String(model)
		if m == "" or seen.has(m):
			continue
		seen[m] = true
		if _templates.get(m) != null:
			continue
		var path := String(world.model_path(m))
		# One the door prefetch parsed already waits in CREATURE_MODEL.prefetched.
		if path != "" and not CREATURE_MODEL.prefetched.has(path):
			paths.append(path)
	LOAD_PROFILE.end("prefetch_list", started)
	var t_start := LOAD_PROFILE.begin()
	var prefetch := MODEL_PREFETCH.new()
	prefetch.start(paths)
	LOAD_PROFILE.end("prefetch_start", t_start)
	if may_wait and _loading_cover != null:
		# The stunt lookups block too: a frame of the loading screen between them and what came before.
		await get_tree().process_frame
	t_start = LOAD_PROFILE.begin()
	# The stunt variants the module's cutscenes and conversations stage (parsed on the workers too, so
	# the first staged frame finds them ready). Looking a path up may convert the variant: that is
	# done here, on the main thread, while the model workers run.
	var stunt_prefetch := _start_stunt_prefetch()
	LOAD_PROFILE.end("stunt_prefetch_start", t_start)
	if may_wait and _loading_cover != null:
		# What the area needs is known now: the rest of the bar is shared out by it.
		var bytes := prefetch.bytes_total() + stunt_prefetch.bytes_total()
		var cost := 0.0
		for i in world.entity_count():
			cost += LOAD_PROGRESS.entity_cost(world.entity_kind(i))
		_loading_cover.progress.plan_build(bytes, world.room_count(), cost)
		# The core's clock is driven by the world node's physics frames: it must not run while the
		# scene is not built (the frames here exist only to move the loading screen).
		var was_stepping := world.is_physics_processing()
		world.set_physics_process(false)
		# The old module is freed a slice a frame meanwhile (a module change in play).
		while true:
			var parsing := not prefetch.is_done() or not stunt_prefetch.is_done()
			if not parsing and doomed.is_empty():
				break
			# With only the old module left to free, bigger slices: the screen still moves.
			_free_doomed(doomed, true, FREE_SLICE_USEC if parsing else FREE_ALONE_USEC)
			_load_part((prefetch.bytes_done() + stunt_prefetch.bytes_done()) / maxf(1.0, float(bytes)))
			await get_tree().process_frame
		world.set_physics_process(was_stepping)
	prefetch.finish()
	stunt_prefetch.finish()
	_free_doomed(doomed, false)
	LOAD_PROFILE.end("prefetch_wait", started)
	LOAD_PROFILE.add_count("prefetched", paths.size())


# Starts the worker parse of the stunt variants this module stages (`module_stunt_models`: "body|stunt"
# pairs, lower case). A pair already parsed, or without a converted file, is skipped; a file the
# build wants more than once gets that many sets of clip copies made ahead. Returns the prefetch
# (empty when the core cannot list them yet).
func _start_stunt_prefetch() -> MODEL_PREFETCH:
	var prefetch := MODEL_PREFETCH.new()
	if not world.has_method("module_stunt_models"):
		prefetch.start(PackedStringArray(), {}, false, true)
		return prefetch
	var paths := PackedStringArray()
	var copies := {}
	for pair in world.module_stunt_models():
		var parts := String(pair).split("|")
		if parts.size() != 2 or parts[0] == "" or parts[1] == "":
			continue
		var path := String(world.stunt_model_path(parts[0], parts[1]))
		if path == "" or CREATURE_MODEL.stunt_prefetched.has(path):
			continue
		if not copies.has(path):
			paths.append(path)
		copies[path] = int(copies.get(path, 0)) + 1
	prefetch.start(paths, copies, false, true)
	LOAD_PROFILE.add_count("stunt_prefetched", paths.size())
	return prefetch


# The loading screen's bar (load_progress.gd): the stage `stage` of the build starts, and `done`
# (0 to 1) of the running one is done. Nothing without a loading screen.
func _load_stage(stage: String) -> void:
	if _loading_cover != null:
		_loading_cover.progress.enter(stage)


func _load_part(done: float) -> void:
	if _loading_cover != null:
		_loading_cover.progress.part(done)


# Whether a loading screen may be used: a windowed run, and not with `--start-veil=0`.
func _covers_allowed() -> bool:
	return DisplayServer.get_name() != "headless" and not "--start-veil=0" in OS.get_cmdline_user_args()


# Puts the loading screen up for this start: from the title, or a save named on the command
# line. A plain `--module=` or `--content=` start (the tooling's) gets it with `--start-veil=1`.
func _cover_loading(launched: Dictionary) -> void:
	if not _covers_allowed():
		return
	if launched.is_empty() and not _saves.has_start() and not "--start-veil=1" in OS.get_cmdline_user_args():
		return
	_loading_cover = START_VEIL.new()
	add_child(_loading_cover)
	_loading_cover.cover()


func _make_spare_cover() -> void:
	if _spare_cover == null and _covers_allowed():
		_spare_cover = START_VEIL.new()
		add_child(_spare_cover)
		_spare_cover.cover_hidden()


# A load that failed: the running scene (or its error text) shows again.
func _drop_loading_cover() -> void:
	if _loading_cover != null:
		_loading_cover.queue_free()
		_loading_cover = null
	_make_spare_cover()


# The load of a save in the running scene (the menus, the quick-load key) is about to block.
func _begin_load() -> void:
	if _spare_cover != null:
		_loading_cover = _spare_cover
		_spare_cover = null
		# It must keep moving while a load on a worker holds the tree paused (threaded_load.gd).
		_loading_cover.process_mode = Node.PROCESS_MODE_ALWAYS
		_loading_cover.show_now()
		_sync_sound_hold()


# The player the character creator made (`player` of a launch request: the `pc_*` values of
# CotoroidWorld.creation_args, as text in the `--pc-*` forms). A value the command line
# already set wins; an empty dictionary changes nothing.
func _take_player(player: Variant) -> void:
	if not player is Dictionary or (player as Dictionary).is_empty():
		return
	var p := player as Dictionary
	var many := func(key: String, have: PackedStringArray) -> PackedStringArray:
		if not have.is_empty() or not p.has(key):
			return have
		var out := PackedStringArray()
		var v: Variant = p[key]
		if v is Array or v is PackedStringArray:
			for s in v:
				out.append(String(s))
		elif String(v) != "":
			out.append(String(v))
		return out
	var one := func(key: String, have: String) -> String:
		return have if have != "" or not p.has(key) else String(p[key])
	pc_class = many.call("pc_class", pc_class)
	pc_gender = one.call("pc_gender", pc_gender)
	pc_portrait = one.call("pc_portrait", pc_portrait)
	pc_abilities = one.call("pc_abilities", pc_abilities)
	pc_skill = many.call("pc_skill", pc_skill)
	pc_feat = many.call("pc_feat", pc_feat)
	pc_name = one.call("pc_name", pc_name)
	pc_creation = bool(p.get("pc_creation", false))


func _exit_tree() -> void:
	# A door prefetch still parsing: let the workers end before what they write to goes.
	_door_forget()
	POWER_REGISTRY.release_prepared()
	if lighting != null:
		lighting.reset_models()
	for t in _templates.values():
		if t != null:
			t.free()
	_templates.clear()
	# What the effect scripts keep in static variables would outlive the renderer at quit.
	FX_CACHES.release()


func _parse_args() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--profile="):
			profile = arg.get_slice("=", 1)
		elif arg.begins_with("--game="):
			_game_arg = arg.substr(7)
		elif arg.begins_with("--module="):
			module_name = arg.get_slice("=", 1)
		elif arg.begins_with("--content="):
			content_dir = arg.substr(10)
		elif arg.begins_with("--cache="):
			cache_dir = arg.substr(8)
		elif arg.begins_with("--config="):
			config_path = arg.substr(9)
		elif arg == "--prefetch=0" or arg == "--prefetch=1":
			_prefetch = arg == "--prefetch=1"
		elif arg == "--change-veil=0" or arg == "--change-veil=1":
			_change_veil = arg == "--change-veil=1"
		elif arg == "--door-prefetch=0" or arg == "--door-prefetch=1":
			_door_prefetch = arg == "--door-prefetch=1"
		elif arg == "--mute" or arg == "--mute=1":
			_mute_audio = true
		elif arg == "--movies=0" or arg == "--movies=1":
			_movies_shown = arg == "--movies=1"
		elif arg == "--hud=0" or arg == "--hud=1":
			_hud_text_visible = arg == "--hud=1"
		elif arg.begins_with("--pc-class="):
			pc_class.append(arg.substr(11))
		elif arg.begins_with("--pc-gender="):
			pc_gender = arg.substr(12)
		elif arg.begins_with("--pc-appearance="):
			pc_appearance = arg.substr(16)
		elif arg.begins_with("--pc-abilities="):
			pc_abilities = arg.substr(15)
		elif arg.begins_with("--pc-power="):
			pc_power.append(arg.substr(11))
		elif arg.begins_with("--pc-force-points="):
			pc_force_points = arg.substr(18)
		elif arg.begins_with("--pc-skill="):
			pc_skill.append(arg.substr(11))
		elif arg.begins_with("--pc-name="):
			pc_name = arg.substr(10)
		elif arg.begins_with("--pc-portrait="):
			pc_portrait = arg.substr(14)
		elif arg.begins_with("--pc-feat="):
			pc_feat.append(arg.substr(10))
		elif arg == "--no-damage-numbers":
			_damage_numbers = false
		elif arg == "--no-model-sprites":
			_model_sprites = false
		elif arg.begins_with("--room-loops="):
			_room_loops_on = ROOM_LOOPS.parse_flag(arg, _room_loops_on)
		elif arg.begins_with("--bodies="):
			_bodies.parse_arg(arg)
		elif arg == "--level-up=auto":
			_level_up_auto = true
		elif arg.begins_with("--force-xp="):
			_force_xp.append(arg.substr(11))
		elif arg.begins_with("--hold-clock="):
			_hold_clock_wanted = arg.substr(13) == "1"
		elif arg.begins_with("--save-at="):
			var spec := arg.substr(10)
			var parts := spec.split(":")
			if parts.size() == 2:
				_save_at_tick = parts[0].to_int()
				_save_at_path = parts[1]
			else:
				_save_at_path = spec
		elif arg.begins_with("--ticks="):
			_tick_limit = arg.substr(8).to_int()


# A fresh copy of a converted model, or null when the cache has none. With
# `sprites` false it has no sprites of `single` emitters (a projectile or muzzle
# flash, whose emitters EMITTERS.fx_attach draws itself). With `moves` false its
# clips are never played (a room with `--room-loops=0`), so its sprites need not follow them.
# With `own_clips` its clips are its own, else every copy of the model shares them.
func _instance(model: String, sprites := true, moves := true, own_clips := false) -> Node3D:
	if model == "":
		return null
	if not _templates.has(model):
		var t0 := LOAD_PROFILE.begin()
		var model_file := String(world.model_path(model))
		LOAD_PROFILE.end("model_path", t0)
		var t2 := LOAD_PROFILE.begin()
		var loaded: Dictionary = CREATURE_MODEL.load_template(model_file, lighting, moves, emitter_stats)
		_transitions[model] = loaded["transitions"]
		_templates[model] = loaded["node"]
		_template_file[model] = model_file
		LOAD_PROFILE.end("template_total", t2)
	var template: Node3D = _templates[model]
	if template == null:
		return null
	_template_used[model] = _shown_module
	var t1 := LOAD_PROFILE.begin()
	var inst: Node3D = CREATURE_MODEL.copy_of(template, own_clips)
	LOAD_PROFILE.end("copy_of", t1)
	if not sprites:
		EMITTERS.strip_sprites(inst)
		return inst
	EMITTERS.sync_visibility(inst)
	# Emitters, meshes and lights a clip keys follow it: drive them every frame (_update_emitters).
	t1 = LOAD_PROFILE.begin()
	var bound := EMITTERS.bind(inst).size() + MESH_FX.bind(inst)
	LOAD_PROFILE.end("bind", t1)
	if bound > 0:
		var players := inst.find_children("*", "AnimationPlayer", true, false)
		_emitter_roots.append({"root": inst, "player": players[0] if not players.is_empty() else null})
	return inst


# (v15, ADR-0033) Extracts animation library from a stunt variant GLB.
func _extract_animation_library(path: String, target_root: Node3D) -> AnimationLibrary:
	if path == "":
		return null
	# Parsed ahead on the workers (`_prefetch_models`), or by an actor staged earlier with the same
	# stunt file; else here, blocking, as before.
	var parsed: Dictionary = CREATURE_MODEL.stunt_prefetched.get(path, {})
	if parsed.is_empty():
		parsed = CREATURE_MODEL.parse_stunt(path)
		if not parsed["ok"]:
			return null
		CREATURE_MODEL.stunt_prefetched[path] = parsed
		LOAD_PROFILE.add_count("stunt_parsed_late", 1)
	return CREATURE_MODEL.stunt_library(parsed, target_root)



# `sliced` (a module change under the loading screen, tree paused): a frame goes by whenever
# BUILD_SLICE_USEC have passed, so the screen keeps moving; nothing reads the half-built scene.
func _build_rooms(sliced := false) -> void:
	var rooms := Node3D.new()
	rooms.name = "Rooms"
	add_child(rooms)
	_room_nodes = []
	_load_stage("rooms")
	var t0 := Time.get_ticks_usec()
	for i in world.room_count():
		if sliced and Time.get_ticks_usec() - t0 > BUILD_SLICE_USEC:
			_load_part(float(i) / float(world.room_count()))
			await get_tree().process_frame
			t0 = Time.get_ticks_usec()
		var room := _instance(world.room_model(i), true, ROOM_LOOPS.sprites_follow(_room_loops_on))
		_room_nodes.append(room)
		if room != null:
			room.position = world.room_position(i)
			rooms.add_child(room)
			ROOM_COPLANAR.separate(room)
			var model_key := String(world.room_model(i)).to_lower()
			if not _rooms_by_model.has(model_key):
				_rooms_by_model[model_key] = []
			_rooms_by_model[model_key].append(room)
			lighting.settle_room_casters(room)
			var t_c := LOAD_PROFILE.begin()
			_add_camera_collision(room, CAMERA_LAYER_ROOM)
			_add_camera_collision(room, CAMERA_LAYER_GLOW)
			LOAD_PROFILE.end("room_collision", t_c)
			_start_room_loops(room)
	lighting.settle_sunlit_rooms(_room_nodes)
	lighting.settle_far_lamps(_room_nodes)
	_culling.setup(world, _room_nodes)


# The grass of the area (scripts/grass.gd): built once the rooms are, so the textures are known.
func _build_grass() -> void:
	if _grass == null:
		_grass = GRASS.new()
		_grass.name = "Grass"
		_grass.parse_args(OS.get_cmdline_user_args())
		_grass.setup(world, camera, Callable(self, "_probe_actors"), lighting)
		add_child(_grass)
	var t_g := LOAD_PROFILE.begin()
	_grass.build(lighting.surfaces.texture_dir)
	LOAD_PROFILE.end("grass", t_g)
	if String(_grass.stats.tex) != "":
		print(_grass.text())


# Plays all the `animloop*` clips of a room, looping, from now (scripts/room_loops.gd),
# and hands the players to the room's emitter entry so its glow, fade, light and emitter
# tracks follow them (`_update_emitters`). A room with loops and nothing bound still loops.
func _start_room_loops(room: Node3D) -> void:
	var loops: Array = ROOM_LOOPS.start(room, _room_loops_on)
	if loops.is_empty():
		return
	_room_loops.append_array(loops)
	for entry in _emitter_roots:
		if entry["root"] == room:
			entry["loops"] = loops



# `PlayRoomAnimation` (the core's snapshot `presentation.room_animations`, which is also what a
# restored save holds): a room whose animation differs from the one applied starts its
# `scriptloopNN` clip (scripts/room_loops.gd `start_script`), looping, from now, in place of
# its earlier script loop. Polled every frame (the list is short); a room not built yet is
# tried again, a clip the model lacks is counted there and not retried. A repeat of the same
# number restarts nothing.
func _sync_room_animations() -> void:
	var n: int = world.room_animation_count()
	for i in n:
		var model := String(world.room_animation_room(i)).to_lower()
		var animation: int = world.room_animation_number(i)
		if _room_anim_applied.get(model, 0) == animation or not _rooms_by_model.has(model):
			continue
		_room_anim_applied[model] = animation
		for room in _rooms_by_model[model]:
			if not is_instance_valid(room):
				continue
			_play_room_script_loop(room, animation)


func _play_room_script_loop(room: Node3D, animation: int) -> void:
	var player := ROOM_LOOPS.start_script(room, animation, _room_loops_on)
	if player == null:
		return
	# The earlier script loop of the room was freed by `start_script`.
	_room_loops = _room_loops.filter(func(p): return is_instance_valid(p))
	_room_loops.append(player)
	for entry in _emitter_roots:
		if entry["root"] != room:
			continue
		var loops: Array = entry["loops"] if entry.has("loops") else []
		loops = loops.filter(func(p): return is_instance_valid(p))
		loops.append(player)
		entry["loops"] = loops

# ---- camera collision ----
# Adds a StaticBody3D to `root` (a model instance) with one trimesh per mesh
# it draws, on physics layer `layer` and with no mask. Models hold only the
# meshes the game draws (the converter drops render-off and walkmesh meshes);
# additive glows and dust are skipped here, and are all there is on
# CAMERA_LAYER_GLOW. Returns the body, or null when the model has no such mesh.
# Presentation only.
func _add_camera_collision(root: Node3D, layer: int) -> StaticBody3D:
	var body: StaticBody3D = null
	for found in root.find_children("*", "MeshInstance3D", true, false):
		var mesh_instance := found as MeshInstance3D
		var mesh := mesh_instance.mesh
		if mesh == null or not mesh_instance.visible or _is_additive(mesh) != (layer == CAMERA_LAYER_GLOW):
			continue
		var shape: ConcavePolygonShape3D = _shape_cache.get(mesh)
		if shape == null:
			shape = mesh.create_trimesh_shape()
			if shape != null:
				# Walls are seen from both sides, whichever way they face.
				shape.backface_collision = true
			_shape_cache[mesh] = shape
		if shape == null or shape.get_faces().is_empty():
			continue
		if layer == CAMERA_LAYER_ROOM:
			lighting.learn_mesh(mesh)
		if body == null:
			body = StaticBody3D.new()
			body.name = "CameraGlows" if layer == CAMERA_LAYER_GLOW else "CameraCollision"
			body.collision_layer = layer
			body.collision_mask = 0
			root.add_child(body)
		var collider := CollisionShape3D.new()
		collider.shape = shape
		# For the lighting probes (area_lighting): which mesh this shape was made from.
		collider.set_meta("mesh_instance", mesh_instance)
		collider.transform = _transform_in(mesh_instance, root)
		body.add_child(collider)
	return body


# The transform of `node` relative to `ancestor` (it works outside the tree).
func _transform_in(node: Node3D, ancestor: Node3D) -> Transform3D:
	var t := Transform3D.IDENTITY
	var n: Node = node
	while n != null and n != ancestor:
		if n is Node3D:
			t = (n as Node3D).transform * t
		n = n.get_parent()
	return t


# Whether a surface of `mesh` is an additive glow (see material_fixups.gd):
# light, not a wall.
func _is_additive(mesh: Mesh) -> bool:
	for s in mesh.get_surface_count():
		var material := mesh.surface_get_material(s)
		if material == null:
			continue
		var extras: Variant = material.get_meta("extras", null)
		if extras is Dictionary:
			var kotor: Variant = extras.get("kotor", null)
			if kotor is Dictionary and kotor.get("blending", "") == "additive":
				return true
	return false


# A closed door blocks the camera; an open or destroyed one does not.
func _update_door_collision() -> void:
	var now := Time.get_ticks_msec()
	for i in _door_bodies:
		var body: StaticBody3D = _door_bodies[i]
		var layer := 0
		if not world.entity_alive(i):
			_door_opened_at.erase(i)
		elif not world.entity_open(i):
			_door_opened_at.erase(i)
			layer = CAMERA_LAYER_DOOR
		elif now - int(_door_opened_at.get_or_add(i, now)) < DOOR_SWING_MSEC:
			layer = CAMERA_LAYER_SWINGING
		if body.collision_layer != layer:
			body.collision_layer = layer


# Whether nothing solid stands between the camera and `point`: a room wall, a closed door or
# a door still swinging open (hp_bars.gd). Presentation only.
func _camera_sees(point: Vector3) -> bool:
	var space := get_world_3d().direct_space_state
	if space == null:
		return true
	_update_door_collision()
	var mask := CAMERA_LAYER_ROOM | CAMERA_LAYER_DOOR | CAMERA_LAYER_SWINGING
	return space.intersect_ray(PhysicsRayQueryParameters3D.create(camera.global_position, point, mask)).is_empty()


# What stops the orbit camera on its way from `from` to `to`: room walls and closed doors, and the
# additive surfaces too when a wall of the core is between the leader's head and where the drawn
# ones would let it go. The wall then has a window there, and one of them is its glass.
func _camera_mask(space: PhysicsDirectSpaceState3D, head: Vector3, from: Vector3, to: Vector3) -> int:
	var mask := CAMERA_LAYER_ROOM | CAMERA_LAYER_DOOR
	var hit := space.intersect_ray(PhysicsRayQueryParameters3D.create(from, to, mask))
	var free: Vector3 = to if hit.is_empty() else hit["position"]
	return mask | CAMERA_LAYER_GLOW if world.camera_leaves_room(head, free) else mask


# The distance from `target` along `dir` (a unit vector toward the camera)
# the camera may keep, given what stands in the line of sight (`head` is the
# leader's, which `target` may be beside, see _camera_mask): the wanted
# distance when nothing does. Pulls in at once and comes back out over
# CAMERA_EASE_OUT seconds.
func _camera_clearance(head: Vector3, target: Vector3, dir: Vector3, wanted: float) -> float:
	var blocked := INF
	var space := get_world_3d().direct_space_state
	if space != null:
		_update_door_collision()
		var right := (-dir).cross(Vector3.UP).normalized()
		var up := right.cross(-dir)
		var end := target + dir * wanted
		var mask := _camera_mask(space, head, target, end)
		for k in CAMERA_RAY_OFFSETS:
			var query := PhysicsRayQueryParameters3D.create(
				target, end + right * k.x + up * k.y, mask
			)
			var hit := space.intersect_ray(query)
			if not hit.is_empty():
				blocked = minf(blocked, ((hit["position"] as Vector3) - target).dot(dir))
	if blocked != INF:
		# In a tight place it comes nearer than CAMERA_MIN_DISTANCE: never past what is in the way.
		blocked = maxf(blocked - CAMERA_MARGIN, minf(minf(CAMERA_MIN_DISTANCE, wanted), maxf(blocked * 0.5, 0.01)))
	if blocked <= _camera_limit:
		_camera_limit = blocked
	else:
		_camera_limit = minf(blocked, _camera_limit + wanted / CAMERA_EASE_OUT * get_process_delta_time())
	return minf(wanted, _camera_limit)


func _marker(kind: String, radius: float) -> MeshInstance3D:
	var mesh: PrimitiveMesh
	if kind == "player":
		var capsule := CapsuleMesh.new()
		capsule.radius = radius
		capsule.height = 1.8
		mesh = capsule
	else:
		var sphere := SphereMesh.new()
		sphere.radius = radius
		sphere.height = radius * 2.0
		mesh = sphere
	var material := StandardMaterial3D.new()
	material.albedo_color = KIND_COLOURS.get(kind, Color.WHITE)
	var node := MeshInstance3D.new()
	node.mesh = mesh
	node.material_override = material
	return node


# First node called `wanted` (compared in lower case) under `root`, or null.
func _find_node_ci(root: Node, wanted: String) -> Node:
	var stack: Array[Node] = [root]
	while not stack.is_empty():
		var n: Node = stack.pop_back()
		if String(n.name).to_lower() == wanted:
			return n
		stack.append_array(n.get_children())
	return null


# Attaches the head model the core named for a creature at the body model's
# `headhook` node (KotOR bodies and heads are separate models; the engines do
# the same, specs/module-loading.md). Presentation only: which creatures have
# a head, and which head, is decided by the core. Returns the head's AnimationPlayer or null.
# The head gets the additive fix-ups like every attached model (a head attached after the scene
# was built, by an armour swap or a preview, missed the scene-wide pass).
func _attach_head(body: Node3D, head_model: String) -> AnimationPlayer:
	var player: AnimationPlayer = CREATURE_MODEL.attach_head(body, head_model, Callable(self, "_instance"), head_stats)
	var head := ARMOUR_BODIES.head_on(body)
	if head != null:
		load("res://scripts/material_fixups.gd").apply(head)
	return player


# Attaches a child model to a named hook (Node3D or bone on Skeleton3D).
func _attach_to_hook(body: Node3D, hook_name: String, child_model: String) -> Node3D:
	return CREATURE_MODEL.attach_to_hook(body, hook_name, child_model, Callable(self, "_instance"))


func _update_entity_weapons(i: int) -> void:
	if i >= _nodes.size() or _nodes[i] == null:
		return
	var rw: String = world.entity_right_weapon_model(i)
	if rw != _right_weapon_model[i]:
		if _right_weapon_node[i] != null and is_instance_valid(_right_weapon_node[i]):
			_right_weapon_node[i].queue_free()
			_right_weapon_node[i] = null
		_right_weapon_model[i] = rw
		if rw != "":
			_right_weapon_node[i] = _attach_to_hook(_nodes[i], "rhand", rw)

	var lw: String = world.entity_left_weapon_model(i)
	if lw != _left_weapon_model[i]:
		if _left_weapon_node[i] != null and is_instance_valid(_left_weapon_node[i]):
			_left_weapon_node[i].queue_free()
			_left_weapon_node[i] = null
		_left_weapon_model[i] = lw
		if lw != "":
			_left_weapon_node[i] = _attach_to_hook(_nodes[i], "lhand", lw)

	_show_entity_weapons(i)


# A8: the participants of a conversation do not hold their weapons in it; a thrown main-hand
# weapon is not in the hand while it flies; and some clips empty both hands (`_note_hands_clip`).
func _show_entity_weapons(i: int) -> void:
	var shown := not _clip_hides_hands.has(i) and not world.entity_weapons_hidden(i)
	var right_shown := shown and int(_thrown_hands.get(i, 0)) <= 0
	for side in 2:
		var weapon: Node3D = _right_weapon_node[i] if side == 0 else _left_weapon_node[i]
		var want := right_shown if side == 0 else shown
		if weapon != null and is_instance_valid(weapon) and weapon.visible != want:
			weapon.visible = want


# Entity `i`'s body plays `clip` now: animations.2da says whether the held items are hidden
# while it does (ADR-0033 amendment 5). Nothing happens at a clip's end: the items come back when
# a clip that does not hide them starts. Asked once for each change of clip.
func _note_hands_clip(i: int, clip: String) -> void:
	if _hands_clip.get(i, "") == clip:
		return
	_hands_clip[i] = clip
	var hides: bool = clip != "" and world.clip_hides_held_items(clip)
	if hides == _clip_hides_hands.has(i):
		return
	if hides:
		_clip_hides_hands[i] = true
	else:
		_clip_hides_hands.erase(i)
	_show_entity_weapons(i)


## The colour of the lightsaber entity `i` holds in its main hand, or null when it holds none
## (the thrown blade of scripts/fx_redesign/families/saber_throw.gd takes it).
func held_blade_colour(i: int) -> Variant:
	return _gear.blade_colour(self, i, false)


## A thrown main-hand weapon left entity `i`'s hand (`thrown`) or came back to it. Counted, so
## overlapping throws give the hand back only when the last one lands.
func set_hand_thrown(i: int, thrown: bool) -> void:
	var n := int(_thrown_hands.get(i, 0)) + (1 if thrown else -1)
	if n > 0:
		_thrown_hands[i] = n
	else:
		_thrown_hands.erase(i)
	if i >= 0 and i < _nodes.size() and _nodes[i] != null:
		_show_entity_weapons(i)


# `sliced`: as `_build_rooms`.
func _build_entities(sliced := false) -> void:
	_entities_root = Node3D.new()
	_entities_root.name = "Entities"
	add_child(_entities_root)
	_load_stage("entities")
	var total := 0.0
	if sliced:
		for i in world.entity_count():
			total += LOAD_PROGRESS.entity_cost(world.entity_kind(i))
	var built := 0.0
	var t0 := Time.get_ticks_usec()
	for i in world.entity_count():
		if sliced and Time.get_ticks_usec() - t0 > BUILD_SLICE_USEC:
			_load_part(built / maxf(1.0, total))
			await get_tree().process_frame
			t0 = Time.get_ticks_usec()
		_build_entity(i)
		if sliced:
			built += LOAD_PROGRESS.entity_cost(world.entity_kind(i))
	_load_stage("panels")


# The creatures and the player that the lighting gives an ambient probe (area_lighting.gd).
func _probe_actors() -> Array:
	var out := []
	for i in _nodes.size():
		var kind := world.entity_kind(i)
		if (kind == "creature" or kind == "player") and not world.entity_is_staged(i):
			out.append(_nodes[i])
	return out


# The debug name tag of entity `i` on its `holder`, visible.
func _make_tag(i: int, kind: String, holder: Node3D) -> Label3D:
	var tag := Label3D.new()
	tag.text = "%s %s" % [kind, world.entity_tag(i)]
	tag.billboard = BaseMaterial3D.BILLBOARD_ENABLED
	tag.no_depth_test = true
	tag.pixel_size = 0.004
	tag.position = Vector3(0.0, 2.0 if kind == "player" else 1.0, 0.0)
	tag.modulate = KIND_COLOURS.get(kind, Color.WHITE)
	holder.add_child(tag)
	return tag


# Shows or hides the debug tag of entity `i`; showing makes it when the entity has none yet.
# `_labels[i]` is null for an entity whose tag was never wanted.
func _set_tag_visible(i: int, shown: bool) -> void:
	if i >= _labels.size():
		return
	var tag: Label3D = _labels[i]
	if tag == null:
		if not shown or i >= _nodes.size() or _nodes[i] == null:
			return
		tag = _make_tag(i, world.entity_kind(i), _nodes[i])
		_labels[i] = tag
	tag.visible = shown


# The per-frame work an entity of `kind` can need: an actor has a body, weapons and gear; a door or a placeable turns
# and may animate; a marker (a waypoint, a trigger, a sound and the like) only has a place.
const ROLE_MARKER := 0
const ROLE_OBJECT := 1
const ROLE_ACTOR := 2
# A marker is brought up to date every this many frames (`_process`).
const MARKER_FRAMES := 8
# An actor's armour body, weapons and gear are looked at every this many frames (`_process`), and
# every frame for this many frames after a conversation or cutscene starts or ends.
const GEAR_FRAMES := 4
const GEAR_RUSH_FRAMES := 2


func _role_of(kind: String) -> int:
	match kind:
		"door", "placeable":
			return ROLE_OBJECT
		"waypoint", "trigger", "sound", "encounter", "store", "camera":
			return ROLE_MARKER
	# A player, a creature, and any kind this list does not know.
	return ROLE_ACTOR


# Builds the node of entity `i` (the next index of `_nodes`). The entity table keeps the place of
# everything that was ever in the module, so one a script destroyed on an earlier visit still has an
# index: it gets a bare node and no model (the Ebon Hawk's crew is made anew at every visit).
func _build_entity(i: int) -> void:
	var kind := world.entity_kind(i)
	var gone := not world.entity_alive(i)
	var holder := Node3D.new()
	var body_player: AnimationPlayer = null
	var head_player: AnimationPlayer = null
	# The body the armour gives (the descriptor's model without armour).
	var t_b := LOAD_PROFILE.begin()
	var model: Node3D = null if gone else _bodies.build(self, i, kind)
	LOAD_PROFILE.end("entity_body", t_b)
	if model != null:
		var players := model.find_children("*", "AnimationPlayer", true, false)
		if not players.is_empty():
			body_player = players[0] as AnimationPlayer
		holder.add_child(model)
		_body_models[i] = model
		if kind == "door":
			t_b = LOAD_PROFILE.begin()
			var door_body := _add_camera_collision(model, CAMERA_LAYER_DOOR)
			LOAD_PROFILE.end("door_collision", t_b)
			if door_body != null:
				_door_bodies[i] = door_body
		var head_name := world.entity_head(i)
		if head_name != "" and not world.entity_head_hidden(i):
			t_b = LOAD_PROFILE.begin()
			head_player = _attach_head(model, head_name)
			_bodies.update_head(self, i)
			LOAD_PROFILE.end("entity_head", t_b)
	elif gone:
		pass
	elif kind == "player":
		var body := _marker(kind, 0.3)
		body.position = Vector3(0.0, 0.9, 0.0)
		holder.add_child(body)
	else:
		var dot := _marker(kind, 0.15)
		dot.position = Vector3(0.0, 0.15, 0.0)
		# Debug dots of entities without a model; the content camera hides them.
		dot.add_to_group("entity_markers")
		dot.visible = _markers_visible
		holder.add_child(dot)
	t_b = LOAD_PROFILE.begin()
	# The debug tag is made when the labels are on (here, or when they are turned on): null until then.
	_labels.append(null)
	if _labels_visible and not world.entity_is_staged(i):
		_labels[-1] = _make_tag(i, kind, holder)
	LOAD_PROFILE.end("entity_tag_and_nodes", t_b)
	holder.position = world.interpolated_position(i)
	holder.rotation.y = world.entity_yaw(i)
	_entities_root.add_child(holder)
	_nodes.append(holder)
	_body_players.append(body_player)
	_roles.append(_role_of(kind))
	_marker_flags.append(1 if _roles[-1] == ROLE_MARKER else 0)
	_kinds.append(kind)
	_head_players.append(head_player)
	_playing_body_clip.append("")
	_playing_head_clip.append("")
	_playing_serial.append(0)
	_playing_loop.append(false)
	_anim_serial.append(0)
	_anim_frame.append(PackedFloat64Array())
	_playing_locomotion.append(false)
	_held_applied.append(false)
	_right_weapon_model.append("")
	_left_weapon_model.append("")
	_right_weapon_node.append(null)
	_left_weapon_node.append(null)
	holder.visible = not gone and not world.entity_hidden(i)
	t_b = LOAD_PROFILE.begin()
	_update_entity_weapons(i)
	_gear.update(self, i)
	LOAD_PROFILE.end("entity_weapons", t_b)


# A fresh body of entity `i` for the inventory screen's model view: the armour it wears (or
# `body_model` / `body_texture` when given), its head and its weapons, built through the same
# paths as the scene (armour_bodies.gd, `_attach_head`, `_attach_to_hook`), and `head_gear` (a mask model resref) on its head (gear.gd). `headless`: the given
# body brings its own head. Null when the cache has no model. The caller owns the node; nothing here touches the scene or the core.
func build_preview_body(i: int, body_model := "", body_texture := "", head_gear := "", hands := {}, headless := false) -> Node3D:
	if i < 0 or i >= world.entity_count():
		return null
	var model := _bodies.preview(self, i, body_model, body_texture)
	if model == null:
		return null
	var head_name := world.entity_head(i)
	var own_head := headless if body_model != "" else world.entity_head_hidden(i)
	if head_name != "" and not own_head:
		_attach_head(model, head_name)
		_bodies.dress_head_preview(self, i, model)
	# The mask: the one it would wear (a previewed pack item), else the one it wears now.
	var mask: String = head_gear if head_gear != "" else world.entity_head_gear_model(i)
	if mask != "" and head_name != "":
		_gear.attach_preview(self, model, mask)
	# Held items are always in hand here (a presentation-only view). `hands` holds
	# a previewed weapon per side ("right" / "left"); "-" empties that hand.
	var rw: String = hands.get("right", world.entity_right_weapon_model(i))
	if rw != "" and rw != "-":
		_mark_preview_weapon(_attach_to_hook(model, "rhand", rw))
	var lw: String = hands.get("left", world.entity_left_weapon_model(i))
	if lw != "" and lw != "-":
		_mark_preview_weapon(_attach_to_hook(model, "lhand", lw))
	return model


# A held weapon of a preview body: inv_model_view.gd gives its blade the modern drawing the world
# gives it (fx_combat_saber.gd), as gear.gd does for the scene's weapons.
func _mark_preview_weapon(weapon: Node3D) -> void:
	if weapon != null:
		weapon.set_meta(&"cot_preview_weapon", true)  # inv_model_view.gd WEAPON_META


func get_entity_head_player(i: int) -> AnimationPlayer:
	if i >= 0 and i < _head_players.size():
		return _head_players[i]
	return null


func get_entity_body_player(i: int) -> AnimationPlayer:
	if i >= 0 and i < _body_players.size():
		return _body_players[i]
	return null


# A fresh copy of a converted model by resref (the cache's glTF), or null when
# the cache has none: the loader the combat effects use for projectile and
# muzzle-flash models (scripts/combat_fx.gd).
func instance_model(model: String) -> Node3D:
	return _instance(model, false)


# The same for the mini-games, which change the clips of the models they show.
func _minigame_instance(model: String, sprites := true) -> Node3D:
	return _instance(model, sprites, true, true)


# The entity's node, and its right or left weapon model node (null when it has
# none), for the combat effects (scripts/combat_fx.gd).
func get_entity_node(i: int) -> Node3D:
	if i >= 0 and i < _nodes.size():
		return _nodes[i]
	return null


func get_entity_weapon_node(i: int, left: bool) -> Node3D:
	var nodes := _left_weapon_node if left else _right_weapon_node
	if i >= 0 and i < nodes.size():
		return nodes[i]
	return null


# The core can add entities at run time (a party NPC made from its template,
# protocol v11 NpcSpawned): the entity table only grows, so build the nodes of
# the indices the scene has not seen yet. Returns how many were built.
func _sync_new_entities() -> int:
	var built := 0
	while _nodes.size() < world.entity_count():
		_build_entity(_nodes.size())
		_set_tag_visible(_nodes.size() - 1, _labels_visible and not world.entity_is_staged(_nodes.size() - 1))
		# Same material fix-ups as the entities built at load (additive glows).
		load("res://scripts/material_fixups.gd").apply(_nodes[-1])
		built += 1
	return built


func _overlay_material(depth_test: bool) -> StandardMaterial3D:
	var m := StandardMaterial3D.new()
	m.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	m.vertex_color_use_as_albedo = true
	m.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	m.cull_mode = BaseMaterial3D.CULL_DISABLED
	m.no_depth_test = not depth_test
	return m


func _build_overlays() -> void:
	# Walkmesh faces, coloured by the core's class, lifted 2 cm.
	var tris := world.walkmesh_triangles()
	var classes := world.walkmesh_classes()
	var verts := PackedVector3Array()
	var colours := PackedColorArray()
	for f in classes.size():
		var c: Color = WALKMESH_COLOURS[clampi(classes[f], 0, 2)]
		for k in 3:
			verts.append(tris[f * 3 + k] + Vector3(0.0, 0.02, 0.0))
			colours.append(c)
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = verts
	arrays[Mesh.ARRAY_COLOR] = colours
	var mesh := ArrayMesh.new()
	if verts.size() > 0:
		mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	_walkmesh_node = MeshInstance3D.new()
	_walkmesh_node.mesh = mesh
	_walkmesh_node.material_override = _overlay_material(true)
	_walkmesh_node.visible = false
	add_child(_walkmesh_node)

	# Trigger and encounter polygons as closed lines.
	var lines := ImmediateMesh.new()
	var polys := world.polygons()
	if polys.size() > 0:
		lines.surface_begin(Mesh.PRIMITIVE_LINES)
		for poly in polys:
			for k in poly.size():
				lines.surface_set_color(Color(1.0, 0.3, 1.0))
				lines.surface_add_vertex(poly[k] + Vector3(0.0, 0.05, 0.0))
				lines.surface_add_vertex(poly[(k + 1) % poly.size()] + Vector3(0.0, 0.05, 0.0))
		lines.surface_end()
	_polygon_node = MeshInstance3D.new()
	_polygon_node.mesh = lines
	_polygon_node.material_override = _overlay_material(false)
	_polygon_node.visible = false
	add_child(_polygon_node)

	_path_node = MeshInstance3D.new()
	_path_node.mesh = _path_mesh
	_path_node.material_override = _overlay_material(false)
	_path_node.visible = false
	add_child(_path_node)


func set_overlays(walkmesh: bool, polygons: bool, labels: bool, path: bool) -> void:
	if not loaded:
		return
	_labels_visible = labels
	_walkmesh_node.visible = walkmesh
	_polygon_node.visible = polygons
	for j in _labels.size():
		if not world.entity_is_staged(j):
			_set_tag_visible(j, labels)
	_path_node.visible = path


func _process(delta: float) -> void:
	_poll_movies()
	_sync_sound_hold()
	if not loaded and _loading_cover != null:
		# The power families the title had no time for load under the loading screen.
		POWER_REGISTRY.prepare_step()
	if not loaded or _module_rebuilding:
		return
	if _check_kept_failure():
		return
	if world.module_serial() != _module_serial:
		if _veiled_changes():
			# Rebuilds under the loading screen over the next frames, with the tree paused.
			_follow_module_change(true)
			return
		_follow_module_change()
	var fs := FRAME_SECTIONS.start()
	_stride_clock += delta
	_door_prefetch_update(delta)
	_sync_new_entities()
	fs = FRAME_SECTIONS.lap(&"m.sync", fs)
	_update_emitters(delta)
	fs = FRAME_SECTIONS.lap(&"m.emitters", fs)
	lighting.update(delta)
	fs = FRAME_SECTIONS.lap(&"m.lighting", fs)
	flares.update()
	_dangly.update(get_tree(), camera, delta, world.clock_held())
	fs = FRAME_SECTIONS.lap(&"m.flares_dangly", fs)
	if _control == null:
		_build_controls()
	_update_controls(delta)
	fs = FRAME_SECTIONS.lap(&"m.controls", fs)
	# The adapter supplies the sign for the keyboard's orbit keys; they turn the camera in the
	# planning pause too (the mouse does not there).
	if not world.camera_is_content():
		_yaw += float(world.input_camera_yaw_sign()) * CAMERA_ROTATE_RATE * delta
	# Scripts can move, turn or destroy any entity: update every node from
	# the core and hide the ones the core no longer has (indices stay fixed).
	var minigame_on: bool = _minigame != null and _minigame.active()
	_culling.update(world, camera, _focus(), delta, minigame_on or world.camera_is_content(), world.dialogue_speaker_index())
	fs = FRAME_SECTIONS.lap(&"m.culling", fs)
	var culled := 0
	var frame := Engine.get_process_frames()
	# Every actor's equipment is looked at on the frames just after a conversation or a cutscene
	# starts or ends: its participants put their weapons away or take them up again then (A8).
	var content_now := world.dialogue_active() or world.camera_is_content()
	if content_now != _content_was:
		_content_was = content_now
		_gear_rush = GEAR_RUSH_FRAMES
	var gear_every_frame := _gear_rush > 0
	_gear_rush = maxi(_gear_rush - 1, 0)
	_clock_held_now = world.clock_held()
	for i in _nodes.size():
		# A marker (waypoint, trigger, sound, camera) draws nothing: once it has had its first
		# update it is brought up to date every MARKER_FRAMES frames, each on its own frame
		# 
		if _roles[i] == ROLE_MARKER and _turn_yaw.has(i) and (frame + i) % MARKER_FRAMES != 0:
			continue
		var alive := world.entity_alive(i)
		if not alive:
			_nodes[i].visible = false
			continue
		var staged := world.entity_is_staged(i)
		# In a room the camera's room does not list: not drawn, posed or
		# animated; its players stop until it shows, then take the core's state at once.
		if not staged and not _culling.entity_shown(world, i, _roles[i], _nodes[i].position, delta):
			culled += 1
			_nodes[i].visible = false
			if not _culled.has(i):
				_culled[i] = true
				_set_players_active(i, false)
			continue
		if _culled.has(i):
			_culled.erase(i)
			_set_players_active(i, true)
		# One a script does not want drawn (EnableRendering) goes on moving and posing unseen.
		_nodes[i].visible = not minigame_on and not world.entity_hidden(i)
		if staged:
			# Stunt libraries come and go on the same players: the clip choice is made afresh.
			_clip_picks.erase(i)
			# A staged actor takes the staging pose and the core's facing at once; its
			# turn and tilt start afresh (a snap) when the staging releases it.
			_turn_yaw.erase(i)
			_turn_side.erase(i)
			_turn_settled.erase(i)
			_tilt_prev.erase(i)
		# A stunt clip is in area space with the node at the origin; every
		# other clip is in the entity's own space at its position. The node
		# changes space only once a stunt clip really drives the body (not on
		# the frames a staged actor has no clip yet, when it would stand at the
		# area origin), and every change of space cuts (see _cut_next).
		var was_area: bool = _in_area_space.get(i, false)
		if staged and not was_area:
			_cut_entity_players(i)
		var area := staged and _update_staged_animation(i)
		if area:
			_nodes[i].position = Vector3(0.0, 0.0, 0.0)
			_nodes[i].rotation = Vector3(0.0, 0.0, 0.0)
		else:
			if was_area:
				# The rest clip starts afresh, cut in, from the pose the body had before the stunt.
				_restore_stunt_rest(i)
				_cut_entity_players(i)
				_playing_serial[i] = -1
				_playing_body_clip[i] = ""
				_playing_head_clip[i] = ""
				_playing_locomotion[i] = false
			_nodes[i].position = world.interpolated_position(i)
			# A marker has no body to turn: it takes its facing once.
			if _roles[i] != ROLE_MARKER or not _turn_yaw.has(i):
				_pose_entity(i, delta)
			_update_entity_animation(i)
		if staged:
			_set_tag_visible(i, false)
		elif _was_staged.get(i, false):
			_set_tag_visible(i, _labels_visible)
		# A change of armour swaps the body in place (before the weapons, which move with it).
		# Equipment changes only on an event: an actor is looked at every GEAR_FRAMES frames,
		# each on its own frame, but every frame while staged, just after a conversation or a
		# cutscene starts or ends, and on its first frame.
		if _roles[i] == ROLE_ACTOR:
			var due := gear_every_frame or staged or (frame + i) % GEAR_FRAMES == 0 or not _geared.has(i)
			if due:
				_geared[i] = true
				_bodies.update(self, i)
				_update_entity_weapons(i)
			# The mask on the head and the blades of held sabers; a held blade's look
			# moves every frame.
			if due or _right_weapon_node[i] != null or _left_weapon_node[i] != null:
				_gear.update(self, i)
		_was_staged[i] = staged
		_in_area_space[i] = area
	_culling.count_hidden(culled)
	fs = FRAME_SECTIONS.lap(&"m.entities", fs)
	# After every staged actor took its clip this frame: arms reach where a contact needs them.
	if _stunt_reach != null:
		_stunt_reach.update(_reach_actors)
	_reach_actors.clear()
	_pass_fade.update(world, _nodes, delta)
	_corpse_fade.update(world, _nodes, delta, _marker_flags)
	_head_turn.update(delta)
	fs = FRAME_SECTIONS.lap(&"m.fades_head", fs)
	_footsteps.process(delta)
	fs = FRAME_SECTIONS.lap(&"m.footsteps", fs)
	_detonation.process(delta)
	fs = FRAME_SECTIONS.lap(&"m.detonation", fs)
	_update_path()
	# A script's SetCameraFacing turns the orbit camera (the core decided it).
	var ordered = _presentation.update(_screen_over_world())
	if ordered != null:
		_yaw = ordered
	# While content owns the camera (a conversation's directive), it places it.
	# When it gives the camera back: if the leader stands within the core's
	# facing-restore radius of where it stood when content took the camera, the
	# orbit camera comes back exactly as it was (yaw, pitch, distance); otherwise
	# it starts behind the leader (provisional), unless a script
	# ordered a facing this frame. The core turns the leader back only after the
	# handover time, so a camera placed behind the in-cutscene facing would then
	# disagree with the leader: it follows the leader's facing until then.
	# A change of leader (Tab, a portrait, a script) keeps the orbit camera's yaw,
	# pitch and distance and follows the new leader.
	var content: bool = _content_camera.update()
	var focus := _focus()
	_behind_left = maxf(0.0, _behind_left - delta)
	if _behind_left <= 0.0 and not content and not _content_camera_was_active:
		_orbit_saved = {}
	if content and not _content_camera_was_active:
		_remember_orbit(focus)
	if not content:
		var released := _content_camera_was_active and ordered == null
		if _content_camera_was_active:
			_camera_limit = INF
		if released:
			_release_camera(focus)
		elif _behind_left > 0.0:
			_follow_behind(focus)
		_update_camera()
	_content_camera_was_active = content
	# A rumble pattern shakes whichever camera is in force (its lens, not its place).
	_presentation.apply_shake(camera, delta)
	fs = FRAME_SECTIONS.lap(&"m.path_camera", fs)
	_skip.update(delta)
	if _dialogue != null:
		_dialogue.refresh()
		_terminal.refresh()
	fs = FRAME_SECTIONS.lap(&"m.dialogue", fs)
	_update_hover()
	_update_hover_name()
	fs = FRAME_SECTIONS.lap(&"m.hover", fs)
	if _hp_bars == null:
		_hp_bars = HP_BARS.new(self)
	if _combat_hud == null:
		_build_combat_hud()
	_combat_hud.update(delta)
	fs = FRAME_SECTIONS.lap(&"m.combat_hud", fs)
	if _item_notices == null:
		_item_notices = ITEM_NOTICES.new()
		_item_notices.setup(world)
		_item_notices.blocked_of = Callable(self, "_hud_blocked")
		add_child(_item_notices)
	_item_notices.update(delta)
	if _combat_markers == null:
		_combat_markers = COMBAT_MARKERS.new(self)
		_combat_markers.icon_of = Callable(_combat_hud, "_action_icon")
		_combat_markers.area_of = Callable(_combat_hud, "action_reach")
	_combat_markers.update(_combat_hud.leader_row(), camera, _nodes, _combat_hud.on_screen(), _combat_hud.unit())
	fs = FRAME_SECTIONS.lap(&"m.notices_markers", fs)
	if _traps == null:
		_traps = TRAP_MARKERS.new(self, world)
		_traps.notice = Callable(self, "_trap_notice")
	var traps_on: bool = loaded and not world.input_suspended() and not _screen_over_world() and not world.camera_is_content()
	_traps.update(delta, traps_on, camera, _hovered < 0)
	fs = FRAME_SECTIONS.lap(&"m.traps", fs)
	var bars_on: bool = loaded and not world.input_suspended() and not _screen_over_world()
	_hp_bars.update(world, camera, _nodes, _hovered, bars_on, Callable(self, "_camera_sees"))
	fs = FRAME_SECTIONS.lap(&"m.hp_bars", fs)
	if _mini_map != null:
		_mini_map.update(delta, loaded and not world.input_suspended() and not _screen_over_world() and not world.map_disabled())
	fs = FRAME_SECTIONS.lap(&"m.mini_map", fs)
	# Near a door that leads away, open or closed, where it leads (ADR-0023 amendments 7, 9).
	if _transition_panel == null:
		_transition_panel = TRANSITION_PANEL.new()
		_transition_panel.build($HUD)
	_transition_panel.update(world, _nodes, traps_on)
	fs = FRAME_SECTIONS.lap(&"m.transition", fs)
	var player := _focus()
	_paused_label.visible = world.tactical_pause()
	_paused_chip.visible = _paused_label.visible
	# Over a scene's fade, and behind a page.
	_paused_layer.layer = 0 if _screen_over_world() else PRESENTATION.WORDS_LAYER
	if _paused_label.visible:
		_paused_label.text = ("Paused  (%s)" % KEYMAP.hint(KEYMAP.TACTICAL_PAUSE)).to_upper()
		if _combat_hud != null and _combat_hud.pause_note() != "":
			_paused_label.text += ("  -  %s" % _combat_hud.pause_note()).to_upper()
	# The debug text (a key toggles it) is built only while it shows; headless runs keep it for the smokes.
	if label.visible or DisplayServer.get_name() == "headless":
		_build_debug_text(player)
	fs = FRAME_SECTIONS.lap(&"m.debug_text", fs)
	if _save_at_path != "" and not _save_at_done and (_save_at_tick < 0 or world.tick() >= _save_at_tick):
		if world.save_world_to(_save_at_path):
			print("save_at: saved tick=%d to %s" % [world.tick(), _save_at_path])
			_save_at_done = true
		else:
			printerr("save_at: failed: %s" % world.last_error())
	if _tick_limit > 0 and world.tick() >= _tick_limit:
		if DisplayServer.get_name() == "headless":
			get_tree().quit(0)


# The debug text under the HUD: status, tick, control, party, presentation and the area's counters.
func _build_debug_text(player: int) -> void:
	var lines: PackedStringArray = [
		_status,
		"tick %d  player %s  gait %s" % [world.tick(), world.position_mm(player), _gait_text(player)],
		"last result: %s  last reject: %s" % [world.last_result(), world.last_reject()],
		world.control_text(),
		world.party_text(),
		world.presentation_text(),
	]
	var combat := world.combat_text()
	if combat != "":
		lines.append(combat)
	var content_camera_line := world.content_camera_text()
	if content_camera_line != "":
		lines.append(content_camera_line)
	if debug_click_move:
		lines.append("debug click-to-move: ON")
	lines.append(lighting.text())
	lines.append(lighting.surfaces_text())
	lines.append(lighting.effects_text())
	lines.append(_culling.text())
	lines.append(_bodies.text())
	lines.append(_dangly.text())
	lines.append(MESH_FX.text())
	lines.append("%s/%s forward/back  %s/%s strafe  %s/%s rotate camera  %s hold: walk  %s pause   right drag: orbit  wheel: zoom   %s hide this text
%s journal  %s log  %s character  %s abilities  %s inventory  %s quick-save  %s quick-load" % [
		KEYMAP.label(KEYMAP.MOVE_FORWARD), KEYMAP.label(KEYMAP.MOVE_BACK), KEYMAP.label(KEYMAP.STRAFE_LEFT), KEYMAP.label(KEYMAP.STRAFE_RIGHT),
		KEYMAP.label(KEYMAP.CAMERA_ROTATE_LEFT), KEYMAP.label(KEYMAP.CAMERA_ROTATE_RIGHT), KEYMAP.label(KEYMAP.WALK), KEYMAP.label(KEYMAP.TACTICAL_PAUSE),
		KEYMAP.label(KEYMAP.DEBUG_TEXT), KEYMAP.label(KEYMAP.OPEN_JOURNAL), KEYMAP.label(KEYMAP.OPEN_LOG), KEYMAP.label(KEYMAP.OPEN_CHARACTER),
		KEYMAP.label(KEYMAP.OPEN_ABILITIES), KEYMAP.label(KEYMAP.OPEN_INVENTORY), KEYMAP.label(KEYMAP.QUICK_SAVE), KEYMAP.label(KEYMAP.QUICK_LOAD)])
	label.text = "\n".join(lines)


# ---- the combat HUD (ADR-0047) ----
# Built once, on the first frame; the panels it works with are handed over again after a restore.
func _build_combat_hud() -> void:
	_combat_hud = COMBAT_HUD.new()
	_combat_hud.setup(world)
	_combat_hud.camera = camera
	_combat_hud.controls = _control
	_combat_hud.node_of = Callable(self, "_node_at")
	_combat_hud.hovered_of = Callable(self, "_hovered_index")
	_combat_hud.blocked_of = Callable(self, "_hud_blocked")
	add_child(_combat_hud)
	_wire_gamepad_refs()
	_wire_combat_hud()


func _wire_combat_hud() -> void:
	_combat_hud.actions = _actions
	_combat_hud.open_picker = Callable(self, "_open_bar_picker")
	_combat_hud.open_form_picker = Callable(self, "_open_form_picker")
	_actions.commands.notice = Callable(_combat_hud, "show_notice")


func _node_at(i: int) -> Node3D:
	return _nodes[i] if i >= 0 and i < _nodes.size() else null


func _hovered_index() -> int:
	return _hovered


# A line about a trap (found, disarmed, failed) in the actions panel's toast.
func _trap_notice(text: String) -> void:
	if _actions != null:
		_actions.notify(text)


# Whether a menu, a panel, a conversation or a cutscene has the screen (the HUD hides).
func _hud_blocked() -> bool:
	if not loaded or _menu_open() or world.dialogue_active() or world.input_suspended() or world.camera_is_content():
		return true
	if world.party_screen_open() or world.galaxy_map_open() or world.store_open() or world.upgrade_screen_open() or world.swoop_screen_open() or world.pazaak_open():
		return true
	return _inventory.inventory_visible() or _inventory.container_visible() or _actions.powers_visible() or _actions.choice_visible()


# Turns the node of entity `i` for this frame: the drawn yaw toward the core's
# facing at the original rate (_drawn_yaw), and for a non-humanoid creature the
# tilt onto the walkmesh under it, composed as tilt x heading.
func _pose_entity(i: int, delta: float) -> void:
	var yaw := _drawn_yaw(i, delta)
	if world.entity_tilts(i):
		_nodes[i].quaternion = _tilt_for(i) * Quaternion(Vector3.UP, yaw)
	else:
		_nodes[i].rotation.y = yaw


# The yaw to draw for entity `i`. The core turns
# an entity at once; the drawn body turns toward that facing at
# the original rate: world.turn_step_yaw is the law (a 180 degree turn takes
# about 0.93 s, 0.89 s running) and it never snaps, except on spawn, load,
# module entry, a teleport (a jump of more than a run could cover since the
# last frame) and for a staged actor and when the staging releases it. The
# turn freezes while the clock is held. Presentation only; movement does not
# wait for it.
func _drawn_yaw(i: int, delta: float) -> float:
	var target := world.entity_target_yaw(i)
	# A body whose head covers its conversation partner holds while the partner is within the head's
	# range (head_turn.gd `body_aim`).
	if _head_turn != null and _turn_yaw.has(i) and _head_turn.covers(i):
		target = HEAD_TURN.body_aim(_turn_yaw[i], target)
	_turn_aim[i] = target
	# The core's own position, not the interpolated one: a teleport is then one
	# jump of the snapshot, not spread over the frames of the interpolation.
	var pos := _core_position(i)
	var snap := not _turn_yaw.has(i)
	if not snap:
		if _turn_snap_m < 0.0:
			_turn_snap_m = world.turn_snap_distance()
		var jump: float = pos.distance_to(_turn_pos[i])
		snap = jump > _turn_snap_m + TELEPORT_RUN_MPS * delta
	_turn_pos[i] = pos
	var drawn := target
	if not snap:
		drawn = _turn_yaw[i]
		# A body that already faces the core's way stays so (the turn law gives the target then).
		if drawn != target and not _clock_held_now:
			drawn = world.turn_step_yaw(drawn, target, delta, world.entity_turn_running(i))
	_turn_yaw[i] = drawn
	if drawn == target:
		_turn_settled[i] = true
	else:
		_turn_settled.erase(i)
	return drawn


# Entity `i`'s position in the latest snapshot, in metres.
func _core_position(i: int) -> Vector3:
	var mm := world.position_mm(i)
	if mm.size() < 3:
		return Vector3.ZERO
	return Vector3(mm[0], mm[1], mm[2]) / 1000.0


# The tilt to show for entity `i`: the spherical halfway point between
# the target retained last frame and the walkmesh normal's new target; the new
# target, not the shown tilt, is retained. The first frame shows the target.
func _tilt_for(i: int) -> Quaternion:
	return _tilt_step(i, world.entity_ground_normal(i))


# One update of the tilt kept under `key` for the surface normal `normal`
# (the zero vector is flat ground).
func _tilt_step(key: int, normal: Vector3) -> Quaternion:
	var target := Quaternion.IDENTITY
	if normal != Vector3.ZERO:
		target = world.tilt_target(normal)
	var shown := target
	if _tilt_prev.has(key):
		shown = world.tilt_blend(_tilt_prev[key], target)
	_tilt_prev[key] = target
	return shown


# Which turn clip entity `i` plays this frame: 1 (left), -1 (right) or 0. A
# creature that stands still (no gait, no cue) and has more than 15 degrees
# left to turn plays it until the drawn body has arrived; the
# side is kept for the whole turn.
func _turn_clip_side(i: int) -> int:
	# A body that faces the core's way this frame (`_drawn_yaw`) and plays no turn clip has
	# nothing left to turn: no clip, as below, without asking the core.
	if _turn_settled.has(i) and not _turn_side.has(i):
		return 0
	if not _turn_yaw.has(i) or not world.entity_turn_clip_allowed(i):
		_turn_side.erase(i)
		return 0
	var remaining := world.turn_remaining(_turn_yaw[i], _turn_aim.get(i, world.entity_target_yaw(i)))
	var side: int = _turn_side.get(i, 0)
	if side == 0:
		if absf(remaining) > world.turn_entry_threshold():
			side = 1 if remaining > 0.0 else -1
	elif absf(remaining) < 0.001:
		side = 0
	if side == 0:
		_turn_side.erase(i)
	else:
		_turn_side[i] = side
	return side


# The playback rate of a walk or run loop:
# the measured ground speed (m/s) times the clip's length over the ground
# distance of one cycle, appearance.2da walkdist or rundist (`cycle.y`, zero
# when the table gives none). Without it the earlier rate stands: the
# measured speed over the creaturespeed.2da speed of the row.
func _stride_rate(cycle: Vector2, clip_length: float, fallback: float) -> float:
	if cycle.x > 0.0 and cycle.y > 0.0 and clip_length > 0.0:
		return clampf(cycle.x * clip_length / cycle.y, STRIDE_RATE_MIN, STRIDE_RATE_MAX)
	return fallback


# The playback rate of the loop `anim` of entity `i`: a walk or run loop plays
# at the stride rate (with the creaturespeed fallback), anything else at
# the driver's rate.
func _gait_rate(i: int, anim: Animation, locomotion: bool, st: Dictionary) -> float:
	if not locomotion or anim == null:
		return float(st.speed)
	return _stride_rate(world.entity_stride_cycle(i), anim.length, float(st.speed))


# The entity the camera, the path and the held keys follow: the party leader
# (ADR-0027), or the player while the leader has no index in the scene (a
# member that joined after the scene was built).
func _focus() -> int:
	var leader := world.leader_index()
	return leader if leader >= 0 else world.player_index()


func _leader_node() -> Node3D:
	var at := _focus()
	return _nodes[at] if at >= 0 and at < _nodes.size() and is_instance_valid(_nodes[at]) else null


func _gait_text(player: int) -> String:
	var gait := world.entity_gait(player)
	return gait if gait != "" else "-"


# The held keys become a Steer for the player (heading from the camera's yaw,
# gait from the walk modifier) in Rust; the Rust filter sends one only when the
# heading (1/1024 turn) or the gait changed. The core decides what happens.
func _physics_process(_delta: float) -> void:
	if loaded:
		world.input_poll(_yaw)


func _notification(what: int) -> void:
	# A key released while the window was elsewhere would stay held.
	if what == NOTIFICATION_WM_WINDOW_FOCUS_OUT and loaded:
		world.input_release_all()
		if _gamepad != null:
			_gamepad.forget()


# The MDL transition time of the clip (seconds, exported by the converter as
# extras.kotor.transition and kept on the Animation as metadata by _instance),
# or the default blend when the cache carries none. Zero is a cut. A step from one one-frame
# pose loop to another (the kolto pods' levels) slides over POSE_SLIDE.SECONDS.
func _blend_into(player: AnimationPlayer, clip: String) -> float:
	if _cut_next.erase(player.get_instance_id()):
		return 0.0
	var slide: float = POSE_SLIDE.blend(player, clip)
	if slide >= 0.0:
		return slide
	var anim := player.get_animation(clip)
	if anim != null and anim.has_meta(TRANSITION_META):
		return clampf(float(anim.get_meta(TRANSITION_META)), 0.0, MAX_BLEND)
	return DEFAULT_BLEND


# `candidates` with the turn clip first, when there is one.
func _with_turn_clip(candidates: PackedStringArray, turn_clip: String) -> PackedStringArray:
	if turn_clip == "":
		return candidates
	var out := PackedStringArray([turn_clip])
	out.append_array(candidates)
	return out


# Updates body and head animations on entity `i`.
# The core says which clip (candidate lists, serial of an active cue, the stride
# rate of a walk or run, the start phase of an idle, whether the clock is held);
# this only decides weights, blends and playback rate. Every change of clip
# crossfades over the incoming clip's MDL transition time (A1); an active cue
# still seeks to the core's elapsed time every frame, which the crossfade
# survives (spike).
func _update_entity_animation(i: int) -> void:
	if i >= _nodes.size():
		return
	var body_player := _body_players[i]
	var head_player := _head_players[i]
	# The core's whole animation state in one call:
	# [serial, looping, speed, elapsed, held, locomotion, phase_offset, clips_key].
	var a := world.entity_anim_frame(i)
	if a.size() < 8:
		a = PackedFloat64Array([0.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0])
	var same := a == _anim_frame[i]
	_anim_frame[i] = a
	if body_player == null and head_player == null:
		# Nothing to drive (a waypoint, a trigger, a model without clips): only the record of what plays.
		var bare := int(a[0])
		_playing_serial[i] = bare
		_playing_loop[i] = a[1] != 0.0
		_playing_locomotion[i] = a[5] != 0.0
		_anim_serial[i] = bare
		return
	var st := {
		"serial": int(a[0]),
		"looping": a[1] != 0.0,
		"speed": a[2],
		"elapsed": a[3],
		"held": a[4] != 0.0,
		"locomotion": a[5] != 0.0,
		"phase_offset": a[6],
	}
	# A creature that stands still and turns plays its turn clip, on the body
	# and the head, until the drawn body has arrived (a model without the clip
	# keeps its idle).
	var turn_clip := ""
	var turn_side := _turn_clip_side(i)
	if turn_side != 0:
		turn_clip = TURN_CLIP_LEFT if turn_side > 0 else TURN_CLIP_RIGHT
	# Which clip each player takes depends only on the candidate lists (their key), the turn clip,
	# whether there is a cue, and the players themselves: kept until one of them changes, so the
	# lists are fetched and searched once, not every frame.
	var pick_key := [int(a[7]), turn_clip, int(a[0]) != 0,
		body_player.get_instance_id() if body_player != null else 0,
		head_player.get_instance_id() if head_player != null else 0]
	var pick: Array = _clip_picks.get(i, [])
	if pick.is_empty() or pick[0] != pick_key:
		pick = [pick_key] + _pick_clips(i, body_player, head_player, int(a[0]) != 0, turn_clip)
		_clip_picks[i] = pick
		same = false
	# At rest with nothing changed since the last frame (the same state, clips and players, no cue,
	# no walk or run, the clock running): the players already play what the core asks, and driving
	# them again would change nothing.
	if same and turn_clip == "" and int(a[0]) == 0 and a[4] == 0.0 and a[5] == 0.0 and not _held_applied[i] \
			and _playing_serial[i] == 0 and _playing_body_clip[i] == pick[2] and _playing_head_clip[i] == pick[3]:
		return
	# A cue whose clips the model lacks (`pausebrd` on most humanoids, `tlklaugh` on a
	# Gammorean) plays the resting state under it, as a resting loop, instead of stopping the
	# player on the bind pose. The core's cue and its timing are unchanged.
	if pick[1]:
		st.serial = 0
		st.looping = true
		st.speed = 1.0
	var serial: int = st.serial
	if body_player != null:
		_playing_body_clip[i] = _drive_player(i, body_player, false, pick[2], st)
		_note_hands_clip(i, _playing_body_clip[i])
	if head_player != null:
		_playing_head_clip[i] = _drive_player(i, head_player, true, pick[3], st)

	# A3: while the clock is held every loop freezes where it is and resumes
	# from that phase on release. (A cue is held by its own branch.)
	# A player that drives nothing (a dead creature's head) is left stopped.
	var held: bool = st.held
	if serial == 0:
		_held_applied[i] = CLOCK_HOLD.apply(
			[body_player, head_player],
			PackedStringArray([_playing_body_clip[i], _playing_head_clip[i]]),
			held, _held_applied[i])

	_playing_serial[i] = serial
	_playing_loop[i] = st.looping
	_playing_locomotion[i] = st.locomotion
	_anim_serial[i] = serial


# The clips entity `i`'s players take from the core's candidate lists: [rest, body clip, head clip],
# `rest` true when a cue's clips are all missing and the resting lists stand in. A clip is ""
# when the player has none of its candidates.
func _pick_clips(i: int, body_player: AnimationPlayer, head_player: AnimationPlayer, cue: bool, turn_clip: String) -> Array:
	var body_candidates := world.entity_anim_candidates(i)
	var head_candidates := world.entity_head_anim_candidates(i)
	var rest := false
	if cue and not _has_any_clip(body_player if body_player != null else head_player, body_candidates):
		body_candidates = world.entity_rest_anim_candidates(i)
		head_candidates = world.entity_rest_head_anim_candidates(i)
		rest = true
	return [rest,
		_first_clip(body_player, _with_turn_clip(body_candidates, turn_clip)),
		_first_clip(head_player, _with_turn_clip(head_candidates, turn_clip))]


# The first of `candidates` that `player` has, or "".
func _first_clip(player: AnimationPlayer, candidates: PackedStringArray) -> String:
	if player == null:
		return ""
	for candidate in candidates:
		if player.has_animation(candidate):
			return candidate
	return ""


# Whether `player` has any of `candidates`.
func _has_any_clip(player: AnimationPlayer, candidates: PackedStringArray) -> bool:
	for candidate in candidates:
		if player.has_animation(candidate):
			return true
	return false


# Drives one AnimationPlayer (the body's or the head's) of entity `i` with `clip` (the first of the
# core's candidates it has, `_pick_clips`). Returns the clip now assigned ("" if none).
func _drive_player(i: int, player: AnimationPlayer, is_head: bool, clip: String, st: Dictionary) -> String:
	var prev_clip: String = _playing_head_clip[i] if is_head else _playing_body_clip[i]
	if clip == "":
		if prev_clip != "":
			player.stop()
			_cue_parked.erase(player.get_instance_id())
		return ""

	var serial: int = st.serial
	var looping: bool = st.looping
	var locomotion: bool = st.locomotion
	var cue := serial != 0
	var restart := false
	if cue:
		restart = serial != _playing_serial[i]
	else:
		restart = clip != prev_clip or _playing_serial[i] != 0 or looping != _playing_loop[i]

	var anim: Animation = player.get_animation(clip)
	if restart:
		_cue_parked.erase(player.get_instance_id())
		# A5: a walk <-> run switch keeps the normalised phase, so the feet do not pop.
		var carried := -1.0
		if not is_head and locomotion and _playing_locomotion[i] and prev_clip != "" and prev_clip != clip:
			var prev_length := player.current_animation_length
			if prev_length > 0.0:
				carried = fposmod(player.current_animation_position / prev_length, 1.0)
		if not is_head:
			player.speed_scale = 1.0 if cue else _gait_rate(i, anim, locomotion, st)
		var blend := _blend_into(player, clip)
		if not is_head:
			if _playing_locomotion[i] and not locomotion and prev_clip != "":
				blend = minf(blend, HALT_BLEND)
				_halt_stride(i, player)
			elif locomotion:
				_stride_shown_at[i] = _stride_clock + blend
		player.play(CLIP_SHARE.for_looping(player, clip, looping), blend, float(st.speed) if cue else 1.0)
		if not cue and anim != null and anim.length > 0.0:
			if carried >= 0.0:
				player.seek(carried * anim.length, true)
			elif not locomotion and float(st.phase_offset) > 0.0 and clip != TURN_CLIP_LEFT and clip != TURN_CLIP_RIGHT:
				# A4: a creature's idle starts at its own phase, not in lockstep.
				player.seek(float(st.phase_offset) * anim.length, true)

	if cue:
		var dur: float = anim.length if anim != null else 0.0
		var elapsed: float = st.elapsed
		if not looping and dur > 0.0 and elapsed >= dur:
			# A finished cue (an open door, a corpse) is put on its last frame once, not every frame: a seek that
			# updates poses the whole model.
			var id := player.get_instance_id()
			if _cue_parked.get(id, 0) != serial or player.is_playing():
				player.seek(dur, true)
				player.pause()
				_cue_parked[id] = serial
		else:
			# The core's elapsed time is the cue's clock. A clip that plays advances on its own at the
			# cue's speed, so it is put on that time only when it has drifted from it, is not playing, or
			# the clock is held: a seek that updates poses the whole model at once, and done every frame
			# it doubled the player's own work.
			var want := fposmod(elapsed, dur) if looping and dur > 0.0 else elapsed
			var drift := INF
			if player.is_playing() and CLIP_SHARE.clip_name(player.current_animation) == clip:
				drift = absf(float(player.current_animation_position) - want)
				if looping and dur > 0.0:
					drift = minf(drift, dur - drift)
			if st.held or drift > CUE_DRIFT:
				player.seek(elapsed, true)
			if st.held:
				player.pause()
			elif not player.is_playing():
				player.play(CLIP_SHARE.for_looping(player, clip, looping), 0.0, float(st.speed))
	elif not is_head:
		# A2: the stride rate follows the measured ground speed.
		player.speed_scale = _gait_rate(i, anim, locomotion, st)
	return clip


# The body of entity `i` has stopped: its walk or run holds the pose it is in while it fades out, so
# the feet do not go on over the ground. Godot drops what still fades out when a clip is played again
# without a blend, which would be a jump while the stride itself still fades in: then it is left alone.
func _halt_stride(i: int, player: AnimationPlayer) -> void:
	if player.current_animation != "" and _stride_clock > float(_stride_shown_at.get(i, 0.0)):
		player.play(player.current_animation, 0.0, 0.0)


# Stops or restarts the body and head players of entity `i` (room culling). A stopped player keeps
# its clip and place; module.gd drives it to the core's state on the frame it shows again.
func _set_players_active(i: int, on: bool) -> void:
	for player in [_body_players[i], _head_players[i]]:
		if player != null and is_instance_valid(player):
			(player as AnimationMixer).active = on


# (v15, ADR-0033) Updates staged actor playback from authoritative core state.
func _cut_entity_players(i: int) -> void:
	for player in [_body_players[i], _head_players[i]]:
		if player != null:
			_cut_next[player.get_instance_id()] = true


# Loads the stunt clips of staged entity `i` and drives them. True when a
# stunt clip drives the body (its node then belongs at the area origin).
func _update_staged_animation(i: int) -> bool:
	if i >= _nodes.size() or _nodes[i] == null:
		return false
	var stunt_model := world.entity_staged_stunt_model(i)
	if stunt_model == "":
		return false
	var body_player := _body_players[i]
	if body_player == null:
		# A body that has no clips of its own (the movie-style hologram mod's
		# `DP_HoloDodonna`: every clip is in its stunt model) has no player;
		# its stunt clips need one to place it.
		body_player = _make_stage_player(i)
		if body_player == null:
			return false
	# The variant is converted for the body the node really shows (its armour's), not the
	# descriptor's base model: a variant of another body keys nodes this one lacks, its tracks
	# resolve to nothing and the actor stands at the area origin, out of the shot (an empty
	# bed at the Taris start for a player in clothes).
	var body_model: String = _bodies.shown_model(self, i)
	var stunt_key := body_model + "+" + stunt_model
	var loaded_stunt: String = _stunt_libs_loaded.get(i, "")
	if loaded_stunt != stunt_key:
		var body_glb := world.stunt_model_path(body_model, stunt_model)
		if body_glb != "":
			var body_root: Node = body_player.get_node_or_null(body_player.root_node)
			if body_root == null:
				body_root = _nodes[i]
			var body_lib := _extract_animation_library(body_glb, body_root as Node3D)
			if body_lib != null:
				if body_player.has_animation_library("stunts"):
					body_player.remove_animation_library("stunts")
				body_player.add_animation_library("stunts", body_lib)
		var head_player := _head_players[i]
		if head_player != null:
			var head_model := world.entity_head(i)
			var head_glb := world.stunt_model_path(head_model, stunt_model)
			if head_glb != "":
				var head_root: Node = head_player.get_node_or_null(head_player.root_node)
				if head_root == null:
					head_root = head_player.get_parent()
				var head_lib := _extract_animation_library(head_glb, head_root as Node3D)
				if head_lib != null:
					if head_player.has_animation_library("stunts"):
						head_player.remove_animation_library("stunts")
					head_player.add_animation_library("stunts", head_lib)
			elif head_player.has_animation_library("stunts"):
				head_player.remove_animation_library("stunts")
		_stunt_libs_loaded[i] = stunt_key

	var clip := world.entity_staged_clip(i)
	var anim_name := "stunts/" + clip
	if clip == "" or not body_player.has_animation(anim_name):
		# No stunt clip to play (yet): the actor stays where the core has it,
		# in its own clip.
		return false
	if not _stunt_rest.has(i):
		_stunt_rest[i] = _rest_of(i)
	var elapsed := world.entity_staged_elapsed_seconds(i)
	var looping := world.entity_staged_looping(i)
	_drive_staged(body_player, anim_name, elapsed, looping, "staging: actor entity=%d clip=%s" % [i, clip])
	_note_hands_clip(i, clip)
	var body_root: Node3D = _bodies._roots.get(i, null)
	if body_root != null:
		var length: float = body_player.get_animation(anim_name).length
		var at := fposmod(elapsed, length) if looping and length > 0.0 else minf(elapsed, length)
		_reach_actors.append({"key": i, "body": body_root, "stunt": stunt_model, "clip": clip, "time": at})
	var head := _head_players[i]
	if head != null:
		_drive_staged(head, anim_name, elapsed, looping, "")
	return true


# An AnimationPlayer for the body of entity `i`, whose model has none, rooted at the body model
# (the stunt library is added to it); null when the entity shows no body model.
func _make_stage_player(i: int) -> AnimationPlayer:
	var root: Node3D = _body_models.get(i, null)
	if root == null or not is_instance_valid(root):
		return null
	var player := AnimationPlayer.new()
	player.name = "StagePlayer"
	root.add_child(player)
	player.root_node = player.get_path_to(root)
	_body_players[i] = player
	return player


# The transforms of the nodes the body and head players of entity `i` animate (`_stunt_rest`).
func _rest_of(i: int) -> Array:
	var kept: Array = []
	for player in [_body_players[i], _head_players[i]]:
		if player == null:
			continue
		var root := (player as AnimationPlayer).get_node_or_null((player as AnimationPlayer).root_node) as Node3D
		if root == null:
			continue
		kept.append([root, root.transform])
		for c in root.find_children("*", "Node3D", true, false):
			kept.append([c, (c as Node3D).transform])
	return kept


# Puts back what `_rest_of` kept for entity `i` and the bones of its skeletons at rest, when a stunt
# clip stops driving it.
func _restore_stunt_rest(i: int) -> void:
	var kept: Array = _stunt_rest.get(i, [])
	_stunt_rest.erase(i)
	for pair in kept:
		var n: Variant = pair[0]
		if is_instance_valid(n):
			(n as Node3D).transform = pair[1]
			if n is Skeleton3D:
				(n as Skeleton3D).reset_bone_poses()


# One player of a staged actor: a different clip crossfades in over its MDL
# transition (A1) from whatever the actor was doing; the core's elapsed time
# is sought every frame.
func _drive_staged(player: AnimationPlayer, anim_name: String, elapsed: float, looping: bool, announce: String) -> void:
	if not player.has_animation(anim_name):
		if player.is_playing():
			player.stop()
		return
	var anim: Animation = player.get_animation(anim_name)
	if anim == null:
		return
	CREATURE_MODEL.set_looping(anim, looping)
	var dur := anim.length
	var fresh := player.assigned_animation != anim_name
	if fresh or not player.is_playing():
		if fresh and announce != "":
			print(announce)
		player.play(anim_name, _blend_into(player, anim_name) if fresh else 0.0)
	if not looping and elapsed >= dur:
		player.seek(dur, true)
		player.pause()
	else:
		player.seek(elapsed, true)
		if not player.is_playing():
			player.play(anim_name, 0.0)


func _play_animation_cue(i: int) -> void:
	_update_entity_animation(i)


func _update_path() -> void:
	_path_mesh.clear_surfaces()
	if not _path_node.visible:
		return
	var player := _focus()
	var points := world.path_points(player)
	if points.is_empty():
		return
	_path_mesh.surface_begin(Mesh.PRIMITIVE_LINE_STRIP)
	_path_mesh.surface_set_color(Color(1.0, 0.9, 0.1))
	_path_mesh.surface_add_vertex(world.interpolated_position(player) + Vector3(0.0, 0.1, 0.0))
	for p in points:
		_path_mesh.surface_set_color(Color(1.0, 0.9, 0.1))
		_path_mesh.surface_add_vertex(p + Vector3(0.0, 0.1, 0.0))
	_path_mesh.surface_end()


# The leader's place in metres, x/y.
func _leader_xy(i: int) -> Vector2:
	var p: PackedInt64Array = world.position_mm(i)
	if p.size() < 2:
		return Vector2.ZERO
	return Vector2(float(p[0]), float(p[1])) / 1000.0


# Content takes the camera: keep the orbit camera and where the leader stands. A chain
# (the next conversation starts inside the handover time) keeps the first record.
func _remember_orbit(i: int) -> void:
	if _behind_left > 0.0 and not _orbit_saved.is_empty():
		return
	_orbit_saved = {"yaw": _yaw, "pitch": _pitch, "distance": _distance, "leader": i, "at": _leader_xy(i)}


# Content gives the camera back (see _process).
func _release_camera(i: int) -> void:
	_behind_left = world.facing_handover_seconds()
	var near := false
	if not _orbit_saved.is_empty() and int(_orbit_saved["leader"]) == i:
		near = _leader_xy(i).distance_to(_orbit_saved["at"]) <= world.facing_restore_radius_m()
	if near:
		_yaw = _orbit_saved["yaw"]
		_pitch = _orbit_saved["pitch"]
		_distance = _orbit_saved["distance"]
		_behind_left = 0.0
		return
	_orbit_saved = {}
	_camera_behind(i)
	_behind_yaw = _yaw
	_behind_at = _leader_xy(i)


# While the core may still turn the leader back, keep the camera behind it. The player's
# or a script's turn of the camera, or a walk of the leader, ends the following.
func _follow_behind(i: int) -> void:
	if not is_equal_approx(_yaw, _behind_yaw) or _leader_xy(i).distance_to(_behind_at) > 0.1:
		_behind_left = 0.0
		return
	_yaw = world.entity_yaw(i)
	_behind_yaw = _yaw


# Takes the area's camera style as the default framing and puts the orbit camera in it (owner
# decision camera_style.gd). Yaw is not touched. Called when an area is entered; a
# leader switch never calls it (it keeps yaw, pitch and distance). An area whose ARE names no
# usable row keeps the BEHIND_ framing, and says so in the stats.
func _apply_area_camera_style() -> void:
	var framing: Dictionary = CAMERA_STYLE.framing(world.area_camera_style())
	if framing.is_empty():
		_default_pitch = BEHIND_PITCH
		_default_distance = BEHIND_DISTANCE
		_camera_style_stats["fallback"] += 1
	else:
		_default_pitch = float(framing["pitch"])
		_default_distance = float(framing["distance"])
		_camera_style_stats["styled"] += 1
		if bool(framing["clamped"]):
			_camera_style_stats["clamped"] += 1
	_default_fov = CAMERA_STYLE.field_of_view(world.area_camera_style())
	_lowest_pitch = CAMERA_STYLE.lowest_pitch(world.area_camera_style(), _default_pitch)
	_pitch = _default_pitch
	_distance = _default_distance


# Puts the orbit camera behind entity `i` (the yaw of its facing), low enough
# to see along a corridor, and no further away than BEHIND_DISTANCE.
func _camera_behind(i: int) -> void:
	_yaw = world.entity_yaw(i)
	_pitch = _default_pitch
	_distance = minf(_distance, _default_distance)


func _update_camera() -> void:
	var head: Vector3 = world.interpolated_position(_focus()) + Vector3(0.0, 1.2, 0.0)
	var target := head
	var shoulder: float = _control.shoulder if _control != null else 0.0
	if shoulder > 0.0:
		var right := Vector3(cos(_yaw), 0.0, -sin(_yaw))
		var offset := (right * SHOULDER_SIDE + Vector3.UP * SHOULDER_UP) * shoulder
		target += offset * _shoulder_room(target, offset)
	if _control != null and not _control.planning and not _control.soft_targeting() and _pitch > -0.1:
		# Back from the Action tilt to the Classic range.
		_pitch = move_toward(_pitch, -0.1, get_process_delta_time())
	var dir := Vector3(cos(_pitch) * sin(_yaw), -sin(_pitch), cos(_pitch) * cos(_yaw))
	var used := _camera_clearance(head, target, dir, CAMERA_STYLE.reach(_distance, _pitch, _lowest_pitch))
	camera.look_at_from_position(target + dir * used, target, Vector3.UP)
	# A conversation's shot leaves its field of view behind. A minigame has its own (minigame_view.gd).
	if _minigame == null or not _minigame.active():
		camera.fov = _default_fov


# The share (0 to 1) of the shoulder offset `offset` from `head` that is clear of room walls and
# doors, so a leader against a wall does not put the camera's aim inside it.
func _shoulder_room(head: Vector3, offset: Vector3) -> float:
	var space := get_world_3d().direct_space_state
	var length := offset.length()
	if space == null or length <= 0.0:
		return 1.0
	var end := head + offset * 1.4
	var query := PhysicsRayQueryParameters3D.create(head, end, _camera_mask(space, head, head, end))
	var hit := space.intersect_ray(query)
	if hit.is_empty():
		return 1.0
	return clampf((((hit["position"] as Vector3) - head).length() - 0.2) / length, 0.0, 1.0)


# ---- control system: Mouse look and Cursor, and the gamepad (control_style.gd, gamepad.gd) ----

func _build_controls() -> void:
	_control = CONTROL_STYLE.new()
	_control.name = "ControlStyle"
	add_child(_control)
	_gamepad = GAMEPAD.new()
	_gamepad.name = "Gamepad"
	_gamepad.world = world
	_gamepad.control = _control
	_gamepad.act = Callable(self, "_pad_act")
	_gamepad.turn = Callable(self, "_turn_camera")
	_gamepad.may_move = Callable(self, "_pad_may_move")
	_gamepad.in_dialogue = Callable(world, "dialogue_active")
	_gamepad.cancel_wanted = Callable(self, "_pad_cancel_wanted")
	if "open_hub" in _gamepad:
		_gamepad.open_hub = Callable(self, "_pad_open_hub")
	if "recentre" in _gamepad:
		_gamepad.recentre = Callable(self, "_pad_recentre")
	add_child(_gamepad)
	_wire_gamepad_refs()


# The gamepad's hooks to the panels that are rebuilt with the world: the actions panel and the combat HUD.
func _wire_gamepad_refs() -> void:
	if _gamepad == null:
		return
	if "actions" in _gamepad:
		_gamepad.actions = _actions
	if "hud" in _gamepad:
		_gamepad.hud = _combat_hud


# Start on the pad: the hub opens on its last tab (or closes). Where no screen may open, nothing happens.
func _pad_open_hub() -> void:
	if _hub == null or not loaded:
		return
	if _hub.is_open():
		_hub.close()
		return
	if _menu_open() or not _can_open_party_screen():
		return
	_hub.open()


# R3 on the pad: the camera goes back behind the leader.
func _pad_recentre() -> void:
	if loaded and not world.camera_is_content():
		_camera_behind(_focus())


# Whether the world view has the screen: no menu, panel, conversation, cutscene, tutorial window,
# minigame or cutscene skip. Mouse look captures the mouse only then.
func _world_view_allowed() -> bool:
	if not loaded or _hud_blocked():
		return false
	if _presentation != null and _presentation.tutorial_window != null and _presentation.tutorial_window.is_open():
		return false
	if _minigame != null and _minigame.active():
		return false
	return _skip == null or not _skip.is_skipping()


# Transfer the reticle's enemy before moving to the HUD clears the soft target.
func _update_controls(delta: float) -> void:
	var was_planning: bool = _control.planning
	var aimed_at: int = _control.target
	_control.update(_world_view_allowed(), delta, world.tactical_pause())
	if _control.planning and not was_planning:
		_orbiting = false
		if _combat_hud != null and aimed_at >= 0 and world.is_attackable(aimed_at):
			_combat_hud.selected = aimed_at


# Whether the soft target replaces the cursor this frame.
func _soft_on() -> bool:
	return _control != null and _control.soft_targeting()


# Turns the orbit camera by (yaw, pitch) radians (mouse look and the right stick).
func _turn_camera(turn: Vector2) -> void:
	if world.camera_is_content():
		return
	_yaw += turn.x
	# The screen centre may point at the floor before the leader's feet (CAMERA_STYLE.reach).
	var lowest := CAMERA_STYLE.MIN_PITCH if _soft_on() else minf(_lowest_pitch, _pitch)
	_pitch = clampf(_pitch + turn.y, lowest, SOFT_PITCH_UP if _soft_on() else -0.1)


# The soft target's candidates this frame (soft_target.gd rows): every entity the core offers an
# affordance for, drawn in front of the camera near the screen centre, within reach and not
# behind a wall. A follower nearer the camera than the leader is left out, as for a click.
func _soft_candidates() -> Array:
	var rows := []
	var focus := _focus()
	var size := get_viewport().get_visible_rect().size
	if size.y <= 0.0:
		return rows
	var centre := size * 0.5
	var leader_at := world.interpolated_position(focus)
	var cam := camera.global_position
	var forward := -camera.global_transform.basis.z
	var near_depth := (_pick_centre(focus) - cam).dot(forward) - PICK_NEAR_MARGIN
	var followers := _followers()
	for i in _nodes.size():
		if i == focus or not pickable(i) or not world.is_affordance(i) or _looked_through(i):
			continue
		var kind := _kind_of(i)
		var at := world.interpolated_position(i)
		var dist := at.distance_to(leader_at)
		if dist > SOFT_TARGET_REACH:
			continue
		var point := at + Vector3(0.0, (PICK_SPHERES[kind] as Vector2).y, 0.0)
		if followers.has(i) and (point - cam).dot(forward) < near_depth:
			continue
		if camera.is_position_behind(point):
			continue
		var screen := camera.unproject_position(point)
		if not Rect2(Vector2.ZERO, size).has_point(screen):
			continue
		var off := (screen - centre).length() / size.y
		if off > SOFT_TARGET_KEEP_OFF:
			continue
		# Behind a room wall or a closed door: not a target (a door's own collision is where it is drawn).
		var to := point - cam
		if _pick_wall_distance(cam, to.normalized()) < to.length() - (1.0 if kind == "door" else 0.2):
			continue
		# Hidden by the leader's (or a party member's) own body: not a target (without it,
		# a box behind the leader was outlined across him).
		if _party_covers(point, i):
			continue
		rows.append({"index": i, "off": off, "dist": dist, "hostile": world.is_attackable(i)})
	return rows


# Whether a party member's body (the leader or a follower, other than `except`) stands between
# the camera and `point`. A hit in the margin of a member's click box leaves the point visible.
func _party_covers(point: Vector3, except := -1) -> bool:
	var cam := camera.global_position
	var to := point - cam
	var length := to.length()
	if length <= 0.0:
		return false
	var direction := to / length
	var members: Array = [_focus()]
	members.append_array(_followers().keys())
	for m in members:
		var j := int(m)
		if j < 0 or j == except or j >= _nodes.size() or not world.entity_alive(j) or _looked_through(j):
			continue
		var t := _pick_distance(j, cam, direction)
		if t < 0.0 or t >= length - SOFT_COVER_MARGIN:
			continue
		var body_t := _pick_body_distance(j, t, cam, direction)
		if body_t >= 0.0 and body_t < length - SOFT_COVER_MARGIN:
			return true
	return false


# How far in front of a point a party body must be to hide it (metres): a member standing right at
# the object does not hide it.
const SOFT_COVER_MARGIN := 0.3


const SOFT_TARGET := preload("res://scripts/soft_target.gd")
const SOFT_TARGET_REACH := SOFT_TARGET.REACH_HOSTILE
const SOFT_TARGET_KEEP_OFF := SOFT_TARGET.LOCK_KEEP_OFF


# This frame's soft target: what the exact centre ray picks if the core offers something for it,
# else the best candidate near the centre (soft_target.gd).
func _soft_target_now() -> int:
	var centre := get_viewport().get_visible_rect().size * 0.5
	var hit := pick_entity(centre)
	if hit >= 0 and (not world.is_affordance(hit)
			or world.interpolated_position(hit).distance_to(world.interpolated_position(_focus())) > SOFT_TARGET_REACH):
		hit = -1
	# The ray tests the visible hit point. The cone's approximate aim point can be hidden
	# or offscreen even when the reticle is on the object.
	if hit >= 0:
		var origin := camera.project_ray_origin(centre)
		var direction := camera.project_ray_normal(centre)
		var t := _pick_distance(hit, origin, direction)
		if t >= 0.0 and _party_covers(origin + direction * t, hit):
			hit = -1
	var t: int = _control.choose(_soft_candidates(), hit)
	_control.target_hostile = t >= 0 and world.is_attackable(t)
	return t


# After a next/previous target key: the soft target stays on the selected enemy until the camera
# turns away.
func _lock_soft_target() -> void:
	if _soft_on() and _combat_hud != null and _combat_hud.selected >= 0:
		_control.lock(_combat_hud.selected)
		_hovered = _combat_hud.selected


# The gamepad's A: the click on the soft target.
func _pad_act() -> void:
	if _soft_on():
		click_entity(get_viewport().get_visible_rect().size * 0.5)


func _pad_may_move() -> bool:
	return loaded and not _screen_over_world() and not world.dialogue_active() and not world.input_suspended() \
		and not (_minigame != null and _minigame.active())


# Whether the gamepad's B means Esc: a panel or an aim is open.
func _pad_cancel_wanted() -> bool:
	return _screen_over_world() or (_actions != null and _actions.armed())


# Whether the wheel may zoom the game camera: not while a screen or panel is open, and not with the
# pointer on a control that takes the mouse (a list at its end passes the wheel on).
func _wheel_zooms() -> bool:
	if _screen_over_world() or world.dialogue_active() or (_control != null and _control.planning):
		return false
	var hovered := get_viewport().gui_get_hovered_control()
	return hovered == null or hovered.mouse_filter == Control.MOUSE_FILTER_IGNORE


func _unhandled_input(event: InputEvent) -> void:
	if not loaded:
		return
	# Esc twice skips a skippable cutscene (the prompt, then the skip). While
	# a skip is under way every other input is ignored (a release still reaches the Rust
	# adapter, so no key stays held). A conversation that cannot be skipped leaves Esc to
	# the menus below.
	# An open conversation history closes on Esc before Esc means a skip.
	var screen := _conversation_screen()
	if KEYMAP.pressed(event, KEYMAP.SKIP_CUTSCENE) and screen != null and screen.handle_key(event):
		get_viewport().set_input_as_handled()
		return
	if KEYMAP.pressed(event, KEYMAP.SKIP_CUTSCENE) and not _menu_open() and _skip.handle_escape():
		get_viewport().set_input_as_handled()
		return
	if _skip.is_skipping():
		if event is InputEventKey and not event.pressed:
			var let_go := KEYMAP.movement_action(event)
			if let_go != &"":
				world.input_action(let_go, false)
		get_viewport().set_input_as_handled()
		return
	if _saves.handle(event, self, world, profile):
		get_viewport().set_input_as_handled()
		return
	# Esc reaches here only when no panel took it (an open panel closes first, in its
	# own _unhandled_key_input; so do the pause menu, the log and the death screen).
	if KEYMAP.pressed(event, KEYMAP.CLOSE_PANEL):
		if _actions.powers_visible():
			_actions.toggle_powers()
		elif not _menu_open():
			# With a pad Start opens the hub; the keyboard's Esc opens the pause menu as before.
			if PAD_HUB.using_pad():
				_pad_open_hub()
			if not _menu_open():
				_pause.open()
		get_viewport().set_input_as_handled()
		return
	# While a menu is open the world does not react. A release still reaches the Rust
	# adapter, so no key stays held.
	if _menu_open():
		if event is InputEventKey and not event.pressed:
			var released := KEYMAP.movement_action(event)
			if released != &"":
				world.input_action(released, false)
		return
	# An open store takes the left click: the world does not react behind its panel.
	if (world.store_open() or world.upgrade_screen_open() or world.swoop_screen_open()) and event is InputEventMouseButton and event.button_index == MOUSE_BUTTON_LEFT:
		return
	# An open Pazaak match takes the left click too (the core refuses world commands).
	if world.pazaak_open() and event is InputEventMouseButton and event.button_index == MOUSE_BUTTON_LEFT:
		return
	if event is InputEventMouseButton:
		if event.button_index == MOUSE_BUTTON_LEFT and event.pressed:
			# With the debug toggle (Ctrl+5) on, a click is the debug floor
			# click-to-move, unchanged. Otherwise a click on an entity is
			# the Classic object click: Interact of the leader (ADR-0020).
			# With the soft target on (Mouse look, a gamepad) the click is at the screen centre.
			var at: Vector2 = POINTER.position(get_viewport()) if _soft_on() else event.position
			if debug_click_move:
				debug_click_move_to(at)
			else:
				click_entity(at)
		elif event.button_index == MOUSE_BUTTON_RIGHT:
			# The mouse already turns the camera in Mouse look: the right button does not orbit.
			_orbiting = event.pressed and not world.camera_is_content() and not (_control != null and (_control.captured or _control.planning))
		elif event.button_index == MOUSE_BUTTON_WHEEL_UP and event.pressed and not world.camera_is_content() and _wheel_zooms():
			_distance = maxf(minf(2.0, _default_distance), _distance * 0.9)
		elif event.button_index == MOUSE_BUTTON_WHEEL_DOWN and event.pressed and not world.camera_is_content() and _wheel_zooms():
			_distance = minf(CAMERA_STYLE.farthest(_default_distance), _distance * 1.1)
	elif event is InputEventMouseMotion and _control != null and _control.captured:
		# Mouse look: the mouse turns the camera; the soft target follows the screen centre (_update_hover).
		_turn_camera(_control.look(event.relative))
	elif event is InputEventMouseMotion and _orbiting and not world.camera_is_content():
		_yaw -= event.relative.x * 0.01
		_pitch = clampf(_pitch - event.relative.y * 0.01, minf(_lowest_pitch, _pitch), -0.1)
	elif event is InputEventMouseMotion and _soft_on():
		pass
	elif event is InputEventMouseMotion:
		_hover_pinned = false
		_hovered = pick_entity(event.position)
	elif event is InputEventKey and not event.echo:
		# In a conversation the digit keys answer and Enter/Space skip or
		# continue; the world does not react (the Rust adapter still tracks key
		# releases, so a held key cannot stick).
		if world.dialogue_active() and event.pressed and _dialogue_key(event):
			get_viewport().set_input_as_handled()
			return
		# A real minigame session takes the movement keys (minigame_view.gd reads its own).
		if _minigame != null and _minigame.active() and KEYMAP.movement_action(event) != &"":
			return
		# Press and release of a movement action go to the Rust adapter, which holds
		# which are down; the key map says which key is which (keymap.gd).
		var move := KEYMAP.movement_action(event)
		if move != &"":
			world.input_action(move, event.pressed)
			return
		if not event.pressed:
			return
		# The debug toggles and the tactical pause are off while a conversation, the
		# party selection screen or a store is up (the digit keys are the replies).
		if world.dialogue_active() or world.party_screen_open() or world.galaxy_map_open() or world.store_open() or world.upgrade_screen_open() or world.swoop_screen_open():
			return
		if world.pazaak_open():
			return
		# The control style's keys: Caps Lock shows or hides the cursor (Mouse look), F11 switches the system.
		if KEYMAP.pressed(event, KEYMAP.FREE_CURSOR) and _control != null:
			_control.toggle_cursor()
			get_viewport().set_input_as_handled()
			return
		if KEYMAP.pressed(event, KEYMAP.SWITCH_CONTROL_STYLE) and _control != null:
			var style_name: String = _control.switch_style()
			if _actions != null:
				_actions.notify(style_name)
			get_viewport().set_input_as_handled()
			return
		# The combat HUD's keys: the action bar, targets, orders, quick items (ADR-0047).
		var target_key := KEYMAP.pressed(event, KEYMAP.NEXT_TARGET) or KEYMAP.pressed(event, KEYMAP.PREV_TARGET)
		if _combat_hud != null and _combat_hud.handle_key(event):
			if target_key:
				_lock_soft_target()
			get_viewport().set_input_as_handled()
			return
		# The player screens: the sheet and the journal open only when
		# nothing else is open; each closes itself on its key or Esc.
		if KEYMAP.pressed(event, KEYMAP.OPEN_BAR_PICKER):
			_open_bar_picker()
			return
		if KEYMAP.pressed(event, KEYMAP.OPEN_MAP):
			if _can_open_screen():
				_map_panel.open()
			return
		if KEYMAP.pressed(event, KEYMAP.OPEN_PARTY):
			# Manage mode: the stances and the character sheets, in combat too; never the selection itself.
			if _can_open_party_screen():
				_party.open_manage()
			return
		if KEYMAP.pressed(event, KEYMAP.OPEN_CHARACTER) or KEYMAP.pressed(event, KEYMAP.OPEN_JOURNAL):
			if _can_open_screen():
				if KEYMAP.pressed(event, KEYMAP.OPEN_CHARACTER):
					_sheet.open()
				else:
					_journal.open()
			return
		if KEYMAP.pressed(event, KEYMAP.TACTICAL_PAUSE):
			# A flag in the stepper (a windowed scene holds the clock, a headless run
			# does not); queued commands are applied without time while it is on.
			world.set_tactical_pause(not world.tactical_pause())
			if _control != null:
				_update_controls(0.0)
			get_viewport().set_input_as_handled()
		elif KEYMAP.pressed(event, KEYMAP.NEXT_PARTY_MEMBER):
			# Take control of the next party member; the core decides.
			world.cycle_leader()
		elif KEYMAP.pressed(event, KEYMAP.OPEN_INVENTORY):
			_inventory.toggle_inventory()
		elif KEYMAP.pressed(event, KEYMAP.OPEN_ABILITIES):
			_actions.toggle_powers()
		elif KEYMAP.pressed(event, KEYMAP.OPEN_LOG):
			if not (_inventory.inventory_visible() or _inventory.container_visible() or _actions.powers_visible() or _actions.choice_visible()):
				_log.open()
		elif KEYMAP.pressed(event, KEYMAP.DEBUG_WALKMESH):
			_walkmesh_node.visible = not _walkmesh_node.visible
		elif KEYMAP.pressed(event, KEYMAP.DEBUG_TRIGGERS):
			_polygon_node.visible = not _polygon_node.visible
		elif KEYMAP.pressed(event, KEYMAP.DEBUG_LABELS):
			_labels_visible = not _labels_visible
			for j in _labels.size():
				if not world.entity_is_staged(j):
					_set_tag_visible(j, _labels_visible)
		elif KEYMAP.pressed(event, KEYMAP.DEBUG_PATH):
			_path_node.visible = not _path_node.visible
		elif KEYMAP.pressed(event, KEYMAP.DEBUG_CLICK_MOVE):
			debug_click_move = not debug_click_move
		elif KEYMAP.pressed(event, KEYMAP.DEBUG_MARKERS):
			_markers_visible = not _markers_visible
			_content_camera.markers_allowed = _markers_visible
			for marker in get_tree().get_nodes_in_group("entity_markers"):
				if marker is Node3D:
					(marker as Node3D).visible = _markers_visible
		elif KEYMAP.pressed(event, KEYMAP.DEBUG_DAMAGE_NUMBERS):
			_combat_fx.set_damage_numbers(not _combat_fx.damage_numbers)
		elif KEYMAP.pressed(event, KEYMAP.DEBUG_EMITTER_SPRITES):
			_model_sprites = not _model_sprites
			EMITTERS.set_sprites_visible(get_tree(), _model_sprites)
			_update_emitters(0.0)
		elif KEYMAP.pressed(event, KEYMAP.DEBUG_LIGHTING_MODE):
			lighting.toggle_mode()
		elif KEYMAP.pressed(event, KEYMAP.DEBUG_LIGHTING_FX):
			lighting.cycle_fx()
		elif KEYMAP.pressed(event, KEYMAP.DEBUG_TRACKS):
			MESH_FX.tracks_enabled = not MESH_FX.tracks_enabled
		elif KEYMAP.pressed(event, KEYMAP.DEBUG_DANGLY):
			_dangly.toggle(get_tree())
		elif KEYMAP.pressed(event, KEYMAP.DEBUG_SURFACES):
			lighting.toggle_surfaces()
		elif KEYMAP.pressed(event, KEYMAP.DEBUG_TEXT):
			_hud_text_visible = not _hud_text_visible
			label.visible = _hud_text_visible


# Builds the pause menu, the death screen and the message log (after the panels:
# each holds the clock through the same flag the inventory panel resets in its
# setup). `loaded` is a restored save: rebuild the scene as after a quick-load.
func _build_menus() -> void:
	if _skip != null:
		_skip.free_layer()
	_skip = CUTSCENE_SKIP.new()
	_skip.setup(world, self)
	_pause = PAUSE_MENU.new()
	_pause.setup(world, profile)
	_pause.load_begun.connect(_begin_load)
	_pause.load_failed.connect(_drop_loading_cover)
	_pause.loaded.connect(_after_restore)
	_pause.quit_requested.connect(get_tree().quit)
	_pause.menu_requested.connect(_return_to_menu)
	add_child(_pause)
	_death = DEATH_SCREEN.new()
	_death.setup(world, profile)
	_death.load_begun.connect(_begin_load)
	_death.load_failed.connect(_drop_loading_cover)
	_death.loaded.connect(_after_restore)
	_death.quit_requested.connect(get_tree().quit)
	_death.menu_requested.connect(_return_to_menu)
	add_child(_death)
	_ending = ENDING_SCREEN.new()
	_ending.setup(world)
	_ending.quit_requested.connect(get_tree().quit)
	_ending.menu_requested.connect(_return_to_menu)
	add_child(_ending)
	_log = MESSAGE_LOG.new()
	_log.setup(world)
	add_child(_log)
	_sheet = CHARACTER_SHEET.new()
	_sheet.setup(world, Callable(self, "_can_open_screen"))
	_sheet.level_up_requested.connect(_open_level_up)
	add_child(_sheet)
	_levelup = LEVEL_UP_SCREEN.new()
	_levelup.setup(world)
	_levelup.closed.connect(_after_level_up)
	add_child(_levelup)
	_journal = JOURNAL_PANEL.new()
	_journal.setup(world)
	add_child(_journal)
	_map_panel = MAP_PANEL.new()
	_map_panel.setup(world)
	add_child(_map_panel)
	_mini_map = MINI_MAP.new()
	_mini_map.setup(world)
	add_child(_mini_map)
	_picker = BAR_PICKER.new()
	_picker.setup(world, Callable(self, "_hud_of"))
	add_child(_picker)
	_form_picker = FORM_PICKER.new()
	_form_picker.setup(world)
	_form_picker.on_closed = Callable(self, "_wake_hud")
	add_child(_form_picker)
	_build_hub()


# (ADR-0031 amendment 34) A save load builds the modules visited earlier after it; when that build
# fails (their content differs from the save's), the run can neither save nor go back to one of
# them, so it ends: back to the title with the choice to bring the save forward (save_forward.gd).
# A headless run has nobody to choose and quits with the reason. True once it has ended.
func _check_kept_failure() -> bool:
	if _kept_failure_handled or not world.has_method("kept_failure"):
		return _kept_failure_handled
	var failure: Dictionary = world.kept_failure()
	if failure.is_empty():
		return false
	_kept_failure_handled = true
	if DisplayServer.get_name() == "headless":
		printerr("kept modules failed after the load: %s" % String(failure.get("reason", "")))
		get_tree().quit(4)
		return true
	SAVE_FORWARD.after_kept_failure(self, world, profile, failure, func() -> void: LAUNCH.back_to_title(get_tree()))
	return true


# "Main menu" of the pause menu or the death screen: the title scene replaces this one, and
# the world is freed with it (launch.gd). Unsaved progress is lost; the prompt said so.
func _return_to_menu() -> void:
	LAUNCH.back_to_title(get_tree())


# Whether the pause menu, the death screen, the message log or a player screen (the
# sheet, the wizard, the journal) is open: the world is held and takes no key or click.
func _menu_open() -> bool:
	return (_movies != null and _movies.is_playing()) or (_pause != null and _pause.is_open()) or (_hub != null and _hub.is_open()) or (_death != null and _death.is_shown()) or (_ending != null and _ending.is_shown()) or (_log != null and _log.is_open()) \
		or (_sheet != null and _sheet.is_open()) or (_levelup != null and _levelup.is_open()) or (_journal != null and _journal.is_open()) \
		or (_map_panel != null and _map_panel.is_open()) or (_picker != null and _picker.is_open()) or (_form_picker != null and _form_picker.is_open()) \
		or (_party != null and _party.manage_open())


# The hub's tabs (pad_hub.gd): each screen through the calls its key uses. The hub ends when none of them is up.
func _build_hub() -> void:
	_hub = PAD_HUB.new()
	var tab := func(id: String, label: String, node: Object, is_open: Callable, open: Callable, close: Callable) -> Dictionary:
		return {"id": id, "label": label, "node": node, "is_open": is_open, "open": open, "close": close}
	_hub.setup([
		tab.call("inventory", "Inventory", _inventory, func() -> bool: return _inventory.is_open(),
				func() -> bool:
					_inventory.open_inventory()
					return _inventory.is_open(),
				func() -> void: _inventory.close_inventory()),
		tab.call("character", "Character", _sheet, func() -> bool: return _sheet.is_open(),
				func() -> bool: return _sheet.open(), func() -> void: _sheet.close()),
		tab.call("abilities", "Abilities", _actions, func() -> bool: return _actions.powers_wanted(),
				func() -> bool:
					if not _actions.powers_wanted():
						_actions.toggle_powers()
					return _actions.powers_wanted(),
				func() -> void:
					if _actions.powers_wanted():
						_actions.toggle_powers()),
		tab.call("journal", "Journal", _journal, func() -> bool: return _journal.is_open(),
				func() -> bool: return _journal.open(), func() -> void: _journal.close()),
		tab.call("map", "Map", _map_panel, func() -> bool: return _map_panel.is_open(),
				func() -> bool: return _map_panel.open(), func() -> void: _map_panel.close()),
		tab.call("party", "Party", _party, func() -> bool: return _party.manage_open(),
				func() -> bool: return _party.open_manage(), func() -> void: _party.close_manage()),
		tab.call("log", "Log", _log, func() -> bool: return _log.is_open(),
				func() -> bool:
					_log.open()
					return _log.is_open(),
				func() -> void: _log.close()),
		tab.call("options", "Options", _pause, func() -> bool: return _pause.is_open(),
				func() -> bool:
					_pause.open()
					return _pause.is_open(),
				func() -> void: _pause.close()),
	], Callable(self, "_hub_busy"))
	_hub.last_tab = _hub_last
	_hub.tab_changed.connect(func(index: int) -> void: _hub_last = index)
	add_child(_hub)


# Whether any screen of the hub (or the level-up wizard the sheet leads to) is up.
func _hub_busy() -> bool:
	for t in _hub.tabs:
		if bool(t["is_open"].call()):
			return true
	return _levelup != null and _levelup.is_open()


# The bar picker (Edit on the bar, or its key): opens only where a screen may.
func _open_bar_picker() -> void:
	if _picker != null and _can_open_screen():
		_picker.open()


# The Force form picker (the chip beside the leader's party frame): opens only where a screen may.
func _open_form_picker() -> void:
	if _form_picker != null and _can_open_screen():
		_form_picker.open()


# The bar wakes after a picker closes.
func _wake_hud() -> void:
	if _combat_hud != null:
		_combat_hud.wake()

# The combat HUD (null before the first frame), for the picker.
func _hud_of() -> Object:
	return _combat_hud


# Whether a screen may open now: no menu, panel or conversation is up. The sheet's
# "level up available" mark asks the same.
func _can_open_screen() -> bool:
	return loaded and not _screen_over_world() and not world.dialogue_active()


# Whether the party screen may open in manage mode: where a screen may, and not in a cutscene or a minigame.
func _can_open_party_screen() -> bool:
	return _can_open_screen() and not world.input_suspended() and not world.camera_is_content() and not (_minigame != null and _minigame.active())


# Whether a menu or a panel covers the world.
func _screen_over_world() -> bool:
	if _menu_open() or world.pazaak_open():
		return true
	if _inventory.inventory_visible() or _inventory.container_visible() or _actions.powers_visible() or _actions.choice_visible():
		return true
	return world.party_screen_open() or world.galaxy_map_open() or world.store_open() or world.upgrade_screen_open() or world.swoop_screen_open()


# The sheet's Level up button: the wizard opens for that character; when it cannot,
# the sheet comes back.
func _open_level_up(actor: int) -> void:
	if not _levelup.open(actor):
		_sheet.open(actor)


# The wizard closed (a level taken, cancelled or Esc): the sheet shows the character
# again, with the new numbers.
func _after_level_up(actor: int) -> void:
	_sheet.open(actor)


# Debug-only floor click-to-move: pick the walkmesh under the cursor and ask
# the core to move the player there (a MoveIntent, which is not a player
# gesture: the original has no click-to-move, ADR-0013
# decision 10). Guarded by `debug_click_move`, which is off by default; with
# it off nothing is sent. The core plans the path or rejects the target.
# Returns the command id, or -1 when nothing was sent.
func debug_click_move_to(screen_position: Vector2) -> int:
	if not debug_click_move or world.input_suspended():
		return -1
	var origin := camera.project_ray_origin(screen_position)
	var direction := camera.project_ray_normal(screen_position)
	var hit: Variant = world.pick(origin, direction)
	if hit == null:
		return -1
	return world.move_to(_focus(), hit)


# ---- object click and hover (protocol v7, ADR-0020) ----
# Picking is presentation: a ray from the camera against a box around each live
# creature, door and placeable as it looks now (scripts/pick_halo.gd `posed_box`:
# the bones of a posed body, the bounds of the other meshes), so a corpse that
# lies on the floor is clicked on the floor and an open door where it stands, and
# nothing behind a room wall or a closed door is picked (_pick_wall_distance). An
# entity that shows no mesh falls back to a sphere (PICK_SPHERES: radius and
# height per kind). The click sends Interact for the leader; the core decides
# whether it is legal, walks the leader up and acts. The hovered entity gets a
# halo (`PICK_HALO.set_halo`: an outline around its meshes, a glow on a door) only
# when the core lists it as an available affordance; the frontend never widens
# that set.
const PICK_SPHERES := {
	"creature": Vector2(0.6, 0.9),  # radius, centre height (metres)
	"door": Vector2(1.0, 1.2),
	"placeable": Vector2(0.6, 0.5),
}
# Entities farther than this from the ray (their position to the ray, metres) are
# not boxed at all: the broad phase that keeps the per-frame cost to a few holders.
const PICK_BROAD_RADIUS := 4.0
# How far over a marker (an object with nothing to outline, pick_halo.gd) its hovered name floats.
const HOVER_MARKER_LIFT := 0.45
# A party member (not the leader) whose centre is this much nearer the camera than
# the leader's, along the camera's view, takes no click and no hover: followers trail
# behind the leader, between it and the orbit camera, and took clicks meant for what
# lies past them. The ray goes on to whatever is behind.
# A member beside or ahead of the leader stays clickable; enemies are never skipped.
const PICK_NEAR_MARGIN := 0.5
# The non-leader party members' entity indexes, made once per rendered frame.
var _pick_followers := {}
var _pick_followers_frame := -1


# The index of the pickable entity the ray through `screen_position` picks, or -1, in
# three tiers, each by distance from the camera:
#   1. the nearest body the ray actually meets (a creature's limbs, pick_halo.gd
#      `body_hit_distance`; a door's or placeable's click box is its body);
#   2. else the nearest click box (or fallback sphere) of anything but a follower;
#   3. else the nearest follower's click box.
# A creature's click box is one box round its arms, weapon and padding. In a fight the
# boxes overlap, and ranked by box alone the nearest one, most often a companion's
# between the camera and the enemies, took clicks meant for the enemy under the pointer
# In a fight the party is looked through altogether (_looked_through).
func pick_entity(screen_position: Vector2) -> int:
	if not loaded:
		return -1
	var origin := camera.project_ray_origin(screen_position)
	var direction := camera.project_ray_normal(screen_position)
	# Nothing behind a wall or a closed door is picked: the nearest hit on the
	# rooms' and doors' camera collision bounds the search.
	var wall_t := _pick_wall_distance(origin, direction)
	var best := [-1, -1, -1]
	var best_t := [wall_t, wall_t, wall_t]
	var forward := -camera.global_transform.basis.z
	var near_depth := -INF
	if not world.camera_is_content():
		near_depth = (_pick_centre(_focus()) - camera.global_position).dot(forward) - PICK_NEAR_MARGIN
	var followers := _followers()
	for i in _nodes.size():
		if not pickable(i):
			continue
		var follower := followers.has(i)
		if follower and (_pick_centre(i) - camera.global_position).dot(forward) < near_depth:
			continue
		if _looked_through(i):
			continue
		var t := _pick_distance(i, origin, direction)
		if t < 0.0 or t >= wall_t:
			continue
		var tier := 2 if follower else 1
		if t < best_t[tier]:
			best_t[tier] = t
			best[tier] = i
		var body_t := _pick_body_distance(i, t, origin, direction)
		if body_t >= 0.0 and body_t < best_t[0]:
			best_t[0] = body_t
			best[0] = i
	for pick in best:
		if pick >= 0:
			return pick
	return -1


# Where the ray meets entity `i`'s body itself (tier 1 of `pick_entity`), given `box_t`, where
# it enters its click box: for a character with a body shown, its limbs (or -1 for a miss, a
# click in its box's margin); for anything else, its click box.
func _pick_body_distance(i: int, box_t: float, origin: Vector3, direction: Vector3) -> float:
	if not (_kind_of(i) in ["creature", "player"]):
		return box_t
	var holder: Node3D = _nodes[i] if i < _nodes.size() else null
	if holder == null or not holder.is_inside_tree() or PICK_HALO.surface_meshes(holder).is_empty():
		return box_t
	return PICK_HALO.body_hit_distance(holder, origin, direction)


# Entity `i`'s position as drawn, 1.2 m up (the height the orbit camera aims at).
func _pick_centre(i: int) -> Vector3:
	return world.interpolated_position(i) + Vector3(0.0, 1.2, 0.0)


# The party members other than the leader, as a set of entity indexes.
func _followers() -> Dictionary:
	var frame := Engine.get_process_frames()
	if frame != _pick_followers_frame:
		_pick_followers.clear()
		_pick_followers_frame = frame
		for m in world.party_members():
			if not bool(m["leader"]) and int(m["entity"]) >= 0:
				_pick_followers[int(m["entity"])] = true
	return _pick_followers


# Whether the click, the hover and the soft target look through entity `i`: a party member (the
# leader or a follower) the party cannot attack, while the party is in combat. In a fight a click
# on a member has no use in either game: talk is refused with anyone in the fight, friendly
# powers are cast on the caster and spread from there, and a medpac or shield goes on its user
# only (spells.2da of KotOR I and II). Their bodies took clicks meant
# for the enemy behind them. A member made hostile stays a target, and so do
# all members while a friendly item is armed for one of them.
func _looked_through(i: int) -> bool:
	if i != _focus() and not _followers().has(i):
		return false
	if not _party_fighting() or world.is_attackable(i):
		return false
	return _actions == null or str(_actions.armed_use().get("kind", "")) != "friend_item"


# Whether any party member is in combat (the combat HUD's answer, or the core's rows when there
# is no HUD), once per rendered frame.
func _party_fighting() -> bool:
	if _combat_hud != null:
		return _combat_hud.in_combat()
	var frame := Engine.get_process_frames()
	if frame != _fighting_frame:
		_fighting_frame = frame
		_fighting = false
		for row in world.combat_status():
			_fighting = _fighting or bool(row["in_combat"])
	return _fighting


var _fighting := false
var _fighting_frame := -1


# How far the ray goes before it meets a room wall or a closed door (their camera
# collision, CAMERA_LAYER_ROOM | CAMERA_LAYER_DOOR), or INF. A closed door's own
# click box starts in front of its collision, so the door itself stays pickable.
func _pick_wall_distance(origin: Vector3, direction: Vector3) -> float:
	var space := get_world_3d().direct_space_state
	if space == null:
		return INF
	_update_door_collision()
	var query := PhysicsRayQueryParameters3D.create(origin, origin + direction * camera.far, CAMERA_LAYER_ROOM | CAMERA_LAYER_DOOR)
	var hit := space.intersect_ray(query)
	if hit.is_empty():
		return INF
	return ((hit["position"] as Vector3) - origin).length()


# The distance along the ray at which it enters entity `i`'s click boxes (for an object that
# shows nothing of its own, those of its shape; for a marker, its sphere at the marker), or -1.
func _pick_distance(i: int, origin: Vector3, direction: Vector3) -> float:
	var holder: Node3D = _nodes[i] if i < _nodes.size() else null
	var base: Vector3 = holder.global_position if holder != null and holder.is_inside_tree() else world.interpolated_position(i)
	# Broad phase: well away from the ray, nothing to test (a door or a large
	# placeable is a few metres across, hence the generous radius).
	var to_base := base + Vector3(0.0, 1.0, 0.0) - origin
	var along_base := to_base.dot(direction)
	if along_base < -PICK_BROAD_RADIUS or (to_base - direction * along_base).length() > PICK_BROAD_RADIUS:
		return -1.0
	# The player's own kind has no sphere of its own (it is never clicked); a creature's stands in
	# when the soft target asks whether the party hides something (_party_covers).
	var sphere: Vector2 = PICK_SPHERES.get(_kind_of(i), PICK_SPHERES["creature"])
	var centre := world.interpolated_position(i) + Vector3(0.0, sphere.y, 0.0)
	if holder != null and holder.is_inside_tree():
		var parts := _click_parts(i, holder)
		if not parts.is_empty():
			return PICK_HALO.hit_distance_any(holder, parts, origin, direction)
		var s := _pick_shape(i)
		if String(s.get("kind", "")) == "marker":
			centre = holder.global_transform * (s["anchor"] as Vector3)
	var to_centre := centre - origin
	var along := to_centre.dot(direction)
	if along <= 0.0:
		return -1.0
	return along if (to_centre - direction * along).length() <= sphere.x else -1.0


# The click box of entity `i`, made once per rendered frame: the box of its own meshes, or the
# union of its shape's boxes (`_click_parts` keeps them apart for the ray test).
func _click_box(i: int, holder: Node3D) -> AABB:
	var frame := Engine.get_process_frames()
	if frame != _pick_boxes_frame:
		_pick_boxes.clear()
		_pick_boxes_frame = frame
		_pick_parts.clear()
	if not _pick_boxes.has(i):
		var box := PICK_HALO.posed_box(holder)
		var parts: Array[AABB] = []
		if box.size.x <= 0.0:
			var s := _pick_shape(i)
			if not s.is_empty():
				parts = PICK_HALO.shape_boxes(holder, s)
			for part in parts:
				box = part if box.size.x <= 0.0 else box.merge(part)
		_pick_boxes[i] = box
		_pick_parts[i] = parts
	return _pick_boxes[i]


# The boxes a click on entity `i` is tested against: its click box, or one per adopted mesh.
func _click_parts(i: int, holder: Node3D) -> Array[AABB]:
	var box := _click_box(i, holder)
	var parts: Array[AABB] = _pick_parts.get(i, [] as Array[AABB])
	if parts.is_empty() and box.size.x > 0.0:
		parts = [box]
	return parts


# What entity `i` is made of for its halo, click, name and marker (pick_halo.gd `shape`): asked
# only of a placeable or a door (a creature always shows a body or its debug dot). Empty for
# anything else or without a node.
func _pick_shape(i: int) -> Dictionary:
	var holder: Node3D = _node_at(i)
	if holder == null or not holder.is_inside_tree() or not (world.entity_kind(i) in ["placeable", "door"]):
		return {}
	return PICK_HALO.shape(holder, get_node_or_null("Rooms"), _adoption_bodies(i))


# The holders an object with no mesh of its own may adopt as its geometry (pick_halo.gd
# `resolve_shape`): the entities near it that take no click themselves (a corpse, a placeable the
# core offers nothing for). Empty once its shape is resolved (kept on the holder), or when it
# shows meshes of its own.
func _adoption_bodies(i: int) -> Array:
	var out: Array = []
	var holder: Node3D = _node_at(i)
	if holder == null or holder.has_meta(PICK_HALO.SHAPE_META) or not PICK_HALO.surface_meshes(holder, true).is_empty():
		return out
	var at := holder.global_position
	for k in _nodes.size():
		var other: Node3D = _nodes[k]
		if k == i or other == null or not other.is_inside_tree():
			continue
		if not (world.entity_kind(k) in ["creature", "placeable"]) or pickable(k) or world.entity_hidden(k):
			continue
		if Vector2(other.global_position.x - at.x, other.global_position.z - at.z).length() <= PICK_HALO.ADOPT_BODY_RADIUS:
			out.append(other)
	return out


# Where the hovered name floats for an object that shows nothing of its own: over its shape's
# anchor (the top of the body or fixtures it adopted, or a little over its marker); null for
# anything else (hover_name.gd's own rule).
func _hover_anchor(i: int) -> Variant:
	var holder: Node3D = _node_at(i)
	if holder == null or not holder.is_inside_tree() or not PICK_HALO.surface_meshes(holder).is_empty():
		return null
	var s := _pick_shape(i)
	if s.is_empty():
		return null
	var lift := HOVER_MARKER_LIFT if String(s["kind"]) == "marker" else 0.0
	return holder.global_transform * ((s["anchor"] as Vector3) + Vector3(0.0, lift, 0.0))


# Entity `i`'s kind ("creature", "door" ...), kept from when its node was built.
func _kind_of(i: int) -> String:
	return _kinds[i] if i >= 0 and i < _kinds.size() else String(world.entity_kind(i))


# Whether entity `i` can take a click: a live, unstaged creature, door or
# placeable the core offers an act for. An open door the core offers nothing for (the player never closes
# one) is skipped: its sphere fills the doorway and would take clicks meant for
# creatures beyond it. An open transition door stays pickable.
func pickable(i: int) -> bool:
	if not PICK_SPHERES.has(_kind_of(i)):
		return false
	if not world.entity_alive(i) or world.entity_is_staged(i):
		return false
	# A creature that is not drawn takes no click (ADR-0029 amendment 36).
	if _kind_of(i) == "creature" and world.entity_hidden(i):
		return false
	if _kind_of(i) == "door" and world.entity_open(i) and not world.is_affordance(i):
		return false
	# A placeable the core offers nothing for (static or not useable: a cage, a
	# crate of scenery) takes no click either: its box would take those meant for
	# what stands inside or behind it (the caged prisoner of the Sith base).
	if _kind_of(i) == "placeable" and not world.is_affordance(i):
		return false
	# Nor does a corpse the core offers nothing for: it would take the clicks meant for the
	# remains beside it, the invisible use point that holds its belongings.
	if _kind_of(i) == "creature" and world.entity_dead(i) and not world.is_affordance(i):
		return false
	return true


# The Classic object click: Interact, or Attack on a hostile (the choice is
# the core's affordance, made in CotoroidWorld.interact). Returns the command
# id, or -1 when nothing was picked or the world input is suspended (a
# conversation).
func click_entity(screen_position: Vector2) -> int:
	if world.input_suspended():
		return -1
	# A thrown item skips the creature under the pointer: the floor takes it.
	# With the soft target on, the click means the soft target, not just what lies under the centre.
	if _soft_on() and not _hover_pinned:
		# The soft target is picked only every few frames when the view is still: afresh for a click.
		_hovered = _soft_target_now()
		_hover_picked_msec = Time.get_ticks_msec()
	var picked: int = _control.target if _soft_on() else pick_entity(screen_position)
	var index := -1 if _combat_hud != null and _combat_hud.aims_at_floor() else picked
	if index < 0:
		var for_item: bool = _actions != null and _actions.armed_for_floor()
		var for_trap: bool = _traps != null and _traps.has_traps()
		if for_item or for_trap:
			var floor_point: Variant = world.pick(camera.project_ray_origin(screen_position), camera.project_ray_normal(screen_position))
			if floor_point != null and for_item:
				_actions.on_floor_click(floor_point)
			elif floor_point != null:
				# A click on a detected trap opens its Disarm / Recover menu instead.
				var trap: Dictionary = _traps.trap_at(floor_point)
				if not trap.is_empty() and _actions != null:
					_actions.offer_trap(trap)
		return -1
	var hostile := world.is_attackable(index)
	if _combat_hud != null and hostile:
		_combat_hud.selected = index
	# An armed power or item takes the click as its target, and a locked object
	# offers Security and Bash (protocol v11, ADR-0030).
	var shift := Input.is_key_pressed(KEY_SHIFT)
	if _actions != null and _actions.on_click(index, Input.is_key_pressed(KEY_CTRL), shift):
		return -1
	# Shift+click on an enemy joins the queue behind what the leader is doing.
	if shift and _combat_hud != null and hostile:
		return _combat_hud.commands.attack(index, true)
	# In the planning HUD, a world click selects the enemy for the next order.
	if hostile and _control != null and _control.planning:
		return -1
	return world.interact(index)


# Puts the hover on entity `i` and keeps it there (-1: none) whatever the real
# cursor does, until the next mouse motion. For screenshot runs
# (smoke/lighting_shot.gd --hover=on): the halo shows only if the core lists `i` as
# an affordance.
func hover_entity(i: int) -> void:
	_hovered = i
	_hover_pinned = true


# Whether the halo is on the meshes of entity `i`.
func is_haloed(i: int) -> bool:
	return i >= 0 and i < _nodes.size() and is_instance_valid(_nodes[i]) and _halo_holder == _nodes[i]


# How far a playing cue's clip may drift from the core's elapsed time before it is put back (s).
const CUE_DRIFT := 0.05


# A still view's hover is picked again this often (ms).
const HOVER_REPICK_MSEC := 100
# A camera move or turn beyond these picks again at once (metres, and the cosine between the old
# and new view directions).
const HOVER_REPICK_MOVE := 0.25
const HOVER_REPICK_TURN_COS := 0.9995


# Whether the hover is due to be picked again for the pointer at `mouse`, and if so notes this pick.
func _hover_due(mouse: Vector2) -> bool:
	var now := Time.get_ticks_msec()
	var view := camera.global_transform
	var due := now - _hover_picked_msec >= HOVER_REPICK_MSEC or mouse != _hover_mouse
	if not due:
		due = view.origin.distance_to(_hover_camera.origin) > HOVER_REPICK_MOVE \
			or (-view.basis.z).dot(-_hover_camera.basis.z) < HOVER_REPICK_TURN_COS
	if due:
		_hover_picked_msec = now
		_hover_camera = view
		_hover_mouse = mouse
	return due


func _update_hover() -> void:
	# The picture under a still cursor changes when something moves or falls, so
	# pick again every frame; not in a headless run (no mouse), not while the
	# orbit drag has the cursor, and not when the hover was set by hand.
	# A pick walks every entity, so a still view is picked again every HOVER_REPICK_MSEC, and at once
	# when the pointer moves or the camera turns or moves (`_hover_due`); a click picks afresh anyway
	# 
	if not _hover_pinned and _soft_on() and not world.input_suspended():
		if _hover_due(Vector2(-1.0, -1.0)):
			_hovered = _soft_target_now()
	elif not _hover_pinned and not _orbiting and DisplayServer.get_name() != "headless" and not world.input_suspended():
		var viewport := get_viewport()
		var mouse := viewport.get_mouse_position()
		if viewport.get_visible_rect().has_point(mouse) and _hover_due(mouse):
			_hovered = pick_entity(mouse)
	var show := _hovered >= 0 and _hovered < _nodes.size() and not world.input_suspended() and world.is_affordance(_hovered) and not world.entity_is_staged(_hovered)
	var want: Node3D = _nodes[_hovered] if show else null
	if _halo_holder != want:
		if _halo_holder != null and is_instance_valid(_halo_holder):
			PICK_HALO.set_halo(_halo_holder, false)
		_halo_holder = want
	if want != null:
		# Every frame: a mesh that appeared since (a head, a weapon) is outlined too.
		var sphere: Vector2 = PICK_SPHERES.get(world.entity_kind(_hovered), Vector2(0.6, 0.5))
		PICK_HALO.set_halo(want, true, world.entity_kind(_hovered) == "door", sphere.x, sphere.y, get_node_or_null("Rooms"), _adoption_bodies(_hovered), PICK_HALO.RETICLE_FLOOR_CREATURE_PX if world.entity_kind(_hovered) == "creature" else PICK_HALO.RETICLE_FLOOR_PX)


# The hovered object's name floats above it while its halo shows (hover_name.gd).
func _update_hover_name() -> void:
	if _hover_name == null:
		_hover_name = HOVER_NAME.new()
		_hover_name.name = "HoverName"
		_hover_name.setup(world, camera, Callable(self, "_node_at"), Callable(self, "_hud_blocked"))
		_hover_name.anchor_of = Callable(self, "_hover_anchor")
		add_child(_hover_name)
	var shown_index: int = _hovered if _halo_holder != null and _halo_holder == _node_at(_hovered) else -1
	_hover_name.update(shown_index)
	if _effects_panel == null:
		_effects_panel = EFFECTS_PANEL.new()
		_effects_panel.name = "EffectsPanel"
		_effects_panel.setup(world, camera, Callable(self, "_node_at"), Callable(self, "_hud_blocked"), Callable(self, "_target_panel_rect"))
		add_child(_effects_panel)
	_effects_panel.update(shown_index)


# ---- conversation screens (protocol v6, ADR-0018) ----
# Presentation only: the core owns the conversation (which entry, which replies,
# how long a line lasts, what a reply does). dialogue_panel.gd shows a cinematic
# conversation, terminal_panel.gd a computer one; each sends the player's choices
# as commands (select_reply, skip_node) and the core accepts or refuses.


func _build_dialogue_panel() -> void:
	_dialogue = DIALOGUE_PANEL.new()
	_dialogue.name = "Dialogue"
	_dialogue.setup(world)
	add_child(_dialogue)
	_terminal = TERMINAL_PANEL.new()
	_terminal.name = "Terminal"
	_terminal.layer = 10
	_terminal.setup(world)
	add_child(_terminal)


# The screen of the conversation in progress (the terminal for a computer one), or null.
func _conversation_screen() -> CanvasLayer:
	if _dialogue == null or not world.dialogue_active():
		return null
	return _terminal if world.dialogue_kind() == "computer" else _dialogue


# A key pressed while a conversation is active, given to its screen. Returns whether it
# was used (digits always are: they are never world keys in a conversation).
func _dialogue_key(event: InputEventKey) -> bool:
	var screen := _conversation_screen()
	if screen != null and screen.handle_key(event):
		return true
	return KEYMAP.reply_number(event) > 0


# ---- module changes (protocol v8, ADR-0023) ----
# Drives the models whose emitters a clip keys (EMITTERS.drive): the clip the
# model's AnimationPlayer plays, at its position (it freezes when the clock
# is held), else the model's `default` clip looped on `_emitter_clock`. A room follows
# all its looping clips at once (`loops`), each emitter, mesh and light the first that keys
# it; the room players freeze with the clock too.
func _update_emitters(delta: float) -> void:
	var held := world.clock_held()
	ROOM_LOOPS.hold(_room_loops, held, camera.global_position if camera != null and camera.is_inside_tree() else Vector3.INF)
	_sync_room_animations()
	if not held:
		_emitter_clock += delta
	for i in range(_emitter_roots.size() - 1, -1, -1):
		var root: Variant = _emitter_roots[i]["root"]
		if not is_instance_valid(root):
			_emitter_roots.remove_at(i)
			continue
		# A model not drawn (its room culled, scripts/room_culling.gd) is driven again when it shows.
		if root is Node3D and not (root as Node3D).is_visible_in_tree():
			continue
		if _emitter_roots[i].has("loops"):
			var loops: Array = _emitter_roots[i]["loops"]
			EMITTERS.drive_loops(root, loops, _emitter_clock)
			MESH_FX.drive_loops(root, loops, _emitter_clock)
			continue
		var player: Variant = _emitter_roots[i]["player"]
		var driver: AnimationPlayer = player if is_instance_valid(player) else null
		# A minigame model runs its clips on lanes beside its own player (minigame_view.gd `_lane_for`):
		# each emitter and mesh follows the newest clip that keys it (the race's start lights fade in).
		var lanes := _active_lanes(driver)
		if not lanes.is_empty():
			EMITTERS.drive_loops(root, lanes + [driver], _emitter_clock)
			MESH_FX.drive_loops(root, lanes + [driver], _emitter_clock)
			continue
		EMITTERS.drive(root, driver, _emitter_clock)
		MESH_FX.drive(root, driver, _emitter_clock)


# The clip lanes of `player` that hold a clip, newest first (minigame_view.gd `_lane_for`).
static func _active_lanes(player: AnimationPlayer) -> Array:
	var out := []
	if player == null or not player.has_meta("lanes"):
		return out
	for l in player.get_meta("lanes", []):
		var lane := l as AnimationPlayer
		if is_instance_valid(lane) and str(lane.get_meta("clip", "")) != "":
			out.append(lane)
	out.sort_custom(func(a, b): return int(a.get_meta("seen", -1)) > int(b.get_meta("seen", -1)))
	return out


# The core changed module: every entity handle of the old one is void and the
# snapshot is the new module's. Free what was built from the old module and
# build the rooms, entities and overlays again from the new view. Models are
# kept (a model the old module had is not converted again); one the cache did
# not hold before is looked for again. The overlay toggles, the camera and the
# panels stay as they are. Presentation only.
# `veiled` (a change in play, windowed: _veiled_changes): the loading screen goes up and the tree
# is paused (the world node's physics frames with it, so no core tick runs on a scene that is not
# built, and no other node reads it) while the models are parsed on the workers; then the build,
# and the screen lifts after a few ticks in the new module. Without it everything happens in this
# call, blocking, as before (headless, `_after_restore`).
func _follow_module_change(veiled := false, extra_doomed: Array = [], restored := false) -> void:
	var t_follow := LOAD_PROFILE.begin()
	var doomed: Array = []
	var was_paused := get_tree().paused
	if veiled:
		_module_rebuilding = true
		if _loading_cover == null:
			_loading_cover = START_VEIL.new()
			# The screen must keep moving while the tree is paused.
			_loading_cover.process_mode = Node.PROCESS_MODE_ALWAYS
			add_child(_loading_cover)
			_loading_cover.cover()
		# A screen that was up already (a load of a save) must keep moving too.
		_loading_cover.process_mode = Node.PROCESS_MODE_ALWAYS
		# A restore builds the panels again.
		_loading_cover.progress.area_only = not restored
		get_tree().paused = true
		# The new area's music waits under the screen (_process does not run while paused).
		_sync_sound_hold()
	if _combat_hud != null:
		_combat_hud.reset()
	# The new area's ambient, fog and colours.
	lighting.refresh_area()
	if _mouth_sync != null:
		_mouth_sync.reset()
	if _head_turn != null:
		_head_turn.reset()
	if _combat_fx != null:
		_combat_fx.reset()
	if _power_fx != null:
		_power_fx.resync()
	if _visual_fx != null:
		_visual_fx.resync()
	if _status_looks != null:
		_status_looks.resync()
	if _grass != null:
		_grass.clear()
	_corpse_fade.reset()
	if _traps != null:
		_traps.reset()
	_module_serial = world.module_serial()
	for n in [get_node_or_null("Rooms"), get_node_or_null("Entities"), _walkmesh_node, _polygon_node, _path_node]:
		if n != null:
			# Out of the tree first, so the new nodes can take the same names.
			remove_child(n)
			if veiled:
				# Freed a slice a frame under the loading screen (_free_doomed): freeing the old
				# module in one go took a frame of about 0.5 s.
				# A reflection probe out of the tree but alive makes the renderer's probe step fail
				# ("scenario is null") in the frames between: those go at once.
				for probe in n.find_children("*", "ReflectionProbe", true, false):
					probe.free()
				doomed.append(n)
			else:
				n.queue_free()
	_door_bodies.clear()
	_door_opened_at.clear()
	_shape_cache.clear()
	lighting.forget_meshes()
	_emitter_roots.clear()
	_room_loops.clear()
	_rooms_by_model.clear()
	_room_nodes = []
	_culled.clear()
	_culling.clear()
	_room_anim_applied.clear()
	_camera_limit = INF
	_nodes.clear()
	_anim_serial.clear()
	_anim_frame.clear()
	_clip_picks.clear()
	_hands_clip.clear()
	_clip_hides_hands.clear()
	_body_players.clear()
	_body_models.clear()
	_roles.clear()
	_marker_flags.clear()
	_kinds.clear()
	_geared.clear()
	_cue_parked.clear()
	_head_players.clear()
	_playing_body_clip.clear()
	_playing_head_clip.clear()
	_playing_serial.clear()
	_playing_loop.clear()
	_playing_locomotion.clear()
	_held_applied.clear()
	_turn_yaw.clear()
	_turn_aim.clear()
	_turn_pos.clear()
	_turn_side.clear()
	_turn_settled.clear()
	_tilt_prev.clear()
	_right_weapon_model.clear()
	_left_weapon_model.clear()
	_right_weapon_node.clear()
	_left_weapon_node.clear()
	_gear.reset()
	_bodies.reset(self)
	_labels.clear()
	_was_staged.clear()
	_cut_next.clear()
	_stride_shown_at.clear()
	_in_area_space.clear()
	_content_camera_was_active = false
	_orbit_saved = {}
	_behind_left = 0.0
	_stunt_libs_loaded.clear()
	_stunt_rest.clear()
	if _stunt_reach != null:
		_stunt_reach.clear()
	CREATURE_MODEL.drop_stunts()
	_hovered = -1
	_hover_pinned = false
	_halo_holder = null
	_pick_boxes.clear()
	_pick_parts.clear()
	# Nodes the caller gave up (a load of a save: the model templates) go a slice a frame, with the old module.
	if veiled:
		doomed.append_array(extra_doomed)
	var missing: Array = []
	for model in _templates:
		if _templates[model] == null:
			missing.append(model)
	for model in missing:
		_templates.erase(model)
	_free_doomed(doomed, true)
	LOAD_PROFILE.end("mc_teardown", t_follow)
	_shown_module = String(world.module_name())
	if veiled:
		# One frame with the loading screen drawn before the work that blocks.
		await get_tree().process_frame
	# What a door prefetch parsed is waiting in CREATURE_MODEL.prefetched; one still parsing is
	# waited for (under the loading screen, frames go on), so `_prefetch_models` parses only the rest.
	var t_s := LOAD_PROFILE.begin()
	if _door_parse != null:
		if veiled:
			var before: float = _door_parse.bytes_done()
			var left := maxf(1.0, float(_door_parse.bytes_total()) - before)
			_loading_cover.progress.plan_door(left)
			while not _door_parse.is_done():
				_load_part((_door_parse.bytes_done() - before) / left)
				_free_doomed(doomed, true)
				await get_tree().process_frame
		_door_parse.finish()
		_door_paths.append_array(_door_parse.paths())
		_door_parse = null
	_door_peek = null
	_door_target = ""
	var door_ready := PackedStringArray()
	for path in _door_paths:
		if CREATURE_MODEL.prefetched.has(path):
			door_ready.append(path)
	_door_paths = PackedStringArray()
	if veiled:
		await _prefetch_models(true, doomed)
	else:
		_prefetch_models(false)
	LOAD_PROFILE.end("mc_prefetch_wait", t_s)
	t_s = LOAD_PROFILE.begin()
	if veiled:
		await _build_rooms(true)
	else:
		_build_rooms()
	LOAD_PROFILE.end("mc_build_rooms", t_s)
	_build_grass()
	t_s = LOAD_PROFILE.begin()
	if veiled:
		await _build_entities(true)
	else:
		_build_entities()
	LOAD_PROFILE.end("mc_build_entities", t_s)
	_apply_area_camera_style()
	t_s = LOAD_PROFILE.begin()
	_build_overlays()
	load("res://scripts/material_fixups.gd").apply(self)
	LOAD_PROFILE.end("mc_overlays", t_s)
	var door_used := 0
	for path in door_ready:
		if not CREATURE_MODEL.prefetched.has(path):
			door_used += 1
	LOAD_PROFILE.add_count("door_prefetch_used", door_used)
	LOAD_PROFILE.add_count("prefetch_unused", CREATURE_MODEL.drop_prefetched())
	_note_shown_module()
	_collect_exits()
	_status = "module %s: %d rooms, %d entities" % [world.module_name(), world.room_count(), world.entity_count()]
	if veiled:
		await _rehearse_powers()
	LOAD_PROFILE.end("mc_follow", t_follow)
	if veiled:
		get_tree().paused = was_paused
		_module_rebuilding = false
		# The paused tree took no key events: a movement key let go under the loading screen
		# would stay held. Report each one's real state.
		KEYMAP.resync_movement(world)
		# The veil lifts once the world has run a few ticks in the new module (start_veil.gd), so
		# the leader is seen only at the destination.
		if _loading_cover != null:
			_loading_cover.lift_when_ready(world, START_VEIL.GRACE_TICKS_RESTORED)
			_loading_cover = null


# Whether a module change in play rebuilds under the loading screen: a window, the prefetch on
# (the workers are what lets the frames go on) and not `--change-veil=0`.
func _veiled_changes() -> bool:
	return _change_veil and _prefetch and _covers_allowed()


# The module now shown goes first in the list of recent ones, and the templates of models no
# module in that list used are freed (KEEP_MODULES). Presentation only.
func _note_shown_module() -> void:
	_recent_modules.erase(_shown_module)
	_recent_modules.push_front(_shown_module)
	while _recent_modules.size() > KEEP_MODULES:
		_recent_modules.pop_back()
	var gone: Array = []
	for model in _templates:
		if _templates[model] != null and not _kept_models.has(model) and not _recent_modules.has(_template_used.get(model, "")):
			gone.append(model)
	for model in gone:
		var t: Node = _templates[model]
		_templates.erase(model)
		_transitions.erase(model)
		_template_used.erase(model)
		_template_file.erase(model)
		t.free()
	LOAD_PROFILE.add_count("templates_evicted", gone.size())


# The doors and triggers of the module shown whose link leaves it (the door prefetch's list).
func _collect_exits() -> void:
	_exits.clear()
	var here := String(world.module_name())
	for i in world.entity_count():
		var to := String(world.entity_link_module(i))
		if to != "" and to != here:
			_exits.append([i, to])


# The door prefetch (see `_door_prefetch`): every DOOR_PREFETCH_PERIOD seconds picks the exit under
# the pointer, else the nearest within DOOR_PREFETCH_METRES of the leader, and prepares its
# destination; drops what it prepared once the leader is DOOR_FORGET_METRES from every exit to it.
# Work already started is never cut short; a new destination waits until it is done.
func _door_prefetch_update(delta: float) -> void:
	if not _prefetch or not _door_prefetch:
		return
	if _door_peek != null and _door_peek.is_done():
		var peek := _door_peek
		_door_peek = null
		LOAD_PROFILE.add(Time.get_ticks_usec() - _door_started_us, "door_prefetch_peek")
		if peek.module() == _door_target:
			_door_parse_start(peek.models())
	if _door_parse != null and _door_parse.is_done():
		_door_parse.finish()
		_door_paths.append_array(_door_parse.paths())
		_door_parse = null
		LOAD_PROFILE.add(Time.get_ticks_usec() - _door_started_us, "door_prefetch_parse")
	_door_check -= delta
	if _door_check > 0.0 or _exits.is_empty():
		return
	_door_check = DOOR_PREFETCH_PERIOD
	var at := world.interpolated_position(_focus())
	var want := ""
	var want_d := DOOR_PREFETCH_METRES
	var target_d := INF
	for e in _exits:
		var d := at.distance_to(world.interpolated_position(int(e[0])))
		if e[0] == _hovered:
			d = 0.0
		if e[1] == _door_target:
			target_d = minf(target_d, d)
		if d < want_d:
			want_d = d
			want = e[1]
	var busy := _door_peek != null or _door_parse != null
	if busy:
		return
	if want == "" and _door_target != "" and target_d > DOOR_FORGET_METRES:
		_door_forget()
		return
	if want == "" or want == _door_target:
		return
	_door_forget()
	_door_target = want
	_door_started_us = Time.get_ticks_usec()
	var kept := world.kept_module_models(want)
	if not kept.is_empty():
		_door_parse_start(kept)
		return
	_door_peek = ModulePeek.new()
	if not _door_peek.start(world.loaded_config_file(), world.loaded_profile(), want):
		_door_peek = null


# Starts parsing, in the background, the models of `uses` ({resref: how often shown}) that are neither
# templates nor parsed already.
func _door_parse_start(uses: Dictionary) -> void:
	var paths := PackedStringArray()
	for m in uses:
		# 0: a descriptor model an armour body replaces (module_peek_api.rs `world_models`).
		if _templates.get(m) != null or int(uses[m]) <= 0:
			continue
		var path := String(world.model_path(m))
		if path == "" or CREATURE_MODEL.prefetched.has(path) or path in paths:
			continue
		paths.append(path)
	LOAD_PROFILE.add_count("door_prefetch_models", paths.size())
	if paths.is_empty():
		return
	_door_parse = MODEL_PREFETCH.new()
	_door_parse.start(paths, {}, true)


# Drops the door prefetch: waits for a parse still running (it cannot be cut short) and frees
# what it parsed and nothing took.
func _door_forget() -> void:
	if _door_parse != null:
		_door_parse.finish()
		_door_paths.append_array(_door_parse.paths())
		_door_parse = null
	CREATURE_MODEL.drop_prefetched_paths(_door_paths)
	_door_paths = PackedStringArray()
	_door_peek = null
	_door_target = ""


# A restore can replace the scene while retaining its module serial. Rebuild
# every presentation cache explicitly, including panel and camera serials.
# (ADR-0031 amendment 26) A restore that brought a save forward, or runs it on its own content,
# says so in the actions toast: a load onto other content is never silent.
var content_note_shown := ""


# A game loaded on its save's own content (ADR-0031 amendment 26) keeps to that content: the
# later loads and save lists of this scene use the profile the world runs on.
func _follow_running_profile() -> void:
	if not world.has_method("running_profile"):
		return
	var running := String(world.running_profile())
	if running in ["k1-patched", "k1-vanilla", "k1-modded", "k2-vanilla", "k2-patched", "k2-modded"]:
		profile = running


func _show_content_note() -> void:
	if not world.has_method("content_note"):
		return
	var note := String(world.content_note())
	if note == "":
		return
	content_note_shown = note
	print("content: %s" % note)
	if _actions != null:
		_actions.notify(note)


# Whether the models read so far serve the restored world too, as they do going back through a door
# (KEEP_MODULES): it is in a module shown lately, and each model is still the same file (a save on
# other content has another cache). A reload after a death then reads no model again. A save
# elsewhere starts from nothing: what the lighting keeps of every model read is let go of there.
func _restore_keeps_models() -> bool:
	if not _recent_modules.has(String(world.module_name())):
		return false
	for model in _templates:
		if _templates[model] != null and String(world.model_path(model)) != String(_template_file.get(model, "")):
			return false
	return true


# The scene is rebuilt for the restored world. Where a module change in play is veiled (a window, the
# prefetch on, not --change-veil=0: `_veiled_changes`) this is a coroutine like it: the loading screen
# stays up and the tree paused while the models are parsed on the workers and the scene is built a
# slice a frame, and the panels are rebuilt when it is done; callers that need the end of it `await`
# it. Everywhere else (headless, --prefetch=0, --change-veil=0) it runs to the end in this call.
func _after_restore() -> void:
	# The restored state asked for no autosave; a request from before the load is dropped.
	if _autosave != null:
		_autosave.reset()
	_follow_running_profile()
	var veiled := _veiled_changes()
	# Unveiled, the screen lifts here as before; veiled, `_follow_module_change` lifts it at its end.
	if not veiled and _loading_cover != null:
		_loading_cover.lift_when_ready(world, START_VEIL.GRACE_TICKS_RESTORED)
		_loading_cover = null
	_make_spare_cover()
	# The door prefetch was for the world before the restore.
	_door_forget()
	var old_templates: Array = []
	if _restore_keeps_models():
		lighting.end_flashes()
	else:
		for t in _templates.values():
			if t != null:
				old_templates.append(t)
		_templates.clear()
		if not veiled:
			for t in old_templates:
				t.free()
		lighting.reset_models()
		_template_used.clear()
		_template_file.clear()
		_recent_modules.clear()
		_transitions.clear()
	_camera_limit = INF
	_was_staged.clear()
	_cut_next.clear()
	_stride_shown_at.clear()
	_in_area_space.clear()
	_content_camera_was_active = false
	_orbit_saved = {}
	_behind_left = 0.0
	_stunt_libs_loaded.clear()
	_stunt_rest.clear()
	if _stunt_reach != null:
		_stunt_reach.clear()
	CREATURE_MODEL.drop_stunts()
	_orbiting = false
	if veiled:
		# The old templates are freed a slice a frame with the old module.
		await _follow_module_change(true, old_templates, true)
	else:
		_follow_module_change()
	remove_child(_pazaak)
	_pazaak.queue_free()
	remove_child(_minigame)
	_minigame.queue_free()
	for panel in [_inventory, _actions, _party, _galaxy, _store, _upgrade, _swoop, _form_picker, _content_camera, _presentation, _pause, _death, _ending, _log, _sheet, _levelup, _journal, _picker, _map_panel, _mini_map, _hub]:
		remove_child(panel)
		panel.queue_free()
	_inventory = INVENTORY_PANEL.new()
	_inventory.setup(world)
	# The model view builds its body through the scene (the first build sets this too).
	_inventory.model_host = self
	add_child(_inventory)
	_actions = ACTIONS_PANEL.new()
	_actions.setup(world)
	add_child(_actions)
	_inventory.use_item.connect(_actions.begin_use)
	_show_content_note()
	_party = PARTY_PANEL.new()
	_party.setup(world)
	add_child(_party)
	_galaxy = GALAXY_MAP_PANEL.new()
	_galaxy.setup(world)
	_galaxy.model_loader = instance_model
	add_child(_galaxy)
	_store = STORE_PANEL.new()
	_store.setup(world)
	add_child(_store)
	_upgrade = UPGRADE_PANEL.new()
	_upgrade.setup(world)
	add_child(_upgrade)
	_swoop = SWOOP_UPGRADE_PANEL.new()
	_swoop.setup(world)
	add_child(_swoop)
	_pazaak = PAZAAK_PANEL.new()
	_pazaak.setup(world)
	add_child(_pazaak)
	_minigame = MINIGAME_VIEW.new()
	_minigame.setup(world, camera, Callable(self, "_minigame_instance"), self)
	add_child(_minigame)
	# The restored world has a new stepper: its screen hold is off again, its
	# screen and shot serials start over, and a screen the save left open
	# shows again.
	world.set_hold_clock_for_screens(_hold_clock_wanted)
	# The world waits while a movie shows, only where this scene shows movies.
	world.set_movie_hold(_movies_shown and _hold_clock_wanted)
	world.set_level_up_auto(_level_up_auto)
	SETTINGS.apply(world)
	_build_menus()
	_wire_gamepad_refs()
	_content_camera = CONTENT_CAMERA.new()
	_content_camera.setup(world, camera, self, _nodes, Callable(self, "_instance"))
	add_child(_content_camera)
	_presentation = PRESENTATION.new()
	_presentation.setup(world)
	_wire_bark()
	add_child(_presentation)
	if _combat_hud != null:
		_combat_hud.reset()
		_wire_combat_hud()
	_audio.reset_from_world()
	if _mouth_sync != null:
		_mouth_sync.reset_from_world()
	if _head_turn != null:
		_head_turn.reset()
	if _combat_fx != null:
		_combat_fx.reset_from_world()
	if _power_fx != null:
		_power_fx.resync()
	if _visual_fx != null:
		_visual_fx.resync()
	if _status_looks != null:
		_status_looks.resync()
	_corpse_fade.reset()
	if _dialogue != null:
		_dialogue.refresh()
		_terminal.refresh()


# Frees the nodes of the module left (`doomed`, out of the tree), the deepest first. With `slice`
# it stops after `budget` microseconds and leaves the rest for the next call (one a frame under the loading
# screen); without it frees all that is left.
func _free_doomed(doomed: Array, slice: bool, budget := FREE_SLICE_USEC) -> void:
	var t0 := Time.get_ticks_usec()
	while not doomed.is_empty():
		var n: Node = doomed[-1]
		if not is_instance_valid(n):
			doomed.pop_back()
			continue
		if n.get_child_count() > 0:
			var c := n.get_child(n.get_child_count() - 1)
			n.remove_child(c)
			doomed.append(c)
			continue
		doomed.pop_back()
		n.free()
		if slice and Time.get_ticks_usec() - t0 > budget:
			return


# ---- movies (movie_screen.gd) ----

# Each frame: the movie the core announced, if any, is shown over everything and the world waits
# (the stepper holds its clock while one is pending, in a windowed run). A movie announced just
# before a module change plays over the loading screen. A run nobody watches (headless, or
# `--movies=0`) drops them at once, so a pending movie never waits for a screen that is not there.
func _poll_movies() -> void:
	if _movies == null or not loaded or world == null:
		return
	if _movies_shown:
		_movies.poll_world(world)
	else:
		while world.movie_pending():
			world.movie_done()


# The movie layer came up: nothing may steer or sound behind it.
func _on_movie_started() -> void:
	world.input_release_all()
	_orbiting = false
	_movie_on = true
	_sync_sound_hold()


func _on_movie_finished() -> void:
	_movie_on = false
	_sync_sound_hold()


# The world's sound waits while a movie shows or a loading screen still covers the world. The
# area's music is set up with the scene, under the loading screen, and a movie the first ticks
# announce (the new game's opening crawl) showed only after it had started.
# Now it starts when the screen fades, after the movie.
func _sync_sound_hold() -> void:
	if _audio == null or not is_instance_valid(_audio):
		return
	var veiled := false
	for veil in get_tree().get_nodes_in_group("loading_veil"):
		if veil.holds_sound():
			veiled = true
			break
	_audio.set_movie_hold(_movie_on or veiled)


# Gives the bark bubble its distance rule and its voice-over: the bubble asks
# the frontend, it decides nothing.
func _wire_bark() -> void:
	var bubble = _presentation.bark_bubble
	bubble.distance_to_leader = _bark_distance
	bubble.play_voice = func(resref: String, slot: int) -> bool:
		if _audio == null:
			return false
		var at: Variant = null
		if slot >= 0 and slot < _nodes.size() and _nodes[slot] != null:
			at = (_nodes[slot] as Node3D).global_position
		return _audio.play_voice_cue(resref, at, "voice:bark")
	bubble.stop_voice = func() -> void:
		if _audio != null:
			_audio.stop_voice_cue("voice:bark")
	bubble.mouth_bark = func(resref: String, slot: int, strref: int) -> void:
		if _mouth_sync != null:
			_mouth_sync.start_bark(slot, resref, strref)


# Metres between entity `slot` and the leader, from the nodes already placed (presentation only;
# the bark bubble's 6 m rule). Negative when either has no node.
func _bark_distance(slot: int) -> float:
	var leader := _focus()
	if slot < 0 or leader < 0 or slot >= _nodes.size() or leader >= _nodes.size():
		return -1.0
	var a: Node3D = _nodes[slot]
	var b: Node3D = _nodes[leader]
	if a == null or b == null:
		return -1.0
	return a.global_position.distance_to(b.global_position)


# The target panel's rectangle while it shows, so the hold-Alt effects panel keeps clear of it.
func _target_panel_rect() -> Rect2:
	return _combat_hud.target_rect() if _combat_hud != null else Rect2()
