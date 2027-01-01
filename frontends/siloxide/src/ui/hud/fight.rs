// SPDX-License-Identifier: GPL-3.0-or-later
//! What the parts of the interface over the world show, worked out once a frame, and what the player does with them
//! (`combat_hud.gd`). The widgets only read [`Fight`] and call it when they are pressed.

use std::collections::{BTreeMap, VecDeque};

use cotoroid_frontend::input::{action_target, hp_bar_shows};
use cotoroid_frontend::stepper::active_effects::EffectGroup;
use cotoroid_frontend::stepper::{
    ActionRow, ActionUiError, CombatNotice, CombatRow, HintUse, PreviewRow, Stepper,
};
use cotoroid_protocol::{
    AttackMode, CommandId, CommandOutcome, EntityId, EntityKind, HintVerdict, ItemId, QueueMode,
};
use siloxide::prelude::*;

use super::bar::{Bars, Deed, Known, Slot};
use super::commands::{Armed, Kind as Watch, Use, Watched};
use super::pause::AutoPause;
use super::plan::Sequence;
use super::quick::{AtHand, Kind};
use super::{alignment, soft};
use crate::area::View;
use crate::area::cast::Cast;
use crate::area::orbit::ROOM;
use crate::menu::aim;
use crate::play::{Play, metres};
use crate::ui::choices::Choices;

/// What belongs to fights stays for this long after the last reason for it.
const LINGER: f32 = 1.5;
/// How much of it comes or goes in a second.
const FADE: f32 = 4.0;
/// How long the display takes to close in when the game stops, in seconds.
const CLOSES: f32 = 0.22;
/// How long the things that are said in passing stay, in seconds.
const NOTICE: f32 = 2.5;
const TOAST: f32 = 2.0;
const REASON: f32 = 3.0;
const CUE: f32 = 4.0;
/// The choices above a slot stay for this long after the mouse has left them.
const GRACE: f32 = 0.25;
/// A throw stays at the feet of whom a shoulder button chose until the camera has turned this far, in radians.
const SNAP_TURN: f32 = 0.005;
/// Some things take the core a while to work out and change little: they are asked for once in so many frames.
const SLOW: u32 = 15;
/// No more than this is between a floor as it is drawn and where one walks, in metres.
const FLOOR_DROP: f32 = 0.6;

/// Something said for a while.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Saying {
    pub text: String,
    pub is_bad: bool,
    pub left: f32,
}

impl Saying {
    fn new(text: impl Into<String>, is_bad: bool, left: f32) -> Self {
        Self {
            text: text.into(),
            is_bad,
            left,
        }
    }

    /// Let time go by. Returns whether it is still said.
    fn is_said(&mut self, delta: f32) -> bool {
        self.left -= delta;
        self.left > 0.0
    }
}

/// How well an attack on the target would go.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Odds {
    pub preview: Option<PreviewRow>,
    /// Why there is none.
    pub refusal: String,
    pub hint: String,
    pub is_wasted: bool,
}

/// An order that came to nothing, for the strip.
#[derive(Debug, Clone, PartialEq)]
pub struct Failure {
    pub reason: String,
    pub left: f32,
}

/// Whom the target panel is about.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub index: usize,
    pub name: String,
    pub is_enemy: bool,
    pub health: Option<[i32; 2]>,
}

/// A slot whose other choices are to be seen.
#[derive(Debug, Clone, PartialEq)]
pub struct Unfolded {
    pub slot: String,
    /// How long it stays after the mouse has left it. Nothing while the mouse is on it.
    left: Option<f32>,
}

/// What the interface over the world shows. A resource of the tree.
#[derive(Debug, Default)]
pub struct Fight {
    /// The player plays: no screen, conversation or scene is before the world.
    pub is_played: bool,
    /// How much of what belongs to fights is to be seen, from 0 to 1.
    pub presence: f32,
    pub is_pinned: bool,
    pub is_fighting: bool,
    pub rows: Vec<CombatRow>,
    pub leader: Option<CombatRow>,
    pub sequence: Sequence,
    pub target: Option<Target>,
    pub odds: Odds,
    /// The key for how the chance to hit comes about is held, and whether the mouse is on the target's panel.
    pub shows_terms: bool,
    pub is_asked: bool,
    /// How far the display has closed in because the game stands still, from 0 to 1.
    pub closed: f32,
    /// Whom something in the plan is aimed at that the mouse is on.
    pub lit: Option<usize>,
    pub known: Known,
    /// The leader's name in the file of bars.
    pub who: String,
    pub slots: Vec<Slot>,
    pub kinds: Vec<Kind>,
    pub is_droid: bool,
    /// Whether the leader sneaks, whether they have what it takes, and why they cannot.
    pub stealth: Option<(bool, bool, &'static str)>,
    pub armed: Option<Armed>,
    /// The way to attack or the power whose slot the mouse is on.
    pub looked_at: Option<Use>,
    /// The slot whose other choices are shown above it.
    pub unfolded: Option<Unfolded>,
    pub notice: Option<Saying>,
    pub toast: Option<Saying>,
    /// Why the game stopped by itself.
    pub reason: Option<Saying>,
    pub cue: Option<Saying>,
    /// The deeds that are still to be told, one after the other.
    pub cues: VecDeque<String>,
    /// The cue can be read now: one plays or someone talks. Else it waits.
    pub sees_cue: bool,
    /// How far the bars of a scene have slid in, from 0 to 1.
    pub letterbox: f32,
    pub failures: Vec<Failure>,
    /// The effects on the party and on whoever is looked at closely, by their place in the core.
    pub effects: BTreeMap<usize, Vec<EffectGroup>>,
    /// Whose effects are shown because the player holds the key on them.
    pub examined: Option<usize>,
    /// Hostile characters that have a bar over their heads: their health, from 0 to 1.
    pub bars: Vec<(usize, f32)>,
    /// Where a shoulder button put the throw, and where the camera looked then.
    snapped: Option<(Vec3, Vec3)>,
    lingers: f32,
    hand: AtHand,
    pause: AutoPause,
    stopped: bool,
    watched: Watched,
    /// The commands whose taking-in is told while the game stands still.
    waiting: Vec<CommandId>,
    asked: Option<(usize, Option<Use>)>,
    age: u32,
    last_attack: Option<usize>,
    /// The dead enemy for whom the next one was already chosen.
    went_on: Option<usize>,
    game: Option<(u64, u64)>,
}

impl Fight {
    /// Work out what is to be shown now. [`is_played`](Self::is_played) has to be right already.
    pub fn update(&mut self, tree: &mut Tree, play: &mut Play, bars: &mut Bars, delta: f32) {
        let game = Some((play.game, play.stepper.module_serial()));
        if self.game != game {
            // What was done stays to be told in the next area of the same game.
            let is_same = self.game.is_some_and(|(before, _)| before == play.game);
            let last = std::mem::take(self);
            *self = Self {
                game,
                is_pinned: last.is_pinned,
                is_played: last.is_played,
                sees_cue: last.sees_cue,
                ..Self::default()
            };
            if is_same {
                (self.cue, self.cues, self.letterbox) = (last.cue, last.cues, last.letterbox);
            }
        }
        let choices = tree.resource::<Choices>().cloned().unwrap_or_default();
        self.rows = play.stepper.combat_status();
        self.leader = self.rows.iter().find(|row| row.leader).cloned();
        self.sequence = self.leader.as_ref().map(Sequence::of).unwrap_or_default();
        self.is_droid = play.stepper.leader_is_droid();
        self.stealth = play.stepper.leader_stealth();
        let bars_there = play.stepper.hp_bars();
        self.is_fighting = bars_there.iter().any(|bar| bar.in_combat)
            || self
                .rows
                .iter()
                .any(|row| row.in_combat || !row.orders.is_empty());

        let notices = play.stepper.take_combat_notices();
        self.hear(&play.stepper, &choices, &notices);
        self.stop_if_wanted(play, &choices, &notices);
        for text in self.watched.update(&play.stepper) {
            self.say(&text, true);
        }
        self.watch_waiting(&play.stepper);
        if self.is_played && choices.goes_on {
            self.go_on(play);
        }
        self.pass_time(play.stepper.tactical_pause(), delta);
        self.close_in(tree, play.stepper.tactical_pause(), delta);

        if self.armed.is_none() {
            self.snapped = None;
        }
        self.look(tree, play, &choices);
        let hovered = index_of(
            &play.stepper,
            tree.resource::<View>().and_then(|v| v.hovered),
        );
        self.bars = bars_there
            .iter()
            .filter(|bar| hp_bar_shows(bar, hovered == Some(bar.index)))
            .map(|bar| (bar.index, bar.hp as f32 / bar.max_hp.max(1) as f32))
            .collect();
        self.age = self.age.wrapping_add(1);
        let who = self.leader.as_ref().map(key_of).unwrap_or_default();
        // Whoever takes the lead does not stand there with what another one knows.
        if self.age % SLOW == 1 || self.who.is_empty() || self.who != who {
            self.known = Known::of(&play.stepper);
        }
        self.who = who;
        let is_fighting = self.leader.as_ref().is_some_and(|row| row.in_combat);
        self.slots = bars.slots(&self.who, &self.known, is_fighting, false);
        self.kinds = self.hand.update(&play.stepper, bars);
    }

    /// Show the other choices of a slot while the mouse is on it or on them.
    pub fn unfold(&mut self, slot: &str, is_on: bool) {
        if is_on {
            self.unfolded = Some(Unfolded {
                slot: slot.to_owned(),
                left: None,
            });
        } else if let Some(unfolded) = self.unfolded.as_mut().filter(|one| one.slot == slot) {
            unfolded.left = Some(GRACE);
        }
    }

    fn pass_time(&mut self, is_paused: bool, delta: f32) {
        if let Some(left) = self.unfolded.as_mut().and_then(|one| one.left.as_mut()) {
            *left -= delta;
            if *left <= 0.0 {
                self.unfolded = None;
            }
        }
        for saying in [&mut self.notice, &mut self.toast, &mut self.reason] {
            if saying.as_mut().is_some_and(|one| !one.is_said(delta)) {
                *saying = None;
            }
        }
        if self.sees_cue {
            if self.cue.as_mut().is_some_and(|one| !one.is_said(delta)) {
                self.cue = None;
            }
            if self.cue.is_none() {
                let next = self.cues.pop_front();
                self.cue = next.map(|text| Saying::new(text, false, CUE));
            }
        }
        self.failures.retain_mut(|failure| {
            failure.left -= delta;
            failure.left > 0.0
        });
        let is_needed = is_paused || self.is_pinned || self.is_fighting || self.armed.is_some();
        self.lingers = if is_needed {
            LINGER
        } else {
            (self.lingers - delta).max(0.0)
        };
        let step = FADE * delta;
        self.presence = if !self.is_played {
            // A conversation or a page has the screen for itself.
            0.0
        } else if self.lingers > 0.0 {
            (self.presence + step).min(1.0)
        } else {
            (self.presence - step).max(0.0)
        };
    }

    /// The display is closed while the game stands still.
    fn close_in(&mut self, tree: &Tree, is_paused: bool, delta: f32) {
        let wanted = if is_paused && self.is_played {
            1.0
        } else {
            0.0
        };
        let step = if tree.comfort().less_motion {
            1.0
        } else {
            delta / CLOSES
        };
        self.closed += (wanted - self.closed).clamp(-step, step);
    }

    /// Keep what belongs to fights on the screen for a moment.
    pub fn wake(&mut self) {
        self.lingers = LINGER;
    }

    pub fn say(&mut self, text: &str, is_bad: bool) {
        self.notice = Some(Saying::new(text, is_bad, NOTICE));
        self.wake();
    }

    fn hear(&mut self, stepper: &Stepper, choices: &Choices, notices: &[CombatNotice]) {
        for notice in notices {
            match notice.kind {
                "order_failed" | "order_dropped" => {
                    let reason = if notice.reason.is_empty() {
                        "order".to_owned()
                    } else {
                        notice.reason.replace('_', " ")
                    };
                    self.failures.push(Failure {
                        reason,
                        left: REASON,
                    });
                }
                // What a companion has to say about an attack that is wasted.
                "hint" => {
                    if choices.shows_hints {
                        let actor = usize::try_from(notice.actor).ok();
                        let who = actor.and_then(|actor| super::name_at(stepper, actor));
                        let who = who.unwrap_or_else(|| "Unnamed".to_owned());
                        let text = format!("{who}: {}", notice.reason);
                        self.notice = Some(Saying::new(text, true, NOTICE));
                    }
                }
                kind => {
                    if let Some(text) = alignment::text(kind, &notice.reason) {
                        self.cues.push_back(text);
                    }
                }
            }
        }
    }

    fn stop_if_wanted(&mut self, play: &mut Play, choices: &Choices, notices: &[CombatNotice]) {
        self.stopped &= play.stepper.tactical_pause();
        let is_busy = !self.is_played;
        let stepper = &play.stepper;
        let is_dead = |index| stepper.entity_view(index).is_some_and(|view| view.dead);
        let why = self
            .pause
            .update(choices.pauses, notices, &self.rows, is_busy, is_dead);
        if let Some(why) = why.filter(|_| play.config.hold_clock && !play.stepper.tactical_pause())
        {
            play.stepper.set_tactical_pause(true);
            self.stopped = true;
            self.reason = Some(Saying::new(why, false, REASON));
        }
    }

    /// While the game stands still nothing is seen of what was asked for, so it is said once.
    fn watch_waiting(&mut self, stepper: &Stepper) {
        let is_held = stepper.clock_is_held();
        let mut is_taken = false;
        self.waiting.retain(|id| match stepper.result(*id) {
            None => is_held,
            Some((_, outcome)) => {
                is_taken |= is_held && matches!(outcome, CommandOutcome::Accepted { .. });
                false
            }
        });
        if is_taken {
            self.toast = Some(Saying::new("Will use when unpaused", false, TOAST));
        }
    }

    /// Attack the nearest of those who already fight once the target is dead.
    fn go_on(&mut self, play: &mut Play) {
        let Some(leader) = self.leader.clone() else {
            return;
        };
        let attack = leader.current.as_ref().filter(|now| now.kind == "attack");
        if let Some(target) = attack.and_then(|now| now.target) {
            self.last_attack = Some(target);
            self.went_on = None;
            return;
        }
        let Some(last) = self.last_attack.filter(|last| self.went_on != Some(*last)) else {
            return;
        };
        if play.stepper.entity_alive(last) {
            return;
        }
        if leader.current.is_some() || !leader.orders.is_empty() || !leader.in_combat {
            self.went_on = Some(last);
            return;
        }
        let eye = leader
            .entity
            .map_or(Vec3::ZERO, |index| play.position(index));
        let seen = seen_by_leader(&play.stepper);
        let engaged = play.stepper.hp_bars().into_iter();
        let next = engaged
            .filter(|bar| bar.in_combat && bar.hp > 0 && seen(bar.index))
            .map(|bar| (bar.index, play.position(bar.index).distance(eye)))
            .min_by(|one, other| one.1.total_cmp(&other.1));
        if let Some((next, _)) = next {
            self.went_on = Some(last);
            self.send(&mut play.stepper, Use::Attack, Some(next), false);
        }
    }

    /// Whom the player looks at, and what an attack on them would do.
    fn look(&mut self, tree: &mut Tree, play: &Play, choices: &Choices) {
        let stepper = &play.stepper;
        let input = tree.resource::<Input>();
        let uses_pad = input.is_some_and(|input| input.last_used().is_pad());
        self.shows_terms = input.is_some_and(|input| input.actions.down("show_hit_terms"));
        if uses_pad && self.is_played {
            // The same as a click means.
            let found = soft::target(tree, play, aim::target(tree));
            if let Some(view) = tree.resource_mut::<View>() {
                view.hovered = found.and_then(|index| stepper.entity_id(index));
            }
        }
        let view = tree.resource::<View>().cloned().unwrap_or_default();
        let hovered = index_of(stepper, view.hovered);
        let selected = index_of(stepper, view.selected);
        let index = self.pointed(stepper, hovered, selected).or(hovered);
        self.target = index.filter(|_| self.is_played).and_then(|index| {
            let health = stepper.hp_bars().into_iter().find(|bar| bar.index == index);
            Some(Target {
                index,
                name: super::name_at(stepper, index)
                    .or_else(|| health.is_some().then(|| "Enemy".to_owned()))?,
                is_enemy: stepper.is_attackable(index),
                health: health.map(|bar| [bar.hp, bar.max_hp]),
            })
        });
        self.examined = hovered.filter(|index| {
            self.shows_terms
                && self.is_played
                && matches!(
                    stepper.entity_kind(*index),
                    Some(EntityKind::Creature | EntityKind::Player)
                )
        });
        self.effects.clear();
        let party = self.rows.iter().filter_map(|row| row.entity);
        for index in party.chain(self.examined).chain(
            self.target
                .as_ref()
                .filter(|_| self.closed > 0.0)
                .map(|target| target.index),
        ) {
            self.effects
                .entry(index)
                .or_insert_with(|| stepper.active_effects(index));
        }
        let what = self
            .looked_at
            .or(self.armed.as_ref().map(|armed| armed.what));
        let enemy = self.target.as_ref().filter(|target| target.is_enemy);
        let asked = enemy.map(|target| (target.index, what));
        if asked != self.asked || self.age.is_multiple_of(SLOW) {
            self.odds = asked.map_or_else(Odds::default, |(index, what)| {
                odds(stepper, index, what, choices)
            });
        }
        self.asked = asked;
    }

    /// The enemy that a key is meant for.
    fn pointed(
        &self,
        stepper: &Stepper,
        hovered: Option<usize>,
        selected: Option<usize>,
    ) -> Option<usize> {
        let enemy = |index: Option<usize>| index.filter(|index| stepper.is_attackable(*index));
        let current = self.current_target();
        action_target(enemy(hovered), enemy(selected), enemy(current)).map(|found| found.index)
    }

    fn current_target(&self) -> Option<usize> {
        let current = self.leader.as_ref()?.current.as_ref()?;
        current.target.filter(|_| current.kind == "attack")
    }

    /// Hand something to the core. The player hears of it if it is refused.
    pub fn send(
        &mut self,
        stepper: &mut Stepper,
        what: Use,
        target: Option<usize>,
        is_order: bool,
    ) {
        let queue = match (what, is_order) {
            (_, true) => QueueMode::Order,
            (Use::Give(_), false) => QueueMode::Free,
            _ => QueueMode::Replace,
        };
        let sent = what.send(stepper, target, queue);
        self.sent(sent, Watch::Fight);
    }

    /// Wait for what the core says to something.
    pub fn sent(&mut self, sent: Result<CommandId, ActionUiError>, kind: Watch) {
        match sent {
            Ok(id) => {
                self.watched.add(id, kind);
                self.waiting.push(id);
            }
            Err(error) => {
                log::warn!("the order could not be given: {error}");
                self.say("Cannot do that now", true);
            }
        }
        self.wake();
    }

    /// How many kinds of things there are quickly at hand, with the way to sneak. That takes a stealth field generator.
    #[must_use]
    pub fn at_hand(&self) -> usize {
        let sneaks = self.stealth.is_some_and(|(is_on, can, _)| is_on || can);
        self.kinds.len() + usize::from(sneaks)
    }

    /// Lay a mine where the leader stands.
    fn lay(&mut self, stepper: &mut Stepper, mine: ItemId) {
        let sent = stepper.lay_mine(mine);
        self.sent(sent, Watch::Lock);
    }

    /// Whether what helps is used when it is its turn, and not at once.
    fn queues_things(&self, choices: &Choices) -> bool {
        !choices.items_are_free && self.leader.as_ref().is_some_and(|row| row.in_combat)
    }
}

/// How someone is called in the file of bars.
fn key_of(row: &CombatRow) -> String {
    if row.player {
        "player".to_owned()
    } else {
        row.tag.to_ascii_lowercase()
    }
}

fn index_of(stepper: &Stepper, id: Option<EntityId>) -> Option<usize> {
    stepper.index_of(id?)
}

/// Whether nothing is between the leader and someone.
fn seen_by_leader(stepper: &Stepper) -> impl Fn(usize) -> bool + use<> {
    let hidden: Vec<usize> = stepper.with_display_affordances(|list| {
        let hidden = list.iter().filter(|one| one.line_of_sight == Some(false));
        hidden
            .filter_map(|one| stepper.index_of(one.target))
            .collect()
    });
    move |index| !hidden.contains(&index)
}

fn odds(stepper: &Stepper, index: usize, what: Option<Use>, choices: &Choices) -> Odds {
    let mode = match what {
        Some(Use::Mode(mode)) => Some(mode),
        _ => None,
    };
    let is_weapon = matches!(what, None | Some(Use::Attack | Use::Mode(_)));
    let (preview, refusal) = if choices.shows_odds && is_weapon {
        match stepper.attack_preview(index, mode) {
            Ok(preview) => (Some(preview), String::new()),
            Err(refusal) => (None, refusal),
        }
    } else {
        (None, String::new())
    };
    let used = match what {
        None | Some(Use::Attack) => Some(HintUse::Weapon(None)),
        Some(Use::Mode(mode)) => Some(HintUse::Weapon(Some(mode))),
        Some(Use::Power(power)) => Some(HintUse::Power(power)),
        Some(Use::Throw(item, _)) => Some(HintUse::Item(item)),
        Some(Use::Skill(_) | Use::Give(_)) => None,
    };
    let hint = used
        .filter(|_| choices.shows_hints)
        .and_then(|used| stepper.attack_effectiveness(index, used).ok());
    Odds {
        preview,
        refusal,
        is_wasted: hint
            .as_ref()
            .is_some_and(|hint| hint.view.verdict == HintVerdict::Wasted),
        hint: hint.map(|hint| hint.line).unwrap_or_default(),
    }
}

/// Do something with the fight and the game at once.
pub fn with_fight<R: Default>(
    tree: &mut Tree,
    act: impl FnOnce(&mut Fight, &mut Play, &mut Tree) -> R,
) -> R {
    let result = tree.with_resource::<Fight, _>(|fight, tree| {
        tree.with_resource::<Play, _>(|play, tree| act(fight, play, tree))
    });
    result.flatten().unwrap_or_default()
}

/// The enemy that a key is meant for. One that the mouse is on becomes the chosen one.
fn take_target(fight: &Fight, play: &Play, tree: &mut Tree) -> Option<usize> {
    let stepper = &play.stepper;
    let view = tree.resource::<View>()?;
    let enemy = |id| index_of(stepper, id).filter(|index| stepper.is_attackable(*index));
    let found = action_target(
        enemy(view.hovered),
        enemy(view.selected),
        fight
            .current_target()
            .filter(|index| stepper.is_attackable(*index)),
    )?;
    if found.select {
        let id = stepper.entity_id(found.index);
        if let Some(view) = tree.resource_mut::<View>() {
            view.selected = id;
        }
    }
    Some(found.index)
}

/// Do what a slot of the bar is for. With Shift it goes into the queue.
pub fn press(tree: &mut Tree, slot: &Slot, is_order: bool) {
    let Some(deed) = slot.deed else { return };
    let (what, is_hostile) = match deed {
        Deed::Attack => (Use::Attack, true),
        Deed::Mode(mode) => (Use::Mode(mode), true),
        Deed::Power(line) => (Use::Power(slot.spell.unwrap_or(line)), slot.is_hostile),
    };
    let is_power = matches!(what, Use::Power(_));
    let is_order = is_order || is_power;
    let (label, is_usable) = (slot.label.clone(), slot.is_usable);
    with_fight(tree, |fight, play, tree| {
        fight.wake();
        if !is_usable {
            fight.say("Not available now", true);
        } else if !is_hostile {
            fight.send(&mut play.stepper, what, None, is_order);
        } else if let Some(target) = take_target(fight, play, tree) {
            fight.send(&mut play.stepper, what, Some(target), is_order);
        } else {
            fight.armed = Some(Armed {
                what,
                label,
                is_order,
            });
        }
    });
}

/// Use the thing of a kind that is chosen. What is thrown is aimed first, and so is what is given to someone.
pub fn use_thing(tree: &mut Tree, kind: &Kind, key: Option<&str>, gives: bool) {
    let thing = kind.things.iter().find(|thing| Some(&*thing.key) == key);
    let thing = thing.unwrap_or(&kind.thing).clone();
    let nothing_fits = kind.things.is_empty();
    let choices = tree.resource::<Choices>().cloned().unwrap_or_default();
    with_fight(tree, |fight, play, _| {
        fight.wake();
        if nothing_fits {
            let who = if fight.is_droid {
                "a droid"
            } else {
                "the living"
            };
            fight.say(&format!("Nothing here {who} can use"), true);
        } else if thing.count == 0 {
            fight.say("None left", true);
        } else if thing.is_hostile {
            fight.armed = Some(Armed {
                what: Use::Throw(thing.item, thing.power),
                label: thing.name,
                is_order: true,
            });
        } else if gives && !thing.is_self_only {
            fight.armed = Some(Armed {
                what: Use::Give(thing.item),
                label: thing.name,
                is_order: fight.queues_things(&choices),
            });
        } else {
            let is_order = fight.queues_things(&choices);
            fight.send(&mut play.stepper, Use::Give(thing.item), None, is_order);
        }
    });
}

/// Use a thing that was chosen on a page: at once, or once one has clicked whom it is for.
pub fn use_item(tree: &mut Tree, item: ItemId, name: &str) {
    let choices = tree.resource::<Choices>().cloned().unwrap_or_default();
    with_fight(tree, |fight, play, _| {
        fight.wake();
        if play.stepper.is_mine(item) {
            fight.lay(&mut play.stepper, item);
        } else if play.stepper.item_needs_target(item) {
            let bar = play.stepper.quickbar();
            let power = bar.iter().find(|row| row.entry.item == item);
            let power = power.map_or(-1, |row| row.entry.power);
            fight.armed = Some(Armed {
                what: Use::Throw(item, power),
                label: name.to_owned(),
                is_order: true,
            });
        } else {
            let is_order = fight.queues_things(&choices);
            fight.send(&mut play.stepper, Use::Give(item), None, is_order);
        }
    });
}

/// What a skill is meant for: what the player aims at, or else the usable thing that the leader stands before.
fn used_target(play: &Play, tree: &Tree) -> Option<usize> {
    let party = &play.stepper.control().party;
    let aimed = tree.resource::<View>()?.hovered;
    let aimed = aimed.filter(|id| !party.contains(id));
    index_of(&play.stepper, aimed).or_else(|| soft::target(tree, play, aim::target(tree)))
}

/// Where what is thrown goes: to the feet of whom a shoulder button chose, or else to the floor that the player points at,
/// whoever stands there.
#[must_use]
pub fn throw_place(tree: &Tree, play: &Play, fight: &Fight, at: Option<Vec2>) -> Option<Vec3> {
    let snapped = fight.snapped.filter(|(_, way)| {
        let now = looks_along(tree);
        now.is_some_and(|now| now.angle_between(*way) < SNAP_TURN)
    });
    match snapped {
        Some((place, _)) => Some(place),
        None => floor_at(tree, &play.stepper, at?),
    }
}

fn looks_along(tree: &Tree) -> Option<Vec3> {
    let camera = &tree.resource::<View>()?.camera;
    Some(camera.transform.transform_vector3(Vec3::NEG_Z))
}

/// Throw what is armed. It stays armed if there is no floor.
fn throw(tree: &Tree, fight: &mut Fight, play: &mut Play, at: Option<Vec2>, is_order: bool) {
    let Some(Armed {
        what: Use::Throw(item, _),
        is_order: is_queued,
        ..
    }) = fight.armed
    else {
        return;
    };
    let Some(place) = throw_place(tree, play, fight, at) else {
        fight.say("No floor there", true);
        return;
    };
    fight.armed = None;
    let queue = if is_order || is_queued {
        QueueMode::Order
    } else {
        QueueMode::Replace
    };
    let place = place.to_array().map(f64::from);
    let sent = play.stepper.use_item_at_queued(item, place, queue);
    fight.sent(sent, Watch::Fight);
}

/// Choose the next enemy, or the one before, and aim the throw at their feet until the camera turns.
pub fn snap_throw(tree: &mut Tree, step: isize) {
    step_target(tree, step);
    with_fight(tree, |fight, play, tree| {
        let chosen = tree.resource::<View>().and_then(|view| view.selected);
        let chosen = index_of(&play.stepper, chosen);
        if let Some((index, way)) = chosen.zip(looks_along(tree)) {
            fight.snapped = Some((play.position(index), way));
        }
    });
}

/// What Enter does: carry out what is aimed, or attack.
pub fn confirm(tree: &mut Tree, is_order: bool) {
    with_fight(tree, |fight, play, tree| {
        fight.wake();
        // A skill is not for an enemy, but for what can be used.
        let what = fight.armed.as_ref().map(|armed| armed.what);
        if matches!(what, Some(Use::Throw(..))) {
            throw(tree, fight, play, aim::pointer(tree), is_order);
            return;
        }
        let is_skill = matches!(what, Some(Use::Skill(_)));
        let target = if is_skill {
            used_target(play, tree)
        } else {
            take_target(fight, play, tree)
        };
        match (target, fight.armed.take()) {
            (Some(target), Some(armed)) => {
                let is_order = is_order || armed.is_order;
                fight.send(&mut play.stepper, armed.what, Some(target), is_order);
            }
            (Some(target), None) => {
                fight.send(&mut play.stepper, Use::Attack, Some(target), is_order);
            }
            (None, armed) => {
                fight.armed = armed;
                let why = if is_skill {
                    "Nothing to use it on"
                } else {
                    "No target - press F"
                };
                fight.say(why, true);
            }
        }
    });
}

/// Use what is armed on whoever or whatever was clicked, or throw it at the floor there. Returns whether anything was armed.
pub fn fire(tree: &mut Tree, at: Vec2, is_order: bool) -> bool {
    with_fight(tree, |fight, play, tree| {
        let Some(armed) = fight.armed.clone() else {
            return false;
        };
        if armed.what.takes_floor() {
            throw(tree, fight, play, Some(at), is_order);
            return true;
        }
        let hovered = tree.resource::<View>().and_then(|view| view.hovered);
        let hovered = index_of(&play.stepper, hovered);
        let is_order = is_order || armed.is_order;
        if let Some(target) = hovered {
            let takes = !matches!(armed.what, Use::Give(_)) || play.stepper.entity_alive(target);
            if takes {
                fight.armed = None;
                fight.send(&mut play.stepper, armed.what, Some(target), is_order);
            }
        }
        true
    })
}

/// Give what is armed to a member of the party whose frame was clicked. Returns whether that was so.
pub fn give(tree: &mut Tree, index: usize) -> bool {
    with_fight(tree, |fight, play, _| {
        let Some(armed) = fight
            .armed
            .take_if(|armed| matches!(armed.what, Use::Give(_)))
        else {
            return false;
        };
        fight.send(&mut play.stepper, armed.what, Some(index), armed.is_order);
        true
    })
}

/// Aim at nothing any more. Returns whether something was aimed.
pub fn disarm(tree: &mut Tree) -> bool {
    let fight = tree.resource_mut::<Fight>();
    fight.is_some_and(|fight| fight.armed.take().is_some())
}

/// The floor under a point of the window, or at the foot of the wall that is there.
#[must_use]
pub fn floor_at(tree: &Tree, stepper: &Stepper, at: Vec2) -> Option<Vec3> {
    floor_and_drop(tree, stepper, at).map(|(floor, _)| floor)
}

/// The floor under a point of the window, if one sees the floor there and no wall.
#[must_use]
pub fn seen_floor_at(tree: &Tree, stepper: &Stepper, at: Vec2) -> Option<Vec3> {
    let (floor, drop) = floor_and_drop(tree, stepper, at)?;
    (drop <= FLOOR_DROP).then_some(floor)
}

/// The floor, and how far it is below what one sees. The walkmesh alone would not do: it has faces that nobody sees, and where the
/// camera is above such a one that would be met first.
fn floor_and_drop(tree: &Tree, stepper: &Stepper, at: Vec2) -> Option<(Vec3, f32)> {
    let (view, size) = (tree.resource::<View>()?, tree.resource::<Window>()?.size());
    let pick = siloxide::world::Pick::at(&view.camera, at, size, 0.0);
    let floor = |from: Vec3, way: Vec3| {
        let numbers = |place: Vec3| place.to_array().map(f64::from);
        stepper.pick(numbers(from), numbers(way)).map(metres)
    };
    let (ray, far) = (&pick.ray, pick.max_distance);
    let stage = tree.resource::<Cast>()?.stage;
    let seen = tree.cast_ray(stage, ray, far, ROOM).and_then(|met| {
        // This side of a wall, and above a floor that is not quite where it is drawn.
        let seen = ray.at((met.hit.distance - 0.1).max(0.0));
        let floor = floor(seen + Vec3::Y * 0.3, Vec3::NEG_Y)?;
        Some((floor, seen.y - floor.y))
    });
    // Rooms without a model have only the walkmesh.
    seen.or_else(|| Some((floor(ray.origin(), ray.direction())?, 0.0)))
}

/// The enemies that are on the screen and can be seen, the nearest to the camera first.
#[must_use]
pub fn visible_enemies(tree: &Tree, play: &Play) -> Vec<usize> {
    let Some(view) = tree.resource::<View>() else {
        return Vec::new();
    };
    let size = tree.ui_size();
    let eye = Vec3::from(view.camera.transform.translation);
    let seen = seen_by_leader(&play.stepper);
    let mut found: Vec<(usize, f32)> = play
        .stepper
        .hp_bars()
        .into_iter()
        .filter(|bar| bar.hp > 0 && seen(bar.index))
        .filter_map(|bar| {
            let place = play.position(bar.index) + Vec3::Y;
            let at = view.camera.project(place, size)?;
            let is_in = at.cmpge(Vec2::ZERO).all() && at.cmple(size).all();
            is_in.then_some((bar.index, place.distance(eye)))
        })
        .collect();
    found.sort_by(|one, other| one.1.total_cmp(&other.1));
    found.into_iter().map(|(index, _)| index).collect()
}

/// Choose the next enemy, or the one before.
pub fn step_target(tree: &mut Tree, step: isize) {
    with_fight(tree, |fight, play, tree| {
        fight.wake();
        let order = visible_enemies(tree, play);
        let from = fight.target.as_ref().filter(|target| target.is_enemy);
        let Some(next) = next_of(&order, from.map(|target| target.index), step) else {
            fight.say("No enemy in view", true);
            return;
        };
        let id = play.stepper.entity_id(next);
        if let Some(view) = tree.resource_mut::<View>() {
            view.selected = id;
        }
        aim::lock(tree, id);
    });
}

/// The one after `from` in a circle. The first, or the last, if that is not in it.
fn next_of(order: &[usize], from: Option<usize>, step: isize) -> Option<usize> {
    let count = order.len() as isize;
    let place = from.and_then(|from| order.iter().position(|index| *index == from));
    let place = match place {
        _ if count == 0 => return None,
        Some(place) => (place as isize + step).rem_euclid(count),
        None if step < 0 => count - 1,
        None => 0,
    };
    order.get(place as usize).copied()
}

/// Take back the last order, one of them, or all.
pub fn clear_order(tree: &mut Tree, which: Option<&ActionRow>, all: bool) {
    let which = which.map(|action| action.action);
    with_fight(tree, |fight, play, _| {
        let last = || {
            fight
                .leader
                .as_ref()
                .and_then(|row| row.orders.last().map(|order| order.action))
        };
        let which = if all { None } else { which.or_else(last) };
        if (all || which.is_some())
            && let Err(error) = play.stepper.clear_orders(None, which)
        {
            log::warn!("the order could not be taken back: {error}");
        }
    });
}

/// Sneak, or stop.
pub fn toggle_stealth(tree: &mut Tree) {
    with_fight(tree, |fight, play, _| {
        let refusal = fight
            .stealth
            .map_or("", |(is_on, _, why)| if is_on { "" } else { why });
        if refusal.is_empty() {
            let leader = play.stepper.leader_index();
            let sent = play.stepper.use_skill(STEALTH, leader);
            fight.sent(sent, Watch::Fight);
        } else {
            fight.say(stealth_refusal(refusal), true);
        }
    });
}

/// The row of the skill in `skills.2da`.
pub const STEALTH: i32 = 2;

/// Why someone cannot sneak.
#[must_use]
pub fn stealth_refusal(why: &str) -> &'static str {
    if why == "not_allowed" {
        "Needs ranks in Stealth and a stealth field generator"
    } else {
        "Cannot enter stealth now"
    }
}

/// How a way to attack is done with [`Fight::send`].
#[must_use]
pub fn with_mode(mode: Option<AttackMode>) -> Use {
    mode.map_or(Use::Attack, Use::Mode)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_come_one_after_the_other_in_a_circle() {
        let order = [4, 7, 9];
        assert_eq!(next_of(&order, None, 1), Some(4));
        assert_eq!(next_of(&order, None, -1), Some(9));
        assert_eq!(next_of(&order, Some(9), 1), Some(4));
        assert_eq!(next_of(&order, Some(4), -1), Some(9));
        assert_eq!(next_of(&order, Some(5), 1), Some(4));
        assert_eq!(next_of(&[], Some(5), 1), None);
    }

    #[test]
    fn a_saying_ends() {
        let mut saying = Saying::new("Yes", false, 1.0);
        assert!(saying.is_said(0.5));
        assert!(!saying.is_said(0.6));
    }
}

#[cfg(test)]
mod told_tests {
    use super::*;

    #[test]
    fn deeds_are_told_one_after_the_other_and_wait_while_they_cannot_be_read() {
        let mut fight = Fight::default();
        fight.cues.extend(["first".to_owned(), "second".to_owned()]);
        fight.pass_time(false, CUE * 3.0);
        assert!(
            fight.cue.is_none() && fight.cues.len() == 2,
            "behind a page"
        );
        let told = |fight: &Fight| fight.cue.as_ref().map(|cue| cue.text.clone());
        fight.sees_cue = true;
        fight.pass_time(false, 0.1);
        assert_eq!(told(&fight).as_deref(), Some("first"));
        fight.pass_time(false, CUE);
        assert_eq!(told(&fight).as_deref(), Some("second"));
        fight.pass_time(false, CUE);
        assert!(told(&fight).is_none());
    }
}
