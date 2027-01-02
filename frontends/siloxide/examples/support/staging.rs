// SPDX-License-Identifier: GPL-3.0-or-later
//! Steps for `gallery` that bring a scene of the story about, and write down how it is shown.
//!
//! ```text
//! nss SetGlobalNumber("X", 2);   a line of NWScript, run by the leader
//! as tag CODE                    the same, run by the thing with this tag
//! put 12.5 30 1.5                the leader stands there, in metres
//! beside tag 2                   the leader stands so many metres south of the thing with this tag
//! look tag 6 30 20               the picture is taken from 6 m away, 30 degrees round and 20 above; `look` alone ends that
//!                                `@name` is a part of a model, by its name, such as one of a room
//! watch 20 1 name tag,tag        for 20 seconds, a picture each second (name-000.png), and in name.tsv a line whenever something
//!                                changed. Questions get the first answer. `*` is for everybody within 15 m of the camera
//! until talk 30                  wait for a conversation, or `world`, for so many seconds
//! pause on                       stop the game as Space does; `pause off` goes on
//! trace 6 name                  for 6 seconds a line for each frame in which a film, the loading screen, a page or the camera's owner
//!                                changed, with a picture of it. A film is skipped after nine seconds
//! enter module 6 name           go there, and `trace` from that moment on
//! aims                           look with the mouse from now on, and print whom it means
//! orders                         print what the leader has been told to do
//! guard 60 5 name                look at each frame for so many seconds, going on to the next line after 5: nobody is drawn at the origin of the
//!                                area or out of their scene, nobody jumps within a shot, and no shot lasts for one or two frames only
//! frames 12 name                 a picture of each of the next frames
//! sways 4 110 tag name           for 4 seconds the picture is taken from beside their head, 110 degrees round from behind, each fourth
//!                                frame is kept, and how far and how fast each loose mesh of theirs swings is printed
//! record 5 name                  write down what is heard for so many seconds (name.wav), and print how loud each half second is
//! state words                    print whether the game is stopped, by what, and who leads
//! join 1 tag                     whoever has this tag joins the party in that place
//! cost shade                     how long the graphics card takes for a frame with and without the meshes of this name
//! hovers 640 360                 point there with the mouse, and print what the frontend finds
//! who 20                         print what is within so many metres of the leader
//! ```

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use cotoroid_protocol::Position;
use cotoroid_resources::ResourceType;
use cotoroid_siloxide::area::cast::Cast;
use cotoroid_siloxide::menu::loading;
use cotoroid_siloxide::people::OnStage;
use cotoroid_siloxide::play::Play;
use cotoroid_siloxide::story::film;
use cotoroid_siloxide::ui::{Shown, shown};
use siloxide::asset::Transform;
use siloxide::prelude::*;
use siloxide::settings::SettingsTree;
use siloxide::testing::{Robot, RobotError};
use siloxide::world::{Bones3d, Rooms3d};

use super::{with_game, wrong};

/// How many scripts there have been, so that each has a name of its own.
static SCRIPTS: AtomicU32 = AtomicU32::new(0);

struct Sources<'a>(&'a Play);

impl cotoroid_nsc::IncludeResolver for Sources<'_> {
    fn resolve(&self, name: &str) -> Option<Vec<u8>> {
        self.0.audio.read(name, ResourceType::Nss).ok().flatten()
    }
}

/// The number of a thing by its tag, or by `#` and its number.
fn index_of(play: &Play, tag: &str) -> Option<usize> {
    if let Some(number) = tag.strip_prefix('#') {
        return number.parse().ok();
    }
    let stepper = &play.stepper;
    (0..stepper.entity_count()).find(|index| {
        stepper.entity_alive(*index)
            && stepper
                .entity_descriptor(*index)
                .and_then(|entity| entity.tag.as_deref())
                .is_some_and(|own| own.eq_ignore_ascii_case(tag))
    })
}

fn run(robot: &mut Robot, by: Option<&str>, code: &str) -> Result<(), RobotError> {
    let play = robot
        .tree()
        .resource_mut::<Play>()
        .ok_or_else(|| wrong("no game"))?;
    let sources = Sources(play);
    let words = cotoroid_nsc::IncludeResolver::resolve(&sources, "nwscript")
        .ok_or_else(|| wrong("no nwscript"))?;
    let words = cotoroid_ncs::nss::parse(&words).map_err(wrong)?;
    let source = format!("void main() {{ {code} }}\n");
    let name = format!("stage{:06}", SCRIPTS.fetch_add(1, Ordering::Relaxed));
    let options = cotoroid_nsc::Options { name: name.clone() };
    let bytes =
        cotoroid_nsc::compile(source.as_bytes(), &sources, &words, &options).map_err(wrong)?;
    let index = match by {
        Some(tag) => Some(index_of(play, tag).ok_or_else(|| wrong(format!("no {tag}")))?),
        None => play.stepper.leader_index(),
    };
    let tick = play.stepper.tick().0 + 1;
    if !play.stepper.world.test_add_script(&name, &bytes)
        || !play.stepper.force_script(tick, &name, index)
    {
        return Err(wrong("the script does not run"));
    }
    robot.pass(0.1)?;
    Ok(())
}

fn numbers(rest: &str) -> Vec<f32> {
    rest.split_whitespace()
        .filter_map(|one| one.parse().ok())
        .collect()
}

fn stand(robot: &mut Robot, at: [f32; 3]) -> Result<(), RobotError> {
    let [x_mm, y_mm, z_mm] = at.map(|one| (one * 1000.0) as i64);
    with_game(robot, |play| {
        let leader = play.stepper.leader_id()?;
        play.stepper
            .world
            .test_set_position(leader, Position { x_mm, y_mm, z_mm })
            .then_some(())
    })?;
    robot.pass(0.2)?;
    Ok(())
}

/// What is shown now, apart from what always changes.
fn state(robot: &mut Robot, tags: &[String]) -> Vec<(String, String)> {
    let is_film = film::is_showing(robot.tree());
    let now = shown(robot.tree());
    let tree = robot.tree();
    let Some(cast) = tree.resource::<Cast>().cloned() else {
        return Vec::new();
    };
    let camera = tree.global_transform(cast.camera);
    let (_, turn, eye) = camera.to_scale_rotation_translation();
    let ahead = turn * Vec3::NEG_Z;
    let Some(play) = tree.resource::<Play>() else {
        return Vec::new();
    };
    let stepper = &play.stepper;
    let mut lines = vec![
        (
            "shown".to_owned(),
            format!("{now:?}{}", if is_film { " film" } else { "" }),
        ),
        (
            "camera".to_owned(),
            format!(
                "{:?} shot {} at {:.1} {:.1} {:.1} ahead {:.2} {:.2} {:.2}",
                stepper.control().camera,
                stepper.camera_shot_serial(),
                eye.x,
                eye.y,
                eye.z,
                ahead.x,
                ahead.y,
                ahead.z,
            ),
        ),
    ];
    if let Some(talk) = stepper.dialogue() {
        let speaker = talk
            .speaker
            .and_then(|id| stepper.index_of(id))
            .and_then(|index| stepper.entity_descriptor(index)?.tag.clone());
        lines.push((
            "talk".to_owned(),
            format!(
                "entry {} {:?} by {speaker:?} paused {}",
                talk.entry, talk.kind, talk.paused
            ),
        ));
    }
    for (index, member) in cast.members.iter().enumerate() {
        if member.id.is_none() || !stepper.entity_alive(index) {
            continue;
        }
        let at = Vec3::from(tree.global_transform(member.holder).translation);
        let tag = stepper
            .entity_descriptor(index)
            .and_then(|entity| entity.tag.clone())
            .unwrap_or_default();
        let is_wanted = tags
            .iter()
            .any(|one| one.eq_ignore_ascii_case(&tag) || (one == "*" && at.distance(eye) < 15.0));
        if !is_wanted {
            continue;
        }
        let body = member
            .body
            .as_ref()
            .map(|part| tree.global_transform(part.node).translation);
        let clip = stepper
            .entity_staged_view(index)
            .filter(|_| stepper.entity_is_staged(index))
            .map(|view| format!(" staged {} {:?}", view.stunt_model, view.clip));
        lines.push((
            format!("{tag}#{index}"),
            format!(
                "clip {:?}{} at {:.1} {:.1} {:.1} visible {}",
                member.clip,
                clip.unwrap_or_default(),
                body.unwrap_or_default().x,
                body.unwrap_or_default().y,
                body.unwrap_or_default().z,
                tree.visible(member.holder),
            ),
        ));
    }
    lines
}

fn watch(robot: &mut Robot, out: &Path, rest: &str) -> Result<(), RobotError> {
    let words: Vec<&str> = rest.split_whitespace().collect();
    let [seconds, every, name, tags @ ..] = words.as_slice() else {
        return Err(wrong("watch 20 1 name tag,tag"));
    };
    let (seconds, every): (f32, f32) = (
        seconds.parse().map_err(wrong)?,
        every.parse().map_err(wrong)?,
    );
    let tags: Vec<String> = tags.join(",").split(',').map(str::to_owned).collect();
    let mut told: BTreeMap<String, String> = BTreeMap::new();
    let mut text = String::new();
    let (mut now, mut due, mut number) = (0.0, 0.0, 0);
    let mut asked = 0.0;
    while now < seconds {
        for (what, line) in state(robot, &tags) {
            if told.get(&what) != Some(&line) {
                _ = writeln!(text, "{now:.2}\t{what}\t{line}");
                told.insert(what, line);
            }
        }
        if now >= due {
            robot.save_picture(out.join(format!("{name}-{number:03}.png")))?;
            _ = writeln!(text, "{now:.2}\tpicture\t{number:03}");
            number += 1;
            due += every;
        }
        let asks = with_game(robot, |play| Some(play.stepper.dialogue_awaiting_reply()))?;
        asked = if asks { asked + 0.1 } else { 0.0 };
        if asked > 1.5 {
            robot.press("Digit1")?;
            asked = 0.0;
        }
        robot.wait(0.1)?;
        now += 0.1;
    }
    std::fs::write(out.join(format!("{name}.tsv")), text).map_err(wrong)
}

pub fn commands(robot: &mut Robot, out: PathBuf) {
    robot.command("nss", |robot, code| run(robot, None, code));
    robot.command("as", |robot, rest| {
        let (tag, code) = rest.split_once(' ').ok_or_else(|| wrong("as tag code"))?;
        run(robot, Some(tag), code)
    });
    robot.command("put", |robot, rest| match numbers(rest)[..] {
        [x, y, z] => stand(robot, [x, y, z]),
        _ => Err(wrong("put x y z")),
    });
    robot.command("beside", |robot, rest| {
        let (tag, away) = rest.split_once(' ').unwrap_or((rest, "2"));
        let away: f32 = away.parse().map_err(wrong)?;
        let at = with_game(robot, |play| {
            let index = index_of(play, tag)?;
            Some(play.stepper.entity_view(index)?.position)
        })?;
        let [x, y, z] = [at.x_mm, at.y_mm, at.z_mm].map(|one| one as f32 / 1000.0);
        stand(robot, [x, y - away, z])
    });
    robot.command("look", |robot, rest| {
        let cast = robot
            .tree()
            .resource::<Cast>()
            .cloned()
            .ok_or_else(|| wrong("no area"))?;
        if rest.trim().is_empty() {
            if let Some(screen) = robot.tree().get_mut::<Screen3d>(cast.screen) {
                screen.camera = cast.camera;
            }
            return Ok(());
        }
        let (tag, how) = rest.split_once(' ').unwrap_or((rest, "6 30 20"));
        let &[away, round, above] = &numbers(how)[..] else {
            return Err(wrong("look tag 6 30 20"));
        };
        let holder = if let Some(part) = tag.strip_prefix('@') {
            let tree = robot.tree();
            let found = cast
                .rooms
                .iter()
                .find_map(|room| room.model.as_ref()?.bone(tree, part));
            let found = found.ok_or_else(|| wrong(format!("no {part}")))?;
            // The room that it is in need not be seen from where the leader is.
            let rooms = cast
                .rooms
                .iter()
                .filter_map(|room| Some(room.model.as_ref()?.node));
            let rooms: Vec<NodeId> = rooms.collect();
            let owner = tree
                .ancestors(found)
                .find(|node| tree.get::<Rooms3d>(*node).is_some());
            if let Some(owner) = owner.and_then(|owner| tree.get_mut::<Rooms3d>(owner)) {
                owner.enter(rooms);
            }
            found
        } else {
            let index = with_game(robot, |play| index_of(play, tag))?;
            cast.members
                .get(index)
                .ok_or_else(|| wrong("it is not shown"))?
                .holder
        };
        let tree = robot.tree();
        let middle = Vec3::from(tree.global_transform(holder).translation) + Vec3::Y;
        let turn =
            Quat::from_rotation_y(round.to_radians()) * Quat::from_rotation_x(-above.to_radians());
        let place = Transform {
            translation: middle + turn * Vec3::Z * away,
            rotation: turn,
            ..Transform::IDENTITY
        };
        let own = tree.spawn_3d(cast.stage, "own camera", place);
        let lens = tree
            .get::<Camera3d>(cast.camera)
            .map(|camera| Camera3d(camera.0));
        if let Some(lens) = lens {
            tree.insert(own, lens);
        }
        if let Some(screen) = tree.get_mut::<Screen3d>(cast.screen) {
            screen.camera = own;
        }
        robot.wait(0.1)?;
        Ok(())
    });
    robot.command("cost", |robot, rest| {
        for turn in ["with", "without"].repeat(4) {
            let tree = robot.tree();
            let cast = tree
                .resource::<Cast>()
                .cloned()
                .ok_or_else(|| wrong("no area"))?;
            let mut left = vec![cast.stage];
            while let Some(node) = left.pop() {
                left.extend(tree.children(node).iter().copied());
                if tree.name(node) == rest.trim()
                    && let Some(mesh) = tree.get_mut::<Mesh3d>(node)
                {
                    mesh.instance.transparency = if turn == "with" { 0.0 } else { 1.0 };
                }
            }
            siloxide::profile::start();
            let mut times = Vec::new();
            for _ in 0..150 {
                robot.frame()?;
                let frame = siloxide::profile::last_frame();
                times.extend(frame.map(|frame| frame.gpu_seconds * 1000.0));
            }
            siloxide::profile::stop();
            times.sort_by(f32::total_cmp);
            let quick = times.get(times.len() / 4).copied().unwrap_or_default();
            println!("{turn} {}: {quick:.3} ms on the graphics card", rest.trim());
        }
        Ok(())
    });
    let folder = out.clone();
    robot.command("watch", move |robot, rest| watch(robot, &folder, rest));
    robot.command("until", |robot, rest| {
        let (what, seconds) = rest.split_once(' ').unwrap_or((rest, "30"));
        let seconds: f32 = seconds.parse().map_err(wrong)?;
        for _ in 0..(seconds / 0.25) as u32 {
            let now = shown(robot.tree());
            if (what == "talk" && now == Shown::Talk) || (what == "world" && now == Shown::World) {
                return Ok(());
            }
            robot.pass(0.25)?;
        }
        Err(wrong(format!("no {what} came")))
    });
    robot.command("who", |robot, rest| {
        let reach: f64 = rest.trim().parse().unwrap_or(20.0);
        with_game(robot, |play| {
            let stepper = &play.stepper;
            let place = |index| {
                let at = stepper.entity_view(index)?.position;
                Some([at.x_mm, at.y_mm, at.z_mm].map(|one| one as f64 / 1000.0))
            };
            let own = place(stepper.leader_index()?)?;
            println!("leader at {own:.1?}");
            for index in 0..stepper.entity_count() {
                let (Some(entity), Some(at)) = (stepper.entity_descriptor(index), place(index))
                else {
                    continue;
                };
                let far = ((at[0] - own[0]).powi(2) + (at[1] - own[1]).powi(2)).sqrt();
                if far > reach || !stepper.entity_alive(index) {
                    continue;
                }
                let state = stepper.entity_animation_state(index);
                println!(
                    "{index}\t{:?}\t{:?}\t{:?}\t{far:.1} m\tat {at:.1?}\thidden {}\tclips {:?} serial {}",
                    stepper.entity_kind(index),
                    entity.tag,
                    entity.model,
                    stepper.entity_hidden(index),
                    state.as_ref().map(|state| state.body_candidates.first()),
                    state.as_ref().map_or(0, |state| state.serial),
                );
            }
            Some(())
        })
    });
}

/// Look at each frame, and keep a picture of those in which something else is over the world than before.
fn trace(robot: &mut Robot, out: &Path, seconds: f32, name: &str) -> Result<(), RobotError> {
    let (mut text, mut told, mut film_for) = (String::new(), String::new(), 0.0);
    let (mut now, mut number) = (0.0, 0);
    while now < seconds {
        let is_film = film::is_showing(robot.tree());
        let is_covered = loading::is_covering(robot.tree());
        let page = shown(robot.tree());
        let play = robot.tree().resource::<Play>();
        let (camera, tick) = play.map_or((String::new(), 0), |play| {
            let camera = format!("{:?}", play.stepper.control().camera);
            (camera, play.stepper.tick().0)
        });
        let line = format!("film {is_film}\tcovered {is_covered}\t{page:?}\tcamera {camera}");
        if line != told {
            robot.save_picture(out.join(format!("{name}-{number:03}.png")))?;
            _ = writeln!(text, "{now:.3}\ttick {tick}\t{line}\tpicture {number:03}");
            told = line;
            number += 1;
        }
        film_for = if is_film { film_for + 1.0 / 60.0 } else { 0.0 };
        if film_for > 9.0 {
            _ = writeln!(text, "{now:.3}\ttick {tick}\tEscape");
            robot.press("Escape")?;
            film_for = 0.0;
        }
        robot.frame()?;
        now += 1.0 / 60.0;
    }
    std::fs::write(out.join(format!("{name}.txt")), text).map_err(wrong)
}

/// Where everybody who can be seen is, by their hips, and whether the core and the picture have them in a scene.
struct Seen {
    at: Vec3,
    of_core: Vec3,
    is_staged: bool,
    is_on_stage: bool,
}

fn everybody(robot: &mut Robot) -> BTreeMap<usize, Seen> {
    let tree = robot.tree();
    let Some(cast) = tree.resource::<Cast>().cloned() else {
        return BTreeMap::new();
    };
    let on_stage = tree.resource::<OnStage>().map(|stage| stage.0.clone());
    let on_stage = on_stage.unwrap_or_default();
    let mut seen = BTreeMap::new();
    for (index, member) in cast.members.iter().enumerate() {
        let Some(body) = member.body.as_ref().filter(|_| member.id.is_some()) else {
            continue;
        };
        let names = ["torso_g", "torsoupr_g", "pelvis_g"];
        let Some(hips) = names.iter().find_map(|name| body.bone(tree, name)) else {
            continue;
        };
        if !tree.visible(hips) {
            continue;
        }
        let at = Vec3::from(tree.global_transform(hips).translation);
        let Some(play) = tree.resource::<Play>() else {
            break;
        };
        if !play.stepper.entity_alive(index) {
            continue;
        }
        seen.insert(
            index,
            Seen {
                at,
                of_core: play.position(index),
                is_staged: play.stepper.entity_is_staged(index),
                is_on_stage: on_stage.contains(&index),
            },
        );
    }
    seen
}

fn guard(robot: &mut Robot, out: &Path, rest: &str) -> Result<(), RobotError> {
    let words: Vec<&str> = rest.split_whitespace().collect();
    let &[seconds, line_for, name] = &words[..] else {
        return Err(wrong("guard 60 5 name"));
    };
    let frames = (seconds.parse::<f32>().map_err(wrong)? * 60.0) as u32;
    let line_for = (line_for.parse::<f32>().map_err(wrong)? * 60.0) as u32;
    let (mut before, mut module, mut line) = (BTreeMap::<usize, Seen>::new(), String::new(), None);
    let (mut shot, mut shot_since, mut line_since, mut asked) = (0, 0, 0, 0);
    let (mut text, mut pictures, mut staged, mut shots) = (String::new(), 0, 0, 0);
    for number in 0..frames {
        robot.frame()?;
        let is_covered = loading::is_covering(robot.tree()) || film::is_showing(robot.tree());
        let now = everybody(robot);
        let (own_module, tick, own_shot, own_line, asks) = with_game(robot, |play| {
            let stepper = &play.stepper;
            Some((
                play.module()
                    .map(|one| one.module.clone())
                    .unwrap_or_default(),
                stepper.tick().0,
                stepper.camera_shot_serial(),
                stepper
                    .dialogue()
                    .map(|talk| (talk.conversation, talk.entry)),
                stepper.dialogue_awaiting_reply(),
            ))
        })?;
        if own_module != module || is_covered {
            module = own_module;
            before.clear();
            (shot, shot_since, line_since) = (own_shot, number, number);
        }
        let mut wrongs = Vec::new();
        for (index, one) in &now {
            staged += u32::from(one.is_staged);
            let flat = |place: Vec3| Vec2::new(place.x, place.z).length();
            if flat(one.at) < 0.2 && one.at.y.abs() < 2.0 && flat(one.of_core) > 1.0 {
                wrongs.push(format!(
                    "#{index} at the origin, the core has it at {}",
                    one.of_core
                ));
            }
            if one.is_staged != one.is_on_stage {
                wrongs.push(format!(
                    "#{index} staged {} drawn so {}",
                    one.is_staged, one.is_on_stage
                ));
            }
            if let Some(old) = before.get(index)
                && own_shot == shot
                && old.at.distance(one.at) > 1.0
                && old.of_core.distance(one.of_core) < 1.0
            {
                wrongs.push(format!("#{index} jumps from {} to {}", old.at, one.at));
            }
        }
        if own_shot != shot {
            shots += 1;
            if number - shot_since <= 2 && number > 2 {
                wrongs.push(format!("a shot of {} frames", number - shot_since));
            }
            (shot, shot_since) = (own_shot, number);
        }
        if !is_covered && !wrongs.is_empty() {
            _ = writeln!(
                text,
                "{module} frame {number} tick {tick} {own_line:?}: {}",
                wrongs.join("; ")
            );
            if pictures < 12 {
                robot.save_picture(out.join(format!("{name}-{number:05}.png")))?;
                pictures += 1;
            }
        }
        before = now;
        if own_line != line {
            (line, line_since) = (own_line, number);
        }
        asked = if asks { asked + 1 } else { 0 };
        if asked > 60 {
            robot.press("Digit1")?;
            asked = 0;
        } else if is_covered && number % 240 == 239 {
            robot.press("Escape")?;
        } else if line.is_some() && number - line_since > line_for {
            robot.press("Space")?;
            line_since = number;
        }
    }
    println!(
        "{name}: {} frames with something wrong, {staged} staged people-frames, {shots} shots, now in {module}",
        text.lines().count()
    );
    std::fs::write(out.join(format!("{name}.txt")), text).map_err(wrong)
}

/// Two channels of 16 bits, at the rate of the mixer.
fn write_sound(file: &Path, heard: &[i16]) -> std::io::Result<()> {
    let size = heard.len() as u32 * 2;
    let mut bytes = b"RIFF".to_vec();
    bytes.extend((size + 36).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16u32.to_le_bytes());
    bytes.extend([1, 0, 2, 0]);
    bytes.extend(48_000u32.to_le_bytes());
    bytes.extend(192_000u32.to_le_bytes());
    bytes.extend([4, 0, 16, 0]);
    bytes.extend(b"data");
    bytes.extend(size.to_le_bytes());
    bytes.extend(heard.iter().flat_map(|one| one.to_le_bytes()));
    std::fs::write(file, bytes)
}

pub fn film_commands(robot: &mut Robot, out: PathBuf) {
    robot.command("pause", |robot, how| {
        let paused = how.trim() == "on";
        with_game(robot, |play| {
            play.stepper.set_tactical_pause(paused);
            Some(())
        })?;
        robot.pass(0.1)?;
        Ok(())
    });
    let folder = out.clone();
    robot.command("guard", move |robot, rest| guard(robot, &folder, rest));
    let folder = out.clone();
    robot.command("frames", move |robot, rest| {
        let (count, name) = rest
            .split_once(' ')
            .ok_or_else(|| wrong("frames 12 name"))?;
        for number in 0..count.parse::<u32>().map_err(wrong)? {
            robot.save_picture(folder.join(format!("{name}-{number:03}.png")))?;
            let page = shown(robot.tree());
            with_game(robot, |play| {
                let stepper = &play.stepper;
                let camera = stepper.control().camera;
                let shot = stepper.camera_shot_serial();
                println!(
                    "{name}-{number:03}: tick {} {page:?} {camera:?} shot {shot}",
                    stepper.tick().0
                );
                Some(())
            })?;
            robot.frame()?;
        }
        Ok(())
    });
    let folder = out.clone();
    robot.command("sways", move |robot, rest| sways(robot, &folder, rest));
    let folder = out.clone();
    robot.command("record", move |robot, rest| {
        let (seconds, name) = rest.split_once(' ').ok_or_else(|| wrong("record 5 name"))?;
        let seconds: f32 = seconds.parse().map_err(wrong)?;
        let mut heard = Vec::new();
        let mut line = String::new();
        for _ in 0..(seconds * 2.0) as u32 {
            robot.record_sound().wait(0.5)?;
            let sound = robot.recorded_sound();
            let loudest = sound.iter().flatten().fold(0.0, |a: f32, b| a.max(b.abs()));
            _ = write!(line, " {loudest:.3}");
            heard.extend(sound.iter().flatten().map(|one| (one * 32767.0) as i16));
        }
        println!("{name} loudest in each half second:{line}");
        write_sound(&folder.join(format!("{name}.wav")), &heard).map_err(wrong)
    });
    let folder = out.clone();
    robot.command("trace", move |robot, rest| {
        let (seconds, name) = rest.split_once(' ').ok_or_else(|| wrong("trace 6 name"))?;
        trace(robot, &folder, seconds.parse().map_err(wrong)?, name)
    });
    robot.command("enter", move |robot, rest| {
        let words: Vec<&str> = rest.split_whitespace().collect();
        let [module, seconds, name] = words[..] else {
            return Err(wrong("enter module 6 name"));
        };
        with_game(robot, |play| {
            play.stepper.world.force_transition(module, "");
            Some(())
        })?;
        trace(robot, &out, seconds.parse().map_err(wrong)?, name)
    });
}

pub fn check_commands(robot: &mut Robot) {
    robot.command("state", |robot, what| {
        let page = shown(robot.tree());
        with_game(robot, |play| {
            let stepper = &play.stepper;
            let leader = stepper.leader_index()?;
            println!(
                "{what}: tick {} {page:?} paused {} held {} leader {leader} {:?} camera {:?}",
                stepper.tick().0,
                stepper.tactical_pause(),
                stepper.clock_is_held(),
                stepper
                    .entity_descriptor(leader)
                    .map(|entity| entity.tag.clone()),
                stepper.control().camera,
            );
            Some(())
        })
    });
}

pub fn party_commands(robot: &mut Robot) {
    robot.command("join", |robot, rest| {
        let (npc, tag) = rest.split_once(' ').ok_or_else(|| wrong("join 1 tag"))?;
        let npc: i32 = npc.parse().map_err(wrong)?;
        with_game(robot, |play| {
            let index = index_of(play, tag)?;
            let id = play.stepper.entity_id(index)?;
            let template = format!("p_{tag}");
            let world = &mut play.stepper.world;
            world.party_add_available(npc, Some(template), None);
            world.party_set_selectable(npc, true);
            world.party_add_member(npc, id).ok()
        })?;
        robot.pass(0.5)?;
        Ok(())
    });
    robot.command("aims", |robot, _| {
        cotoroid_siloxide::menu::aim::allow(robot.tree(), true);
        robot
            .tree()
            .defer(|tree| tree.set_setting("controls.style", "mouse_look"));
        robot.wait(0.3)?;
        let view = robot
            .tree()
            .resource::<cotoroid_siloxide::area::View>()
            .cloned();
        println!(
            "mouse {:?}, hovered {:?}, selected {:?}",
            robot.game().window().mouse_mode(),
            view.as_ref().and_then(|view| view.hovered),
            view.as_ref().and_then(|view| view.selected),
        );
        Ok(())
    });
    robot.command("orders", |robot, _| {
        with_game(robot, |play| {
            let rows = play.stepper.combat_status();
            let leader = rows.into_iter().find(|row| row.leader)?;
            let all = leader.current.iter().chain(&leader.orders);
            let all: Vec<String> = all.map(|action| action.kind.to_owned()).collect();
            println!("orders: {all:?}");
            Some(())
        })
    });
    robot.command("hovers", |robot, rest| {
        let &[x, y] = &numbers(rest)[..] else {
            return Err(wrong("hovers x y"));
        };
        robot.hover_at(Vec2::new(x, y))?;
        robot.wait(0.3)?;
        let view = robot
            .tree()
            .resource::<cotoroid_siloxide::area::View>()
            .cloned();
        let hovered = view.and_then(|view| view.hovered);
        with_game(robot, |play| {
            let name = hovered
                .and_then(|id| play.stepper.index_of(id))
                .and_then(|index| play.stepper.entity_descriptor(index)?.tag.clone());
            println!("at {x} {y}: {name:?}");
            Some(())
        })
    });
}

/// Film the hair of someone, and print how it moves.
fn sways(robot: &mut Robot, folder: &Path, rest: &str) -> Result<(), RobotError> {
    let &[seconds, round, tag, name] = &rest.split_whitespace().collect::<Vec<_>>()[..] else {
        return Err(wrong("sways 4 110 tag name"));
    };
    let (seconds, round): (f32, f32) = (
        seconds.parse().map_err(wrong)?,
        round.parse().map_err(wrong)?,
    );
    let index = with_game(robot, |play| index_of(play, tag))?;
    let tree = robot.tree();
    let cast = tree.resource::<Cast>().cloned();
    let cast = cast.ok_or_else(|| wrong("no area"))?;
    let holder = cast.members.get(index).map(|member| member.holder);
    let holder = holder.ok_or_else(|| wrong("it is not shown"))?;
    let own = tree.spawn_3d(cast.stage, "own camera", Transform::IDENTITY);
    let lens = tree.get::<Camera3d>(cast.camera);
    if let Some(lens) = lens.map(|camera| Camera3d(camera.0)) {
        tree.insert(own, lens);
    }
    if let Some(screen) = tree.get_mut::<Screen3d>(cast.screen) {
        screen.camera = own;
    }
    let rate = 60.0;
    // For each mesh: how far it went, the sum of its speeds squared, how many there were, and where its bones were.
    let mut all: BTreeMap<String, (f32, f32, usize, Vec<Vec3>)> = BTreeMap::new();
    for frame in 0..(seconds * rate) as usize {
        let tree = robot.tree();
        let loose: Vec<(NodeId, Vec<Vec3>)> = tree
            .iter::<Bones3d>()
            .map(|(node, own)| {
                let bones = own.bones.iter().skip(1);
                (node, bones.map(|bone| bone.translation.into()).collect())
            })
            .collect();
        for (node, now) in loose {
            if !tree.ancestors(node).any(|above| above == holder) {
                continue;
            }
            let (far, fast, count, before) = all.entry(tree.name(node).to_owned()).or_default();
            for (index, now) in now.iter().enumerate() {
                *far = far.max(now.length());
                if let Some(before) = before.get(index) {
                    *fast += (now.distance(*before) * rate).powi(2);
                    *count += 1;
                }
            }
            *before = now;
        }
        let head = tree
            .iter::<Mesh3d>()
            .map(|(node, _)| node)
            .find(|node| {
                tree.name(*node).to_ascii_lowercase().contains("head")
                    && tree.ancestors(*node).any(|above| above == holder)
            })
            .unwrap_or(holder);
        let (_, facing, at) = tree
            .global_transform(holder)
            .to_scale_rotation_translation();
        let high = tree.global_transform(head).translation.y.max(at.y + 1.5);
        let turn = facing * Quat::from_rotation_y(round.to_radians());
        let middle = Vec3::new(at.x, high, at.z);
        let place = Transform {
            translation: middle + turn * Vec3::Z * 1.1 + Vec3::Y * 0.1,
            rotation: turn,
            ..Transform::IDENTITY
        };
        if let Some(own) = tree.get_mut::<Spatial>(own) {
            own.local = place;
        }
        if frame % 4 == 0 {
            robot.save_picture(folder.join(format!("{name}-{:03}.png", frame / 4)))?;
        }
        robot.frame()?;
    }
    for (mesh, (far, fast, count, _)) in all {
        let fast = (fast / count.max(1) as f32).sqrt();
        println!(
            "{name} {mesh}: {:.1} cm far, {:.1} cm/s",
            far * 100.0,
            fast * 100.0
        );
    }
    Ok(())
}
