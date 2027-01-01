// SPDX-License-Identifier: GPL-3.0-or-later
//! The buttons of a gamepad with something aimed, the page that chooses them, the hints at the foot of the pages, and the
//! window that Alt+Enter changes.

use crate::common::install::Install;
use crate::common::{self, Content, Loads};
use crate::common::{connect, tap};
use crate::interact_common;
use crate::items_common;
use crate::panels_hud::{doing, fighting, play, thrown};
use crate::party_common;
use crate::pazaak_fixture;
use crate::scripts_common::{E, St, TestModule, call, d, s};
use cotoroid_formats::gff::{Struct, Value};
use cotoroid_siloxide::area::View;
use cotoroid_siloxide::menu::pad::Pad;
use cotoroid_siloxide::options::Options;
use cotoroid_siloxide::ui::hud::fight::{Fight, visible_enemies};
use cotoroid_siloxide::ui::hud::minimap;
use cotoroid_siloxide::ui::{self, Page, Shown};
use siloxide::app::{Folders, WindowMode};
use siloxide::input::{Key, PadAxis, PadButton};
use siloxide::prelude::*;
use siloxide::settings::{SettingValue, SettingsTree};
use siloxide::testing::Robot;
use siloxide::ui::{MapView, Scroll};

type Checked = Result<(), BoxError>;

fn armed(robot: &mut Robot) -> bool {
    let fight = robot.tree().resource::<Fight>();
    fight.is_some_and(|fight| fight.armed.is_some())
}

fn pad(robot: &mut Robot) -> Result<&mut Pad, BoxError> {
    let pad = robot.tree().resource_mut::<Pad>();
    pad.ok_or_else(|| "no gamepad".into())
}

fn turn_until_an_enemy_is_seen(robot: &mut Robot) -> Checked {
    robot
        .hold(Key::KeyE, true)?
        .wait_until("one is seen", |robot| {
            let tree = &*robot.tree();
            let play = tree.resource::<cotoroid_siloxide::play::Play>();
            play.is_some_and(|play| !visible_enemies(tree, play).is_empty())
        })?;
    robot.hold(Key::KeyE, false)?.wait(0.2)?;
    Ok(())
}

/// A fight with a companion, and the enemy far away.
fn with_a_friend() -> Result<(Content, Robot), BoxError> {
    fighting(|module| {
        interact_common::move_object(module, "Creature List", 0, 40.0, 40.0);
        party_common::add_creature(module, "syn_friend", [4.0, 1.0, 0.0]);
        let friend = call("GetObjectByTag", vec![s("syn_friend")]);
        let joins = d("AddPartyMember", vec![E::I(2), friend]);
        let player = call("GetFirstPC", vec![]);
        let heals = d("CreateItemOnObject", vec![s("syn_med"), player, E::I(2)]);
        module.script("syn_begin", vec![joins, heals]);
    })
}

/// The hints at the foot of what is shown.
fn hints(robot: &mut Robot) -> Result<String, BoxError> {
    robot.wait(0.2)?;
    let tree = robot.tree();
    let node = tree.find_anywhere(tree.root(), "key hints");
    // The keys and what they do, in turn.
    let parts = node.map(|node| tree.descendants(node)).unwrap_or_default();
    let parts = parts.into_iter().filter_map(|node| tree.get::<Label>(node));
    let parts: Vec<&str> = parts.map(|label| label.text.as_str()).collect();
    let hints: Vec<String> = parts.chunks(2).map(|hint| hint.join("  ")).collect();
    Ok(hints.join("    "))
}

/// How many of the things that heal are left.
fn medpacs(robot: &mut Robot) -> u32 {
    let fight = robot.tree().resource::<Fight>();
    let kinds = fight.into_iter().flat_map(|fight| &fight.kinds);
    let things = kinds.filter(|kind| !kind.thing.is_hostile);
    things.map(|kind| kind.thing.count).sum()
}

#[test]
fn the_right_button_puts_down_what_is_aimed() -> Checked {
    let (_content, mut robot) = fighting(|_| ())?;
    robot.wait(0.5)?;
    connect(&mut robot)?;
    // The quick grenade, which waits for where it is to go.
    tap(&mut robot, PadButton::DpadLeft)?;
    assert!(armed(&mut robot));
    tap(&mut robot, PadButton::East)?;
    assert!(!armed(&mut robot));
    assert!(doing(&mut robot)?.is_empty());
    assert_eq!(ui::shown(robot.tree()), Shown::World);
    Ok(())
}

#[test]
fn the_shoulder_buttons_aim_a_throw_at_an_enemy() -> Checked {
    let (_content, mut robot) = fighting(|_| ())?;
    robot.wait(0.5)?;
    turn_until_an_enemy_is_seen(&mut robot)?;
    connect(&mut robot)?;
    // Also when the next enemy is on another button.
    pad(&mut robot)?
        .bindings
        .take("next_target", PadButton::RightStick, false);
    tap(&mut robot, PadButton::DpadLeft)?;
    assert!(armed(&mut robot));
    tap(&mut robot, PadButton::RightShoulder)?;
    let chosen = robot
        .tree()
        .resource::<View>()
        .and_then(|view| view.selected);
    let stepper = &play(&mut robot)?.stepper;
    let chosen = chosen.and_then(|id| stepper.index_of(id));
    assert!(chosen.is_some_and(|index| stepper.is_attackable(index)));
    assert!(armed(&mut robot));
    // It comes down at their feet, wherever the player looks.
    let feet = play(&mut robot)?.position(chosen.ok_or("nobody is chosen")?);
    tap(&mut robot, PadButton::South)?;
    let (place, is_for_someone) = thrown(&mut robot)?;
    let off = place.ok_or("not at the floor")?.distance(feet);
    assert!(off < 0.3 && !is_for_someone, "{off} m from the enemy");
    Ok(())
}

#[test]
fn the_shoulder_buttons_choose_who_of_the_party_gets_a_thing() -> Checked {
    let (_content, mut robot) = with_a_friend()?;
    robot.wait(0.5)?;
    // With Shift the thing that helps is for someone who is chosen.
    robot.press("Shift+KeyV")?.wait(0.2)?;
    assert!(armed(&mut robot));
    let before = medpacs(&mut robot);
    assert!(before > 0);
    connect(&mut robot)?;
    tap(&mut robot, PadButton::RightShoulder)?;
    assert!(!armed(&mut robot));
    robot.wait_until("one is used up", |robot| medpacs(robot) < before)?;
    Ok(())
}

#[test]
fn with_nobody_else_a_thing_stays_with_the_leader() -> Checked {
    let (_content, mut robot) = fighting(|_| ())?;
    robot.wait(0.5)?;
    robot.press("Shift+KeyV")?.wait(0.2)?;
    connect(&mut robot)?;
    tap(&mut robot, PadButton::LeftShoulder)?;
    assert!(armed(&mut robot));
    robot.expect("No one else to give it to")?;
    Ok(())
}

#[test]
fn a_button_does_what_the_player_has_put_on_it() -> Checked {
    let (_content, mut robot) = fighting(|_| ())?;
    robot.wait(0.5)?;
    connect(&mut robot)?;
    let bindings = &mut pad(&mut robot)?.bindings;
    bindings.take("tactical_pause", PadButton::RightStick, false);
    bindings.take("quick_throw", PadButton::Back, false);
    tap(&mut robot, PadButton::RightStick)?;
    assert!(play(&mut robot)?.stepper.tactical_pause());
    tap(&mut robot, PadButton::Back)?;
    assert!(armed(&mut robot));
    Ok(())
}

/// What `ConfigFile` of the Godot frontend writes.
const GODOT_FILE: &str = "[pad]\n\ntactical_pause=8\n";

#[test]
fn the_buttons_that_the_godot_frontend_has_kept_hold_here_too() -> Checked {
    let install = Install::of(Content::hall()?)?;
    let folders = Folders::inside(install.folder().join("user"));
    std::fs::create_dir_all(&folders.data)?;
    std::fs::write(folders.data.join("pad_bindings.cfg"), GODOT_FILE)?;
    let config = Config {
        folders: Some(folders),
        ..cotoroid_siloxide::config()
    };
    let options = install.options();
    let mut robot = Robot::new(config, |tree, fonts| {
        cotoroid_siloxide::launch(tree, fonts, options)
    })?;
    let bindings = &pad(&mut robot)?.bindings;
    assert_eq!(
        bindings.button("tactical_pause"),
        Some(PadButton::RightStick)
    );
    Ok(())
}

fn kept(robot: &mut Robot) -> Option<String> {
    let folders = robot.tree().resource::<Folders>()?;
    std::fs::read_to_string(folders.data.join("pad_bindings.cfg")).ok()
}

#[test]
fn another_button_is_chosen_on_the_page_of_the_gamepad() -> Checked {
    let install = Install::of(Content::hall()?)?;
    let mut robot = install.robot()?;
    robot.expect("New Game")?.wait_for_title()?;
    robot.click("Settings")?.wait(0.3)?;
    robot.click("#section gamepad")?.expect("#gamepad page")?;
    robot.expect("Recentre the camera")?;
    connect(&mut robot)?;
    robot.click("#pad_tactical_pause")?.wait(0.2)?;
    tap(&mut robot, PadButton::RightStick)?;
    robot.expect("\"Tactical pause\" is now R3.")?;
    assert_eq!(kept(&mut robot).as_deref(), Some(GODOT_FILE));
    // Start leaves it as it is.
    robot.click("#pad_attack_target")?.wait(0.2)?;
    tap(&mut robot, PadButton::Start)?;
    assert_eq!(kept(&mut robot).as_deref(), Some(GODOT_FILE));
    // A button that another action has is asked about, and can be swapped.
    robot.click("#pad_attack_target")?.wait(0.2)?;
    tap(&mut robot, PadButton::RightStick)?;
    robot.expect("#pad_swap")?;
    assert_eq!(kept(&mut robot).as_deref(), Some(GODOT_FILE));
    robot.click("#pad_swap")?.wait(0.3)?;
    let text = "[pad]\n\nattack_target=8\ntactical_pause=2\n";
    assert_eq!(kept(&mut robot).as_deref(), Some(text));
    robot.click("#pad_reset_all")?.wait(0.3)?;
    assert_eq!(kept(&mut robot), None);
    Ok(())
}

#[test]
fn an_arrow_finds_something_on_a_page_that_was_opened() -> Checked {
    let (_content, mut robot) = fighting(|_| ())?;
    robot.wait(0.5)?;
    robot.press("KeyJ")?.wait(0.3)?;
    assert!(robot.tree().focused().is_none());
    robot.press("ArrowDown")?.wait(0.2)?;
    assert!(robot.tree().focused().is_some());
    Ok(())
}

#[test]
fn every_page_names_its_keys_at_its_foot() -> Checked {
    let (_content, mut robot) = fighting(|_| ())?;
    robot.wait(0.5)?;
    assert_eq!(hints(&mut robot)?, "");
    let pages = [
        ("KeyI", "Tab  Member    Enter  Open slot    Escape  Back"),
        (
            "KeyC",
            "Up / Down  Move    Enter  Select    Tab  Next member    C / Escape  Close",
        ),
        ("KeyK", "Tab  Move    Enter  Use    K / Escape  Close"),
        ("KeyJ", "Up / Down  Quests    J / Escape  Close"),
        ("KeyL", "Up / Down  Scroll    L / Escape  Close"),
        (
            "KeyM",
            "Up / Down  Notes    PgUp / PgDn  Zoom    M / Escape  Close",
        ),
        ("KeyP", "Tab  Move    P / Escape  Close"),
        ("Escape", "Up / Down  Move    Enter  Select    Escape  Back"),
    ];
    for (key, wanted) in pages {
        robot.press(key)?;
        assert_eq!(hints(&mut robot)?, wanted, "{key}");
        robot.press("Escape")?.wait(0.2)?;
    }
    // Another key is named as it is bound.
    let own = SettingValue::Keys(Some(vec!["KeyO".to_owned()]));
    robot
        .tree()
        .defer(move |tree| tree.set_setting("keys_screens.open_journal", own));
    robot.wait(0.1)?;
    robot.press("KeyO")?;
    let wanted = "Up / Down  Quests    O / Escape  Close";
    assert_eq!(hints(&mut robot)?, wanted);
    // And the buttons once a gamepad is used.
    connect(&mut robot)?;
    tap(&mut robot, PadButton::DpadDown)?;
    assert_eq!(hints(&mut robot)?, "D-pad  Quests    B  Close");
    tap(&mut robot, PadButton::East)?;
    robot.wait(0.2)?;
    tap(&mut robot, PadButton::Start)?;
    assert_eq!(hints(&mut robot)?, "Y  Member    A  Open slot    B  Back");
    Ok(())
}

fn find_save(tree: &Tree, node: NodeId) -> Option<NodeId> {
    if tree.name(node).ends_with(".cotsav") {
        return Some(node);
    }
    let mut children = tree.children(node).iter();
    children.find_map(|child| find_save(tree, *child))
}

#[test]
fn the_saves_are_renamed_and_deleted_with_buttons() -> Checked {
    let install = Install::of(Content::hall()?)?;
    let mut robot = install.robot()?;
    robot.expect("New Game")?.wait_for_title()?;
    robot.click("New Game")?;
    robot.wait_for_load("the game", |robot| {
        let tree = robot.tree();
        tree.resource::<cotoroid_siloxide::play::Play>().is_some()
            && !cotoroid_siloxide::menu::loading::is_covering(tree)
    })?;
    robot.wait(0.5)?.press("F5")?.wait(0.5)?;
    robot.press("Escape")?.wait(0.3)?;
    robot.click("Load")?.wait(0.5)?;
    assert_eq!(ui::shown(robot.tree()), Shown::Page(Page::Load));
    let wanted = "Up / Down  Move    Enter  Select    Escape  Back    F2  Rename    Del  Delete";
    assert_eq!(hints(&mut robot)?, wanted);
    connect(&mut robot)?;
    // The row of the save has the name of its file.
    robot.tree().defer(|tree| {
        let rows = tree.find_anywhere(tree.root(), "load page");
        let row = rows.and_then(|page| find_save(tree, page));
        tree.grab_focus(row.expect("the save"));
    });
    // A stick that is clicked makes the gamepad the one that was used, and leaves the focus.
    tap(&mut robot, PadButton::RightStick)?;
    let wanted = "D-pad  Move    A  Select    B  Back    X  Rename    Y  Delete";
    assert_eq!(hints(&mut robot)?, wanted);
    tap(&mut robot, PadButton::North)?;
    robot.wait(0.2)?;
    assert!(robot.tree().is_modal(), "nothing is asked");
    Ok(())
}

#[test]
fn the_upper_button_shows_the_next_of_the_party_on_the_character_sheet() -> Checked {
    let (_content, mut robot) = with_a_friend()?;
    robot.wait(0.5)?;
    robot.press("KeyC")?.wait(0.3)?;
    connect(&mut robot)?;
    let before = ui::member(robot.tree());
    tap(&mut robot, PadButton::North)?;
    robot.wait(0.2)?;
    assert_ne!(ui::member(robot.tree()), before);
    Ok(())
}

#[test]
fn the_title_and_setup_name_the_way_back() -> Checked {
    let install = Install::of(Content::hall()?)?;
    let mut robot = install.robot()?;
    robot.expect("New Game")?.wait_for_title()?;
    robot.click("Settings")?.wait(0.3)?;
    assert_eq!(hints(&mut robot)?, "Escape  Back");
    let mut robot = install.robot_with(Options {
        first_run: true,
        ..install.options()
    })?;
    robot.wait(0.5)?;
    assert_eq!(hints(&mut robot)?, "Escape  Quit");
    Ok(())
}

#[test]
fn alt_and_enter_is_remembered_and_shown() -> Checked {
    let install = Install::of(Content::hall()?)?;
    let mut robot = install.robot()?;
    robot.expect("New Game")?.wait_for_title()?;
    let chosen = |robot: &mut Robot| {
        let mode = robot.game().window().mode();
        let setting = robot.tree().setting("graphics.window_mode");
        (mode, setting.choice().to_owned())
    };
    let is = |mode, name: &str| (mode, name.to_owned());
    let (borderless, windowed) = (
        is(WindowMode::Borderless, "borderless"),
        is(WindowMode::Windowed, "windowed"),
    );
    assert_eq!(chosen(&mut robot), borderless);
    robot.press("Alt+Enter")?.wait(0.1)?;
    assert_eq!(chosen(&mut robot), windowed);
    robot.press("Alt+Enter")?.wait(0.1)?;
    assert_eq!(chosen(&mut robot), borderless);
    // It goes back to the full screen mode that it came from.
    robot
        .tree()
        .defer(|tree| tree.set_setting("graphics.window_mode", "fullscreen"));
    robot.wait(0.1)?;
    robot.press("Alt+Enter")?.wait(0.1)?;
    assert_eq!(chosen(&mut robot), windowed);
    robot.press("Alt+Enter")?.wait(0.1)?;
    assert_eq!(chosen(&mut robot), is(WindowMode::Exclusive, "fullscreen"));
    Ok(())
}

#[test]
fn escape_only_stops_the_waiting_for_a_button() -> Checked {
    let install = Install::of(Content::hall()?)?;
    let mut robot = install.robot()?;
    robot.expect("New Game")?.wait_for_title()?;
    let stops = |robot: &mut Robot| -> Checked {
        robot.click("#section gamepad")?.expect("#gamepad page")?;
        robot.click("#pad_attack_target")?.wait(0.2)?;
        robot.press("Escape")?.wait(0.2)?;
        robot.expect("#gamepad page")?;
        robot.expect("Cancelled. (Start cancels a gamepad capture.)")?;
        Ok(())
    };
    robot.click("Settings")?.wait(0.3)?;
    stops(&mut robot)?;
    // The next one leaves, as always.
    robot.press("Escape")?.wait(0.3)?;
    robot.expect_gone("#gamepad page")?;
    robot.click("New Game")?;
    robot.wait_for_load("the game", |robot| {
        let tree = robot.tree();
        tree.resource::<cotoroid_siloxide::play::Play>().is_some()
            && !cotoroid_siloxide::menu::loading::is_covering(tree)
    })?;
    robot.wait(0.5)?.press("Escape")?.wait(0.3)?;
    robot.click("Settings")?.wait(0.3)?;
    stops(&mut robot)?;
    assert_eq!(ui::shown(robot.tree()), Shown::Page(Page::Settings));
    robot.press("Escape")?.wait(0.3)?;
    assert_eq!(ui::shown(robot.tree()), Shown::Page(Page::Pause));
    Ok(())
}

#[test]
fn the_keys_page_gives_no_buttons_of_a_gamepad() -> Checked {
    let (_content, mut robot) = fighting(|_| ())?;
    robot.wait(0.5)?;
    // A file may still name a button for an action of the world.
    let keys = vec!["KeyJ".to_owned(), "Pad West".to_owned()];
    robot.tree().defer(move |tree| {
        tree.set_setting("keys_screens.open_journal", SettingValue::Keys(Some(keys)));
    });
    connect(&mut robot)?;
    tap(&mut robot, PadButton::West)?;
    assert_eq!(ui::shown(robot.tree()), Shown::World);
    robot.press("Escape")?.wait(0.3)?;
    robot.click("Settings")?.wait(0.3)?;
    robot.click("#section keys")?.wait(0.3)?;
    let tree = robot.tree();
    let line = tree.find_anywhere(tree.root(), "keys_screens.open_journal");
    let line = line.ok_or("no line")?;
    assert!(tree.find_anywhere(line, "keyboard").is_some());
    assert!(tree.find_anywhere(line, "pad").is_none());
    // Races and turrets have no other place for theirs.
    let line = tree.find_anywhere(tree.root(), "keys_minigame.minigame_fire");
    let line = line.ok_or("no line")?;
    assert!(tree.find_anywhere(line, "pad").is_some());
    Ok(())
}

fn offset(robot: &mut Robot) -> Result<f32, BoxError> {
    robot.wait(0.1)?;
    let tree = robot.tree();
    let node = tree.find_anywhere(tree.root(), "messages");
    let scroll = node.and_then(|node| tree.get::<Scroll>(node));
    Ok(scroll.ok_or("no messages")?.offset.y)
}

#[test]
fn the_messages_are_scrolled_with_keys_and_a_gamepad() -> Checked {
    let (_content, mut robot) = fighting(|module| {
        let player = || call("GetFirstPC", vec![]);
        // Every gift of credits is a line of the log.
        let mut body: Vec<St> = (0..80)
            .map(|_| d("GiveGoldToCreature", vec![player(), E::I(1)]))
            .collect();
        body.push(d(
            "CreateItemOnObject",
            vec![s("syn_med"), player(), E::I(1)],
        ));
        module.script("syn_begin", body);
    })?;
    robot.wait(0.5)?;
    robot.press("KeyL")?.wait(0.3)?;
    assert_eq!(offset(&mut robot)?, 0.0);
    robot.press("ArrowDown")?;
    let one = offset(&mut robot)?;
    assert!(one > 0.0);
    robot.press("PageDown")?;
    assert!(offset(&mut robot)? > one);
    robot.press("End")?;
    let end = offset(&mut robot)?;
    robot.press("PageDown")?;
    assert_eq!(offset(&mut robot)?, end);
    robot.press("Home")?;
    assert_eq!(offset(&mut robot)?, 0.0);
    // At the top the next one leads to what is above, and the way down back again.
    robot.press("ArrowUp")?.press("ArrowDown")?;
    assert_eq!(offset(&mut robot)?, 0.0);
    connect(&mut robot)?;
    tap(&mut robot, PadButton::DpadDown)?;
    assert_eq!(offset(&mut robot)?, one);
    robot.hold_axis(PadAxis::RightY, 1.0)?;
    robot.wait(0.3)?;
    assert!(offset(&mut robot)? > one + 100.0);
    Ok(())
}

/// How much of the interface one of the map takes.
fn closeness(robot: &mut Robot) -> Result<f32, BoxError> {
    robot.wait(0.1)?;
    let tree = robot.tree();
    let node = tree.find_anywhere(tree.root(), "area map");
    let node = node.ok_or("no map")?;
    closeness_of(tree, node)
}

fn closeness_of(tree: &Tree, node: NodeId) -> Result<f32, BoxError> {
    let room = tree.rect(node).ok_or("not placed")?.size();
    let map = tree.get::<MapView>(node).ok_or("no map")?;
    let middle = room / 2.0;
    Ok(1.0 / (map.place_at(middle + Vec2::X, room) - map.place_at(middle, room)).x)
}

fn mapped() -> Result<(Content, Robot), BoxError> {
    let mut module = TestModule::new();
    let mut map = Struct::new(0);
    for (name, value) in [
        ("MapPt1X", 0.1),
        ("MapPt1Y", 0.1),
        ("MapPt2X", 0.9),
        ("MapPt2Y", 0.9),
        ("WorldPt1X", 0.0),
        ("WorldPt1Y", 4.0),
        ("WorldPt2X", 12.0),
        ("WorldPt2Y", 0.0),
    ] {
        map.push(name, Value::Float(value));
    }
    map.push("NorthAxis", Value::Int(0));
    map.push("MapZoom", Value::Int(1));
    map.push("MapResX", Value::Int(18));
    module.set("syn_area.are", "Map", Value::Struct(Box::new(map)));
    let content = Content::of(module.files(), None)?;
    let robot = content.robot()?;
    Ok((content, robot))
}

#[test]
fn the_map_is_zoomed_with_keys_and_the_triggers() -> Checked {
    let (_content, mut robot) = mapped()?;
    robot.wait(0.5)?.press("KeyM")?.wait(0.3)?;
    let whole = closeness(&mut robot)?;
    robot.press("PageUp")?.press("PageUp")?;
    let near = closeness(&mut robot)?;
    assert!((near / whole - 1.5625).abs() < 0.05, "{near} {whole}");
    robot.press("PageDown")?;
    assert!(closeness(&mut robot)? < near);
    connect(&mut robot)?;
    let before = closeness(&mut robot)?;
    robot.push_pad(PadAxis::RightTrigger, 1.0, 0.3)?;
    let after = closeness(&mut robot)?;
    assert!(after > before, "{after} {before}");
    robot.push_pad(PadAxis::LeftTrigger, 1.0, 1.0)?;
    assert!((closeness(&mut robot)? - whole).abs() < 1e-3);
    Ok(())
}

#[test]
fn the_wheel_goes_closer_to_the_small_map_upwards_and_away_from_it_downwards() -> Checked {
    fn seen(robot: &mut Robot) -> Result<f32, BoxError> {
        robot.wait(0.1)?;
        let tree = robot.tree();
        let (map, _) = tree.iter::<MapView>().next().ok_or("no small map")?;
        closeness_of(tree, map)
    }
    let (content, mut robot) = mapped()?;
    robot.wait(0.5)?;
    // The place is in units of the interface, the mouse in pixels.
    let room = robot.tree().ui_size();
    let at = minimap::place(room).center() / room * content.size;
    let first = seen(&mut robot)?;
    robot.wheel_at(at, -1.0)?;
    let near = seen(&mut robot)?;
    assert!(near > first * 1.1, "{first} became {near}");
    robot.wheel_at(at, 1.0)?;
    let back = seen(&mut robot)?;
    assert!(back < near / 1.1, "{near} became {back}");
    Ok(())
}

#[test]
fn a_trigger_that_is_held_goes_on_zooming_when_the_map_gets_the_focus() -> Checked {
    let (_content, mut robot) = mapped()?;
    robot.wait(0.5)?.press("KeyM")?.wait(0.3)?;
    connect(&mut robot)?;
    robot.tree().release_focus();
    robot.hold_axis(PadAxis::RightTrigger, 1.0)?;
    // Whoever holds a gamepad is given the focus on a page within a moment, at no set frame.
    let tree = robot.tree();
    let map = tree
        .find_anywhere(tree.root(), "area map")
        .ok_or("no map")?;
    tree.grab_focus(map);
    let before = closeness(&mut robot)?;
    robot.wait(0.2)?;
    let after = closeness(&mut robot)?;
    assert!(after > before, "{after} {before}");
    Ok(())
}

/// Whether what has the focus is within the node of this name.
fn focus_is_in(robot: &mut Robot, name: &str) -> bool {
    let tree = robot.tree();
    let within = tree.find_anywhere(tree.root(), name);
    let focused = tree.focused();
    focused.is_some_and(|node| tree.ancestors(node).any(|one| Some(one) == within))
}

#[test]
fn x_goes_to_the_other_list_of_a_store() -> Checked {
    let mut module = items_common::items_module();
    let mut stock = items_common::inventory_entry("syn_blaster");
    stock.push("Infinite", Value::Byte(0));
    module.set("syn_m.utm", "BuySellFlag", Value::Byte(3));
    module.set("syn_m.utm", "ItemList", Value::List(vec![stock]));
    let player = || call("GetFirstPC", vec![]);
    let store = call("GetObjectByTag", vec![s("SYN_STORE")]);
    module.script(
        "syn_begin",
        vec![
            d(
                "CreateItemOnObject",
                vec![s("syn_medpac"), player(), E::I(1)],
            ),
            d("OpenStore", vec![store, player(), E::I(0), E::I(0)]),
        ],
    );
    module.on_module_load("syn_begin");
    let content = common::Content::of(module.files(), None)?;
    let mut robot = content.robot()?;
    robot.expect("#store")?.wait(0.3)?;
    connect(&mut robot)?;
    tap(&mut robot, PadButton::West)?;
    assert!(focus_is_in(&mut robot, "For sale"));
    tap(&mut robot, PadButton::West)?;
    assert!(focus_is_in(&mut robot, "Your pack"));
    tap(&mut robot, PadButton::West)?;
    assert!(focus_is_in(&mut robot, "For sale"));
    assert_eq!(
        hints(&mut robot)?,
        "D-pad  Browse    A  Select    B  Close    X  Other list"
    );
    Ok(())
}

#[test]
fn x_goes_to_the_other_sign_of_a_pazaak_card() -> Checked {
    let mut module = pazaak_fixture::module();
    // Every card that is held can be played as plus or minus.
    for card in 1..=pazaak_fixture::CARDS_HELD {
        let tag = Value::ExoString("G_I_PAZCARD_013".to_owned());
        module.set(&format!("pz_c{card}.uti"), "Tag", tag);
    }
    let content = common::Content::of(module.files(), None)?;
    let mut robot = content.robot()?;
    robot.patience = std::time::Duration::from_secs(5);
    robot
        .expect("#pazaak")?
        .click("Start")?
        .expect("Your turn")?;
    connect(&mut robot)?;
    // Down to the first card in the hand.
    robot.tree().defer(|tree| {
        let card = tree.find_anywhere(tree.root(), "card 0").expect("a card");
        let first = first_button(tree, card).expect("a sign");
        tree.grab_focus(first);
    });
    tap(&mut robot, PadButton::RightStick)?;
    let first = robot.tree().focused().ok_or("no focus")?;
    assert!(hints(&mut robot)?.ends_with("X  Other sign"));
    tap(&mut robot, PadButton::West)?;
    let other = robot.tree().focused().ok_or("no focus")?;
    assert_ne!(other, first);
    assert!(focus_is_in(&mut robot, "card 0"));
    tap(&mut robot, PadButton::West)?;
    assert_eq!(robot.tree().focused(), Some(first));
    Ok(())
}

fn first_button(tree: &Tree, node: NodeId) -> Option<NodeId> {
    if tree.get::<Button>(node).is_some() {
        return Some(node);
    }
    let mut parts = tree.children(node).iter();
    parts.find_map(|part| first_button(tree, *part))
}

#[test]
fn a_save_is_renamed_and_deleted_on_the_page_for_saving() -> Checked {
    let install = Install::of(Content::hall()?)?;
    let mut robot = install.robot()?;
    robot.expect("New Game")?.wait_for_title()?;
    robot.click("New Game")?;
    robot.wait_for_load("the game", |robot| {
        let tree = robot.tree();
        tree.resource::<cotoroid_siloxide::play::Play>().is_some()
            && !cotoroid_siloxide::menu::loading::is_covering(tree)
    })?;
    robot.wait(0.5)?.press("F5")?.wait(0.5)?;
    robot.press("Escape")?.wait(0.3)?;
    robot.click("Save")?.wait(0.5)?;
    assert_eq!(
        hints(&mut robot)?,
        "Up / Down  Move    Enter  Select    Escape  Back    F2  Rename    Del  Delete"
    );
    let save = |tree: &Tree| {
        let page = tree.find_anywhere(tree.root(), "save page")?;
        find_save(tree, page)
    };
    let focus = |robot: &mut Robot| -> Checked {
        robot.tree().defer(move |tree| {
            let row = save(tree).expect("the save");
            tree.grab_focus(row);
        });
        robot.wait(0.2)?;
        Ok(())
    };
    // With the name in the field a button of the gamepad does not take letters from it.
    connect(&mut robot)?;
    tap(&mut robot, PadButton::North)?;
    assert!(!robot.tree().is_modal());
    focus(&mut robot)?;
    robot.press("F2")?.wait(0.2)?;
    assert!(robot.tree().is_modal(), "no other name is asked for");
    robot.click("#dialog > Cancel")?.wait(0.3)?;
    focus(&mut robot)?;
    tap(&mut robot, PadButton::North)?;
    assert!(robot.tree().is_modal(), "nothing is asked");
    robot.click("#dialog > Delete")?.wait(0.3)?;
    assert!(save(robot.tree()).is_none(), "the row is still there");
    Ok(())
}

#[test]
fn a_long_message_does_not_make_a_page_wider_than_the_window() -> Checked {
    let (mut content, _) = (Content::hall()?, ());
    content.size = Vec2::new(1280.0, 720.0);
    let mut robot = content.robot()?;
    robot
        .tree()
        .defer(|tree| tree.set_setting("graphics.ui_scale", "150"));
    robot.wait(0.5)?.press("KeyI")?.wait(0.3)?;
    let long = "A very long word of what did not work. ".repeat(8);
    robot.stop_keeping_quiet();
    robot.tree().defer(move |tree| ui::complain(tree, &long));
    robot.wait(0.3)?;
    let tree = robot.tree();
    let window = tree.ui_size();
    for name in ["top strip", "foot strip", "key hints"] {
        let node = tree.find_anywhere(tree.root(), name).ok_or(name)?;
        let rect = tree.rect(node).ok_or("not placed")?;
        assert!(rect.min.cmpge(Vec2::ZERO).all(), "{name}: {rect:?}");
        assert!(rect.max.cmple(window).all(), "{name}: {rect:?} in {window}");
    }
    Ok(())
}

/// The name of what has the focus.
fn marked(robot: &mut Robot) -> String {
    let tree = robot.tree();
    let focused = tree.focused();
    focused.map_or_else(String::new, |node| tree.name(node).to_owned())
}

#[test]
fn a_gamepad_goes_from_a_thing_to_what_can_be_done_with_it_and_back() -> Checked {
    let content = Content::of(items_common::items_module().files(), None)?;
    let mut robot = content.robot()?;
    let stepper = &mut play(&mut robot)?.stepper;
    let leader = stepper.leader_id().ok_or("nobody leads")?;
    let given = stepper.world.create_item_on("syn_blaster", leader, 1);
    given.map_err(|error| format!("{error:?}"))?;
    connect(&mut robot)?;
    tap(&mut robot, PadButton::Start)?;
    robot.wait(0.4)?;
    assert_eq!(marked(&mut robot), "Right hand");
    tap(&mut robot, PadButton::South)?;
    robot.wait(0.3)?;
    assert_eq!(marked(&mut robot), "SYN_BLASTER");
    // To what can be done with it, and back to the same row.
    tap(&mut robot, PadButton::DpadRight)?;
    assert_eq!(marked(&mut robot), "Equip");
    tap(&mut robot, PadButton::DpadLeft)?;
    assert_eq!(marked(&mut robot), "SYN_BLASTER");
    tap(&mut robot, PadButton::South)?;
    assert_eq!(marked(&mut robot), "Equip");
    tap(&mut robot, PadButton::South)?;
    robot.expect("Equipped SYN_BLASTER.")?.wait(0.3)?;
    // What a hand holds is taken off with a button of its own.
    robot.wait_until("the slots", |robot| robot.sees("#Right hand"))?;
    robot.tree().release_focus();
    robot.wait(0.3)?;
    assert_eq!(marked(&mut robot), "Right hand");
    tap(&mut robot, PadButton::South)?;
    robot.wait(0.2)?.expect("Take off")?;
    tap(&mut robot, PadButton::West)?;
    robot.expect("SYN_BLASTER is back in the pack.")?;
    Ok(())
}
