// SPDX-License-Identifier: GPL-3.0-or-later
//! What is over the world while one plays: the bar, the orders, the things at hand, targets, the small map and notices.

use crate::common::{self, Loads};
use crate::common::{connect, tap};
use crate::interact_common;
use crate::look_support::{add_node, edit};
use crate::party_common;
use crate::scripts_common::{E, TestModule, call, d, s};
use crate::transition_common;
use crate::use_common;
use cotoroid_formats::gff::{FileType, Gff, LocString, LocSubstring, ResRef, Struct, Value};
use cotoroid_protocol::{EntityKind, Position};
use cotoroid_siloxide::area::View;
use cotoroid_siloxide::menu::aim;
use cotoroid_siloxide::play::Play;
use cotoroid_siloxide::ui::hud::bar::{Deed, Slot};
use cotoroid_siloxide::ui::hud::fight::{Fight, visible_enemies};
use cotoroid_siloxide::ui::hud::{menu, slots};
use siloxide::app::MouseMode;
use siloxide::input::{Key, Modifiers, MouseButton, PadAxis, PadButton};
use siloxide::prelude::*;
use siloxide::testing::Robot;

type Checked = Result<(), BoxError>;

/// Something that casts a power when it is used.
fn usable(name: &str, title: &str, power: i32) -> Result<Vec<u8>, BoxError> {
    let mut file = Gff::new(FileType(*b"UTI "));
    let root = &mut file.root;
    root.push("TemplateResRef", Value::ResRef(ResRef::new(name)));
    root.push("Tag", Value::ExoString(name.to_ascii_uppercase()));
    let title = LocSubstring {
        id: 0,
        text: title.to_owned(),
    };
    let title = LocString {
        strref: None,
        substrings: vec![title],
    };
    root.push("LocalizedName", Value::LocString(title));
    root.push("BaseItem", Value::Int(0));
    root.push("Identified", Value::Byte(1));
    let mut casts = Struct::new(0);
    casts.push("PropertyName", Value::Word(use_common::ACTIVATE as u16));
    casts.push("Subtype", Value::Word(power as u16));
    root.push("PropertiesList", Value::List(vec![casts]));
    Ok(file.to_bytes()?)
}

/// A picture in one colour, with a frame in another.
fn picture(inside: [u8; 3]) -> Vec<u8> {
    let places = (0..32).flat_map(|y| (0..32).map(move |x| (x, y)));
    let pixels = places.flat_map(|(x, y): (u32, u32)| {
        let is_edge = [x, y].iter().any(|at| *at < 3 || *at > 28);
        let [r, g, b] = if is_edge { [235; 3] } else { inside };
        [r, g, b, 255]
    });
    pixels.collect()
}

/// An enemy beside the player, who has a power, a grenade and something that heals.
pub(crate) fn fighting(
    change: impl Fn(&mut TestModule),
) -> Result<(common::Content, Robot), BoxError> {
    let mut module = use_common::module();
    module.file(
        "syn_nade.uti",
        usable("syn_nade", "Small Grenade", use_common::GRENADE)?,
    );
    module.file(
        "syn_med.uti",
        usable("syn_med", "First Aid", use_common::MEDPAC)?,
    );
    module.set("syn_c.utc", "MaxHitPoints", Value::Short(400));
    module.set("syn_c.utc", "CurrentHitPoints", Value::Short(400));
    module.set("syn_c.utc", "HitPoints", Value::Short(400));
    let give = |name: &str, count| {
        let player = call("GetFirstPC", vec![]);
        d("CreateItemOnObject", vec![s(name), player, E::I(count)])
    };
    module.script("syn_begin", vec![give("syn_nade", 3), give("syn_med", 2)]);
    module.on_module_load("syn_begin");
    change(&mut module);
    let pictures = [
        ("ip0", picture([120, 60, 200])),
        ("ip1", picture([60, 180, 90])),
        ("ip2", picture([200, 90, 40])),
    ];
    let mut content = common::Content::furnished(module.files(), Some("beta:2"), &pictures)?;
    content.powers = vec![use_common::ZAP.to_string()];
    if std::env::var_os("COTOROID_PICTURES").is_some() {
        content.size = Vec2::new(1280.0, 720.0);
    }
    let mut robot = content.robot()?;
    // A frame takes the processor long, so there are fewer of them.
    robot.game().delta = 0.05;
    robot.patience = std::time::Duration::from_secs(5);
    Ok((content, robot))
}

/// Keep a picture of what is shown, if someone wants to look: `COTOROID_PICTURES=folder cargo test --test integration panels_hud::`.
fn look(robot: &mut Robot, name: &str) -> Checked {
    if let Some(folder) = std::env::var_os("COTOROID_PICTURES") {
        let file = std::path::Path::new(&folder).join(format!("{name}.png"));
        robot.wait(0.1)?.save_picture(file)?;
    }
    Ok(())
}

pub(crate) fn play(robot: &mut Robot) -> Result<&mut Play, BoxError> {
    robot
        .tree()
        .resource_mut::<Play>()
        .ok_or_else(|| "there is no game".into())
}

/// The kinds of what the leader does and will do.
pub(crate) fn doing(robot: &mut Robot) -> Result<Vec<String>, BoxError> {
    let rows = play(robot)?.stepper.combat_status();
    let leader = rows.into_iter().find(|row| row.leader);
    let leader = leader.ok_or("nobody leads")?;
    let all = leader.current.iter().chain(&leader.orders);
    Ok(all.map(|action| action.kind.to_owned()).collect())
}

/// How far the ring on the floor is from the nearest enemy, and how high it is for its size.
fn ring(robot: &mut Robot) -> Result<(f32, f32), BoxError> {
    let tree = &*robot.tree();
    let play = tree.resource::<Play>().ok_or("there is no game")?;
    let mark = tree.find_anywhere(tree.root(), "mark").ok_or("no ring")?;
    let (scale, _, at) = tree.global_transform(mark).to_scale_rotation_translation();
    let enemies = play.stepper.hp_bars();
    let flat = |one: Vec3| Vec2::new(one.x, one.z);
    let off = enemies
        .iter()
        .map(|bar| flat(play.position(bar.index)).distance(flat(at)))
        .fold(f32::INFINITY, f32::min);
    Ok((off, scale.y / scale.x))
}

#[test]
fn a_fight_is_fought_from_the_bar() -> Checked {
    let (content, mut robot) = fighting(|_| ())?;
    robot.wait(0.5)?;
    look(&mut robot, "hud calm")?;
    // The enemy stands beside the picture at first.
    robot
        .hold(Key::KeyE, true)?
        .wait_until("one is seen", |robot| {
            let tree = &*robot.tree();
            let play = tree.resource::<Play>();
            play.is_some_and(|play| !visible_enemies(tree, play).is_empty())
        })?;
    robot.hold(Key::KeyE, false)?;
    robot.press("KeyF")?.expect("#target")?;
    // An attack at once, and a power after it.
    robot.press("Digit1")?.wait(0.5)?;
    assert_eq!(doing(&mut robot)?, ["attack"]);
    let (off, height) = ring(&mut robot)?;
    assert!(off < 0.1, "the ring is {off} m from the enemy");
    assert!(height < 0.5, "the ring is not flat: {height}");
    robot.press("Shift+Digit2")?.wait(0.2)?;
    assert_eq!(doing(&mut robot)?, ["attack", "cast"]);
    robot.expect("#step 2")?;
    look(&mut robot, "hud fight")?;
    robot.press("Backspace")?.wait(0.2)?;
    assert_eq!(doing(&mut robot)?, ["attack"]);
    // What needs a place to go is aimed first.
    robot
        .press("KeyG")?
        .expect("Click the floor for Small Grenade (Esc cancels)")?;
    look(&mut robot, "hud aim")?;
    robot.press("Escape")?.expect_gone("#saying")?;
    assert!(!robot.sees("#pause"));
    let below = Vec2::new(0.5, 0.8) * content.size;
    robot
        .hover_at(below)?
        .press("KeyG")?
        .expect("#saying")?
        .press("KeyG")?;
    robot.wait_until("the grenade is thrown", |robot| {
        doing(robot).is_ok_and(|doing| doing.contains(&"item".to_owned()))
    })?;
    Ok(())
}

/// A grenade that hurts whoever is nearest to where it comes down, up to 4 m away.
pub(crate) fn blast(module: &mut TestModule) {
    let place = call("GetSpellTargetLocation", vec![]);
    let (sphere, creatures) = (E::I(4), E::I(1));
    let near = vec![
        sphere,
        E::F(4.0),
        place,
        E::I(0),
        creatures,
        E::V(0.0, 0.0, 0.0),
    ];
    let hurt = vec![
        E::I(0),
        call("EffectDamage", vec![E::I(8)]),
        call("GetFirstObjectInShape", near),
        E::F(0.0),
    ];
    module.script("syn_nade", vec![d("ApplyEffectToObject", hurt)]);
}

/// Where the marks are of those whom the throw would hit.
fn struck(robot: &mut Robot) -> Vec<Vec3> {
    let tree = &*robot.tree();
    let marks = tree.iter::<Mesh3d>().map(|(node, _)| node);
    let marks = marks.filter(|node| tree.name(*node) == "struck");
    marks
        .map(|node| tree.global_transform(node).translation.into())
        .collect()
}

/// The place that the leader throws at now or next, and whether it is meant for someone.
pub(crate) fn thrown(robot: &mut Robot) -> Result<(Option<Vec3>, bool), BoxError> {
    robot.wait_until("it is thrown", |robot| {
        doing(robot).is_ok_and(|doing| doing.contains(&"item".to_owned()))
    })?;
    let rows = play(robot)?.stepper.combat_status();
    let leader = rows.into_iter().find(|row| row.leader);
    let leader = leader.ok_or("nobody leads")?;
    let mut all = leader.current.iter().chain(&leader.orders);
    let throw = all.find(|action| action.kind == "item").ok_or("no throw")?;
    let place = throw
        .point
        .map(|at| Vec3::from_array(at.map(|part| part as f32)));
    Ok((place, throw.target.is_some()))
}

#[test]
fn a_throw_goes_to_the_floor_and_shows_whom_it_would_hit() -> Checked {
    let (content, mut robot) = fighting(|module| {
        blast(module);
        // The enemy stands apart from the player, with nothing before them.
        interact_common::move_object(module, "Creature List", 0, 7.0, 1.0);
        interact_common::move_object(module, "Door List", 0, 9.0, 5.0);
        interact_common::move_object(module, "Placeable List", 0, 9.0, 5.0);
    })?;
    robot.wait(0.5)?;
    robot
        .hold(Key::KeyE, true)?
        .wait_until("one is seen", |robot| {
            let tree = &*robot.tree();
            let play = tree.resource::<Play>();
            play.is_some_and(|play| !visible_enemies(tree, play).is_empty())
        })?;
    robot.hold(Key::KeyE, false)?.wait(0.2)?;
    assert!(struck(&mut robot).is_empty(), "nothing is aimed yet");
    let tree = &*robot.tree();
    let play = tree.resource::<Play>().ok_or("there is no game")?;
    let enemy = *visible_enemies(tree, play).first().ok_or("no enemy")?;
    let (feet, id) = (play.position(enemy), play.stepper.entity_id(enemy));
    let view = tree.resource::<View>().ok_or("no view")?;
    // Something may stand before a part of them.
    let parts = (2..18).map(|tenths| feet + Vec3::Y * tenths as f32 * 0.1);
    let parts = parts.filter_map(|part| view.camera.project(part, content.size));
    let mut on_body = None;
    for part in parts.collect::<Vec<_>>() {
        robot.hover_at(part)?.wait(0.2)?;
        let view = robot.tree().resource::<View>();
        if view.and_then(|view| view.hovered) == id {
            on_body = Some(part);
            break;
        }
    }
    let on_body = on_body.ok_or("the enemy cannot be pointed at")?;

    // The mouse is on the enemy, and still it is the floor that is aimed at.
    robot.press("KeyG")?.wait(0.3)?;
    look(&mut robot, "hud throw")?;
    let marks = struck(&mut robot);
    assert_eq!(marks.len(), 1, "{marks:?}");
    let off = (marks[0] - feet).with_y(0.0).length();
    assert!(off < 0.1, "the mark is {off} m from the enemy");
    robot.click_at(MouseButton::Left, on_body)?;
    let (place, is_for_someone) = thrown(&mut robot)?;
    assert!(place.is_some() && !is_for_someone, "{place:?}");
    robot.wait(0.1)?;
    assert!(struck(&mut robot).is_empty(), "nothing is aimed any more");
    Ok(())
}

#[test]
fn what_is_shown_names_the_buttons_of_a_gamepad_while_one_is_used() -> Checked {
    let (_content, mut robot) = fighting(|_| ())?;
    robot
        .press("Space")?
        .expect("#paused > Paused")?
        .expect("Space")?;
    look(&mut robot, "hud paused keys")?;
    // What is on the caps of the slots is only painted, so it is written here as well.
    let texts = follow(
        |tree| {
            let of = |action| slots::hint_text(tree, action);
            ["quick_item_1", "toggle_stealth", "open_bar_picker"].map(of)
        },
        |_, texts| label(&format!("caps {}", texts.join(" ; "))),
    );
    let root = robot.tree().root();
    robot.tree().add(root, texts);
    robot.expect("caps V ; Z ; Y")?;
    connect(&mut robot)?;
    tap(&mut robot, PadButton::RightStick)?;
    robot
        .expect("#paused > Paused")?
        .expect("View")?
        .expect_gone("Space")?;
    robot.expect("caps Up ; LT ; ")?;
    look(&mut robot, "hud paused gamepad")?;
    // That button lets the game go on.
    tap(&mut robot, PadButton::Back)?;
    robot.expect_gone("#paused")?;
    Ok(())
}

#[test]
fn whoever_takes_the_lead_brings_their_own_powers_to_the_bar_at_once() -> Checked {
    let (_content, mut robot) = fighting(|module| {
        interact_common::move_object(module, "Creature List", 0, 40.0, 40.0);
        party_common::add_creature(module, "syn_friend", [4.0, 1.0, 0.0]);
        let friend = call("GetObjectByTag", vec![s("syn_friend")]);
        let joins = d("AddPartyMember", vec![E::I(2), friend]);
        module.script("syn_begin", vec![joins]);
    })?;
    robot.wait(0.5)?;
    let seen = |robot: &mut Robot| -> Result<(bool, bool), BoxError> {
        let stepper = &play(robot)?.stepper;
        let leads = stepper.leader_id() == stepper.player_id();
        let fight = robot.tree().resource::<Fight>().ok_or("no fight")?;
        let is_power = |slot: &Slot| matches!(slot.deed, Some(Deed::Power(_)));
        Ok((leads, fight.slots.iter().any(is_power)))
    };
    assert_eq!(seen(&mut robot)?, (true, true), "the player has a power");
    // Several times, since the powers are asked for only once in so many frames.
    for round in 0..4 {
        for leads in [false, true] {
            robot.press("Tab")?;
            robot.wait_until("someone else leads", |robot| {
                seen(robot).is_ok_and(|seen| seen.0 == leads)
            })?;
            robot.frame()?;
            assert_eq!(seen(&mut robot)?, (leads, leads), "round {round}");
        }
    }
    Ok(())
}

#[test]
fn the_bar_is_arranged() -> Checked {
    let (_content, mut robot) = fighting(|_| ())?;
    robot.press("KeyY")?.expect("#bar picker")?;
    look(&mut robot, "bar picker")?;
    robot.press("KeyY")?.expect_gone("#bar picker")?;
    robot.press("Space")?.expect("#paused")?;
    Ok(())
}

#[test]
fn a_locked_box_can_be_opened_in_several_ways() -> Checked {
    let (content, mut robot) = fighting(|module| {
        use_common::locked_container(module);
        // One blow is enough.
        module.set("syn_p.utp", "HP", Value::Short(1));
        module.set("syn_p.utp", "CurrentHP", Value::Short(1));
        module.set("syn_p.utp", "Hardness", Value::Byte(0));
    })?;
    let view = robot.tree().resource::<View>().ok_or("no view")?.clone();
    let window = content.size;
    let place = {
        let stepper = &play(&mut robot)?.stepper;
        let all = 0..stepper.entity_count();
        let of_box = |index: &usize| stepper.entity_kind(*index) == Some(EntityKind::Placeable);
        all.into_iter().find(of_box).ok_or("no box")?
    };
    let at = play(&mut robot)?.position(place) + Vec3::Y * 0.3;
    let at = view.camera.project(at, window).ok_or("it cannot be seen")?;
    robot
        .hover_at(at)?
        .wait(0.2)?
        .click_at(MouseButton::Left, at)?;
    robot.expect("Bash")?;
    look(&mut robot, "locked")?;
    robot.click("Bash")?;
    robot.patience = std::time::Duration::from_secs(20);
    robot.wait_until("it is bashed", |robot| {
        play(robot).is_ok_and(|play| play.stepper.object_actions(place).is_empty())
    })?;
    Ok(())
}

/// A locked door beside the player, and nobody near who would start a fight. Which of all things it is comes with it.
fn locked_door() -> Result<(common::Content, Robot, usize), BoxError> {
    let (content, mut robot) = fighting(|module| {
        use_common::locked_door(module);
        // Whoever tries opens it.
        module.set("syn_d.utd", "OpenLockDC", Value::Byte(1));
        interact_common::move_object(module, "Creature List", 0, 11.0, 5.0);
        interact_common::move_object(module, "Door List", 0, 2.5, 1.0);
        interact_common::move_object(module, "Placeable List", 0, 9.0, 1.0);
    })?;
    robot.patience = std::time::Duration::from_secs(20);
    let stepper = &play(&mut robot)?.stepper;
    let is_door = |index: &usize| stepper.entity_kind(*index) == Some(EntityKind::Door);
    let door = (0..stepper.entity_count()).find(is_door);
    Ok((content, robot, door.ok_or("no door")?))
}

/// Turn until the middle of the picture points at something.
fn turn_to(robot: &mut Robot, wanted: usize) -> Checked {
    robot
        .hold(Key::KeyE, true)?
        .wait_until("it is in the middle", |robot| {
            aim::target(robot.tree()) == Some(wanted)
        })?;
    robot.hold(Key::KeyE, false)?;
    Ok(())
}

fn look_with_mouse(robot: &mut Robot) -> Checked {
    aim::allow(robot.tree(), true);
    robot.wait_until("the mouse looks", |robot| {
        robot.game().window().mouse_mode() == MouseMode::Captured
    })?;
    Ok(())
}

fn is_unlocked(robot: &mut Robot, door: usize) -> Checked {
    robot.wait_until("it is unlocked", |robot| {
        play(robot).is_ok_and(|play| play.stepper.object_actions(door).is_empty())
    })?;
    Ok(())
}

/// The ways to open what is locked, all of them there.
fn sees_ways(robot: &mut Robot) -> Checked {
    for way in [
        "The door is locked",
        "Try to open",
        "Security",
        "Bash",
        "Cancel",
    ] {
        robot.expect(way)?;
    }
    Ok(())
}

#[test]
fn a_click_on_a_locked_door_offers_the_ways_to_open_it() -> Checked {
    let (content, mut robot, door) = locked_door()?;
    let mut at = None;
    robot
        .hold(Key::KeyE, true)?
        .wait_until("the door is seen", |robot| {
            let view = robot.tree().resource::<View>().map(|view| view.camera);
            let place = play(robot).map(|play| play.position(door) + Vec3::Y);
            at = view
                .zip(place.ok())
                .and_then(|(camera, place)| camera.project(place, content.size))
                .filter(|at| (at.x / content.size.x - 0.5).abs() < 0.2);
            at.is_some()
        })?;
    robot.hold(Key::KeyE, false)?;
    let at = at.ok_or("the door cannot be seen")?;
    robot
        .hover_at(at)?
        .wait(0.2)?
        .click_at(MouseButton::Left, at)?;
    sees_ways(&mut robot)?;
    look(&mut robot, "door cursor")?;
    // The menu begins where one clicked, however large the interface is.
    let tree = robot.tree();
    assert!((tree.ui_scale() - 1.0).abs() > 0.1, "nothing is scaled");
    let menu = tree.focused().and_then(|menu| tree.window_rect(menu));
    let off = menu.map(|menu| menu.min.distance(at));
    assert!(off.is_some_and(|off| off < 4.0), "{off:?} from {at}");
    robot.click("Security")?;
    is_unlocked(&mut robot, door)?;
    Ok(())
}

#[test]
fn a_locked_door_offers_them_too_while_the_mouse_looks() -> Checked {
    let (_content, mut robot, door) = locked_door()?;
    look_with_mouse(&mut robot)?;
    turn_to(&mut robot, door)?;
    robot.click_at(MouseButton::Left, Vec2::new(40.0, 40.0))?;
    sees_ways(&mut robot)?;
    // One needs the pointer to choose.
    robot.wait(0.1)?;
    assert_eq!(robot.game().window().mouse_mode(), MouseMode::Free);
    look(&mut robot, "door mouse look")?;
    robot.click("Security")?;
    is_unlocked(&mut robot, door)?;
    assert_eq!(robot.game().window().mouse_mode(), MouseMode::Captured);
    robot.expect_gone("The door is locked")?;
    Ok(())
}

/// Some boxes are locked and cannot be used otherwise: they have no action of their own, but Security and Bash open them.
#[test]
fn a_box_that_only_can_be_forced_is_meant_while_the_mouse_looks() -> Checked {
    let (content, mut robot) = fighting(|module| {
        use_common::locked_container(module);
        module.set("syn_p.utp", "Useable", Value::Byte(0));
        interact_common::move_object(module, "Creature List", 0, 11.0, 5.0);
        interact_common::move_object(module, "Placeable List", 0, 3.0, 1.5);
    })?;
    let stepper = &play(&mut robot)?.stepper;
    let mut all = 0..stepper.entity_count();
    let place = all
        .find(|index| stepper.entity_kind(*index) == Some(EntityKind::Placeable))
        .ok_or("no box")?;
    let list = stepper.affordances();
    let own = list
        .iter()
        .find(|one| Some(one.target) == stepper.entity_id(place))
        .ok_or("nothing can be done with it")?;
    assert!(own.action.is_none() && !own.extra.is_empty(), "{own:?}");
    look_at(&mut robot, &content, place, 0.35)?;
    look(&mut robot, "forced box")?;
    assert_eq!(aim::target(robot.tree()), Some(place));
    robot.click_at(MouseButton::Left, Vec2::new(40.0, 40.0))?;
    robot.expect("Security")?.expect("Bash")?;
    Ok(())
}

#[test]
fn letting_go_of_the_button_chooses_nothing_while_the_mouse_looks() -> Checked {
    let (_content, mut robot, door) = locked_door()?;
    look_with_mouse(&mut robot)?;
    turn_to(&mut robot, door)?;
    let click = |robot: &mut Robot| -> Checked {
        for pressed in [true, false] {
            robot.game().mouse_button(MouseButton::Left, pressed);
            robot.frame()?.frame()?;
        }
        Ok(())
    };
    click(&mut robot)?;
    sees_ways(&mut robot)?;
    // The pointer stays where this was, and the next menu opens in the same place.
    robot.click("Cancel")?.expect_gone("The door is locked")?;
    robot.wait_until("the mouse looks", |robot| {
        robot.game().window().mouse_mode() == MouseMode::Captured
    })?;
    click(&mut robot)?;
    robot.wait(0.2)?;
    assert!(robot.sees("The door is locked"), "the menu is gone again");
    robot.click("Security")?;
    is_unlocked(&mut robot, door)?;
    Ok(())
}

#[test]
fn a_locked_door_offers_them_too_to_a_gamepad() -> Checked {
    let (_content, mut robot, door) = locked_door()?;
    connect(&mut robot)?;
    // Any button, so that it is what was used last.
    tap(&mut robot, PadButton::RightStick)?;
    robot.hold_axis(PadAxis::RightX, 1.0)?;
    robot.wait_until("it is in the middle", |robot| {
        aim::target(robot.tree()) == Some(door)
    })?;
    robot.hold_axis(PadAxis::RightX, 0.0)?;
    tap(&mut robot, PadButton::South)?;
    sees_ways(&mut robot)?;
    look(&mut robot, "door gamepad")?;
    // The right button leaves it, and nothing is done.
    tap(&mut robot, PadButton::East)?;
    robot.expect_gone("The door is locked")?;
    assert!(doing(&mut robot)?.is_empty());
    tap(&mut robot, PadButton::South)?;
    sees_ways(&mut robot)?;
    // "Try to open" is the first, and this the second.
    tap(&mut robot, PadButton::DpadDown)?;
    tap(&mut robot, PadButton::DpadDown)?;
    look(&mut robot, "door gamepad second")?;
    tap(&mut robot, PadButton::South)?;
    robot.expect_gone("The door is locked")?;
    is_unlocked(&mut robot, door)?;
    Ok(())
}

#[test]
fn what_is_aimed_is_thrown_while_the_mouse_looks() -> Checked {
    let (_content, mut robot, door) = locked_door()?;
    look_with_mouse(&mut robot)?;
    turn_to(&mut robot, door)?;
    robot.press("KeyG")?.expect("#saying")?;
    robot.click_at(MouseButton::Left, Vec2::new(40.0, 40.0))?;
    robot.wait(0.2)?;
    robot.expect_gone("The door is locked")?;
    assert_eq!(doing(&mut robot)?, ["item"]);
    Ok(())
}

#[test]
fn an_enemy_is_attacked_in_other_ways_with_shift_and_ctrl_while_the_mouse_looks() -> Checked {
    let (_content, mut robot) = fighting(|_| ())?;
    robot.patience = std::time::Duration::from_secs(20);
    look_with_mouse(&mut robot)?;
    let enemy = {
        let stepper = &play(&mut robot)?.stepper;
        let mut all = 0..stepper.entity_count();
        all.find(|index| stepper.is_attackable(*index))
            .ok_or("no enemy")?
    };
    turn_to(&mut robot, enemy)?;
    let click = |robot: &mut Robot, key: Key| -> Checked {
        robot.hold(key, true)?;
        robot.click_at(MouseButton::Left, Vec2::new(40.0, 40.0))?;
        robot.hold(key, false)?;
        Ok(())
    };
    click(&mut robot, Key::ShiftLeft)?;
    click(&mut robot, Key::ShiftLeft)?;
    assert_eq!(doing(&mut robot)?, ["attack", "attack"]);
    click(&mut robot, Key::ControlLeft)?;
    robot.expect("Computer Use")?.press("Escape")?;
    robot.expect_gone("Computer Use")?;
    assert!(!robot.sees("#pause"));
    Ok(())
}

#[test]
fn a_click_means_what_is_below_the_pointer_when_the_interface_is_scaled() -> Checked {
    let (content, mut robot) = fighting(|_| ())?;
    robot.patience = std::time::Duration::from_secs(20);
    robot.hold(Key::KeyE, true)?.wait_until(
        "one is seen near the middle, with no door before it",
        |robot| {
            let tree = &*robot.tree();
            let (Some(play), Some(view)) = (tree.resource::<Play>(), tree.resource::<View>())
            else {
                return false;
            };
            let enemy = visible_enemies(tree, play).first().copied();
            let at = enemy.map(|enemy| play.position(enemy) + Vec3::Y);
            let at = at.and_then(|at| view.camera.project(at, content.size));
            at.is_some_and(|at| (at.x / content.size.x - 0.5).abs() < 0.15)
        },
    )?;
    robot.hold(Key::KeyE, false)?.wait(0.2)?;
    let tree = &*robot.tree();
    assert!((tree.ui_scale() - 1.0).abs() > 0.1, "nothing is scaled");
    let view = tree.resource::<View>().ok_or("no view")?;
    let play = tree.resource::<Play>().ok_or("no game")?;
    let enemy = visible_enemies(tree, play)[0];
    let at = play.position(enemy) + Vec3::Y;
    let at = view.camera.project(at, content.size);
    let at = at.ok_or("it cannot be seen")?;
    robot.hover_at(at)?.wait(0.1)?;
    robot.click_at(MouseButton::Left, at)?;
    assert_eq!(doing(&mut robot)?, ["attack"]);
    Ok(())
}

/// The leader stands right before a force field, with an enemy further on.
fn field_behind() -> Result<(common::Content, Robot, [usize; 2]), BoxError> {
    field_at([3.0, 0.3], 0.0)
}

fn glow(document: &mut serde_json::Value) {
    for material in document["materials"].as_array_mut().into_iter().flatten() {
        material["extras"]["kotor"]["blending"] = "additive".into();
    }
}

/// The leader stands at 3.6 and 1 m, an enemy at 7 and 1 m, and a force field here, turned so far.
fn field_at(
    place: [f32; 2],
    bearing: f32,
) -> Result<(common::Content, Robot, [usize; 2]), BoxError> {
    door_at(place, bearing, glow)
}

/// The same with a door that looks as `change` makes it.
fn door_at(
    [x, y]: [f32; 2],
    bearing: f32,
    change: impl FnOnce(&mut serde_json::Value),
) -> Result<(common::Content, Robot, [usize; 2]), BoxError> {
    let mut module = use_common::module();
    module.set("syn_c.utc", "MaxHitPoints", Value::Short(400));
    module.set("syn_c.utc", "CurrentHitPoints", Value::Short(400));
    module.set("syn_c.utc", "HitPoints", Value::Short(400));
    use_common::locked_door(&mut module);
    interact_common::move_object(&mut module, "Creature List", 0, 7.0, 1.0);
    interact_common::move_object(&mut module, "Door List", 0, x, y);
    transition_common::set_git_field(
        &mut module,
        "Door List",
        0,
        "Bearing",
        Value::Float(bearing),
    );
    interact_common::move_object(&mut module, "Placeable List", 0, 9.0, 5.0);
    let mut content = common::Content::furnished(module.files(), Some("beta:2"), &[])?;
    content.size = Vec2::new(640.0, 360.0);
    edit(&content, "syn_md", change)?;
    let mut robot = content.robot()?;
    robot.game().delta = 0.05;
    robot.patience = std::time::Duration::from_secs(20);
    let play = play(&mut robot)?;
    let leader = play.stepper.leader_id().ok_or("nobody leads")?;
    let at = Position {
        x_mm: 3600,
        y_mm: 1000,
        z_mm: 0,
    };
    assert!(play.stepper.world.test_set_position(leader, at));
    let find = |kind| {
        let mut all = 0..play.stepper.entity_count();
        all.find(|index| play.stepper.entity_kind(*index) == Some(kind))
            .ok_or("it is not there")
    };
    let both = [find(EntityKind::Creature)?, find(EntityKind::Door)?];
    robot.wait(0.3)?;
    Ok((content, robot, both))
}

/// Turn the camera with the mouse until something is in the middle, so far above its feet.
fn look_at(robot: &mut Robot, content: &common::Content, index: usize, high: f32) -> Checked {
    look_with_mouse(robot)?;
    robot.wait_until("one looks at it", |robot| {
        let view = robot.tree().resource::<View>().map(|view| view.camera);
        let place = play(robot).map(|play| play.position(index) + Vec3::Y * high);
        let at = view
            .zip(place.ok())
            .and_then(|(camera, place)| camera.project(place, content.size));
        let off = at.map_or(Vec2::X * 100.0, |at| at - content.size / 2.0);
        aim::push(robot.tree(), off * 0.3, "controls.mouse_sensitivity");
        off.length() < 6.0
    })?;
    robot.wait(0.1)?;
    Ok(())
}

#[test]
fn the_mouse_does_nothing_while_the_player_is_in_another_program() -> Checked {
    fn eye(robot: &mut Robot) -> Result<Vec3, BoxError> {
        robot.wait(0.3)?;
        let view = robot.tree().resource::<View>().ok_or("no view")?;
        Ok(Vec3::from(view.camera.transform.translation))
    }
    fn stir(robot: &mut Robot, delta: Vec2, lines: f32) {
        let position = Vec2::splat(200.0);
        let modifiers = Modifiers::default();
        robot.game().event(InputEvent::MouseMotion {
            position,
            delta,
            modifiers,
        });
        robot.game().wheel(position, Vec2::new(0.0, lines));
    }
    let (_content, mut robot, _) = field_behind()?;
    for looks in [true, false] {
        if looks {
            look_with_mouse(&mut robot)?;
        } else {
            aim::allow(robot.tree(), false);
        }
        robot.wait(1.0)?;
        robot.game().event(InputEvent::Focus(false));
        let before = eye(&mut robot)?;
        stir(&mut robot, Vec2::new(150.0, 0.0), 3.0);
        let away = eye(&mut robot)?;
        assert!(before.distance(away) < 0.01, "{before} became {away}");
        if !looks {
            assert_eq!(aim::pointer(robot.tree()), None);
        }
        robot.game().event(InputEvent::Focus(true));
        // The wheel works in both, so it shows that the mouse counts again.
        stir(&mut robot, Vec2::new(150.0, 0.0), -3.0);
        let back = eye(&mut robot)?;
        assert!(before.distance(back) > 0.1, "{before} stayed {back}");
    }
    Ok(())
}

#[test]
fn a_force_field_behind_the_leader_does_not_take_the_click() -> Checked {
    let (content, mut robot, [enemy, field]) = field_behind()?;
    look_at(&mut robot, &content, enemy, 1.0)?;
    look(&mut robot, "field behind")?;
    let camera = robot.tree().resource::<View>().ok_or("no view")?.camera;
    let eye = Vec3::from(camera.transform.translation);
    let (at, own) = {
        let play = play(&mut robot)?;
        let leader = play.stepper.leader_index().ok_or("nobody leads")?;
        (play.position(field), play.position(leader))
    };
    assert!(
        eye.x < at.x && at.x < own.x,
        "the field at {at} is not between the camera at {eye} and the leader at {own}"
    );
    assert_eq!(aim::target(robot.tree()), Some(enemy));
    Ok(())
}

/// The camera looks over the right shoulder, so it can be beyond a field along which the leader stands.
#[test]
fn a_force_field_beside_the_leader_does_not_take_the_click() -> Checked {
    let (content, mut robot, [enemy, field]) = field_at([4.6, 0.72], std::f32::consts::FRAC_PI_2)?;
    look_at(&mut robot, &content, enemy, 1.0)?;
    look(&mut robot, "field beside")?;
    let camera = robot.tree().resource::<View>().ok_or("no view")?.camera;
    let (eye, way) = camera.ray(content.size / 2.0, content.size);
    let (at, own) = {
        let play = play(&mut robot)?;
        let leader = play.stepper.leader_index().ok_or("nobody leads")?;
        (play.position(field), play.position(leader))
    };
    // Where one looks through it.
    let through = eye + way * ((at.z - eye.z) / way.z);
    assert!(
        own.z < at.z && at.z < eye.z && through.x > own.x && (through.x - at.x).abs() < 0.8,
        "from {eye} one looks through the field at {at} in {through}, and the leader is at {own}"
    );
    assert_eq!(aim::target(robot.tree()), Some(enemy));
    Ok(())
}

#[test]
fn a_force_field_before_the_leader_can_be_clicked() -> Checked {
    let (content, mut robot, [_, field]) = field_behind()?;
    look_at(&mut robot, &content, field, 1.0)?;
    assert_eq!(aim::target(robot.tree()), Some(field));
    robot.click_at(MouseButton::Left, Vec2::new(40.0, 40.0))?;
    sees_ways(&mut robot)?;
    look(&mut robot, "field before")?;
    Ok(())
}

/// A shut door that has a pane before it, and the camera and the leader have that between them.
#[test]
fn a_door_with_a_pane_is_no_force_field() -> Checked {
    let (content, mut robot, [_, door]) = door_at([5.0, 1.0], 0.0, |document| {
        let mut own = document["meshes"][0].clone();
        let mut glass = document["materials"][0].clone();
        glass["extras"]["kotor"]["blending"] = "additive".into();
        let materials = document["materials"].as_array_mut().expect("materials");
        materials.push(glass);
        let last = materials.len() - 1;
        for part in own["primitives"].as_array_mut().into_iter().flatten() {
            part["material"] = last.into();
        }
        let meshes = document["meshes"].as_array_mut().expect("meshes");
        meshes.push(own);
        let mesh = meshes.len() - 1;
        let pane =
            serde_json::json!({ "name": "pane", "mesh": mesh, "translation": [-2.0, 0.0, 0.0] });
        add_node(document, pane);
    })?;
    look_at(&mut robot, &content, door, 1.0)?;
    aim::allow(robot.tree(), false);
    robot.wait(0.3)?;
    look(&mut robot, "door with a pane")?;
    let camera = robot.tree().resource::<View>().ok_or("no view")?.camera;
    let eye = camera.transform.translation;
    assert!(eye.x < 2.9, "the camera at {eye} is not behind the pane");
    let play = play(&mut robot)?;
    let (at, door) = (play.position(door), play.stepper.entity_id(door));
    // Everywhere on it, but for where the leader stands before it.
    let mut missed = Vec::new();
    for (across, up) in (0..36).map(|i| (i % 6, i / 6)) {
        let place = at + Vec3::new(-0.1, 0.5 + 0.3 * up as f32, 0.12 * across as f32 - 0.7);
        let pixel = camera
            .project(place, content.size)
            .ok_or("it is not seen")?;
        robot.hover_at(pixel)?.wait(0.05)?;
        let hovered = robot
            .tree()
            .resource::<View>()
            .and_then(|view| view.hovered);
        if hovered != door {
            missed.push((across, up));
        }
    }
    assert!(missed.is_empty(), "it is not chosen at {missed:?}");
    Ok(())
}

#[test]
fn nobody_stays_chosen_in_another_game() -> Checked {
    let (content, mut robot, [enemy, _]) = field_behind()?;
    let play_before = play(&mut robot)?;
    let (id, game) = (play_before.stepper.entity_id(enemy), play_before.game);
    let view = robot.tree().resource_mut::<View>().ok_or("no view")?;
    view.selected = id;
    robot.wait(0.1)?;
    let selected = |robot: &mut Robot| {
        let view = robot.tree().resource::<View>();
        view.and_then(|view| view.selected)
    };
    assert_eq!(selected(&mut robot), id);
    let session = content.options().open()?;
    play(&mut robot)?.replace(session);
    robot.frame()?;
    robot.wait_for_load("another game", |robot| {
        let is_other = play(robot).is_ok_and(|play| play.game != game);
        let view = robot.tree().resource::<View>();
        is_other && view.is_some_and(|view| view.ready)
    })?;
    robot.wait(0.1)?;
    let play = play(&mut robot)?;
    assert_eq!(
        play.stepper.entity_id(enemy),
        id,
        "the numbers are the same"
    );
    assert_eq!(selected(&mut robot), None);
    Ok(())
}

#[test]
fn the_ways_to_open_a_door_are_not_offered_in_another_game() -> Checked {
    let (content, mut robot, door) = locked_door()?;
    look_with_mouse(&mut robot)?;
    turn_to(&mut robot, door)?;
    robot.click_at(MouseButton::Left, Vec2::new(40.0, 40.0))?;
    sees_ways(&mut robot)?;
    let game = play(&mut robot)?.game;
    let session = content.options().open()?;
    play(&mut robot)?.replace(session);
    robot.frame()?;
    robot.wait_for_load("another game", |robot| {
        let is_other = play(robot).is_ok_and(|play| play.game != game);
        let view = robot.tree().resource::<View>();
        is_other && view.is_some_and(|view| view.ready)
    })?;
    robot.wait(0.3)?;
    assert!(!menu::is_open(robot.tree()));
    robot.expect_gone("Bash")?;
    Ok(())
}

/// Whoever was clicked is attacked, but the middle of the picture points at something else as soon as the player looks there.
#[test]
fn whoever_was_clicked_is_not_meant_when_one_looks_at_something_else() -> Checked {
    let mut module = use_common::module();
    module.set("syn_c.utc", "MaxHitPoints", Value::Short(400));
    module.set("syn_c.utc", "CurrentHitPoints", Value::Short(400));
    module.set("syn_c.utc", "HitPoints", Value::Short(400));
    use_common::locked_door(&mut module);
    interact_common::move_object(&mut module, "Creature List", 0, 7.0, 1.0);
    interact_common::move_object(&mut module, "Door List", 0, 6.5, 2.6);
    interact_common::move_object(&mut module, "Placeable List", 0, 9.0, 5.0);
    let mut content = common::Content::furnished(module.files(), Some("beta:2"), &[])?;
    content.size = Vec2::new(640.0, 360.0);
    let mut robot = content.robot()?;
    robot.game().delta = 0.05;
    robot.patience = std::time::Duration::from_secs(20);
    let find = |robot: &mut Robot, kind| {
        let stepper = &play(robot)?.stepper;
        let mut all = 0..stepper.entity_count();
        let found = all.find(|index| stepper.entity_kind(*index) == Some(kind));
        found.ok_or_else(|| BoxError::from("it is not there"))
    };
    let enemy = find(&mut robot, EntityKind::Creature)?;
    let door = find(&mut robot, EntityKind::Door)?;
    look_at(&mut robot, &content, enemy, 1.0)?;
    robot.click_at(MouseButton::Left, Vec2::new(40.0, 40.0))?;
    robot.wait(0.1)?;
    assert_eq!(doing(&mut robot)?, ["attack"]);
    look_at(&mut robot, &content, door, 1.0)?;
    look(&mut robot, "another target")?;
    assert_eq!(aim::target(robot.tree()), Some(door));
    // Whoever was chosen with the key for the next enemy is meant, though the door is in the middle, until one looks away.
    robot.press("KeyF")?.wait(0.1)?;
    assert_eq!(aim::target(robot.tree()), Some(enemy));
    for way in [1.0, -1.0] {
        aim::push(
            robot.tree(),
            Vec2::X * 100.0 * way,
            "controls.mouse_sensitivity",
        );
        robot.wait(0.1)?;
    }
    look_at(&mut robot, &content, door, 1.0)?;
    assert_eq!(aim::target(robot.tree()), Some(door));
    Ok(())
}
