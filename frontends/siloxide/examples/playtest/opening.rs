// SPDX-License-Identifier: GPL-3.0-or-later
//! The opening of a game, from the title until the party leaves the first area. Nothing about the story is written here. What to do next is
//! decided by the project's playtest bot, which sees only the state of the game, and there is a hand for each kind of thing that it decides.
//! The bot plays the same opening alone first: if it does not arrive, it is not the interface that is to blame.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use cotoroid_content::plot::{self, PlotGraph};
use cotoroid_core::World;
use cotoroid_frontend::menu::new_game_module;
use cotoroid_frontend::session::resolve_config;
use cotoroid_playtest::runner::tell_of_created;
use cotoroid_playtest::{Decision, Observation, Policy, RoutePolicy};
use cotoroid_protocol::{
    ActionId, AttackEndReason, Command, CommandId, CoreCommand, CoreEvent, EntityId, EntityKind,
    InteractionFailure, ItemId, PlayContext, Position, QueryResult, WorldSnapshot,
};
use cotoroid_resources::{ResolvedConfig, ResourceManager, StackOptions};
use cotoroid_siloxide::menu::loading;
use cotoroid_siloxide::options::Options;
use cotoroid_siloxide::play::{Play, from_core};
use cotoroid_siloxide::ui::Shown;
use cotoroid_siloxide::ui::hud::bar::Deed;
use cotoroid_siloxide::ui::hud::fight::Fight;
use cotoroid_siloxide::ui::hud::menu;
use siloxide::input::{PadAxis, PadButton};
use siloxide::prelude::*;
use siloxide::world::Rig;

use crate::pages;
use crate::plan;
use crate::player::{NotRun, Player, Result, Style};
use crate::setup;
use crate::steps::{count_of, orders, there};
use crate::walk::{go, has_menu, is_held_up};

pub const STEPS: [&str; 3] = ["bot", "character", "way"];

/// How long the way may take, in ticks of the game: an hour and a quarter.
const LONGEST: u64 = 75 * 60 * 60;
/// So long nothing may happen that the bot could notice.
const STILL: u64 = 5 * 60 * 60;
/// So long the bot may be without an idea before it thinks about everything afresh. It gave up what a hand could not do.
const NO_IDEA: u64 = 40 * 60;
/// So many pictures in a row something may be over the world that the bot does not see.
const HELD: usize = 1200;
/// So often a lost game is loaded again.
const LIVES: usize = 3;
/// So often in a row something may go wrong. The time of the game stands still on a page, so no other limit would end it.
const IN_A_ROW: usize = 8;

/// Decides what to do, and does nothing.
pub struct Brain {
    policy: RoutePolicy,
    graph: PlotGraph,
    towards: &'static str,
    /// The area that it was told about.
    module: String,
}

impl Brain {
    fn new(config: &ResolvedConfig, towards: &'static str) -> Result<Self> {
        let profile = config.active_profile();
        let (mut manager, _) = ResourceManager::open_profile(&profile, StackOptions::default())?;
        let from = new_game_module(Some(config));
        let run = plot::run_plot(&mut manager, &profile.id.to_string(), Some(&from))?;
        Ok(Self {
            policy: RoutePolicy::new(towards),
            graph: run.graph,
            towards,
            module: String::new(),
        })
    }

    /// Forget everything about a game that is no more.
    fn forget(&mut self) {
        self.policy = RoutePolicy::new(self.towards);
        self.module.clear();
    }

    /// What to do now, if there is something.
    fn ask(
        &mut self,
        world: &World,
        snapshot: &WorldSnapshot,
        mut events: Vec<CoreEvent>,
    ) -> Result<Option<CoreCommand>> {
        let module = world.module_view().ok_or("there is no area")?;
        if self.module != module.module {
            self.module.clone_from(&module.module);
            tell_of_created(&mut events, world.created_descriptors(), snapshot.tick);
        }
        let mut answers: Vec<QueryResult> = Vec::new();
        for _ in 0..3 {
            let Decision {
                queries, commands, ..
            } = self.policy.decide(&Observation {
                snapshot,
                events: &events,
                module,
                query_results: &answers,
                graph: &self.graph,
            });
            if queries.is_empty() {
                let mut commands = commands.into_iter();
                return Ok(commands.find(|command| !matches!(command, CoreCommand::Wait)));
            }
            answers = world.query(&queries);
        }
        Err("the bot has no end of questions".into())
    }
}

/// The configuration that a run was given, for the profile that is played.
pub fn config(file: &Path, profile: &str) -> Result<ResolvedConfig> {
    let here = Path::new(".").canonicalize()?;
    Ok(resolve_config(Some(file), &here, profile)?)
}

/// Everything that the steps know of each other.
#[derive(Default)]
pub struct Opening {
    brain: Option<Brain>,
    /// Why the bot did not arrive.
    lost: Option<String>,
}

pub fn run(
    player: &mut Player,
    opening: &mut Opening,
    options: &Options,
    config: &ResolvedConfig,
    step: &str,
) -> Result {
    if opening.brain.is_none() {
        let towards = plan::towards(&options.profile).ok_or("there is no plan")?;
        opening.brain = Some(Brain::new(config, towards)?);
    }
    let brain = opening.brain.as_mut().ok_or("nobody decides")?;
    if step == "bot" {
        let result = alone(player, brain, options, config);
        opening.lost = result.as_ref().err().map(ToString::to_string);
        brain.forget();
        return result.map_err(|why| NotRun::because(why.to_string()));
    }
    if let Some(why) = &opening.lost {
        return Err(NotRun::because(format!("not even the bot alone: {why}")));
    }
    if step == "character" {
        return character(player);
    }
    if player.robot.tree().resource::<Play>().is_none() {
        return Err(NotRun::because("no game has begun"));
    }
    way(player, brain)
}

/// Whether this is something one does in an area, and not only talk or a setting.
fn is_deed(command: &CoreCommand) -> bool {
    matches!(
        command,
        CoreCommand::MoveIntent { .. } | CoreCommand::Interact { .. } | CoreCommand::Attack { .. }
    )
}

/// The bot plays without an interface, as it does elsewhere.
fn alone(
    player: &mut Player,
    brain: &mut Brain,
    options: &Options,
    config: &ResolvedConfig,
) -> Result {
    let options = Options {
        module: new_game_module(Some(config)),
        ..options.clone()
    };
    let mut world = options.open()?.world;
    let (mut snapshot, mut events) = (world.snapshot(), Vec::new());
    let mut first: Option<String> = None;
    let mut count = 0;
    for tick in 0..LONGEST {
        let module = world.module_view().ok_or("there is no area")?;
        if first.as_ref().is_some_and(|first| *first != module.module) {
            let minutes = tick as f32 / 3600.0;
            let first = first.unwrap_or_default();
            player.note = format!(
                "{first} -> {} in {minutes:.1} minutes of the game with {count} commands",
                module.module
            );
            return Ok(());
        }
        let command = brain.ask(&world, &snapshot, events)?;
        if first.is_none() && command.as_ref().is_some_and(is_deed) {
            first = Some(module.module.clone());
        }
        count += usize::from(command.is_some());
        if let Some(command) = &command {
            player.tell(&format!("alone, tick {tick}: {}", told(command)));
        }
        let commands: Vec<_> = command
            .map(|body| Command::new(CommandId(tick + 1), body))
            .into_iter()
            .collect();
        (events, snapshot) = world.step(&commands);
        let is_dead = |id: &EntityId| {
            let one = snapshot.entities.iter().find(|one| one.id == *id);
            one.is_none_or(|one| one.dead)
        };
        let party = &snapshot.control.party;
        if !party.is_empty() && party.iter().all(is_dead) {
            return Err("the bot loses a fight".into());
        }
    }
    Err("the bot does not leave the first area".into())
}

/// Whoever is made can be seen, as soon as they were read.
fn stands_there(player: &mut Player) -> Result {
    let clock = std::time::Instant::now();
    while player.robot.tree().iter::<Rig>().next().is_none() {
        if clock.elapsed().as_secs() > 60 {
            return Err("nobody stands on the stage".into());
        }
        player.robot.frame()?;
    }
    player.robot.wait(0.3)?;
    Ok(())
}

/// A new game is begun from the title, and everything about the character is looked at and something of it chosen.
fn character(player: &mut Player) -> Result {
    title(player)?;
    player.press("New Game")?;
    player.robot.expect("Customise")?.wait(0.5)?;
    // The first of the classes has the strongest arm in both games.
    for _ in 0..5 {
        if player.style == Style::Gamepad {
            player.tap(PadButton::DpadLeft)?;
        } else {
            player.robot.press("Left")?;
        }
    }
    stands_there(player)?;
    player.whole("classes")?;
    if player.style == Style::Gamepad {
        // The cross chooses the class here. The stick goes from button to button.
        player.push(PadAxis::LeftX, -1.0)?;
        player.robot.wait(0.1)?;
        player.push(PadAxis::LeftX, 0.0)?;
        player.robot.wait(0.1)?;
        let there = player.robot.node("Customise")?;
        if player.robot.tree().focused() != Some(there) {
            return Err("the stick does not get to “Customise”".into());
        }
        player.tap(PadButton::South)?;
    } else {
        player.press("Customise")?;
    }
    player.robot.expect("Recommended build")?.wait(0.3)?;
    for section in ["Appearance", "Abilities", "Skills", "Feats", "Name"] {
        player.press(&format!("#section {section}"))?;
        player.robot.wait(0.5)?;
        stands_there(player)?;
        player.whole(&section.to_lowercase())?;
        if section == "Abilities" {
            player.press("lower Charisma")?;
            player.robot.expect("Custom build")?;
            player.press("raise Charisma")?;
        }
    }
    // Nobody writes with a gamepad. It keeps the name that is offered.
    if player.style != Style::Gamepad {
        player.robot.fill("First name", "Robin")?;
        player.robot.fill("Last name", "Playtest")?;
        player.robot.expect("Play as Robin Playtest")?;
    }
    player.press("#play")?;
    let mut waited = 0;
    while player.robot.tree().resource::<Play>().is_none() {
        player.robot.frame()?;
        waited += 1;
        if waited > 6000 {
            return Err("the game does not begin".into());
        }
    }
    player
        .play_mut()?
        .heard
        .get_or_insert_default()
        .shrink_to_fit();
    player.has_begun = true;
    player.arrive()?;
    let stepper = &player.play()?.stepper;
    let leader = stepper.player_id().ok_or("nobody plays")?;
    let sheet = stepper.character_sheet(leader).ok_or("no sheet")?;
    let class = sheet.classes.first().map(|one| one.class.row);
    player.note = format!("level {} of class {class:?}", sheet.level);
    player.look("begins")?;
    Ok(())
}

/// Wait for the title, and get past the films before it.
pub fn title(player: &mut Player) -> Result {
    let patience = std::mem::replace(
        &mut player.robot.patience,
        std::time::Duration::from_secs(60),
    );
    player.robot.expect("New Game")?;
    player.robot.patience = patience;
    player.take_up()?;
    // The films of those who made the game come first.
    let mut films = 0;
    for _ in 0..20 {
        player.robot.wait(0.5)?;
        if player.is_film() {
            player.back()?;
            films += 1;
        } else if films > 0 {
            break;
        }
    }
    player.robot.wait(1.0)?;
    player.look("title")?;
    Ok(())
}

/// What the hands have done of each kind.
#[derive(Default)]
struct Deeds(BTreeMap<&'static str, Count>);

#[derive(Default)]
struct Count {
    well: usize,
    wrong: usize,
    /// Why it went wrong at last.
    why: String,
    /// There was no way there, such as through a locked door. The bot finds that out by trying.
    far: usize,
}

/// Play until the party is in another area than the first in which there was something to do.
fn way(player: &mut Player, brain: &mut Brain) -> Result {
    let begin = player.play()?.stepper.tick().0;
    let (mut first, mut lost, mut game): (Option<String>, usize, _) =
        (None, 0, player.play()?.game);
    let mut deeds = Deeds::default();
    let mut failed = BTreeSet::new();
    let mut emptied = BTreeSet::new();
    let mut last = begin;
    let mut thought = begin;
    let mut held = 0;
    let mut in_a_row = 0;
    player.take_up()?;
    loop {
        let now = player.play()?.stepper.tick().0;
        if clear(player)? {
            continue;
        }
        if player.shown() == Shown::Over {
            lost += 1;
            if lost > LIVES {
                return Err(format!("the player died {lost} times. {}", deeds.tell()).into());
            }
            player.look("died")?;
            player.press("Load last save")?;
            player.arrive()?;
            continue;
        }
        if player.play()?.game != game {
            game = player.play()?.game;
            // The ticks begin at another place now.
            last = player.play()?.stepper.tick().0;
            thought = last;
            emptied.clear();
            brain.forget();
            player.play_mut()?.heard = Some(Vec::new());
        }
        let play = player.play_mut()?;
        let module = play.module().map(|own| own.module.clone());
        let module = module.ok_or("there is no area")?;
        if let Some(first) = first.as_ref().filter(|first| **first != module) {
            player.note = format!(
                "{first} -> {module} in {:.1} minutes of the game, {lost} times dead; {}",
                now.saturating_sub(begin) as f32 / 3600.0,
                deeds.tell()
            );
            player.arrive()?;
            player.look("next-area")?;
            return deeds.judge();
        }
        if now.saturating_sub(begin) > LONGEST || now.saturating_sub(last) > STILL {
            return Err(format!("the party does not leave {module}. {}", deeds.tell()).into());
        }
        let events = play.heard.replace(Vec::new()).unwrap_or_default();
        let command = brain.ask(&play.stepper.world, play.stepper.snapshot(), events)?;
        let Some(command) = command else {
            if now.saturating_sub(last) > NO_IDEA && now.saturating_sub(thought) > NO_IDEA {
                player.tell("the bot has no idea, and thinks afresh");
                brain.forget();
                thought = now;
            }
            // The clock stops by itself when an enemy comes into sight, and the bot waits for something to happen.
            player.go_on()?;
            player.robot.game().step_undrawn()?;
            continue;
        };
        if first.is_none() && is_deed(&command) {
            first = Some(module);
        }
        last = now;
        if needs_world(&command) {
            // Someone may have wanted something else from it.
            if menu::is_open(player.robot.tree()) {
                player.back()?;
            }
            let shown = player.shown();
            if matches!(
                shown,
                Shown::Container | Shown::Page(_) | Shown::Workbench | Shown::Store
            ) {
                player.close()?;
            }
            // Someone talks, or a message has come. The bot sees it in a moment.
            if is_held_up(player) {
                held += 1;
                if held > HELD {
                    let (shown, is_modal) = (player.shown(), player.robot.tree().is_modal());
                    let why = format!("{shown:?} stays over the world, something asks: {is_modal}");
                    return Err(format!("{why}. {}", deeds.tell()).into());
                }
                player.robot.frame()?;
                continue;
            }
        }
        held = 0;
        let name = name(&command);
        player.tell(&told(&command));
        let result = match command {
            // Whoever thinks afresh would look into each once more. A player remembers.
            CoreCommand::Interact { target, .. }
                if emptied.contains(&target)
                    && player.play()?.stepper.inventory(target).is_empty() =>
            {
                Err(NotRun::because("it was emptied before"))
            }
            _ => obey(player, &command),
        };
        if let (CoreCommand::TakeAll { container, .. }, Ok(())) = (&command, &result) {
            emptied.insert(*container);
        }
        player.let_go()?;
        // The time that a hand took is not one in which nothing happened.
        last = player.play()?.stepper.tick().0.max(now);
        let is_interrupted = needs_world(&command)
            && result.is_err()
            && (matches!(
                player.shown(),
                Shown::Talk | Shown::Loading | Shown::PartySelection | Shown::Over
            ) || player.is_film()
                || player.robot.sees("#message"));
        let own = deeds.0.entry(name).or_default();
        match result {
            Ok(()) => {
                own.well += 1;
                in_a_row = 0;
            }
            // Someone talks, or another area is read, before the hand was done.
            Err(why) if is_interrupted => player.tell(&format!("{name} was interrupted: {why}")),
            Err(why) => {
                let is_far = why.is::<NotRun>();
                if is_far {
                    own.far += 1;
                    player.tell(&format!("{name} could not be done: {why}"));
                } else {
                    own.wrong += 1;
                    own.why = why.to_string();
                    in_a_row += 1;
                    player.tell(&format!("{name} went wrong: {why}"));
                }
                let count = if is_far { own.far } else { own.wrong };
                if count <= 3 {
                    player.look(&format!("wrong-{}", name.replace(' ', "-")))?;
                }
                if in_a_row >= IN_A_ROW {
                    let why = format!("{in_a_row} things in a row went wrong, the last {name}");
                    return Err(format!("{why}. {}", deeds.tell()).into());
                }
                // A new order would have ended what the leader does, such as hitting a door that never breaks. Walking does it too.
                if is_far && player.shown() == Shown::World && !orders(player.play()?).is_empty() {
                    player.step_aside(count % 2 == 0)?;
                }
                // The core would say that it cannot be reached. Then the bot thinks of something else. But whoever only missed it tries twice.
                let tick = player.play()?.stepper.tick();
                let news = match command {
                    CoreCommand::Interact { actor, target, .. } => Some((
                        target,
                        CoreEvent::InteractionFailed {
                            tick,
                            action: ActionId(0),
                            actor,
                            target,
                            reason: InteractionFailure::Unreachable,
                        },
                    )),
                    CoreCommand::Attack { actor, target, .. }
                    | CoreCommand::ModeAttack { actor, target, .. }
                    | CoreCommand::CastPower { actor, target, .. } => Some((
                        target,
                        CoreEvent::AttackEnded {
                            tick,
                            action: ActionId(0),
                            actor,
                            target,
                            rounds: 0,
                            reason: AttackEndReason::Unreachable,
                        },
                    )),
                    _ => None,
                };
                if let Some((target, news)) = news
                    && (!failed.insert(target) || is_far)
                {
                    let play = player.play_mut()?;
                    play.heard.get_or_insert_default().push(news);
                }
                // Whatever was open may be in the way of the next thing.
                if matches!(player.shown(), Shown::Page(_)) {
                    player.close()?;
                }
            }
        }
    }
}

impl Deeds {
    fn tell(&self) -> String {
        let all = self.0.iter().map(|(name, own)| {
            let mut text = format!("{name} {}", own.well);
            if own.wrong > 0 {
                text += &format!(" and {} wrong ({})", own.wrong, own.why);
            }
            if own.far > 0 {
                text += &format!(" and {} without a way there", own.far);
            }
            text
        });
        all.collect::<Vec<_>>().join(", ")
    }

    /// Someone who gets there may still have found that something never works.
    fn judge(&self) -> Result {
        let mut all = self.0.iter();
        let never = all.find(|(_, own)| own.wrong > 0 && own.well == 0);
        never.map_or(Ok(()), |(name, own)| {
            Err(format!("{name} went wrong all {} times: {}", own.wrong, own.why).into())
        })
    }
}

/// Deal with what stands before the game: loading, films and messages. Returns whether something did.
fn clear(player: &mut Player) -> Result<bool> {
    if let Some(failure) = &player.play()?.failure {
        return Err(failure.clone().into());
    }
    if player.shown() == Shown::Loading || loading::is_covering(player.robot.tree()) {
        player.robot.frame()?;
        return Ok(true);
    }
    if player.is_film() || player.robot.sees("#message") {
        player.robot.wait(0.3)?;
        player.back()?;
        return Ok(true);
    }
    Ok(false)
}

fn name(command: &CoreCommand) -> &'static str {
    match command {
        CoreCommand::MoveIntent { .. } => "going",
        CoreCommand::Interact { .. } => "using",
        CoreCommand::Attack { .. } => "attacking",
        CoreCommand::ModeAttack { .. } => "attacking in a way",
        CoreCommand::CastPower { .. } => "using a power",
        CoreCommand::SelectReply { .. } => "answering",
        CoreCommand::SkipNode { .. } => "listening",
        CoreCommand::TakeAll { .. } => "taking everything",
        CoreCommand::CloseContainer { .. } => "closing a box",
        CoreCommand::CloseUpgradeScreen { .. } => "leaving a workbench",
        CoreCommand::Equip { .. } => "wearing",
        CoreCommand::UseItem { .. } => "using a thing",
        CoreCommand::UseItemAt { .. } => "throwing",
        CoreCommand::LevelUp { .. } => "a level",
        CoreCommand::ChooseParty { .. } => "choosing the party",
        CoreCommand::SetLeader { .. } => "leading",
        CoreCommand::Security { .. } => "Security",
        CoreCommand::Bash { .. } => "Bash",
        CoreCommand::Rest => "resting",
        CoreCommand::SetPartyTactics { .. } | CoreCommand::SetDifficulty { .. } => "settings",
        _ => "something without a hand",
    }
}

/// What the bot wants, without the words of the game.
fn told(command: &CoreCommand) -> String {
    let mut text = format!("{command:?}");
    text.truncate(160);
    text
}

/// Whether this is done in the area, and not in a conversation or on a page.
fn needs_world(command: &CoreCommand) -> bool {
    !matches!(
        command,
        CoreCommand::SelectReply { .. }
            | CoreCommand::SkipNode { .. }
            | CoreCommand::TakeAll { .. }
            | CoreCommand::CloseContainer { .. }
            | CoreCommand::CloseUpgradeScreen { .. }
            | CoreCommand::ChooseParty { .. }
    )
}

/// Do by hand what the bot decided.
fn obey(player: &mut Player, command: &CoreCommand) -> Result {
    match command {
        CoreCommand::MoveIntent { entity, target } => {
            // The others follow by themselves.
            if player.play()?.stepper.leader_id() == Some(*entity) {
                go(player, *target, true, |_| Ok(false))?;
            }
            Ok(())
        }
        CoreCommand::Interact { target, .. } => use_it(player, *target, None),
        CoreCommand::Security { target, .. } => use_it(player, *target, Some("Security")),
        CoreCommand::Bash { target, .. } => use_it(player, *target, Some("Bash")),
        CoreCommand::Attack { target, .. } => attack(player, *target, Deed::Attack),
        CoreCommand::ModeAttack { target, mode, .. } => attack(player, *target, Deed::Mode(*mode)),
        CoreCommand::CastPower { target, power, .. } => {
            attack(player, *target, Deed::Power(*power))
        }
        CoreCommand::SelectReply { reply, node, .. } => {
            // An answer given at once is not taken.
            player.robot.pass(0.5)?;
            player.press(&format!("#reply {}", reply + 1))?;
            player.until("the talk goes on after the answer", 5.0, |player| {
                let talk = player.play()?.stepper.dialogue();
                Ok(talk.is_none_or(|talk| talk.node != *node))
            })
        }
        CoreCommand::SkipNode { node, .. } => {
            for _ in 0..4 {
                let talk = player.play()?.stepper.dialogue();
                let is_same = talk.is_some_and(|talk| talk.node == *node);
                if !is_same || player.play()?.stepper.dialogue_awaiting_reply() {
                    return Ok(());
                }
                if player.style == Style::Gamepad {
                    player.tap(PadButton::South)?;
                } else {
                    player.key("dialogue_continue")?;
                }
                player.robot.pass(0.4)?;
            }
            // Some lines cannot be cut short.
            Ok(())
        }
        CoreCommand::TakeAll { container, .. } => {
            let id = *container;
            player.robot.pass(0.5)?;
            if player.shown() == Shown::World {
                // It was opened by force. The bot can empty it now, and a player clicks on it once more.
                use_it(player, id, None)?;
            }
            player.until("the box is shown", 3.0, |player| {
                Ok(player.shown() == Shown::Container)
            })?;
            if player.play()?.stepper.inventory(id).is_empty() {
                // Someone who thinks afresh looks into it once more.
                return Ok(());
            }
            match player.style {
                Style::MouseLook => player.key("loot_take_all")?,
                Style::Gamepad => player.tap(PadButton::West)?,
                Style::Cursor => player.press("Take all")?,
            }
            player.until("everything was taken", 5.0, |player| {
                let rest = player.play()?.stepper.inventory(id);
                Ok(rest.is_empty() || player.shown() == Shown::World)
            })
        }
        CoreCommand::CloseContainer { .. } | CoreCommand::CloseUpgradeScreen { .. } => {
            player.close()
        }
        CoreCommand::Equip { actor, item, slot } => {
            leads(player, *actor)?;
            pages::wear(player, *item, *slot)
        }
        CoreCommand::UseItem { actor, item, .. } => {
            leads(player, *actor)?;
            pages::use_up(player, *item)
        }
        CoreCommand::UseItemAt { item, point, .. } => throw(player, *item, *point),
        CoreCommand::LevelUp { actor, .. } => {
            leads(player, *actor)?;
            pages::take_level(player)
        }
        CoreCommand::SetLeader { actor } => leads(player, *actor),
        CoreCommand::ChooseParty { .. } => {
            player.press("Confirm")?;
            player.until("the party was chosen", 5.0, |player| {
                let control = player.play()?.stepper.control();
                Ok(control.context != PlayContext::PartySelection)
            })
        }
        CoreCommand::Rest => {
            player.robot.pass(1.0)?;
            Ok(())
        }
        // Only how the companions fight, and the game begins with a good way.
        CoreCommand::SetPartyTactics { .. } | CoreCommand::SetDifficulty { .. } => Ok(()),
        other => Err(format!("there is no hand for {}", told(other)).into()),
    }
}

fn leads(player: &mut Player, who: EntityId) -> Result {
    for _ in 0..4 {
        if player.play()?.stepper.leader_id() == Some(who) {
            return Ok(());
        }
        player.next_leader()?;
    }
    Err("the one who should lead does not".into())
}

/// Whether the leader sees a thing that is no farther than this.
fn sees(player: &mut Player, id: EntityId, metres: u64) -> Result<bool> {
    let list = there(player.play()?);
    let own = list.iter().find(|one| one.target == id);
    Ok(own.is_some_and(|one| one.line_of_sight != Some(false) && one.distance_mm <= metres * 1000))
}

/// Go where a thing can be pointed at, and point at it. Returns nothing if something stopped the player on the way.
fn reach(player: &mut Player, id: EntityId, metres: u64) -> Result<Option<usize>> {
    let gone = "it is not there any more";
    let index = player.play()?.stepper.index_of(id).ok_or(gone)?;
    let mut why = "one cannot get near it".into();
    let is_door = player.play()?.stepper.entity_kind(index) == Some(EntityKind::Door);
    // From where it is seen first, then from right before it, and from beside that.
    for near in [metres, 3, 3] {
        if !sees(player, id, near)? {
            let play = player.play()?;
            let own = play.stepper.entity_view(index).ok_or(gone)?.position;
            let spots = setup::spots(play, index).into_iter().map(|spot| spot.at);
            for to in std::iter::once(own).chain(spots.take(2)) {
                match go(player, to, false, |player| sees(player, id, near)) {
                    Ok(true) => break,
                    Ok(false) => return Ok(None),
                    // The way may end at a closed door, which is what is wanted.
                    Err(error) => {
                        why = error;
                        if is_door && is_by(player, own)? {
                            break;
                        }
                    }
                }
            }
            // The place beside it from which it can be used may be a step farther away than that.
            if !(sees(player, id, near.max(5))? || is_door && is_by(player, own)?) {
                // There is no way there. The bot has to know at once.
                return Err(NotRun::because(why.to_string()));
            }
        }
        match player.point_at(index) {
            Ok(()) => return Ok(Some(index)),
            Err(error) => {
                why = error;
                // What lies under the camera or behind oneself is seen from a step beside it.
                player.step_aside(near == 3)?;
            }
        }
        if is_held_up(player) {
            return Ok(None);
        }
    }
    Err(why)
}

/// Whether the leader stands right before a place.
fn is_by(player: &mut Player, place: Position) -> Result<bool> {
    Ok(player.stands()?.distance(from_core(place)) < 4.0)
}

/// Whether the core was told something of a kind since a tick, through whatever the hand did.
fn was_told(player: &mut Player, since: u64, is_it: impl Fn(&CoreCommand) -> bool) -> Result<bool> {
    let log = player.play()?.stepper.command_log().iter().rev();
    let mut own = log.take_while(|(tick, _)| tick.0 >= since);
    Ok(own.any(|(_, commands)| commands.iter().any(|command| is_it(&command.body))))
}

/// Click on a thing, and choose what to do with it if the game asks.
fn use_it(player: &mut Player, id: EntityId, way: Option<&str>) -> Result {
    if reach(player, id, 8)?.is_none() {
        return Ok(());
    }
    let since = player.play()?.stepper.tick().0;
    player.click()?;
    if has_menu(player)? {
        player.choose(way.unwrap_or("Try to open"))?;
    } else if let Some(way) = way {
        return Err(format!("a click offers no {way}").into());
    }
    player.until("the click does something", 2.0, |player| {
        let is_it = |command: &CoreCommand| {
            matches!(command,
                CoreCommand::Interact { target, .. }
                | CoreCommand::Security { target, .. }
                | CoreCommand::Bash { target, .. } if *target == id)
        };
        Ok(player.shown() != Shown::World || was_told(player, since, is_it)?)
    })
}

/// Point at an enemy, and attack them as is wanted: with a click, or with the slot of the bar.
fn attack(player: &mut Player, id: EntityId, deed: Deed) -> Result {
    let is_self = player.play()?.stepper.leader_id() == Some(id);
    if is_self && player.style == Style::Gamepad {
        return Err(NotRun::because("no hand for a power on oneself"));
    }
    let index = if is_self {
        // One does not point at oneself.
        player.play()?.stepper.index_of(id)
    } else {
        match reach(player, id, 12) {
            Ok(index) => index,
            Err(why) => {
                let stepper = &player.play()?.stepper;
                let index = stepper.index_of(id);
                return Err(if index.is_some_and(|index| stepper.entity_alive(index)) {
                    why
                } else {
                    NotRun::because("a companion was faster")
                });
            }
        }
    };
    let Some(index) = index else {
        return Ok(());
    };
    let since = player.play()?.stepper.tick().0;
    let slots = player.robot.tree().resource::<Fight>();
    let slots = slots.map(|fight| fight.slots.clone()).unwrap_or_default();
    let place = slots
        .iter()
        .position(|slot| slot.is_usable && slot.deed == Some(deed));
    match place {
        Some(place) if deed != Deed::Attack && player.style != Style::Gamepad => {
            player.key(&format!("action_bar_{}", place + 1))?;
        }
        _ if matches!(deed, Deed::Power(_)) => return Err("the power is not on the bar".into()),
        // The usual attack does it too.
        _ => {
            player.click()?;
            // The clock may have stopped by itself right then, and a click then only chooses.
            if player.shown() == Shown::World && player.play()?.stepper.tactical_pause() {
                player.go_on()?;
                if reach(player, id, 12)?.is_some() {
                    player.click()?;
                }
            }
        }
    }
    player.until("the attack is ordered", 2.0, |player| {
        let is_it = |command: &CoreCommand| {
            matches!(command,
                CoreCommand::Attack { target, .. }
                | CoreCommand::ModeAttack { target, .. }
                | CoreCommand::CastPower { target, .. }
                | CoreCommand::Interact { target, .. } if *target == id)
        };
        let is_over = !player.play()?.stepper.entity_alive(index);
        Ok(is_over || player.shown() != Shown::World || was_told(player, since, is_it)?)
    })
}

/// Aim a grenade at a place, and throw it.
fn throw(player: &mut Player, item: ItemId, point: Position) -> Result {
    let had = count_of(player.play()?, item);
    if player.style == Style::Gamepad {
        player.tap(PadButton::DpadLeft)?;
    } else {
        player.key("quick_throw")?;
    }
    player.robot.expect("Click the floor")?;
    player.point_at_floor(from_core(point) + Vec3::Y * 0.1)?;
    player.click()?;
    player.until("the grenade was thrown", 15.0, |player| {
        Ok(count_of(player.play()?, item) < had || player.shown() != Shown::World)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_never_works_is_a_failure_and_what_works_once_is_not() {
        let mut deeds = Deeds::default();
        let count = |well, wrong, why: &str, far| Count {
            well,
            wrong,
            why: why.to_owned(),
            far,
        };
        deeds.0.insert("going", count(3, 1, "a wall", 0));
        deeds.0.insert("using", count(0, 0, "", 2));
        assert!(deeds.judge().is_ok());
        assert_eq!(
            deeds.tell(),
            "going 3 and 1 wrong (a wall), using 0 and 2 without a way there"
        );
        deeds.0.insert("wearing", count(0, 2, "no button", 1));
        let why = deeds.judge().map_err(|why| why.to_string());
        assert_eq!(
            why,
            Err("wearing went wrong all 2 times: no button".to_owned())
        );
    }

    #[test]
    fn talk_does_not_make_an_area_the_first() {
        let actor = EntityId {
            index: 0,
            generation: 0,
        };
        assert!(!is_deed(&CoreCommand::SetLeader { actor }));
    }
}
