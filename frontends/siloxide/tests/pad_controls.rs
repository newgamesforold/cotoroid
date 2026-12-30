// SPDX-License-Identifier: GPL-3.0-or-later
//! The buttons of a gamepad with something aimed, the page that chooses them, the hints at the foot of the pages, and the
//! window that Alt+Enter changes.

use crate::common::install::Install;
use crate::common::{Content, Loads};
use crate::interact_common;
use crate::panels_hud::{doing, fighting, play, tap};
use crate::party_common;
use crate::scripts_common::{E, call, d, s};
use cotoroid_siloxide::area::View;
use cotoroid_siloxide::menu::pad::Pad;
use cotoroid_siloxide::options::Options;
use cotoroid_siloxide::ui::hud::fight::{Fight, visible_enemies};
use cotoroid_siloxide::ui::{self, Page, Shown};
use siloxide::app::{Folders, WindowMode};
use siloxide::input::{Key, PadButton, PadId};
use siloxide::prelude::*;
use siloxide::settings::{SettingValue, SettingsTree};
use siloxide::testing::Robot;

type Checked = Result<(), BoxError>;

fn connect(robot: &mut Robot) -> Checked {
    let (pad, name) = (PadId(0), "a gamepad".to_owned());
    robot.game().event(InputEvent::PadConnected { pad, name });
    robot.frame()?;
    Ok(())
}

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
    let label = node.and_then(|node| tree.get::<Label>(node));
    Ok(label.map(|label| label.text.clone()).unwrap_or_default())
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
    tap(&mut robot, PadButton::South)?;
    robot.wait_until("it is thrown", |robot| {
        doing(robot).is_ok_and(|doing| doing.contains(&"item".to_owned()))
    })?;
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
        ("KeyK", "Enter  Cast    K / Escape  Close"),
        ("KeyJ", "Up / Down  Quests    J / Escape  Close"),
        ("KeyL", "L / Escape  Close"),
        ("KeyM", "Up / Down  Notes    M / Escape  Close"),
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
