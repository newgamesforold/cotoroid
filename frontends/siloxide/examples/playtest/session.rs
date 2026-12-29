// SPDX-License-Identifier: GPL-3.0-or-later
//! One long game. The steps of the other parts are played one after the other without a new game in between, each with something else in
//! the hand. Right before the party leaves an area, and before a save is loaded, the player is in the middle of something: a target is
//! chosen, a grenade is aimed, a menu is open, a key is held. On the other side nothing of that may be left.

use cotoroid_protocol::Position;
use cotoroid_siloxide::area::View;
use cotoroid_siloxide::menu::aim;
use cotoroid_siloxide::menu::loading;
use cotoroid_siloxide::play::Play;
use cotoroid_siloxide::saving;
use cotoroid_siloxide::ui::Shown;
use cotoroid_siloxide::ui::hud::{self, fight::Fight};
use siloxide::app::MouseMode;
use siloxide::input::{PadAxis, PadButton};
use siloxide::prelude::*;

use crate::pages;
use crate::plan::{Places, Plan};
use crate::player::{NotRun, Player, Result, Style};
use crate::setup;
use crate::steps::{self, orders, there};
use crate::walk;

/// The health of everyone in the party.
const HEALTH: i32 = 400;

/// What the player is in the middle of when everything changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Middle {
    /// A target is chosen with the key for the next one.
    Target,
    /// A grenade is aimed.
    Grenade,
    /// The menu on something is open.
    Menu,
    /// The leader has orders.
    Orders,
    /// The leader walks, and the key or the stick is let go of while the next area is read.
    Walking,
    /// The camera turns, with the right button of the mouse or a stick held.
    Turning,
    /// The wheel with the powers is open.
    Wheel,
    /// The clock stands. Nobody leaves an area then, but a save can be loaded.
    Pause,
}

impl Middle {
    fn name(self) -> &'static str {
        match self {
            Self::Target => "a chosen target",
            Self::Grenade => "an aimed grenade",
            Self::Menu => "an open menu",
            Self::Orders => "orders",
            Self::Walking => "walking",
            Self::Turning => "a turning camera",
            Self::Wheel => "the open wheel",
            Self::Pause => "a stopped clock",
        }
    }
}

/// What is known of the long game on the way.
#[derive(Debug, Default)]
pub struct Session {
    /// Where there is something to be in the middle of.
    plan: Option<Plan>,
    /// What the player is in the middle of at the next change of the area.
    next: Option<Middle>,
    /// How often the area has changed, or a save was loaded.
    changes: usize,
    /// What could not be tried on the way, and where.
    missed: Vec<String>,
}

/// A stop of the game: its name, the step that it is, what is in the hand there, and what goes on when the area changes next.
type Stop = (&'static str, Deed, Style, Option<Middle>);

#[derive(Debug, Clone, Copy)]
enum Deed {
    Step(&'static str),
    Page(&'static str),
    /// Save with a key, be in the middle of something, and load with a key.
    Reload(Middle),
    /// Walk out of the area on foot.
    Walk,
}

use Deed::{Page, Reload, Step, Walk};
use Style::{Cursor, Gamepad, MouseLook};

const ROUTE: [Stop; 23] = [
    ("items", Page("items"), MouseLook, Some(Middle::Walking)),
    ("shop", Page("shop"), Cursor, Some(Middle::Turning)),
    ("orders", Page("orders"), Gamepad, None),
    ("load-1", Reload(Middle::Orders), Gamepad, None),
    ("load-2", Reload(Middle::Grenade), MouseLook, None),
    ("fight", Step("fight"), MouseLook, Some(Middle::Grenade)),
    ("talk", Step("talk"), Cursor, Some(Middle::Walking)),
    ("door", Step("door"), MouseLook, Some(Middle::Menu)),
    ("container", Step("container"), Gamepad, Some(Middle::Wheel)),
    ("leader", Page("leader"), Cursor, None),
    ("load-3", Reload(Middle::Pause), Cursor, None),
    (
        "load-4",
        Reload(Middle::Walking),
        Gamepad,
        Some(Middle::Turning),
    ),
    ("mine", Step("mine"), MouseLook, Some(Middle::Target)),
    ("bench", Page("bench"), Gamepad, Some(Middle::Walking)),
    ("level", Page("level"), Cursor, Some(Middle::Grenade)),
    ("pazaak", Page("pazaak"), MouseLook, Some(Middle::Walking)),
    ("recover", Page("recover"), Gamepad, None),
    (
        "load-5",
        Reload(Middle::Wheel),
        Gamepad,
        Some(Middle::Target),
    ),
    ("save", Step("save"), Cursor, None),
    ("race", Page("race"), MouseLook, None),
    ("walk", Walk, MouseLook, Some(Middle::Turning)),
    ("again", Page("items"), Cursor, None),
    ("end", Reload(Middle::Target), MouseLook, None),
];

/// The stops that are wanted, in their order.
pub fn steps(wanted: &[String]) -> Vec<&'static str> {
    let all = ROUTE.iter().map(|stop| stop.0);
    all.filter(|name| wanted.is_empty() || wanted.iter().any(|own| own == name))
        .collect()
}

fn stop(name: &str) -> Option<&'static Stop> {
    ROUTE.iter().find(|stop| stop.0 == name)
}

/// The area in which the game begins with a stop.
pub fn area(plan: &Plan, places: &Places, name: &str) -> &'static str {
    match stop(name).map(|stop| stop.1) {
        Some(Step(step)) => plan.area(step),
        Some(Page(step)) => pages::area(plan, places, step),
        Some(Walk) => places.ways[0],
        Some(Reload(_)) | None => plan.fight,
    }
}

pub fn run(player: &mut Player, plan: &Plan, places: &Places, name: &str) -> Result {
    let (_, deed, style, next) = *stop(name).ok_or("there is no such stop")?;
    let session = player.session.get_or_insert_default();
    session.plan = Some(*plan);
    let (before, missed) = (session.changes, session.missed.len());
    if player.has_begun {
        // If the stop before has failed, this one can still be tried.
        if matches!(player.shown(), Shown::Page(_) | Shown::Container) {
            player.close()?;
        }
        // After a race someone may offer the next one.
        if player.shown() == Shown::Talk {
            player.take_leave()?;
        }
        if player.shown() == Shown::Over {
            player.robot.click("Load last save")?;
            player.arrive()?;
            player.take_control()?;
        }
        if player.shown() == Shown::Minigame {
            // Only the story leads away from a track, and it would begin anew.
            setup::leave(player, plan.container)?;
            player.arrive()?;
            player.take_control()?;
        }
        // A fight that began at the end of the last stop has stopped the clock, and then the pointer is free.
        player.go_on()?;
        // Earlier fights are not what this is about.
        setup::toughen(player, HEALTH)?;
        // Whoever leads after the last step may be someone else.
        first_leads(player)?;
        player.style = style;
        player.take_controls()?;
    } else {
        player.style = style;
    }
    match deed {
        Step(step) => steps::run(player, plan, step),
        Page(step) => pages::run(player, plan, places, step),
        Reload(middle) => reload(player, plan, middle),
        Walk => walk_out(player, places),
    }?;
    let session = player.session.as_mut().ok_or("there is no session")?;
    session.next = next;
    let mut note = format!("{} changes", session.changes - before);
    if session.missed.len() > missed {
        note += &format!("; not tried: {}", session.missed[missed..].join(", "));
    }
    if !player.note.is_empty() {
        note = format!("{}; {note}", player.note);
    }
    player.note = note;
    Ok(())
}

/// Let the main character lead again, with the key or the button for that.
fn first_leads(player: &mut Player) -> Result {
    if player.shown() != Shown::World {
        player.take_control()?;
    }
    for _ in 0..4 {
        let stepper = &player.play()?.stepper;
        if stepper.leader_index() == stepper.player_index() {
            return Ok(());
        }
        player.next_leader()?;
    }
    Err("the main character does not get to lead again".into())
}

/// The party goes to another area, in the middle of something.
pub fn travel(player: &mut Player, module: &str) -> Result {
    let is_there = |player: &mut Player| -> Result<bool> {
        let own = player.play()?.module();
        Ok(own.is_some_and(|own| own.module.eq_ignore_ascii_case(module)))
    };
    if is_there(player)? {
        return Ok(());
    }
    let session = player.session.as_mut().ok_or("there is no session")?;
    let (plan, next) = (session.plan, session.next.take());
    let plan = plan.ok_or("there is no plan")?;
    // What the player did before the step had this in the hand too.
    let middle = begin(player, &plan, next)?;
    setup::leave(player, module)?;
    player.tell(&format!("the party goes to {module}"));
    arrive_clean(player, middle)?;
    // Whoever is there may be stronger than the party. That is not what this is about.
    setup::toughen(player, HEALTH)
}

/// Save, be in the middle of something, and load.
fn reload(player: &mut Player, plan: &Plan, middle: Middle) -> Result {
    if !player.has_begun {
        setup::enter(player, plan.fight)?;
    }
    let needs_enemy = matches!(middle, Middle::Target | Middle::Orders);
    if needs_enemy && steps::enemies(player.play()?, plan).is_empty() {
        setup::enter(player, plan.fight)?;
    }
    let newest = |player: &mut Player| -> Result<_> {
        let saves = saving::list(player.robot.tree())?;
        Ok(saves.iter().map(|save| save.modified).max())
    };
    let before = newest(player)?;
    // Nothing can be saved in a fight, which goes on by itself for a while.
    player.until("the fight is over", 90.0, |player| {
        Ok(!is_fighting(player)?)
    })?;
    player.key("quick_save")?;
    player.robot.expect("Game saved")?;
    // The key always writes to the same save of a game.
    player.until("there is a new save", 5.0, |player| {
        Ok(newest(player)? > before)
    })?;
    player.take_controls()?;
    let game = player.play()?.game;
    let middle = begin(player, plan, Some(middle))?;
    player.key("quick_load")?;
    let mut waited = 0;
    while player.play()?.game == game {
        player.robot.frame()?;
        waited += 1;
        if waited > 3000 {
            return Err("no other game was loaded".into());
        }
    }
    arrive_clean(player, middle)
}

/// Be in the middle of something. What cannot be tried here is noted.
fn begin(player: &mut Player, plan: &Plan, middle: Option<Middle>) -> Result<Option<Middle>> {
    let Some(middle) = middle else {
        return Ok(None);
    };
    match start(player, plan, middle) {
        Ok(()) => {
            player.look(&format!("before-{middle:?}"))?;
            Ok(Some(middle))
        }
        Err(why) if why.is::<NotRun>() => {
            player.tell(&format!("{} could not be tried: {why}", middle.name()));
            if let Some(session) = &mut player.session {
                session.missed.push(format!("{} ({why})", middle.name()));
            }
            Ok(None)
        }
        Err(why) => Err(why),
    }
}

fn start(player: &mut Player, plan: &Plan, middle: Middle) -> Result {
    let is_pad = player.style == Style::Gamepad;
    match middle {
        Middle::Target | Middle::Orders => {
            let enemies = steps::enemies(player.play()?, plan);
            steps::stand_before_one(player, "enemies", &enemies, &[8.0, 6.0, 10.0])?;
            if middle == Middle::Orders {
                player.pause_clock()?;
            }
            if is_pad {
                player.tap(PadButton::RightShoulder)?;
            } else {
                player.key("next_target")?;
            }
            player.robot.wait(0.3)?;
            let tree = player.robot.tree();
            let selected = tree.resource::<View>().and_then(|view| view.selected);
            let chosen = aim::locked(tree).or(selected);
            if !chosen.is_some_and(|chosen| enemies.contains(&chosen)) {
                return Err(NotRun::because("there is no enemy in sight"));
            }
            if middle == Middle::Orders {
                if is_pad {
                    player.tap(PadButton::West)?;
                } else {
                    player.key("attack_target")?;
                }
                player.robot.wait(0.2)?;
                if orders(player.play()?).is_empty() {
                    return Err("the attack is not ordered".into());
                }
            }
        }
        Middle::Grenade => {
            setup::give(player, plan.grenade, 1)?;
            if is_pad {
                player.tap(PadButton::DpadLeft)?;
            } else {
                player.key("quick_throw")?;
            }
            let fight = player.robot.tree().resource::<Fight>();
            let has_any =
                fight.is_some_and(|fight| fight.kinds.iter().any(|one| one.thing.is_hostile));
            if !has_any {
                return Err(NotRun::because("there is no grenade left"));
            }
            player.robot.expect("Click an enemy or the floor")?;
        }
        Middle::Menu => {
            let list = there(player.play()?);
            let locked = list.iter().filter(|one| !one.extra.is_empty());
            let locked: Vec<_> = locked.map(|one| one.target).collect();
            // Whether each of them can be pointed at is not what this is about.
            let mut points = Err("there is nothing locked".into());
            for one in locked {
                points = steps::stand_before_one(player, "locked things", &[one], &steps::NEAR)
                    .and_then(|index| player.point_at(index));
                if points.is_ok() {
                    break;
                }
            }
            points.map_err(|why| NotRun::because(why.to_string()))?;
            player.click()?;
            player.robot.wait(0.2)?;
            if !hud::menu::is_open(player.robot.tree()) {
                return Err("no menu has opened".into());
            }
        }
        Middle::Walking => {
            if is_pad {
                player.push(PadAxis::LeftY, -1.0)?;
            } else {
                player.hold("move_forward", true)?;
            }
            player.robot.wait(0.3)?;
        }
        Middle::Turning => {
            match player.style {
                Style::Gamepad => player.push(PadAxis::RightX, 0.8)?,
                Style::Cursor => player.hold_right(true)?,
                Style::MouseLook => player.hold("camera_rotate_right", true)?,
            }
            player.robot.wait(0.3)?;
        }
        Middle::Wheel => {
            if !is_pad {
                return Err(NotRun::because("only a gamepad has it"));
            }
            player.push(PadAxis::LeftTrigger, 1.0)?;
            player.push(PadAxis::RightX, 1.0)?;
            player.robot.wait(0.3)?;
            if !player.robot.sees("#powers") {
                return Err("the wheel does not open".into());
            }
        }
        Middle::Pause => player.pause_clock()?,
    }
    Ok(())
}

/// Let go of whatever is held, wait for the area, and look for what is left over.
fn arrive_clean(player: &mut Player, middle: Option<Middle>) -> Result {
    // Someone lets go sooner or later, and most of the time that is while the screen is dark.
    for _ in 0..200 {
        if loading::is_covering(player.robot.tree()) {
            break;
        }
        player.robot.frame()?;
    }
    player.robot.wait(0.1)?;
    player.let_go()?;
    // Only with the hand that has it: a button of the mouse means that the mouse is used again.
    match player.style {
        Style::Cursor => player.hold_right(false)?,
        Style::Gamepad => player.push(PadAxis::LeftTrigger, 0.0)?,
        Style::MouseLook => {}
    }
    player.arrive()?;
    let mut left = Vec::new();
    let stepper = &player.play()?.stepper;
    // Enemies in sight stop the clock too, and say so.
    let has_reason = |fight: &Fight| fight.reason.is_some();
    let stands = stepper.tactical_pause();
    let fight = player.robot.tree().resource::<Fight>();
    if middle == Some(Middle::Pause) && stands && !fight.is_some_and(has_reason) {
        left.push("the clock stands still".to_owned());
    }
    player.take_control()?;
    left.extend(left_over(player)?);
    if let Some(session) = &mut player.session {
        session.changes += 1;
    }
    let after = middle.map_or("nothing", Middle::name);
    player.look("arrived")?;
    if left.is_empty() {
        return Ok(());
    }
    Err(format!(
        "after {after} it is not as it should be: {}",
        left.join("; ")
    )
    .into())
}

fn is_fighting(player: &mut Player) -> Result<bool> {
    let stepper = &player.play()?.stepper;
    let leader = stepper.leader_index();
    Ok(leader.is_some_and(|own| stepper.entity_in_combat(own)))
}

/// Everything that belongs to before.
fn left_over(player: &mut Player) -> Result<Vec<String>> {
    let mut left = Vec::new();
    let mut add = |is_so: bool, what: &str| {
        if is_so {
            left.push(what.to_owned());
        }
    };
    let shown = player.shown();
    add(shown != Shown::World, &format!("{shown:?} is shown"));
    add(player.robot.tree().is_modal(), "a message is shown");
    add(player.robot.sees("#powers"), "the wheel is open");
    let tree = player.robot.tree();
    add(hud::menu::is_open(tree), "a menu is open");
    let selected = tree.resource::<View>().and_then(|view| view.selected);
    add(selected.is_some(), "someone is chosen");
    add(aim::locked(tree).is_some(), "someone is chosen as a target");
    let fight = tree.resource::<Fight>();
    add(
        fight.is_some_and(|fight| fight.armed.is_some()),
        "something is aimed",
    );
    add(
        fight.is_some_and(|fight| fight.unfolded.is_some()),
        "a slot is unfolded",
    );
    let play = tree.resource::<Play>().ok_or("there is no game")?;
    let in_fight = play
        .stepper
        .leader_index()
        .is_some_and(|own| play.stepper.entity_in_combat(own));
    add(
        !in_fight && !orders(play).is_empty(),
        "the leader has orders",
    );
    let actions = &player.robot.game().input().actions;
    for action in [
        "move_forward",
        "move_back",
        "camera_rotate_right",
        "camera_rotate_left",
    ] {
        add(actions.down(action), &format!("{action} is held"));
    }
    let mode = player.robot.game().window().mouse_mode();
    let is_right = match player.style {
        Style::MouseLook => mode == MouseMode::Captured,
        Style::Cursor => mode == MouseMode::Free,
        // Either way it is not in the picture.
        Style::Gamepad => mode != MouseMode::Free,
    };
    add(!is_right, &format!("the mouse is {mode:?}"));
    // Nobody touches anything for a moment.
    let look = |player: &mut Player| -> Result<Vec3> {
        let view = player.robot.tree().resource::<View>().ok_or("no area")?;
        Ok(view.camera.transform.transform_vector3(Vec3::NEG_Z))
    };
    let (at, way) = (player.stands()?, look(player)?);
    player.robot.wait(0.8)?;
    let (went, turned) = (at.distance(player.stands()?), way.distance(look(player)?));
    let is_free = !in_fight && player.shown() == Shown::World;
    add(
        is_free && went > 0.3,
        &format!("the leader walks {went:.1} m by themself"),
    );
    add(is_free && turned > 0.1, "the camera turns by itself");
    Ok(left)
}

/// A way out is at least so far, in millimetres.
const FAR: u64 = 20_000;

/// Walk out of an area on foot, through the first of its ways out to which one can walk.
fn walk_out(player: &mut Player, places: &Places) -> Result {
    let mut why = "the areas have no way out on foot".to_owned();
    for module in places.ways {
        setup::enter(player, module)?;
        let play = player.play()?;
        let leader = play.stepper.leader_index().ok_or("nobody leads")?;
        let from = play.stepper.entity_view(leader).ok_or("nobody leads")?;
        let from = from.position;
        let world = &play.stepper.world;
        let mut ways: Vec<(u64, Position)> = Vec::new();
        for (_, x, y, leads) in world.trigger_centres() {
            let to = Position {
                x_mm: x.into(),
                y_mm: y.into(),
                z_mm: from.z_mm,
            };
            if !leads {
                continue;
            }
            if let Some(Ok(path)) = world.plan_path(from, to)
                && path.length_mm >= FAR
                && walk::shut(play, from, &walk::corners(&path), 0.0).is_none()
            {
                ways.push((path.length_mm, to));
            }
        }
        ways.sort_by_key(|way| way.0);
        let Some((far, to)) = ways.into_iter().next() else {
            why = format!("{module} has no way out to which one can walk");
            continue;
        };
        player.tell(&format!("{} m to walk in {module}", far / 1000));
        player.look("way")?;
        let serial = player.play()?.stepper.module_serial();
        let is_gone = |player: &mut Player| {
            let play = player.robot.tree().resource::<Play>();
            Ok(play.is_none_or(|play| play.stepper.module_serial() != serial))
        };
        for _ in 0..6 {
            if walk::go(player, to, false, is_gone)? {
                break;
            }
            // Someone speaks, or attacks. Then one walks on.
            if is_gone(player)? {
                break;
            }
            player.take_control()?;
        }
        // It may need a moment, or a step more.
        player.until("the next area begins", 10.0, |player| {
            Ok(player.play()?.stepper.module_serial() != serial)
        })?;
        player.note = format!("{} m on foot", far / 1000);
        return arrive_clean(player, None);
    }
    Err(NotRun::because(why))
}
