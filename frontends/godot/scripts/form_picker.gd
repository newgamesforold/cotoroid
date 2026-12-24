# SPDX-License-Identifier: GPL-3.0-or-later
#
# The Force form picker (protocol v46, ADR-0066, KotOR II): a modal list of the forms
# the party leader knows, opened from the form chip beside the leader's party frame
# (combat_hud.gd) or its key (`open_forms`; LT + D-pad up on the pad). Each row has the form's picture, its name and a note: "Current" for the one held,
# "needs a lightsaber" for a lightsaber form while no lightsaber is in the right hand. Such a form
# can still be chosen (the core accepts it; it is just not active until a lightsaber is held), so
# it is never greyed. Presentation only: the core lists the forms, decides which are known and
# answers SetForm (it only refuses a form the leader does not know, which the list never offers). Choosing a row sends SetForm and closes
# the picker; Esc, the same key, the pad's back button and Close shut it. Opening it holds the core's clock
# (CotoroidWorld.set_inventory_open, as the bar picker does) and SetForm acts at once while held.
extends CanvasLayer

const UI := preload("res://scripts/ui_kit.gd")
const KEYMAP := preload("res://scripts/keymap.gd")
const PAD_HUB := preload("res://scripts/pad_hub.gd")
const TILE := preload("res://scripts/ui_tile.gd")
const FORM_TEXT := preload("res://scripts/form_text.gd")

# A CotoroidWorld (untyped so that a smoke can pass a stand-in).
var world
## Called when the picker closes (the HUD wakes its bar).
var on_closed := Callable()

var _open := false
var _root: Control
var _body: VBoxContainer
var _list: VBoxContainer
var _actor := -1
var _sig := ""
var _icons := {}


func setup(w) -> void:
	world = w
	name = "FormPicker"
	# With the other pickers: above the HUD and the item panels, under the pause menu.
	layer = 9
	var made: Array = UI.modal(510.0)
	_root = made[0]
	_root.visible = false
	_body = made[1]
	add_child(_root)
	_body.add_child(UI.text("Force form", "title"))
	_list = VBoxContainer.new()
	_list.name = "List"
	UI.gap(_list, 0.25)
	_body.add_child(_list)
	var close_button := UI.button("Close", close)
	close_button.name = "Close"
	close_button.alignment = HORIZONTAL_ALIGNMENT_CENTER
	_body.add_child(close_button)


func is_open() -> bool:
	return _open


## Opens on the party leader's forms. False when it cannot: it is open already, there is no
## world, a conversation is going, or the leader knows no forms (KotOR I).
func open() -> bool:
	if _open or world == null or not world.has_module() or world.dialogue_active():
		return false
	var forms: Dictionary = world.leader_forms()
	if forms.is_empty():
		return false
	_open = true
	world.input_release_all()
	world.set_inventory_open(true)
	_sig = ""
	_root.visible = true
	PAD_HUB.hold(self, true)
	_fill(forms)
	_focus_start.call_deferred()
	return true


func close() -> void:
	if not _open:
		return
	_open = false
	world.set_inventory_open(false)
	_root.visible = false
	PAD_HUB.hold(self, false)
	if on_closed.is_valid():
		on_closed.call()


func _exit_tree() -> void:
	if _open and is_instance_valid(world):
		world.set_inventory_open(false)


func _process(_delta: float) -> void:
	if not _open:
		return
	var forms: Dictionary = world.leader_forms()
	if forms.is_empty():
		close()
		return
	_fill(forms)


## Sends SetForm for form `id` of the leader and closes. Returns the command id (-1: none sent).
func choose(id: int) -> int:
	if _actor < 0:
		return -1
	var sent: int = world.set_form(_actor, id)
	close()
	return sent


func _fill(forms: Dictionary) -> void:
	_actor = int(forms.get("actor", -1))
	var sig := "%s|%s|%s" % [forms.get("current"), forms.get("active"), str(forms.get("known", []).map(func(f): return [f["id"], f["usable"]]))]
	if sig == _sig:
		return
	_sig = sig
	var focused := get_viewport().gui_get_focus_owner() if is_inside_tree() else null
	var keep := str(focused.get_meta("key")) if focused != null and focused.has_meta("key") else ""
	UI.clear(_list)
	var current := int(forms.get("current", -1))
	for f in forms.get("known", []):
		var id := int(f["id"])
		var b = TILE.new("row")
		b.text = FORM_TEXT.name_of(f)
		b.initial = b.text.substr(0, 1)
		b.icon_tex = UI.picture(str(f.get("icon", "")), _icons)
		var waiting: bool = bool(f.get("lightsaber", false)) and not bool(f.get("usable", true))
		if id == current:
			b.sub = "Current, %s" % FORM_TEXT.NEEDS_SABER if waiting else "Current"
		elif waiting:
			b.sub = FORM_TEXT.NEEDS_SABER
		b.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		UI.min_size(b, 0.0, 2.6)
		b.set_pressed_no_signal(id == current)
		b.set_meta("key", "form/%d" % id)
		b.set_meta("form", id)
		b.pressed.connect(choose.bind(id))
		_list.add_child(b)
	if forms.get("known", []).is_empty():
		_list.add_child(UI.empty("No forms known"))
	if keep != "":
		for c in _list.get_children():
			if c.has_meta("key") and str(c.get_meta("key")) == keep:
				UI.focus.bind(c).call_deferred()


func _focus_start() -> void:
	var first: Control = null
	for c in _list.get_children():
		if not c.has_meta("key"):
			continue
		if first == null:
			first = c
		if c is Button and c.button_pressed:
			first = c
	UI.focus(first)


# Keys come through `_unhandled_key_input` (the key handler of old, which tests call), the pad through `_unhandled_input`.
func _unhandled_key_input(event: InputEvent) -> void:
	_handle_unhandled(event)


func _unhandled_input(event: InputEvent) -> void:
	if not (event is InputEventKey):
		_handle_unhandled(event)


func _handle_unhandled(event: InputEvent) -> void:
	if not _open:
		return
	if PAD_HUB.cancel(event) or (event is InputEventKey and event.pressed and not event.echo and (KEYMAP.matches(event, KEYMAP.CLOSE_PANEL) or KEYMAP.matches(event, KEYMAP.OPEN_FORMS))):
		close()
		get_viewport().set_input_as_handled()
