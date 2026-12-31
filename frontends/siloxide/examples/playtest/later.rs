// SPDX-License-Identifier: GPL-3.0-or-later
//! What a game from the middle of the story has and a new one has not: a save to load from the title, a pack and a journal that are longer
//! than the page, and more powers than fit on the wheel at once. After that the long game of `session.rs` goes on from there.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use cotoroid_siloxide::play::Play;
use cotoroid_siloxide::saving;
use cotoroid_siloxide::ui::Page;
use cotoroid_siloxide::ui::inventory::name_of;
use siloxide::input::{PadAxis, PadButton};
use siloxide::ui::Wheel;

use crate::plan::{self, Plan};
use crate::player::{NotRun, Player, Result};
use crate::{opening, pages};

/// The folder that the save is put into, as if it were a playthrough.
const RUN: &str = "Later";
/// Reading a save, and bringing it forward to other content, takes no longer than this. A late one takes minutes.
pub const PATIENCE: Duration = Duration::from_secs(600);

/// The save with which the game begins.
#[derive(Debug)]
pub struct Later {
    /// Where the program has its saves.
    saves: PathBuf,
    /// Where else a step can be played.
    pub plans: &'static [Plan],
    /// It was tried, and did not go well. Nothing else is to be had from it.
    has_failed: bool,
}

impl Later {
    pub fn new(saves: PathBuf, profile: &str) -> Self {
        Self {
            saves,
            plans: plan::later(profile),
            has_failed: false,
        }
    }
}

/// Where a save is kept that was brought forward, so that the next run need not do it again.
fn kept(out: &Path, name: &str) -> PathBuf {
    out.join("forward").join(format!("{name}.cotsav"))
}

/// The saves that are meant: each file, and all of each folder, by their names.
pub fn saves(wanted: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let is_save = |file: &Path| file.extension().is_some_and(|own| own == "cotsav");
    let mut all = Vec::new();
    for one in wanted {
        if one.is_dir() {
            let mut own = Vec::new();
            for entry in std::fs::read_dir(one)? {
                own.push(entry?.path());
            }
            own.retain(|file| is_save(file));
            own.sort();
            if own.is_empty() {
                return Err(format!("there is no save in {}", one.display()).into());
            }
            all.extend(own);
        } else if one.is_file() && is_save(one) {
            all.push(one.clone());
        } else {
            return Err(format!("{} is no save", one.display()).into());
        }
    }
    all.into_iter()
        .map(|file| Ok(std::path::absolute(file)?))
        .collect()
}

/// What a save is called in the report.
pub fn name(save: &Path) -> String {
    let name = save.file_stem().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// Copy the save to where the program looks for saves, or what an earlier run has brought forward of it. The file itself is only read.
pub fn put(save: &Path, saves: &Path, out: &Path) -> Result {
    let folder = saves.join(RUN);
    std::fs::create_dir_all(&folder)?;
    let kept = kept(out, &name(save));
    let made = |file: &Path| std::fs::metadata(file).and_then(|about| about.modified());
    let is_newer = made(&kept).is_ok_and(|kept| made(save).is_ok_and(|own| kept > own));
    let from = if is_newer { &kept } else { save };
    std::fs::copy(from, folder.join(format!("{}.cotsav", name(save))))?;
    Ok(())
}

pub fn run(player: &mut Player, step: &str) -> Result {
    match step {
        // Whatever comes first has loaded it.
        "load" => check(player),
        "pack" => pack(player),
        "journal" => journal(player),
        "powers" => powers(player),
        "wheel" => wheel(player),
        "map" => map(player),
        _ => Err(format!("there is no stop {step} in a later game").into()),
    }
}

/// Load the save, once. If that does not go well, nothing after it can be tried.
pub fn begin(player: &mut Player) -> Result {
    let later = player.later.as_mut().ok_or("there is no save")?;
    if later.has_failed {
        return Err(NotRun::because("the save was not loaded"));
    }
    later.has_failed = true;
    load(player)?;
    if let Some(later) = &mut player.later {
        later.has_failed = false;
    }
    Ok(())
}

/// Load the save from the title, and say yes if it has to be brought forward.
fn load(player: &mut Player) -> Result {
    opening::title(player)?;
    let saves = saving::list(player.robot.tree())?;
    let save = saves.first().ok_or("the title knows of no save")?.clone();
    player.press("Load")?;
    player.robot.expect("#load page")?.wait(0.3)?;
    player.whole("load-page")?;
    if !save.can_load() {
        return Err(NotRun::because(format!(
            "the save cannot be loaded: {}",
            save.refusal
        )));
    }
    player.press(&format!("#load page > {}", save.name))?;
    player.robot.wait(0.3)?;
    if player.robot.sees("#load page") && player.robot.sees("#load") {
        player.press("#load")?;
    }
    let clock = Instant::now();
    let mut asked = None;
    while player.robot.tree().resource::<Play>().is_none() {
        if player.robot.sees("Bring forward") {
            player.look("asked")?;
            player.press("Bring forward")?;
            asked = Some(clock.elapsed().as_secs());
        } else if player.robot.sees("Other content") {
            player.look("refused")?;
            return Err(NotRun::because(
                "the save cannot be brought forward to this content",
            ));
        }
        if clock.elapsed() > PATIENCE {
            return Err("the save is not loaded".into());
        }
        player.robot.wait(0.1)?;
    }
    player.has_begun = true;
    player.arrive()?;
    let play = player.play()?;
    let module = play.module().map(|own| own.module.clone());
    if module.as_ref() != Some(&save.module) {
        return Err(format!("the save is of {}, and {module:?} is there", save.module).into());
    }
    let own = play.stepper.player_id().ok_or("nobody plays")?;
    let sheet = play.stepper.character_sheet(own).ok_or("no sheet")?;
    let (who, level) = (sheet.name.clone(), i32::try_from(sheet.level)?);
    // The list is about the main character. In some places a companion plays in their stead.
    if save.level > 0 && who.as_deref() == Some(save.who.as_str()) && level != save.level {
        return Err(format!("the list says level {}, and it is {level}", save.level).into());
    }
    player.look("loaded")?;
    if let Some(seconds) = asked {
        keep(player, &save.name)?;
        player.note = format!("brought forward after {seconds} s");
    }
    player.take_control()
}

/// Keep what the game has written when it brought the save forward.
fn keep(player: &Player, name: &str) -> Result {
    let later = player.later.as_ref().ok_or("there is no save")?;
    let kept = kept(&player.out, name);
    std::fs::create_dir_all(kept.parent().ok_or("there is no folder")?)?;
    for entry in std::fs::read_dir(later.saves.join(RUN))? {
        let file = entry?.path();
        let own = self::name(&file);
        if own != name && own.starts_with(name) {
            std::fs::copy(file, &kept)?;
            return Ok(());
        }
    }
    Err("the game keeps no copy of a save that was brought forward".into())
}

fn level(play: &Play) -> Result<u32> {
    let own = play.stepper.player_id().ok_or("nobody plays")?;
    let sheet = play.stepper.character_sheet(own);
    Ok(sheet.ok_or("no sheet")?.level)
}

/// The leader can walk where the save was made.
fn check(player: &mut Player) -> Result {
    if player.walk()? < 0.5 {
        return Err("the leader does not walk after loading".into());
    }
    let play = player.play()?;
    let stepper = &play.stepper;
    let module = play.module().map(|own| own.module.clone());
    let note = format!(
        "{}, level {}, {} in the party, {} things, {} quests",
        module.unwrap_or_default(),
        level(play)?,
        stepper.party_members().len(),
        stepper.party_pack().len(),
        stepper.journal_text().len(),
    );
    player.note = if player.note.is_empty() {
        note
    } else {
        format!("{note}; {}", player.note)
    };
    Ok(())
}

/// Every one of these was seen, or else which not.
fn all_seen(what: &str, wanted: &BTreeSet<String>, seen: &BTreeSet<String>) -> Result {
    let missing: Vec<_> = wanted.difference(seen).collect();
    if missing.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{} of {} {what} are never shown, such as {}",
        missing.len(),
        wanted.len(),
        missing[0]
    )
    .into())
}

/// Everything in the pack comes into sight.
fn pack(player: &mut Player) -> Result {
    let wanted = player.play()?.stepper.party_pack();
    let wanted: BTreeSet<_> = wanted.iter().map(|(_, one)| name_of(one)).collect();
    pages::open_pack(player)?;
    player.press("#All")?;
    player.whole("pack")?;
    let seen = player.read_list("#pack")?;
    player.look("end")?;
    all_seen("things in the pack", &wanted, &seen)?;
    player.note = format!("{} different things", wanted.len());
    player.close()
}

/// Every quest can be chosen, and is then read.
fn journal(player: &mut Player) -> Result {
    let quests = player.play()?.stepper.journal_text();
    player.open(Page::Journal)?;
    player.whole("journal")?;
    if quests.is_empty() {
        return Err(NotRun::because("the journal is empty"));
    }
    // Those that go on and those that are finished are two lists.
    let total = quests.len();
    for (is_done, filter) in [(false, "Active"), (true, "Finished")] {
        let mut some: Vec<_> = quests
            .iter()
            .filter(|quest| quest.ends_quest == is_done)
            .collect();
        if some.is_empty() {
            continue;
        }
        player.press(&format!("#journal > #filter {filter}"))?;
        player.robot.wait(0.1)?;
        // From above, as they are on the page. The cross goes from one to the next.
        let page = player.robot.node("#journal")?;
        let tree = player.robot.tree();
        let order: Vec<_> = tree.descendants(page).into_iter().collect();
        let order: Vec<_> = order.iter().map(|node| tree.name(*node)).collect();
        let place = |quest: &str| order.iter().position(|own| *own == quest);
        some.sort_by_key(|quest| place(&quest.tag));
        for quest in some {
            player.press(&format!("#journal > #{}", quest.tag))?;
            player.robot.wait(0.1)?;
            let name = quest.name.as_ref().unwrap_or(&quest.tag);
            if !name.trim().is_empty() && !player.says("#quest", name)? {
                return Err(format!("{} was chosen, and another is shown", quest.tag).into());
            }
        }
    }
    player.whole("last")?;
    player.note = format!("{total} quests");
    player.close()
}

/// The sheet is whole, and every power of the leader is in the list.
fn powers(player: &mut Player) -> Result {
    player.open(Page::Character)?;
    player.whole("sheet")?;
    player.close()?;
    let stepper = &player.play()?.stepper;
    let leader = stepper.leader_id().ok_or("nobody leads")?;
    let own = stepper.powers(leader).into_iter();
    let wanted: BTreeSet<_> = own
        .map(|power| stepper.power_name(power.spell).unwrap_or(power.label))
        .collect();
    player.robot.press("KeyK")?;
    player.robot.expect("#abilities")?.wait(0.3)?;
    player.whole("powers")?;
    if wanted.is_empty() {
        player.robot.expect("Whoever leads knows no powers.")?;
    } else {
        let seen = player.read_list("#abilities")?;
        all_seen("powers", &wanted, &seen)?;
    }
    player.note = format!("{} powers", wanted.len());
    player.close()
}

/// The stick gets to everything on the wheel, on each of its pages, and letting go in the middle does nothing.
fn wheel(player: &mut Player) -> Result {
    /// So many are on a page.
    const PAGE: usize = 8;
    let stepper = &player.play()?.stepper;
    let leader = stepper.leader_id().ok_or("nobody leads")?;
    let lines: BTreeSet<_> = stepper
        .powers(leader)
        .iter()
        .filter(|power| !power.conversation)
        .map(|power| power.line)
        .collect();
    let has_stealth = stepper
        .leader_stealth()
        .is_some_and(|(is_on, can, _)| is_on || can);
    let count = lines.len() + usize::from(has_stealth);
    if count == 0 {
        return Err(NotRun::because("the leader has nothing on the wheel"));
    }
    let force = |player: &mut Player| -> Result<Option<i32>> {
        let points = player.play()?.stepper.leader_force_points();
        Ok(points.map(|points| points.0))
    };
    let before = force(player)?;
    let fields = if count > PAGE { PAGE } else { count };
    player.push(PadAxis::LeftTrigger, 1.0)?;
    // It opens when the stick is pushed, and only hears what comes after that.
    player.push(PadAxis::RightY, -0.8)?;
    player.robot.expect("#powers")?;
    for place in 0..count {
        if place > 0 && place.is_multiple_of(PAGE) {
            player.tap(PadButton::RightShoulder)?;
        }
        let angle = std::f32::consts::TAU * (place % PAGE) as f32 / fields as f32;
        player.push(PadAxis::RightX, angle.sin())?;
        player.push(PadAxis::RightY, -angle.cos())?;
        player.robot.wait(0.1)?;
        let node = player.robot.node("#powers")?;
        let chosen = player.robot.tree().get::<Wheel>(node);
        let chosen = chosen.and_then(Wheel::chosen);
        if chosen != Some(place) {
            player.look("other")?;
            return Err(format!(
                "the stick points at {place} of {count} on the wheel, and {chosen:?} is chosen"
            )
            .into());
        }
        if (place + 1).is_multiple_of(PAGE) || place + 1 == count {
            player.look(&format!("page-{}", place / PAGE + 1))?;
        }
    }
    player.push(PadAxis::RightX, 0.0)?;
    player.push(PadAxis::RightY, 0.0)?;
    player.push(PadAxis::LeftTrigger, 0.0)?;
    player.robot.expect_gone("#powers")?;
    player.robot.pass(0.5)?;
    if force(player)? < before {
        return Err("a power was used, though the stick was in the middle".into());
    }
    player.note = format!("{count} on {} pages", count.div_ceil(PAGE));
    Ok(())
}

fn map(player: &mut Player) -> Result {
    player.open(Page::Map)?;
    player.whole("map")?;
    player.close()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_stands_for_all_saves_in_it() -> Result {
        let folder = tempfile::tempdir()?;
        assert!(saves(&[folder.path().into()]).is_err(), "it is empty");
        for file in ["two.cotsav", "one.cotsav", "title.toml"] {
            std::fs::write(folder.path().join(file), "")?;
        }
        let names = |all: Vec<PathBuf>| all.iter().map(|one| name(one)).collect::<Vec<_>>();
        assert_eq!(names(saves(&[folder.path().into()])?), ["one", "two"]);
        let one = folder.path().join("two.cotsav");
        assert_eq!(names(saves(std::slice::from_ref(&one))?), ["two"]);
        assert!(saves(&[folder.path().join("title.toml")]).is_err());

        // The file stays where it is.
        let (saves, copy) = (
            folder.path().join("saves"),
            folder.path().join("saves/Later/two.cotsav"),
        );
        std::fs::write(&one, "old")?;
        put(&one, &saves, folder.path())?;
        assert!(one.is_file() && std::fs::read_to_string(&copy)? == "old");
        // What was brought forward is taken in its place, unless there is a newer save.
        let forward = kept(folder.path(), "two");
        std::fs::create_dir_all(folder.path().join("forward"))?;
        std::fs::write(&forward, "new")?;
        let later = std::time::SystemTime::now() + Duration::from_secs(60);
        std::fs::File::options()
            .write(true)
            .open(&forward)?
            .set_modified(later)?;
        put(&one, &saves, folder.path())?;
        assert_eq!(std::fs::read_to_string(&copy)?, "new");
        Ok(())
    }
}
