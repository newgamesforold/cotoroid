// SPDX-License-Identifier: GPL-3.0-or-later
//! The pages with something on them: things, a store, a level, a party and a map. The modules are those of the core's own
//! tests.

use crate::common;
use crate::galaxy_fixture;
use crate::items_common;
use crate::k2_common::K2Module;
use crate::pazaak_fixture;
use crate::screens_fixture;
use crate::scripts_common::{E, St, TestModule, call, d, s, tag};
use cotoroid_core::items::slots;
use cotoroid_formats::gff::{Struct, Value};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::EntityKind;
use cotoroid_siloxide::play::Play;
use cotoroid_siloxide::ui::bay::{Frame, PANELS};
use cotoroid_siloxide::ui::chart::Chart;
use cotoroid_siloxide::ui::{Page, Shown, member, shown};
use siloxide::canvas::TextureId;
use siloxide::input::{Binding, PadButton, PadId};
use siloxide::prelude::*;
use siloxide::settings::SettingsTree;
use siloxide::testing::Robot;
use siloxide::world::Rig;

type Checked = Result<(), BoxError>;

fn player() -> E {
    call("GetFirstPC", vec![])
}

fn at_load(module: &mut TestModule, body: Vec<St>) {
    module.script("syn_begin", body);
    module.on_module_load("syn_begin");
}

fn robot(module: &TestModule, class: Option<&str>) -> Result<(common::Content, Robot), BoxError> {
    let mut content = common::Content::of(module.files(), class)?;
    if std::env::var_os("COTOROID_PICTURES").is_some() {
        content.size = Vec2::new(1280.0, 720.0);
    }
    let robot = content.robot()?;
    Ok((content, robot))
}

/// Keep a picture of what is shown, if someone wants to look: `COTOROID_PICTURES=folder cargo test --test integration pages::`.
fn look(robot: &mut Robot, name: &str) -> Checked {
    if let Some(folder) = std::env::var_os("COTOROID_PICTURES") {
        let file = std::path::Path::new(&folder).join(format!("{name}.png"));
        robot.wait(0.1)?.save_picture(file)?;
    }
    Ok(())
}

fn play(robot: &mut Robot) -> Result<&mut Play, BoxError> {
    robot
        .tree()
        .resource_mut::<Play>()
        .ok_or_else(|| "there is no game".into())
}

/// The names of what someone wears, and where.
fn worn(robot: &mut Robot) -> Result<Vec<(u8, String)>, BoxError> {
    let stepper = &play(robot)?.stepper;
    let leader = stepper
        .leader_id()
        .or_else(|| stepper.player_id())
        .ok_or("nobody leads")?;
    let worn = stepper.equipment(leader);
    Ok(worn
        .iter()
        .map(|worn| (worn.slot, worn.item.tag.clone()))
        .collect())
}

#[test]
fn the_key_that_takes_everything_closes_the_box() -> Checked {
    let (_content, mut robot) = robot(&items_common::items_module(), None)?;
    let stepper = &mut play(&mut robot)?.stepper;
    let things = stepper.module_view().ok_or("no module")?.entities.iter();
    let first = things
        .filter(|one| one.kind == EntityKind::Placeable)
        .find_map(|one| stepper.index_of(one.id));
    let first = first.ok_or("no box")?;
    let sent = stepper.interact(first);
    sent.map_err(|error| format!("{error:?}"))?;
    robot.expect("#container")?.expect("SYN_BLASTER")?;
    robot.press("KeyR")?.expect_gone("#container")?;
    assert_eq!(shown(robot.tree()), Shown::World);
    robot
        .press("KeyI")?
        .click("#to the pack")?
        .expect("#pack > SYN_BLASTER")?;
    Ok(())
}

/// The key on the button that takes everything.
fn take_all_key(robot: &mut Robot) -> Result<String, BoxError> {
    let node = robot.node("Take all")?;
    let button = robot.tree().get::<Button>(node).ok_or("no button")?;
    Ok(button.hint.clone())
}

#[test]
fn the_button_that_takes_everything_names_its_key() -> Checked {
    let (_content, mut robot) = robot(&items_common::items_module(), None)?;
    let stepper = &mut play(&mut robot)?.stepper;
    let things = stepper.module_view().ok_or("no module")?.entities.iter();
    let first = things
        .filter(|one| one.kind == EntityKind::Placeable)
        .find_map(|one| stepper.index_of(one.id));
    let sent = stepper.interact(first.ok_or("no box")?);
    sent.map_err(|error| format!("{error:?}"))?;
    robot.expect("#container")?.expect("SYN_BLASTER")?;
    assert_eq!(take_all_key(&mut robot)?, "R");
    look(&mut robot, "container key")?;

    let other = "KeyT".parse::<Binding>()?;
    let actions = &mut robot.game().input().actions;
    actions.set_bindings("loot_take_all", [other]);
    robot.wait(0.1)?;
    assert_eq!(take_all_key(&mut robot)?, "T");

    let pad = PadId(0);
    let name = "a gamepad".to_owned();
    robot.game().event(InputEvent::PadConnected { pad, name });
    let tap = |robot: &mut Robot, button: PadButton| -> Checked {
        for pressed in [true, false] {
            let event = InputEvent::PadButton {
                pad,
                button,
                pressed,
            };
            robot.game().event(event);
            robot.frame()?.frame()?;
        }
        robot.wait(0.1)?;
        Ok(())
    };
    tap(&mut robot, PadButton::DpadDown)?;
    assert_eq!(take_all_key(&mut robot)?, "X");
    look(&mut robot, "container button")?;
    tap(&mut robot, PadButton::West)?;
    robot.expect_gone("#container")?;
    Ok(())
}

#[test]
fn things_are_taken_out_of_a_box_and_worn() -> Checked {
    let (_content, mut robot) = robot(&items_common::items_module(), None)?;
    let stepper = &mut play(&mut robot)?.stepper;
    let things = stepper.module_view().ok_or("no module")?.entities.iter();
    let first = things
        .filter(|one| one.kind == EntityKind::Placeable)
        .map(|one| one.id)
        .next();
    let first = first
        .and_then(|one| stepper.index_of(one))
        .ok_or("no box")?;
    stepper
        .interact(first)
        .map_err(|error| format!("{error:?}"))?;
    robot.expect("#container")?.expect("SYN_BLASTER")?;
    look(&mut robot, "container")?;
    robot.click("SYN_BLASTER")?.expect_gone("SYN_BLASTER")?;
    robot
        .click("Take all")?
        .click("Close")?
        .expect_gone("#container")?;

    robot
        .press("KeyI")?
        .click("#to the pack")?
        .expect("#pack > SYN_BLASTER")?;
    look(&mut robot, "inventory")?;
    // The keys turn to the next kind of things and back, and words are looked for in the names.
    let listed = |count: usize| {
        move |robot: &mut Robot| {
            let mut lists = robot.tree().iter::<LongList>();
            lists.next().is_some_and(|(_, list)| list.len() == count)
        }
    };
    // The keys go from one end of a long list to the other.
    robot
        .wait_until("both are listed", listed(2))?
        .press("ArrowDown")?
        .press("End")?
        .expect("#card > SYN_MEDPAC")?
        .press("Home")?
        .expect("#card > SYN_BLASTER")?
        .press("PageDown")?
        .expect("#card > SYN_MEDPAC")?;
    robot
        .wait_until("both are listed", listed(2))?
        .press("BracketRight")?
        .wait_until("only the weapon is listed", listed(1))?
        .press("BracketLeft")?
        .wait_until("both are listed again", listed(2))?
        .fill("#search", "med")?
        .wait_until("one was found", listed(1))?;
    look(&mut robot, "inventory search")?;
    // What is typed there opens no other page.
    robot.press("KeyM")?.press("KeyP")?.press("BracketRight")?;
    assert_eq!(shown(robot.tree()), Shown::Page(Page::Inventory));
    robot
        .fill("#search", "")?
        .wait_until("everything is there", listed(2))?;
    robot
        .click("#pack > SYN_BLASTER")?
        .click("#Equip")?
        .expect("Equipped SYN_BLASTER.")?;
    assert_eq!(
        worn(&mut robot)?,
        [(slots::RIGHT_WEAPON, "SYN_BLASTER".to_owned())]
    );
    // The slot leads to the pack, where what is worn is selected.
    robot
        .press("Escape")?
        .click("#Right hand")?
        .click("#Unequip")?
        .expect("SYN_BLASTER is back in the pack.")?;
    assert_eq!(worn(&mut robot)?, []);
    Ok(())
}

#[test]
fn one_of_two_of_a_kind_is_worn_and_joins_the_other_again() -> Checked {
    let mut module = items_common::items_module();
    let mut kinds = items_common::baseitems_table();
    let stacking = kinds.column_index("stacking").ok_or("no such column")?;
    kinds.rows[items_common::BLASTER as usize].cells[stacking] = Some("20".to_owned());
    module.file("baseitems.2da", kinds.to_binary()?);
    let (_content, mut robot) = robot(&module, None)?;
    let stepper = &mut play(&mut robot)?.stepper;
    let leader = stepper.leader_id().ok_or("nobody leads")?;
    let given = stepper.world.create_item_on("syn_blaster", leader, 2);
    given.map_err(|error| format!("{error:?}"))?;
    robot
        .wait(0.2)?
        .press("KeyI")?
        .click("#to the pack")?
        .click("#pack > SYN_BLASTER")?
        .click("#Equip")?
        .expect("Equipped SYN_BLASTER.")?;
    assert_eq!(worn(&mut robot)?.len(), 1);
    robot
        .press("Escape")?
        .click("#Right hand")?
        .click("#Unequip")?
        .expect("SYN_BLASTER is back in the pack.")?;
    assert_eq!(worn(&mut robot)?, []);
    Ok(())
}

#[test]
fn the_first_arrow_goes_to_the_list_of_the_pack() -> Checked {
    let (_content, mut robot) = robot(&items_common::items_module(), None)?;
    let stepper = &mut play(&mut robot)?.stepper;
    let leader = stepper.leader_id().ok_or("nobody leads")?;
    let given = stepper.world.create_item_on("syn_blaster", leader, 1);
    given.map_err(|error| format!("{error:?}"))?;
    robot.wait(0.2)?.press("KeyI")?.click("#to the pack")?;
    robot.wait(0.5)?.press("ArrowDown")?.wait(0.3)?;
    let line = robot.node("#pack > SYN_BLASTER")?;
    let focused = robot.tree().focused().ok_or("nothing has the focus")?;
    let is_in =
        |tree: &Tree, one, other| one == other || tree.ancestors(one).any(|node| node == other);
    let tree = robot.tree();
    assert!(is_in(tree, focused, line) || is_in(tree, line, focused));
    Ok(())
}

#[test]
fn a_store_sells_and_buys() -> Checked {
    let mut module = items_common::items_module();
    for (file, cost) in [
        ("syn_blaster.uti", 120),
        ("syn_medpac.uti", 10),
        ("syn_great.uti", 400),
    ] {
        module.set(file, "Cost", Value::Dword(cost));
    }
    let stock = |name: &str| {
        let mut entry = items_common::inventory_entry(name);
        entry.push("Infinite", Value::Byte(0));
        entry
    };
    module.set("syn_m.utm", "MarkUp", Value::Int(100));
    module.set("syn_m.utm", "MarkDown", Value::Int(50));
    module.set("syn_m.utm", "BuySellFlag", Value::Byte(3));
    module.set(
        "syn_m.utm",
        "ItemList",
        Value::List(vec![stock("syn_blaster"), stock("syn_great")]),
    );
    at_load(
        &mut module,
        vec![
            d("GiveGoldToCreature", vec![player(), E::I(200)]),
            d(
                "OpenStore",
                vec![tag("SYN_STORE"), player(), E::I(0), E::I(0)],
            ),
        ],
    );
    let (_content, mut robot) = robot(&module, None)?;
    robot
        .expect("#store")?
        .expect("#credits > 200")?
        .expect("SYN_GREAT")?;
    look(&mut robot, "store")?;
    robot
        .click("#For sale > SYN_BLASTER")?
        .click("Buy")?
        .expect("#credits > 80")?
        .click("#show Your pack")?
        .expect("#Your pack > SYN_BLASTER")?
        .expect_gone("#For sale")?
        .click("#show For sale")?;
    // What the player is told is a warning in the log too.
    robot
        .stop_keeping_quiet()
        .click("#For sale > SYN_GREAT")?
        .click("Buy")?
        .expect("Not enough credits.")?;
    assert_eq!(
        play(&mut robot)?.stepper.credits(),
        80,
        "it was bought without the credits for it"
    );
    robot
        .click("#show Your pack")?
        .click("#Your pack > SYN_BLASTER")?
        .click("Sell")?
        .expect("#credits > 140")?;
    robot.click("Close")?.expect_gone("#store")?;
    assert_eq!(shown(robot.tree()), Shown::World);
    Ok(())
}

/// The table of classes names pictures that the content does not always have. An empty frame would be shown for them.
#[test]
fn a_class_shows_its_picture_if_there_is_one() -> Checked {
    let mut module = screens_fixture::module(1000);
    let files = module.files();
    let table = files.iter().find(|(name, _)| name == "classes.2da");
    let mut classes = TwoDa::parse(&table.ok_or("there are no classes")?.1)?;
    let icon = classes.columns.iter().position(|name| name == "icon");
    let icon = icon.unwrap_or_else(|| {
        classes.columns.push("icon".to_owned());
        classes.columns.len() - 1
    });
    let mut named = TwoDa::new(classes.columns.clone());
    for row in 0..classes.row_count() {
        let cells = (0..named.columns.len()).map(|column| match column == icon {
            true => Some("syn_class".to_owned()),
            false => classes.cell(row, column).map(str::to_owned),
        });
        named.push_row(cells.collect());
    }
    module.file("classes.2da", named.to_binary()?);

    let (_content, mut robot) = self::robot(&module, Some("beta:1"))?;
    robot
        .press("KeyC")?
        .expect("#character")?
        .expect_gone("#class picture")?;

    module.file("syn_class.tga", common::plain_tga(16, [200, 40, 40]));
    let (_content, mut robot) = self::robot(&module, Some("beta:1"))?;
    robot.press("KeyC")?.expect("#character > #class picture")?;
    Ok(())
}

#[test]
fn a_level_is_chosen_and_taken() -> Checked {
    let (_content, mut robot) = robot(&screens_fixture::module(1000), Some("beta:1"))?;
    robot.press("KeyC")?.expect("#character")?;
    look(&mut robot, "character")?;
    robot.click("Level up")?.expect("#level up")?;
    look(&mut robot, "level up")?;
    let level = |robot: &mut Robot| -> Result<u32, BoxError> {
        let stepper = &play(robot)?.stepper;
        let leader = stepper.leader_id().ok_or("nobody leads")?;
        Ok(stepper.character_sheet(leader).ok_or("no sheet")?.level)
    };
    assert_eq!(level(&mut robot)?, 1);
    // Every step can be looked at, forth and back.
    robot.expect("Summary")?;
    while robot.sees("Next") {
        robot.click("Next")?;
    }
    robot.expect("Confirm")?;
    look(&mut robot, "level up summary")?;
    robot.click("Auto-fill the rest")?.expect("#character")?;
    assert_eq!(level(&mut robot)?, 2);
    robot
        .press("KeyC")?
        .expect_gone("#character")?
        .press("KeyJ")?
        .expect("Quest A")?
        .expect("Finished")?;
    look(&mut robot, "journal")?;
    // Those that go on and those that are finished are listed apart, and the chosen one is read beside them.
    robot
        .click("#filter Finished")?
        .expect("#quest > ✓ Finished")?
        .click("#filter Active")?
        .expect("#quest > Active")?;
    Ok(())
}

/// Beside the bay a panel ends on a curve. What a step lists must not push the head of the panel out over it.
#[test]
fn a_step_of_a_level_stays_in_its_panel_in_a_narrow_window() -> Checked {
    let module = screens_fixture::module(1000);
    let mut content = common::Content::of(module.files(), Some("beta:1"))?;
    content.size = Vec2::new(960.0, 720.0);
    let mut robot = content.robot()?;
    robot.press("KeyC")?.expect("#character")?;
    robot.click("Level up")?.expect("#level up")?;
    loop {
        if robot.sees("#count") {
            let node = robot.expect("#count")?.node("#count")?;
            let tree = robot.tree();
            let count = tree.rect(node).ok_or("no count")?;
            let edge = Frame::of(tree.ui_size()).left_at(PANELS, 0.0, count.min.y);
            assert!(count.max.x <= edge, "{count:?} reaches past {edge}");
        }
        if !robot.sees("Next") {
            return Ok(());
        }
        robot.click("Next")?;
    }
}

#[test]
fn the_character_page_stays_in_the_window_at_a_large_size_of_the_interface() -> Checked {
    let module = screens_fixture::module(1000);
    let mut content = common::Content::of(module.files(), Some("beta:1"))?;
    content.size = Vec2::new(1280.0, 720.0);
    let mut robot = content.robot()?;
    robot
        .tree()
        .defer(|tree| tree.set_setting("graphics.ui_scale", "150"));
    robot.wait(0.5)?.press("KeyC")?.expect("#character")?;
    let node = robot.expect("#character")?.node("#character")?;
    let tree = robot.tree();
    let window = tree.ui_size();
    let mut left = vec![node];
    while let Some(node) = left.pop() {
        if let Some(rect) = tree.rect(node) {
            assert!(
                rect.max.x <= window.x + 0.5,
                "{}: {rect:?}",
                tree.name(node)
            );
        }
        left.extend_from_slice(tree.children(node));
    }
    Ok(())
}

#[test]
fn a_party_is_chosen() -> Checked {
    let mut module = TestModule::new();
    at_load(
        &mut module,
        vec![
            d("AddAvailableNPCByTemplate", vec![E::I(0), s("syn_c")]),
            d("AddAvailableNPCByTemplate", vec![E::I(3), s("syn_c")]),
            d("ShowPartySelectionGUI", vec![s(""), E::I(-1), E::I(-1)]),
        ],
    );
    let (_content, mut robot) = robot(&module, None)?;
    robot.expect("#party selection")?.expect("0 / 2")?;
    look(&mut robot, "party")?;
    robot.click("Companion 4")?.expect("1 / 2")?;
    robot.click("Confirm")?.expect_gone("#party selection")?;
    robot.wait_until("someone came along", |robot| {
        play(robot).is_ok_and(|play| play.stepper.party_members().len() == 2)
    })?;
    // The keys go from one to the next while things are looked at.
    robot.press("KeyI")?.expect("#inventory")?;
    let leader = member(robot.tree());
    for (there, back) in [("Tab", "PageUp"), ("Shift+Tab", "Tab")] {
        robot.press(there)?;
        assert_ne!(member(robot.tree()), leader, "{there}");
        robot.press(back)?;
        assert_eq!(member(robot.tree()), leader, "{back}");
    }
    robot.press("KeyP")?.expect("#party")?;
    look(&mut robot, "party of two")?;
    Ok(())
}

#[test]
fn the_map_shows_the_notes_of_places_that_were_seen() -> Checked {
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
    // A picture of 16 by 16 points, all of one colour.
    let mut picture = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 16, 0, 16, 0, 32, 8];
    picture.extend([200, 160, 40, 255].repeat(16 * 16));
    module.file("lbl_mapsyn_area.tga", picture);
    let (_content, mut robot) = robot(&module, None)?;
    robot.wait_until("the picture of the map", |robot| {
        let chart = robot.tree().resource::<Chart>().and_then(Chart::state);
        chart.is_some_and(|(picture, _)| picture != TextureId::WHITE)
    })?;
    robot.wait(0.3)?.press("KeyM")?.expect("#map > Notes")?;
    look(&mut robot, "map")?;
    Ok(())
}

#[test]
fn a_planet_is_chosen_on_the_galaxy_map() -> Checked {
    let (_content, mut robot) = robot(&galaxy_fixture::module(), None)?;
    robot
        .expect("#galaxy map")?
        .expect("#Home > Current")?
        .expect("#Beta > Locked")?
        .expect("#destination > Alpha")?
        .expect_gone("Hidden")?;
    look(&mut robot, "galaxy map")?;
    robot.click("#travel")?.expect_gone("#galaxy map")?;
    assert_eq!(shown(robot.tree()), Shown::World);
    Ok(())
}

/// The models of planets come in any size. Here one is six metres wide and far from its middle.
#[test]
fn a_planet_with_a_model_is_as_large_as_the_others() -> Checked {
    let (middle, size) = ([5.0, -2.0, 3.0], [6.0, 4.0, 5.0]);
    let (mdl, mdx) = common::hall::part("syn_planet", middle, size, "metal").build();
    let mut module = galaxy_fixture::module();
    let columns = ["label", "name", "description", "icon", "model", "guitag"];
    let mut planets = TwoDa::new(columns.map(str::to_owned).to_vec());
    for (label, ..) in galaxy_fixture::ROWS {
        let model = (label == "Alpha").then(|| "syn_planet".to_owned());
        planets.push_row(vec![Some(label.to_owned()), None, None, None, model, None]);
    }
    module
        .file("planetary.2da", planets.to_binary()?)
        .file("syn_planet.mdl", mdl)
        .file("syn_planet.mdx", mdx);
    let mut content = common::Content::seen(module.files(), &common::hall::pictures())?;
    if std::env::var_os("COTOROID_PICTURES").is_some() {
        content.size = Vec2::new(1280.0, 720.0);
    }
    let mut robot = content.robot()?;
    robot.expect("#galaxy map")?;
    let planet = |tree: &Tree| {
        let nodes = tree.descendants(tree.root());
        nodes.into_iter().find(|node| {
            tree.get::<Rig>(*node).is_some()
                && tree
                    .parent(*node)
                    .is_some_and(|holder| tree.name(holder) == "globe")
        })
    };
    robot.wait_until("the planet's model", move |robot| {
        planet(robot.tree()).is_some()
    })?;
    look(&mut robot, "galaxy map with a model")?;
    let tree = robot.tree();
    let bounds = planet(tree).and_then(|planet| tree.model_bounds(planet));
    let bounds = bounds.ok_or("the planet has no shape")?;
    let largest = bounds.extents().max_element() * 2.0;
    assert!((largest - 1.0).abs() < 1e-3, "{largest} instead of 1");
    assert!(bounds.center().length() < 1e-3, "{}", bounds.center());
    Ok(())
}

#[test]
fn a_match_of_pazaak_is_played_and_given_up() -> Checked {
    let (_content, mut robot) = robot(&pazaak_fixture::module(), None)?;
    robot.patience = std::time::Duration::from_secs(5);
    robot
        .expect("#pazaak")?
        .expect("10 of 10")?
        .expect("From 1 to 50")?;
    look(&mut robot, "pazaak stake")?;
    robot
        .click("#stake 50")?
        .click("#stake 25")?
        .click("#stake more")?
        .click("Start")?
        .expect("Your turn")?;
    look(&mut robot, "pazaak")?;
    robot
        .click("Stand")?
        .expect_gone("Your turn")?
        .click("Forfeit...")?
        .expect("Forfeit the match?")?;
    look(&mut robot, "pazaak forfeit")?;
    robot
        .press("Escape")?
        .expect_gone("Forfeit the match?")?
        .click("Forfeit...")?
        .click("#yes")?
        .expect_gone("#pazaak")?;
    robot.expect("You forfeited the match. Stake 26, credits now 174.")?;
    assert_eq!(play(&mut robot)?.stepper.credits(), 174);
    Ok(())
}

#[test]
fn a_part_is_put_into_a_weapon_and_taken_out() -> Checked {
    let mut module = items_common::items_module();
    let mut parts = TwoDa::new(
        ["label", "template", "upgradetype"]
            .map(String::from)
            .to_vec(),
    );
    parts.push_row(
        ["Scope", "syn_medpac", "4"]
            .map(|cell| Some(cell.to_owned()))
            .to_vec(),
    );
    module.file("upgrade.2da", parts.to_binary()?);
    let mut better = Struct::new(0);
    better.push("PropertyName", Value::Word(38));
    better.push("Subtype", Value::Word(0));
    better.push("CostTable", Value::Byte(1));
    better.push("CostValue", Value::Word(2));
    better.push("UpgradeType", Value::Byte(0));
    module.set(
        "syn_blaster.uti",
        "PropertiesList",
        Value::List(vec![better]),
    );
    let give = |name: &str| d("CreateItemOnObject", vec![s(name), player(), E::I(1)]);
    at_load(
        &mut module,
        vec![
            give("syn_blaster"),
            give("syn_medpac"),
            d("ShowUpgradeScreen", vec![E::Invalid]),
        ],
    );
    let (_content, mut robot) = robot(&module, None)?;
    robot
        .expect("#workbench")?
        .expect("SYN_BLASTER > 0 / 1")?
        .expect("#Upgrade > SYN_MEDPAC")?
        .expect("#preview")?;
    look(&mut robot, "workbench")?;
    robot
        .click("Install")?
        .expect("SYN_BLASTER > 1 / 1")?
        .expect("Without it")?
        .click("Remove")?
        .expect("SYN_BLASTER > 0 / 1")?
        .press("Escape")?
        .expect_gone("#workbench")?;
    assert_eq!(shown(robot.tree()), Shown::World);
    Ok(())
}

/// A game that begins with the page for the parts of a swoop bike, and an engine that the player has.
fn swoop() -> Result<TestModule, BoxError> {
    let mut module = TestModule::new();
    let columns = ["label", "template", "level", "group"].map(String::from);
    let mut parts = TwoDa::new(columns.to_vec());
    for row in [
        ["Stock", "", "0", "0"],
        ["Fast", "syn_fast", "1", "0"],
        ["Light", "syn_light", "1", "2"],
    ] {
        let cells = row.map(|cell| (!cell.is_empty()).then(|| cell.to_owned()));
        parts.push_row(cells.to_vec());
    }
    module.file("swoopupgrade.2da", parts.to_binary()?);
    let engine = items_common::uti(
        "syn_fast",
        vec![
            ("BaseItem", Value::Int(0)),
            ("Tag", items_common::tag_of("syn_fast")),
        ],
    );
    module.file("syn_fast.uti", engine);
    module.k2_script(
        "syn_begin",
        vec![
            d("CreateItemOnObject", vec![s("syn_fast"), player(), E::I(1)]),
            d("ShowSwoopUpgradeScreen", vec![]),
        ],
    );
    module.on_module_load("syn_begin");
    Ok(module)
}

#[test]
fn a_swoop_gets_another_engine() -> Checked {
    let (_content, mut robot) = robot(&swoop()?, None)?;
    robot
        .expect("#swoop upgrades")?
        .expect("#Engine > Stock > Equipped")?
        .expect("#Frame > Light > Level 1, not owned")?;
    look(&mut robot, "swoop")?;
    robot
        .click("#Engine > Fast")?
        .expect("#Engine > Fast > Equipped")?
        .click("Close")?
        .expect_gone("#swoop upgrades")?;
    assert_eq!(shown(robot.tree()), Shown::World);
    Ok(())
}

#[test]
fn a_part_that_has_no_words_for_players_is_named_by_its_number() -> Checked {
    let mut module = swoop()?;
    let columns = ["label", "template", "level", "group"].map(String::from);
    let mut parts = TwoDa::new(columns.to_vec());
    for row in [
        ["Default_Engine", "", "0"],
        ["Bad StrRef 12", "syn_none", "1"],
        ["Fast", "syn_fast", "1"],
    ] {
        let [name, template, level] = row;
        let cells = [name, template, level, "0"];
        let cells = cells.map(|cell| (!cell.is_empty()).then(|| cell.to_owned()));
        parts.push_row(cells.to_vec());
    }
    module.file("swoopupgrade.2da", parts.to_binary()?);
    let (_content, mut robot) = robot(&module, None)?;
    robot
        .expect("#Engine > Stock part")?
        .expect("#Engine > Part 1")?
        .expect("#Engine > Fast")?;
    assert!(!robot.sees("Default_Engine") && !robot.sees("Bad StrRef"));
    Ok(())
}

#[test]
fn a_gamepad_reaches_the_parts_of_a_swoop_and_closes_the_page() -> Checked {
    let (_content, mut robot) = robot(&swoop()?, None)?;
    robot.expect("#swoop upgrades")?;
    let pad = PadId(0);
    let name = "a gamepad".to_owned();
    let event = InputEvent::PadConnected { pad, name };
    robot.game().event(event);
    let tap = |robot: &mut Robot, button: PadButton| -> Checked {
        for pressed in [true, false] {
            let event = InputEvent::PadButton {
                pad,
                button,
                pressed,
            };
            robot.game().event(event);
            robot.frame()?.frame()?;
        }
        robot.wait(0.1)?;
        Ok(())
    };
    tap(&mut robot, PadButton::DpadDown)?;
    let tree = robot.tree();
    let page = tree
        .find_anywhere(tree.root(), "swoop upgrades")
        .ok_or("no page")?;
    let focused = tree.focused().ok_or("nothing has the focus")?;
    assert!(tree.ancestors(focused).any(|above| above == page));
    tap(&mut robot, PadButton::East)?;
    robot.expect_gone("#swoop upgrades")?;
    assert_eq!(shown(robot.tree()), Shown::World);
    Ok(())
}
