// SPDX-License-Identifier: GPL-3.0-or-later

//! Words that wait for an event and words that name what they act on, both
//! resolved while the run is going (chain tools).
//!
//! A *live word* is an ordinary `module run` word (`--attack`, `--use-item`,
//! `--interact`, ...) whose tick field is `after:EVENT...` instead of a tick,
//! or whose entity or item arguments use a name (`tag=`, `template=`,
//! `role=`, `item=`; see [`crate::live_names`]). Everything else about the
//! word is parsed by the flag's own parser, so every flag that takes a tick
//! takes a wait.
//!
//! Marks (segments): `--seam after:...:NAME` and `--save-at after:...:NAME` are words
//! with no command. A seam is a place in the sequence: it holds up what follows, the world is
//! saved after its tick, and what follows is released from the next tick, so a run of the later
//! words alone from that save is the same run. A save word stands aside (as `@every` does).
//! `--wait after:...` is a place in the sequence and nothing else: what follows waits for it.
//!
//! ```text
//! after:conversation-end+30           30 ticks after a conversation ends
//! after:store-opened                  when a store opens (buy and sell words)
//! after:level-pending[:ENTITY]        when the creature has a level to take (state or gain)
//! after:died:ENTITY                   when that creature dies
//! after:journal:QUEST[/STATE]         when that journal entry is set
//! after:opened:ENTITY                 when that door or container opens
//! after:used:ENTITY                   when someone finishes using that object
//! after:container:ENTITY              when that container or body shows its contents
//! after:talk[:DIALOGUE]               when a conversation (that one) starts
//! after:conversation-end:DIALOGUE     when that conversation ends
//! after:node:DIALOGUE/NODE            when that conversation enters that node
//! after:party-select                  when the party screen opens
//! after:upgrade-opened                when a bench opens
//! after:joined                        when a member joins the party
//! --attack after:prev:role=leader:fight=25,heal=50,frags=4,stun=2,quiet=240,max=6000
//!                                     a standing order: until nothing is left to fight, the actor
//!                                     attacks the nearest hostile the party sees within 25 m,
//!                                     drinks a medpac below 50 percent, throws up to 4 grenades
//!                                     at the thickest group clear of the party and up to 2 stun
//!                                     grenades at the strongest; the sequence waits for it;
//!                                     `aside=1` throws at the floor beside a target in melee so
//!                                     that the blast misses the party (`UseItemAt`), `finish=1`
//!                                     also throws at a lone target under 30 hit points, `left=N`
//!                                     allows N targets to stay standing when it goes quiet (with
//!                                     none named it fails, as a fight not finished), `seen=1`
//!                                     counts only what it sees as busy, a poisoned actor takes an
//!                                     antidote before a medpac (a droid a repair kit for a medpac);
//!                                     medpacs, antidotes, stims and shields are free items
//!                                     (ADR-0047), one a round per member, beside the attack;
//!                                     `team=1` lets a hurt follower lead to spend its own free
//!                                     medpac; a cast is finished before the next is ordered
//!                                     (`fight_orders` in the summary, never strict-counted)
//! --attack after:prev:role=leader:fight=25,power=8/46,casts=4,mode=flurry
//!                                     as `fight=`, with Force powers (rows of `spells.2da`, by whoever
//!                                     knows one and has the points) and the leader's attack mode;
//!                                     a healing power (Cure, Heal) only while a member is below
//!                                     `heal=` (`healer=1`: cast by the member with the most Force
//!                                     points, not the leader first); `weak=1` aims at the target with the fewest hit
//!                                     points first (the nearest among equals), `strong=1` at the
//!                                     one with the most (a dangerous leader first); `focus=TAG`
//!                                     aims at the foes with that tag before all others, `focus=!TAG`
//!                                     after all others; `ignore=PREFIX` leaves foes whose tag starts
//!                                     with PREFIX out of the fight (turrets a console switches off).
//!                                     `assist=1`: with no foe of its own, the lead fights the ones
//!                                     its members see
//! --attack after:prev:role=leader:fight=25,stims=2,shield=3,flee=40
//!                                     as `fight=`; once there is a target, up to 3 times a member
//!                                     who wears an energy shield with none on switches it on, the
//!                                     leader takes up to 2 stims, best first; the fight breaks off
//!                                     (done) when the party is below 40 percent of its hit points;
//!                                     `keep=N` uses medpacs only while the party holds more than N,
//!                                     `stimkeep=N` takes stims only while it holds more than N,
//!                                     `lskeep=N` uses life support packs only while it holds more
//!                                     than N of them (the next best medpac otherwise)
//!                                     `hints=report` (default) prints `HINT:` lines for attacks the
//!                                     hinter judges wasted or reduced, changing no order; `hints=act`
//!                                     also equips the better weapon, aims elsewhere, skips wasted
//!                                     powers and grenades (it changes outcomes: needs a re-tune)
//! --attack after:prev:role=leader:rest=70
//!                                     out of a fight, a member who knows Cure waits for its Force
//!                                     points and casts it until nobody is below 70 percent; Cure
//!                                     does not heal a droid, so a hurt droid uses its repair kits
//!                                     on itself first and one without a kit is not waited on
//! --attack after:prev:role=leader:outfit=act
//!                                     out of a fight (given up after 300 ticks of a conversation or a
//!                                     hostile), dresses every party member in the best gear
//!                                     the packs hold and, at an open bench, fits upgrade parts into
//!                                     the worn weapons and armour (`crate::live_outfit`); `outfit=report` only
//!                                     prints the `outfit:` lines and changes nothing
//! --attack after:prev:role=leader:loot=25
//!                                     takes what the bodies and containers within 25 m hold,
//!                                     the nearest first, when no hostile is in sight
//! --interact after:prev@fight=25,heal=50:tag=Door
//!                                     (also --move) goes on until it is done, the module changes or
//!                                     `max` runs out, fighting whatever the party sees on the way
//!                                     as a `fight=` word does, then giving the order again
//! --attack after:prev:role=leader:patch=60,keep=2
//!                                     out of a fight: each member below 60 percent drinks medpacs
//!                                     (leaving 2) and a poisoned one an antidote, taking the lead
//!                                     in turn, a droid repair kits instead (not counted by `keep`);
//!                                     the player leads again at the end
//! after:level-pending:ENTITY@every      each time: the word goes back to waiting after it is sent
//! after:level-pending:ENTITY@every@upto=6  and leaves a level above 6 pending
//! after:...@every@until-seam            a standing word that ends at the next `--seam` after it
//! after:prev@until=DIALOGUE@fight=...   a goal that also ends when that conversation ends
//! after:combat-end                    when no combat event was seen for 120 ticks
//! after:arrived:role=leader           when the leader's walk reaches its target
//! after:module:tar_m05aa+60           60 ticks after that module is entered
//! after:combat-end+10@from=250000@timeout=6000:#0:#9
//!                                     events before tick 250000 do not count;
//!                                     fail if nothing came by tick 256000
//! ```
//!
//! The first event of the kind with a tick after `@from` (default 0) is the
//! anchor; the word is sent at `anchor + N` (at the next tick if that has
//! passed). A word that is armed or waiting is *not* a script command: it
//! takes its command id from the run's driver counter when it is sent (ids
//! therefore depend on the order of sending, deterministically, and are kept
//! in a save), and words with plain handles and ticks keep their positional
//! ids and so their hashes. Live words are sent after the scripted commands
//! of their tick that precede the first `Interact`.
//!
//! Resume: the state of the live words (waiting, armed with its fire tick,
//! sent, failed) is written next to every save as `NAME.cotsav.waits` and
//! read when the save is resumed, so a resumed run sends the same commands at
//! the same ticks as the uninterrupted one. A save with no such file can
//! resume a run whose live words are all still ahead of the save (a tick word
//! after it, an event word with `@from` at or after it); otherwise the run
//! refuses to start.
//!
//! Not expressible this way: a word that depends on the *absence* of an
//! event, on the order of two words that fire in one tick, on a creature's
//! hit points or a script global (use the event that causes the change), or
//! on an event kind that is not listed above. A word without `@from` takes
//! the first matching event of the whole run, so it needs a floor when the
//! event repeats.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use anyhow::{Context, bail};
use cotoroid_core::ScheduledCommand;
use cotoroid_core::World;
use cotoroid_protocol::{
    CommandId, CommandOutcome, CoreCommand, CoreEvent, EffectivenessView, EntityId,
    HintAlternative, HintAttack, HintVerdict, ItemId, LockKind, RejectReason,
};
use serde::{Deserialize, Serialize};

use crate::live_names::{ItemPlace, has_tag, resolve_item_name, word_has_name};
use crate::module_deferred::{Pending, entity_slots, flag_of, is_placeholder, resolve_at};

/// Ticks of the placeholder range: a word rewritten to `LIVE_BASE + k` is live
/// word number `k`.
pub const LIVE_BASE: u64 = 1 << 60;

/// Ticks without a combat event after which `combat-end` has happened.
pub const COMBAT_QUIET: u64 = 120;

/// How often a standing level word (`@every`) looks for a level already pending.
const EVERY_LOOK: u64 = 600;

/// Whether a parsed command's tick is a live-word placeholder.
#[must_use]
pub const fn is_live_tick(tick: u64) -> bool {
    tick >= LIVE_BASE
}

/// What a live word waits for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    /// The word before this one in the sequence (`@o=`) was sent or failed.
    Prev,
    /// A conversation ended.
    ConversationEnd,
    /// No combat event for [`COMBAT_QUIET`] ticks after one was seen.
    CombatEnd,
    /// The entity (an entity word) reached its walk target.
    Arrived(String),
    /// The module was entered.
    Module(String),
    /// A creature (any, or the entity word) has a level pending after an
    /// experience gain.
    LevelPending(Option<String>),
    /// A store opened.
    StoreOpened,
    /// The creature the entity word names died.
    Died(String),
    /// A journal quest changed ('QUEST', or 'QUEST/STATE' for one new state).
    Journal(String, Option<i32>),
    /// The door or container the entity word names opened.
    Opened(String),
    /// Someone finished using the object the entity word names.
    Used(String),
    /// The container or body the entity word names showed its contents.
    ContainerOpened(String),
    /// A conversation (with a name: that one) started.
    Talk(Option<String>),
    /// That conversation ended.
    ConversationEndOf(String),
    /// That conversation entered that node.
    Node(String, u64),
    /// The party screen opened.
    PartySelect,
    /// A bench opened.
    UpgradeOpened,
    /// A member joined the party.
    Joined,
}

/// When a live word is sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Trigger {
    /// At this tick (the word has a name argument).
    AtTick(u64),
    /// After an event.
    After {
        /// The event.
        kind: Kind,
        /// Ticks after the event.
        plus: u64,
        /// Events at or before this tick do not count.
        from: u64,
        /// Fail when no event came within this many ticks of the later of
        /// `from` and the first tick of the run; 0: no timeout.
        timeout: u64,
        /// The place in the sequence (`@o=N`): the word is armed only when
        /// every live word with a smaller N has been sent, failed or skipped,
        /// and events before the latest of those do not count.
        seq: Option<u64>,
        /// `@every`: the word goes back to waiting each time it is sent (a standing
        /// answer: a level-up); it never counts as unsent.
        every: bool,
        /// `@until-seam` (with `@every`): the standing word ends when the next `--seam` after it in
        /// the word list is reached.
        #[serde(default)]
        until_seam: bool,
        /// `@upto=N`: a level word that leaves a level above N pending.
        #[serde(default)]
        upto: Option<u32>,
        /// `@atleast=N`: a level word for levels from N on.
        #[serde(default)]
        atleast: Option<u32>,
        /// `@fight=...`: the word persists, fighting what comes on the way.
        fight: Option<Box<FightSpec>>,
        /// `@until=DIALOGUE`: a goal that also ends when that conversation ends (the walk is
        /// there for a scene on the way).
        #[serde(default)]
        until: Option<String>,
    },
}

/// Parses `after:...` up to the end of the wait spec; returns the trigger and
/// what follows (the rest of the word, without its leading `:`).
///
/// # Errors
///
/// A malformed spec.
pub fn parse_after(word: &str) -> anyhow::Result<(Trigger, String)> {
    let s = word
        .trim()
        .strip_prefix("after:")
        .with_context(|| format!("`{word}` is not an `after:` word"))?;
    let end_of = |t: &str| t.find([':', '+', '@']).unwrap_or(t.len());
    let k = end_of(s);
    let (kind_word, mut rest) = s.split_at(k);
    let kind = match kind_word.to_ascii_lowercase().as_str() {
        "conversation-end" | "talk" => {
            let mut arg = None;
            // A resref is the dialogue; `#0` or `tag=X` is the word's own first name.
            if let Some(r) = rest.strip_prefix(':') {
                let n = end_of(r);
                let (a, tail) = r.split_at(n);
                if a.is_empty() {
                    bail!("`after:{kind_word}:` names nothing");
                }
                if !a.starts_with('#') && !a.contains('=') {
                    arg = Some(a.to_ascii_lowercase());
                    rest = tail;
                }
            }
            match (kind_word.eq_ignore_ascii_case("talk"), arg) {
                (true, a) => Kind::Talk(a),
                (false, Some(a)) => Kind::ConversationEndOf(a),
                (false, None) => Kind::ConversationEnd,
            }
        }
        "combat-end" => Kind::CombatEnd,
        "store-opened" => Kind::StoreOpened,
        "party-select" => Kind::PartySelect,
        "upgrade-opened" => Kind::UpgradeOpened,
        "joined" => Kind::Joined,
        "prev" => Kind::Prev,
        "level-pending" => {
            let mut arg = None;
            if let Some(r) = rest.strip_prefix(':') {
                let n = end_of(r);
                let (a, tail) = r.split_at(n);
                if a.is_empty() {
                    bail!("`after:level-pending:` names nothing");
                }
                arg = Some(a.to_owned());
                rest = tail;
            }
            Kind::LevelPending(arg)
        }
        which @ ("arrived" | "module" | "died" | "journal" | "opened" | "used" | "container"
        | "node") => {
            let r = rest
                .strip_prefix(':')
                .with_context(|| format!("`after:{which}` wants `after:{which}:NAME`"))?;
            let n = end_of(r);
            let (arg, tail) = r.split_at(n);
            if arg.is_empty() {
                bail!("`after:{which}` names nothing");
            }
            rest = tail;
            if which == "arrived" {
                Kind::Arrived(arg.to_owned())
            } else if which == "opened" {
                Kind::Opened(arg.to_owned())
            } else if which == "used" {
                Kind::Used(arg.to_owned())
            } else if which == "container" {
                Kind::ContainerOpened(arg.to_owned())
            } else if which == "node" {
                let (d, n) = arg
                    .split_once('/')
                    .with_context(|| format!("`after:node:{arg}` wants DIALOGUE/NODE"))?;
                Kind::Node(
                    d.to_ascii_lowercase(),
                    n.parse().with_context(|| format!("`{n}` is not a node"))?,
                )
            } else if which == "died" {
                Kind::Died(arg.to_owned())
            } else if which == "journal" {
                match arg.split_once('/') {
                    Some((q, st)) => Kind::Journal(
                        q.to_ascii_lowercase(),
                        Some(
                            st.parse()
                                .with_context(|| format!("`{st}` is not a journal state"))?,
                        ),
                    ),
                    None => Kind::Journal(arg.to_ascii_lowercase(), None),
                }
            } else {
                Kind::Module(arg.to_ascii_lowercase())
            }
        }
        other => bail!(
            "`after:{other}` is not a wait; use conversation-end[:DIALOGUE], combat-end, store-opened, arrived:ENTITY, module:NAME, level-pending[:ENTITY], died:ENTITY, journal:QUEST[/STATE], opened:ENTITY, used:ENTITY, container:ENTITY, talk[:DIALOGUE], node:DIALOGUE/NODE, party-select, upgrade-opened or joined"
        ),
    };
    let (mut plus, mut from, mut timeout) = (0_u64, 0_u64, 0_u64);
    let mut seq: Option<u64> = None;
    let mut every = false;
    let mut until_seam = false;
    let mut upto = None;
    let mut atleast = None;
    let mut fight = None;
    let mut until = None;
    loop {
        let number = |t: &str| -> anyhow::Result<(u64, usize)> {
            let n = t.find(|c: char| !c.is_ascii_digit()).unwrap_or(t.len());
            Ok((
                t[..n]
                    .parse()
                    .with_context(|| format!("`{t}` does not start with a number"))?,
                n,
            ))
        };
        if let Some(t) = rest.strip_prefix('+') {
            let (v, n) = number(t)?;
            plus = v;
            rest = &t[n..];
        } else if let Some(t) = rest.strip_prefix("@from=") {
            let (v, n) = number(t)?;
            from = v;
            rest = &t[n..];
        } else if let Some(t) = rest.strip_prefix("@o=") {
            let (v, n) = number(t)?;
            seq = Some(v);
            rest = &t[n..];
        } else if let Some(t) = rest.strip_prefix("@fight=") {
            let n = t.find([':', '@']).unwrap_or(t.len());
            fight =
                Some(Box::new(FightSpec::parse(&t[..n]).with_context(|| {
                    format!("`@fight={}` is malformed", &t[..n])
                })?));
            rest = &t[n..];
        } else if let Some(t) = rest.strip_prefix("@until=") {
            let n = t.find([':', '@']).unwrap_or(t.len());
            until = Some(t[..n].to_ascii_lowercase());
            rest = &t[n..];
        } else if let Some(t) = rest.strip_prefix("@upto=") {
            let (v, n) = number(t)?;
            upto = Some(u32::try_from(v).unwrap_or(u32::MAX));
            rest = &t[n..];
        } else if let Some(t) = rest.strip_prefix("@atleast=") {
            let (v, n) = number(t)?;
            atleast = Some(u32::try_from(v).unwrap_or(u32::MAX));
            rest = &t[n..];
        } else if let Some(t) = rest.strip_prefix("@until-seam") {
            until_seam = true;
            rest = t;
        } else if let Some(t) = rest.strip_prefix("@every") {
            every = true;
            rest = t;
        } else if let Some(t) = rest.strip_prefix("@timeout=") {
            let (v, n) = number(t)?;
            timeout = v;
            rest = &t[n..];
        } else {
            break;
        }
    }
    if until_seam && !every {
        bail!("`@until-seam` ends a standing word: it goes with `@every`");
    }
    let tail = if rest.is_empty() {
        String::new()
    } else if let Some(t) = rest.strip_prefix(':') {
        t.to_owned()
    } else {
        bail!("`{word}`: expected `:` after the wait, found `{rest}`");
    };
    Ok((
        Trigger::After {
            kind,
            plus,
            from,
            timeout,
            seq,
            every,
            until_seam,
            upto,
            atleast,
            fight,
            until,
        },
        tail,
    ))
}

/// Rewrites the live words of a flag's list into placeholders the flag's own
/// parser accepts, and remembers what each stands for.
#[derive(Debug, Default, Clone)]
pub struct Rewriter {
    /// Live word `k`: its trigger and its text as given.
    pub specs: Vec<(Trigger, String)>,
}

impl Rewriter {
    /// One word: unchanged unless it waits or names something.
    ///
    /// # Errors
    ///
    /// A malformed wait, or a named word whose tick is not a number.
    pub fn word(&mut self, word: &str) -> anyhow::Result<String> {
        let w = word.trim();
        let (trigger, tail) = if w.starts_with("after:") {
            parse_after(w)?
        } else if word_has_name(w) {
            let (tick, tail) = w.split_once(':').unwrap_or((w, ""));
            let tick: u64 = tick
                .trim()
                .parse()
                .with_context(|| format!("`{tick}` is not a tick number (in `{w}`)"))?;
            (Trigger::AtTick(tick), tail.to_owned())
        } else {
            return Ok(word.to_owned());
        };
        let k = u64::try_from(self.specs.len()).unwrap_or(u64::MAX);
        self.specs.push((trigger, w.to_owned()));
        let tick = LIVE_BASE + k;
        Ok(if tail.is_empty() {
            tick.to_string()
        } else {
            format!("{tick}:{tail}")
        })
    }

    /// A list of words.
    ///
    /// # Errors
    ///
    /// As [`Rewriter::word`].
    pub fn all(&mut self, words: &[String]) -> anyhow::Result<Vec<String>> {
        words.iter().map(|w| self.word(w)).collect()
    }
}

/// What became of a live word.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    /// Not yet sent, not yet anchored.
    Waiting,
    /// Anchored: sent at `fire_at`.
    Armed {
        /// The tick of the event.
        anchor: u64,
        /// The tick the word is sent.
        fire_at: u64,
    },
    /// Sent at this tick.
    Fired(u64),
    /// Not sent: unresolved name or timeout.
    Failed {
        /// The tick it failed.
        tick: u64,
        /// Why.
        reason: String,
    },
    /// Its tick was before the save this run resumed from.
    Skipped,
    /// A `fight=` word in its fight.
    Fighting {
        /// When the fight began for this word.
        started: u64,
        /// The last tick with something to fight or a combat event.
        last_busy: u64,
        /// The last attack order.
        last_order: u64,
        /// The last medpac.
        last_heal: u64,
        /// Grenades thrown.
        #[serde(default)]
        thrown: u32,
        /// Stun grenades thrown.
        #[serde(default)]
        stunned: u32,
        /// The last grenade.
        #[serde(default)]
        last_throw: u64,
        /// Force powers ordered.
        #[serde(default)]
        cast: u32,
        /// The last attack mode ordered.
        #[serde(default)]
        last_mode: u64,
        /// Stims used (`stims=`).
        #[serde(default)]
        stimmed: u32,
        /// Energy shields switched on (`shield=N`).
        #[serde(default)]
        shielded: u32,
    },
}

/// A word with no command: it saves the world.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mark {
    /// `--seam`: a segment's end. Holds up what follows until the next tick.
    Seam {
        /// The bare name.
        name: String,
        /// Where the save goes.
        path: PathBuf,
    },
    /// `--save-at after:...`: a save that holds nobody up.
    Save {
        /// The bare name.
        name: String,
        /// Where the save goes.
        path: PathBuf,
    },
    /// `--wait after:...`: holds up what follows until its event, and does nothing else.
    Wait,
}

impl Mark {
    /// The bare name.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Seam { name, .. } | Self::Save { name, .. } => name,
            Self::Wait => "",
        }
    }

    /// Where the save goes.
    #[must_use]
    pub fn path(&self) -> &Path {
        match self {
            Self::Seam { path, .. } | Self::Save { path, .. } => path,
            Self::Wait => Path::new(""),
        }
    }
}

/// One live word.
#[derive(Debug, Clone)]
pub struct Word {
    /// The word as given.
    pub text: String,
    /// The flag it belongs to.
    pub flag: &'static str,
    trigger: Trigger,
    command: CoreCommand,
    /// What became of it.
    pub state: State,
    combat_last: Option<u64>,
    /// The placeholder tick the parser saw.
    place: u64,
    /// A save or a seam instead of a command.
    pub mark: Option<Mark>,
}

impl Word {
    /// A word that holds nobody up: a standing answer or a save.
    fn stands(&self) -> bool {
        matches!(self.trigger, Trigger::After { every: true, .. })
            || matches!(self.mark, Some(Mark::Save { .. }))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
enum Seen {
    ConversationEnd(u64),
    Arrived(u64, EntityId),
    Module(u64, String),
    Combat(u64),
    StoreOpened(u64),
    LevelPending(u64, EntityId),
    Died(u64, EntityId),
    Journal(u64, String, i32),
    Opened(u64, EntityId),
    Used(u64, EntityId),
    ContainerOpened(u64, EntityId),
    Talk(u64, String),
    ConversationEndOf(u64, String),
    Node(u64, String, u64),
    PartySelect(u64),
    UpgradeOpened(u64),
    Joined(u64),
    Unlocked(EntityId),
}

/// The state of the live words, written next to a save.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Sidecar {
    /// Format version.
    pub version: u32,
    /// The tick of the save.
    pub tick: u64,
    /// The keyed reply state (conversation names, visit counts); absent in older files.
    #[serde(default)]
    pub keyed: KeyedState,
    /// The words in order.
    pub words: Vec<SideWord>,
    /// No sequence word is released before this tick (the tick after the last seam).
    #[serde(default)]
    pub floor: u64,
    /// What each running fight word has had as a target.
    #[serde(default)]
    engaged: BTreeMap<String, BTreeSet<EntityId>>,
    /// The events of the save's own tick, which the words have not looked at yet.
    #[serde(default)]
    seen: Vec<Seen>,
}

/// One word of a [`Sidecar`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SideWord {
    /// The word as given.
    pub text: String,
    /// Its state.
    pub state: State,
    /// The last combat event seen (for `combat-end`).
    pub combat_last: Option<u64>,
}

/// The path of the sidecar of a save.
#[must_use]
pub fn sidecar_path(save: &Path) -> PathBuf {
    let mut s = save.as_os_str().to_owned();
    s.push(".waits");
    PathBuf::from(s)
}

/// The live words of a run.
#[derive(Debug, Clone)]
pub struct Engine {
    /// The words, in command-line order.
    pub words: Vec<Word>,
    pending: Pending,
    seen: Vec<Seen>,
    /// The commands sent: word index, tick, resolved command.
    pub emitted: Vec<(usize, u64, CoreCommand)>,
    /// Print each event of a word's life as it happens.
    pub chatty: bool,
    start: u64,
    /// Conversion report (`--name-report`): the scripted commands to look at
    /// and the lines found.
    pub reporter: Option<Reporter>,
    /// The keyed reply rules (`--choose`) and what the run remembers of them.
    pub rules: Vec<ChooseRule>,
    /// The conversations whose lines are skipped (`--choose DIALOGUE:skip`).
    pub skips: Vec<String>,
    /// What the keyed replies remember (saved in the sidecar).
    pub keyed: KeyedState,
    /// Orders the `fight=` words sent.
    pub fight_orders: u64,
    /// Hints the fight words printed (`HINT:` lines; never strict-counted).
    pub hints: u64,
    /// The hints already given: (word, member, target, attack) once each.
    hinted: BTreeSet<(usize, EntityId, EntityId, String)>,
    /// Orders refused in a row since the last accepted one, and the last reason: a goal whose
    /// order is refused every time fails on that reason, not on its time limit.
    refused_row: (u32, Option<String>),
    /// What each running fight word has had as a target, by its text.
    engaged: BTreeMap<String, BTreeSet<EntityId>>,
    /// (`power=auto`) The tick each member is free again after its last power or throw: a cast
    /// keeps only its caster busy, not the party. Not saved: a resumed fight starts all free.
    busy_until: BTreeMap<EntityId, u64>,
    /// (`power=auto`) The last healing power ordered, so that two members do not heal at once.
    power_heal_at: u64,
    /// No sequence word is released before this tick (the tick after the last seam).
    pub floor: u64,
    /// The marks that fell due, for the run to save after this tick's step.
    due: Vec<(Mark, u64)>,
    /// The seam that ends the run (`--end-seam`).
    pub end_seam: Option<String>,
    stop: bool,
    /// Words not in the save's wait state are new, not lost (`--segment-resume`).
    pub lenient: bool,
    /// `--choose` rules of other segments: they answer, but none fails the run for being unused.
    pub foreign: std::collections::BTreeSet<String>,
    /// `--fail-fast N`: end the run N ticks after the first failed word.
    pub fail_fast: Option<u64>,
    failed_at: Option<u64>,
    /// `--stall N`: end the run when the sequence has not moved for N ticks.
    pub stall: Option<u64>,
    last_progress: u64,
}

/// What `--name-report` collects: for each scripted command, at the tick it is
/// sent, the stable name of every entity and item it names.
#[derive(Debug, Clone, Default)]
pub struct Reporter {
    /// The commands to report on.
    pub script: Vec<ScheduledCommand>,
    /// `NAME tick flag E|I handle name` lines, tab separated.
    pub lines: Vec<String>,
}

/// A shared engine, held by the run's driver and watcher.
pub type Shared = Rc<RefCell<Engine>>;

/// One keyed reply rule (`--choose DIALOGUE:ENTRY:IDX[@VISIT]`): the reply index to take at the
/// prompt of entry ENTRY (its place in the conversation's entry list, which no earlier play
/// moves) of the conversation DIALOGUE, at its VISIT-th prompt (any when absent).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChooseRule {
    /// The conversation's resref (lowercase).
    pub dialogue: String,
    /// The entry of the prompt.
    pub node: u64,
    /// The reply index.
    pub reply: u32,
    /// The visit (1 is the first prompt of that node in the run).
    pub visit: Option<u32>,
}

impl ChooseRule {
    /// The rule as its word writes it.
    #[must_use]
    pub fn key(&self) -> String {
        let visit = self.visit.map_or(String::new(), |v| format!("@{v}"));
        format!("{}:{}:{}{visit}", self.dialogue, self.node, self.reply)
    }
}

/// Parses one `--choose` word.
///
/// # Errors
///
/// A malformed word.
pub fn parse_choose(word: &str) -> anyhow::Result<ChooseRule> {
    let (body, visit) = match word.trim().split_once('@') {
        Some((b, v)) => (
            b,
            Some(
                v.parse::<u32>()
                    .with_context(|| format!("`{v}` is not a visit number (in `{word}`)"))?,
            ),
        ),
        None => (word.trim(), None),
    };
    let parts: Vec<&str> = body.split(':').collect();
    let [dialogue, node, reply] = parts.as_slice() else {
        bail!("expected DIALOGUE:NODE:IDX[@VISIT], got `{word}`");
    };
    if dialogue.is_empty() {
        bail!("`{word}` names no conversation");
    }
    Ok(ChooseRule {
        dialogue: dialogue.to_ascii_lowercase(),
        node: node
            .parse()
            .with_context(|| format!("`{node}` is not a node (in `{word}`)"))?,
        reply: reply
            .parse()
            .with_context(|| format!("`{reply}` is not a reply index (in `{word}`)"))?,
        visit,
    })
}

/// What the keyed replies remember between ticks (kept in the wait sidecar of a save).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyedState {
    /// The resref of each open or recent conversation id.
    pub dialogues: std::collections::BTreeMap<u64, String>,
    /// Prompts seen per `dialogue/entry`.
    pub visits: std::collections::BTreeMap<String, u32>,
    /// The prompt answered last (conversation, node), until it changes or the talk ends.
    pub sent: Option<(u64, u64)>,
    /// The `--choose` rules that have answered a prompt (a stale one is a failure of the run).
    #[serde(default)]
    pub used: std::collections::BTreeSet<String>,
    /// The line skipped last (conversation, node), for `--choose DIALOGUE:skip`.
    #[serde(default)]
    pub skipped: Option<(u64, u64)>,
}

impl Engine {
    /// Turns on keyed replies: with rules, the engine answers every reply prompt itself (the
    /// matching rule's index, else the first reply) and the run passes no dialogue plan.
    pub fn set_rules(&mut self, rules: Vec<ChooseRule>) {
        self.rules = rules;
    }

    /// Turns on `--choose DIALOGUE:skip`: every line of these conversations is skipped as soon
    /// as it may be, as the skip key does, for a terminal worked under fire.
    pub fn set_skips(&mut self, dialogues: Vec<String>) {
        self.skips = dialogues;
    }

    /// Names a conversation that is already open when the run starts (restored from a save):
    /// its `DialogueStarted` event came before the run, so `--choose` rules and skips could not
    /// otherwise match it. A name the sidecar already holds is kept.
    pub fn seed_open_conversation(&mut self, conversation: u64, dialogue: &str) {
        self.keyed
            .dialogues
            .entry(conversation)
            .or_insert_with(|| dialogue.to_ascii_lowercase());
    }

    /// The skip of the line the snapshot shows, if its conversation is one of `set_skips`.
    fn skip_line(&mut self, snapshot: &cotoroid_protocol::WorldSnapshot) -> Vec<CoreCommand> {
        use cotoroid_protocol::DialoguePhase;
        let Some(d) = snapshot
            .dialogue
            .as_ref()
            .filter(|d| matches!(d.phase, DialoguePhase::Speaking { .. }))
        else {
            return Vec::new();
        };
        let name = self.keyed.dialogues.get(&d.conversation.0);
        let Some(name) = name.filter(|n| self.skips.contains(n)).cloned() else {
            return Vec::new();
        };
        let key = (d.conversation.0, d.node.0);
        if self.keyed.skipped == Some(key) {
            return Vec::new();
        }
        let Some(actor) = snapshot.control.leader else {
            return Vec::new();
        };
        self.keyed.skipped = Some(key);
        self.keyed.used.insert(format!("{name}:skip"));
        vec![CoreCommand::SkipNode {
            actor,
            node: d.node,
        }]
    }

    /// The reply for the prompt the snapshot shows, if one is open and not yet answered.
    pub fn answer(&mut self, snapshot: &cotoroid_protocol::WorldSnapshot) -> Vec<CoreCommand> {
        use cotoroid_protocol::DialoguePhase;
        let skip = self.skip_line(snapshot);
        if !skip.is_empty() {
            return skip;
        }
        if self.rules.is_empty() {
            return Vec::new();
        }
        let Some(d) = snapshot
            .dialogue
            .as_ref()
            .filter(|d| d.phase == DialoguePhase::AwaitingReply)
        else {
            self.keyed.sent = None;
            return Vec::new();
        };
        let Some(actor) = snapshot.control.leader else {
            return Vec::new();
        };
        let key = (d.conversation.0, d.node.0);
        let name = self
            .keyed
            .dialogues
            .get(&d.conversation.0)
            .cloned()
            .unwrap_or_default();
        // A prompt answered last tick and still showing was refused: ask again, without a new visit.
        let visit = {
            let v = self
                .keyed
                .visits
                .entry(format!("{name}/{}", d.entry))
                .or_insert(0);
            if self.keyed.sent != Some(key) {
                *v += 1;
            }
            *v
        };
        self.keyed.sent = Some(key);
        let rule = self
            .rules
            .iter()
            .find(|r| r.dialogue == name && r.node == u64::from(d.entry) && r.visit == Some(visit))
            .or_else(|| {
                self.rules.iter().find(|r| {
                    r.dialogue == name && r.node == u64::from(d.entry) && r.visit.is_none()
                })
            });
        // A rule whose reply is not offered did not answer the prompt: it stays unused.
        let reply = match rule {
            Some(r) if (r.reply as usize) < d.replies.len() => {
                self.keyed.used.insert(r.key());
                r.reply
            }
            _ => 0,
        };
        vec![CoreCommand::SelectReply {
            actor,
            node: d.node,
            reply,
        }]
    }
}

impl Engine {
    /// The engine for the live commands of a parsed script (those with a
    /// placeholder tick) and the specs the rewriter made.
    ///
    /// # Errors
    ///
    /// A live command whose placeholder has no spec.
    pub fn new(
        specs: &[(Trigger, String)],
        live: &[ScheduledCommand],
        pending: Pending,
    ) -> anyhow::Result<Self> {
        let mut words: Vec<(u64, Word)> = Vec::new();
        for c in live {
            let k = usize::try_from(c.tick - LIVE_BASE).unwrap_or(usize::MAX);
            let (trigger, text) = specs
                .get(k)
                .with_context(|| format!("live word {k} has no spec"))?;
            words.push((
                c.tick,
                Word {
                    text: text.clone(),
                    flag: flag_of(&c.command),
                    trigger: trigger.clone(),
                    command: c.command.clone(),
                    state: State::Waiting,
                    combat_last: None,
                    place: c.tick,
                    mark: None,
                },
            ));
        }
        words.sort_by_key(|(t, _)| *t);
        Ok(Self {
            words: words.into_iter().map(|(_, w)| w).collect(),
            pending,
            seen: Vec::new(),
            emitted: Vec::new(),
            chatty: true,
            start: 0,
            reporter: None,
            rules: Vec::new(),
            skips: Vec::new(),
            keyed: KeyedState::default(),
            fight_orders: 0,
            hints: 0,
            hinted: BTreeSet::new(),
            refused_row: (0, None),
            engaged: BTreeMap::new(),
            busy_until: BTreeMap::new(),
            power_heal_at: 0,
            floor: 0,
            due: Vec::new(),
            end_seam: None,
            stop: false,
            lenient: false,
            foreign: std::collections::BTreeSet::new(),
            fail_fast: None,
            failed_at: None,
            stall: None,
            last_progress: 0,
        })
    }

    /// Makes the word at this placeholder a mark: it sends nothing.
    pub fn set_mark(&mut self, place: u64, mark: Mark) {
        if let Some(w) = self.words.iter_mut().find(|w| w.place == place) {
            w.flag = match mark {
                Mark::Seam { .. } => "--seam",
                Mark::Save { .. } => "--save-at",
                Mark::Wait => "--wait",
            };
            w.mark = Some(mark);
        }
    }

    /// Whether any word is a mark.
    #[must_use]
    pub fn has_marks(&self) -> bool {
        self.words.iter().any(|w| w.mark.is_some())
    }

    /// The marks that fell due since the last call, with their ticks.
    pub fn take_due(&mut self) -> Vec<(Mark, u64)> {
        std::mem::take(&mut self.due)
    }

    /// Whether the run should end after this tick's step: the end seam came, a word failed
    /// `--fail-fast` ticks ago, or the sequence stalled.
    pub fn wants_stop(&mut self, tick: u64) -> bool {
        if self.stop {
            return true;
        }
        if let (Some(n), Some(at)) = (self.fail_fast, self.failed_at)
            && tick >= at + n
        {
            println!("run stopped at tick {tick}: a word failed at tick {at} (--fail-fast {n})");
            return true;
        }
        if let Some(n) = self.stall
            && tick > self.last_progress + n
            && let Some(w) = self
                .words
                .iter()
                .filter(|w| !w.stands() && matches!(w.state, State::Waiting))
                .min_by_key(|w| match &w.trigger {
                    Trigger::After { seq, .. } => seq.unwrap_or(0),
                    Trigger::AtTick(_) => 0,
                })
        {
            println!(
                "STALLED: run stopped at tick {tick}: nothing moved for {n} ticks; the next word is {} `{}`",
                w.flag, w.text
            );
            return true;
        }
        false
    }

    /// Whether there are no live words.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// Prepares the words for a run that starts after tick `start` (0 for a
    /// run from the load), with the sidecar of the save it resumes from.
    ///
    /// # Errors
    ///
    /// A word whose state before the save is unknown.
    pub fn begin(&mut self, start: u64, sidecar: Option<&Sidecar>) -> anyhow::Result<()> {
        self.start = start;
        self.last_progress = start;
        if let Some(s) = sidecar {
            self.keyed = s.keyed.clone();
            self.floor = s.floor;
            self.engaged.clone_from(&s.engaged);
            self.seen.clone_from(&s.seen);
        }
        let mut used = vec![false; sidecar.map_or(0, |s| s.words.len())];
        // A sequence of waits is placed by its head: when the head waits for
        // events after the save, nothing before the save can have released the
        // words behind it.
        let head = self
            .words
            .iter()
            .filter_map(|w| match &w.trigger {
                Trigger::After {
                    seq: Some(q), from, ..
                } => Some((*q, *from, w.text.clone())),
                _ => None,
            })
            .min_by_key(|h| h.0);
        let head_ahead = head.as_ref().is_some_and(|(_, from, text)| {
            *from >= start || sidecar.is_some_and(|s| s.words.iter().any(|sw| &sw.text == text))
        });
        for w in &mut self.words {
            let found = sidecar.and_then(|s| {
                s.words
                    .iter()
                    .enumerate()
                    .find(|(i, sw)| !used[*i] && sw.text == w.text)
                    .map(|(i, sw)| (i, sw.clone()))
            });
            if let Some((i, sw)) = found {
                used[i] = true;
                w.state = sw.state;
                w.combat_last = sw.combat_last;
                continue;
            }
            if start == 0 || self.lenient {
                continue;
            }
            match &w.trigger {
                Trigger::AtTick(t) if *t <= start => w.state = State::Skipped,
                Trigger::After {
                    from, seq, every, ..
                } if !*every
                    && *from < start
                    && !(head_ahead
                        && seq.is_some_and(|q| Some(q) != head.as_ref().map(|h| h.0))) =>
                {
                    bail!(
                        "the word `{}` waits for an event after tick {from}, which is before the save this run resumes from (tick {start}), and the save has no `.waits` file that says what became of it; resume from a save made by a run that had this word, or give it (or the first word of its `@o=` sequence) `@from={start}` or later",
                        w.text
                    )
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// The state to write next to a save made after `tick`.
    #[must_use]
    pub fn sidecar(&self, tick: u64) -> Sidecar {
        Sidecar {
            version: 1,
            tick,
            keyed: self.keyed.clone(),
            floor: self.floor,
            engaged: self.engaged.clone(),
            seen: self.seen.clone(),
            words: self
                .words
                .iter()
                .map(|w| SideWord {
                    text: w.text.clone(),
                    state: w.state.clone(),
                    combat_last: w.combat_last,
                })
                .collect(),
        }
    }

    /// Takes note of the events of one step (the watcher).
    pub fn watch(&mut self, tick: u64, events: &[CoreEvent]) {
        for e in events {
            match e {
                // A script's `NoClicksFor` always runs out: an order refused
                // under it waits for the lock, it is not refused for good
                // (a Shadowlands heartbeat takes it every round of a fight).
                CoreEvent::CommandResult {
                    outcome: CommandOutcome::Rejected(RejectReason::InputLocked(LockKind::NoClicks)),
                    ..
                } => {}
                CoreEvent::CommandResult {
                    outcome: CommandOutcome::Rejected(r),
                    ..
                } => {
                    self.refused_row.0 += 1;
                    self.refused_row.1 = Some(reject_name(r));
                }
                CoreEvent::CommandResult {
                    outcome: CommandOutcome::Accepted { .. },
                    ..
                } => self.refused_row.0 = 0,
                CoreEvent::DialogueStarted {
                    conversation,
                    dialogue,
                    ..
                } => {
                    self.keyed
                        .dialogues
                        .insert(conversation.0, dialogue.to_ascii_lowercase());
                    self.keyed.sent = None;
                    self.seen
                        .push(Seen::Talk(tick, dialogue.to_ascii_lowercase()));
                }
                CoreEvent::DialogueEnded { conversation, .. } => {
                    self.keyed.sent = None;
                    self.seen.push(Seen::ConversationEnd(tick));
                    if let Some(name) = self.keyed.dialogues.get(&conversation.0) {
                        self.seen.push(Seen::ConversationEndOf(tick, name.clone()));
                    }
                }
                CoreEvent::DialogueNodeEntered {
                    conversation, node, ..
                } => {
                    if let Some(name) = self.keyed.dialogues.get(&conversation.0) {
                        self.seen.push(Seen::Node(tick, name.clone(), node.0));
                    }
                }
                CoreEvent::OpenStateChanged {
                    entity, open: true, ..
                } => self.seen.push(Seen::Opened(tick, *entity)),
                CoreEvent::InteractionCompleted { target, .. } => {
                    self.seen.push(Seen::Used(tick, *target));
                }
                CoreEvent::ContainerOpened { container, .. } => {
                    self.seen.push(Seen::ContainerOpened(tick, *container));
                }
                CoreEvent::PartySelectionOpened { .. } => {
                    self.seen.push(Seen::PartySelect(tick));
                }
                CoreEvent::UpgradeScreenOpened { .. } => {
                    self.seen.push(Seen::UpgradeOpened(tick));
                }
                CoreEvent::PartyMemberJoined { .. } => self.seen.push(Seen::Joined(tick)),
                CoreEvent::LockChanged {
                    entity,
                    locked: false,
                    ..
                } => self.seen.push(Seen::Unlocked(*entity)),
                CoreEvent::TargetReached { entity, .. } => {
                    self.seen.push(Seen::Arrived(tick, *entity));
                }
                CoreEvent::ModuleChanged { module, .. } => {
                    self.seen.push(Seen::Module(tick, module.clone()));
                }
                CoreEvent::StoreOpened { .. } => self.seen.push(Seen::StoreOpened(tick)),
                CoreEvent::ExperienceChanged {
                    creature,
                    level_pending: true,
                    ..
                } => self.seen.push(Seen::LevelPending(tick, *creature)),
                CoreEvent::JournalUpdated { quest, state, .. } => {
                    self.seen
                        .push(Seen::Journal(tick, quest.to_ascii_lowercase(), *state));
                }
                CoreEvent::Died { entity, .. } => {
                    self.seen.push(Seen::Died(tick, *entity));
                    self.seen.push(Seen::Combat(tick));
                }
                CoreEvent::AttackResolved { .. }
                | CoreEvent::Damaged { .. }
                | CoreEvent::CombatRoundEnded { .. }
                | CoreEvent::AttackEnded { .. }
                | CoreEvent::InitiativeRolled { .. } => self.seen.push(Seen::Combat(tick)),
                _ => {}
            }
        }
    }

    fn say(&self, line: &str) {
        if self.chatty {
            println!("{line}");
        }
    }

    /// The commands to send before the step of `tick` (the driver).
    pub fn step(&mut self, tick: u64, world: &World) -> Vec<CoreCommand> {
        let seen = std::mem::take(&mut self.seen);
        let start = self.start;
        let mut out = Vec::new();
        if let Some(r) = &mut self.reporter {
            for c in r.script.iter().filter(|c| c.tick == tick) {
                report_command(world, c, &mut r.lines);
            }
        }
        let mut lines: Vec<String> = Vec::new();
        let mut moved = false;
        let mut every_fired: Vec<usize> = Vec::new();
        let any_combat = seen.iter().any(|s| matches!(s, Seen::Combat(_)));
        for i in 0..self.words.len() {
            if matches!(self.words[i].state, State::Fighting { .. }) {
                self.fight_tick(i, tick, world, any_combat, &seen, &mut out, &mut lines);
            }
        }
        // A word that a word before it in the list releases this tick is
        // released in the next pass, so the order of the list does not matter.
        for _pass in 0..4 {
            let mut changed = false;
            // Only a waiting word at the head of the sequence needs its gate worked out.
            let frontier = self
                .words
                .iter()
                .filter(|w| {
                    matches!(
                        w.state,
                        State::Waiting | State::Armed { .. } | State::Fighting { .. }
                    )
                })
                // A standing word in the sequence starts there and holds nobody up.
                .filter(|w| !w.stands())
                .filter_map(|w| match &w.trigger {
                    Trigger::After { seq: Some(s), .. } => Some(*s),
                    _ => None,
                })
                .min();
            for i in 0..self.words.len() {
                if matches!(
                    self.words[i].state,
                    State::Fired(_)
                        | State::Failed { .. }
                        | State::Skipped
                        | State::Fighting { .. }
                ) {
                    continue;
                }
                let behind = matches!(
                    (&self.words[i].state, &self.words[i].trigger, frontier),
                    (State::Waiting, Trigger::After { seq: Some(s), .. }, Some(f)) if *s > f
                );
                if behind {
                    continue;
                }
                // A word behind a seam that fell due this tick is released from the next tick,
                // as in a run that starts from the seam's save.
                let gate = gate_of(&self.words, i, self.floor).filter(|g| *g <= tick);
                let w = &mut self.words[i];
                if let (
                    State::Waiting,
                    Trigger::After {
                        kind,
                        plus,
                        from,
                        timeout,
                        every,
                        upto,
                        atleast,
                        ..
                    },
                    Some(gate_tick),
                ) = (&w.state, &w.trigger.clone(), gate)
                {
                    let from = &(*from).max(gate_tick.saturating_sub(1));
                    let mut anchor: Option<u64> = None;
                    for s in &seen {
                        match (kind, s) {
                            (Kind::ConversationEnd, Seen::ConversationEnd(t)) if *t > *from => {
                                anchor = anchor.or(Some(*t));
                            }
                            (Kind::Module(m), Seen::Module(t, name))
                                if *t > *from && name.eq_ignore_ascii_case(m) =>
                            {
                                anchor = anchor.or(Some(*t));
                            }
                            (Kind::Arrived(who), Seen::Arrived(t, e))
                                if *t > *from && resolve_at(world, who) == Some(*e) =>
                            {
                                anchor = anchor.or(Some(*t));
                            }
                            (Kind::StoreOpened, Seen::StoreOpened(t)) if *t > *from => {
                                anchor = anchor.or(Some(*t));
                            }
                            (Kind::LevelPending(who), Seen::LevelPending(t, e))
                                if *t > *from
                                    && who
                                        .as_ref()
                                        .is_none_or(|w| resolve_at(world, w) == Some(*e)) =>
                            {
                                anchor = anchor.or(Some(*t));
                            }
                            (Kind::Died(who), Seen::Died(t, e))
                                if *t > *from && resolve_at(world, who) == Some(*e) =>
                            {
                                anchor = anchor.or(Some(*t));
                            }
                            (Kind::Journal(q, st), Seen::Journal(t, name, state))
                                if *t > *from && name == q && st.is_none_or(|s| s == *state) =>
                            {
                                anchor = anchor.or(Some(*t));
                            }
                            (Kind::Opened(who), Seen::Opened(t, e))
                            | (Kind::Used(who), Seen::Used(t, e))
                            | (Kind::ContainerOpened(who), Seen::ContainerOpened(t, e))
                                if *t > *from && resolve_at(world, who) == Some(*e) =>
                            {
                                anchor = anchor.or(Some(*t));
                            }
                            (Kind::Talk(name), Seen::Talk(t, d))
                                if *t > *from && name.as_ref().is_none_or(|n| n == d) =>
                            {
                                anchor = anchor.or(Some(*t));
                            }
                            (Kind::ConversationEndOf(n), Seen::ConversationEndOf(t, d))
                                if *t > *from && n == d =>
                            {
                                anchor = anchor.or(Some(*t));
                            }
                            (Kind::Node(n, k), Seen::Node(t, d, m))
                                if *t > *from && n == d && k == m =>
                            {
                                anchor = anchor.or(Some(*t));
                            }
                            (Kind::PartySelect, Seen::PartySelect(t))
                            | (Kind::UpgradeOpened, Seen::UpgradeOpened(t))
                            | (Kind::Joined, Seen::Joined(t))
                                if *t > *from =>
                            {
                                anchor = anchor.or(Some(*t));
                            }
                            (Kind::CombatEnd, Seen::Combat(t)) if *t > *from => {
                                w.combat_last = Some(w.combat_last.map_or(*t, |l| l.max(*t)));
                            }
                            _ => {}
                        }
                    }
                    if matches!(kind, Kind::Prev) {
                        anchor = Some(gate_tick);
                    }
                    // A level already pending when the word is released counts as its event.
                    if let (Kind::LevelPending(who), None) = (kind, anchor)
                        && (!*every || tick.is_multiple_of(EVERY_LOOK))
                        && resolve_at(world, who.as_deref().unwrap_or("role=player"))
                            .is_some_and(|e| world.pending_level(e).is_some())
                    {
                        anchor = Some(tick.saturating_sub(1).max(gate_tick));
                    }
                    // `@upto=N` leaves a higher level pending.
                    if let (Kind::LevelPending(who), Some(n)) = (kind, upto)
                        && resolve_at(world, who.as_deref().unwrap_or("role=player"))
                            .and_then(|e| world.pending_level(e))
                            .is_some_and(|l| l > *n)
                    {
                        anchor = None;
                    }
                    // `@atleast=N` leaves a lower level to the word that takes it.
                    if let (Kind::LevelPending(who), Some(n)) = (kind, atleast)
                        && !resolve_at(world, who.as_deref().unwrap_or("role=player"))
                            .and_then(|e| world.pending_level(e))
                            .is_some_and(|l| l >= *n)
                    {
                        anchor = None;
                    }
                    // Only a party member can take a level: a companion outside the party
                    // (benched, or standing in the module) gains plot experience (ADR-0027
                    // amendment 14) and takes its level once it is back in the party.
                    // A member lying dead cannot level either (`CannotLevelUp(Dead)`): the word
                    // waits until it stands again.
                    if let Kind::LevelPending(who) = kind
                        && !resolve_at(world, who.as_deref().unwrap_or("role=player")).is_some_and(
                            |e| world.control().party().contains(&e) && !world.is_dead(e),
                        )
                    {
                        anchor = None;
                    }
                    // A standing word answers an event once.
                    if every_fired.contains(&i) {
                        anchor = None;
                    }
                    if let (Kind::CombatEnd, Some(l)) = (kind, w.combat_last)
                        && anchor.is_none()
                        && tick.saturating_sub(1) >= l + COMBAT_QUIET
                    {
                        anchor = Some(tick - 1);
                    }
                    if let Some(a) = anchor {
                        w.state = State::Armed {
                            anchor: a,
                            fire_at: a + plus,
                        };
                        changed = true;
                    } else if *timeout > 0 && tick > (*from).max(gate_tick).max(start) + timeout {
                        let reason = format!("no event within {timeout} ticks of tick {from}");
                        lines.push(format!(
                            "LIVE WORD FAILED: {} `{}` at tick {tick}: {reason}",
                            self.words[i].flag, self.words[i].text
                        ));
                        self.words[i].state = State::Failed { tick, reason };
                        changed = true;
                    }
                }
                // Fire.
                let w = &self.words[i];
                let due = match (&w.state, &w.trigger) {
                    (State::Waiting, Trigger::AtTick(t)) => *t == tick,
                    (State::Armed { fire_at, .. }, _) => *fire_at <= tick,
                    _ => false,
                };
                if !due {
                    continue;
                }
                if let Some(mark) = w.mark.clone() {
                    lines.push(format!("{} `{}` at tick {tick}", w.flag, w.text));
                    if matches!(mark, Mark::Seam { .. }) {
                        self.floor = tick + 1;
                        // A standing word that said `@until-seam` ends with the first seam after it.
                        for k in 0..i {
                            if matches!(
                                self.words[k].trigger,
                                Trigger::After {
                                    every: true,
                                    until_seam: true,
                                    ..
                                }
                            ) && matches!(
                                self.words[k].state,
                                State::Waiting | State::Armed { .. }
                            ) {
                                self.words[k].state = State::Fired(tick);
                            }
                        }
                        if self.end_seam.as_deref() == Some(mark.name()) {
                            self.stop = true;
                        }
                    }
                    if !matches!(mark, Mark::Wait) {
                        self.due.push((mark, tick));
                    }
                    self.words[i].state = State::Fired(tick);
                    changed = true;
                    continue;
                }
                if self.fight_spec(i).is_some()
                    || self.patch_spec(i).is_some()
                    || self.loot_spec(i).is_some()
                    || self.outfit_spec(i).is_some()
                    || self.rest_spec(i).is_some()
                {
                    lines.push(format!(
                        "live word: {} `{}` begins its fight at tick {tick}",
                        w.flag, w.text
                    ));
                    self.words[i].state = State::Fighting {
                        started: tick,
                        last_busy: tick,
                        last_order: 0,
                        last_heal: 0,
                        thrown: 0,
                        stunned: 0,
                        last_throw: 0,
                        cast: 0,
                        last_mode: 0,
                        stimmed: 0,
                        shielded: 0,
                    };
                    changed = true;
                    continue;
                }
                match resolve_commands(world, &self.pending, &w.command) {
                    // A one-shot order that a script's `NoClicksFor` blocks
                    // would be refused and lost: it waits for the lock to run
                    // out. Orders the lock does not block (equipping, the
                    // store) go at once; an `AtTick` word cannot wait.
                    Ok(cmds)
                        if matches!(w.state, State::Armed { .. })
                            && cmds.iter().any(|c| {
                                c.class().is_some_and(|k| {
                                    world.control().blocking(k) == Some(LockKind::NoClicks)
                                })
                            }) => {}
                    Ok(cmds) => {
                        lines.push(format!(
                            "live word: {} `{}` sent at tick {tick}",
                            w.flag, w.text
                        ));
                        for cmd in cmds {
                            self.emitted.push((i, tick, cmd.clone()));
                            out.push(cmd);
                        }
                        self.words[i].state = if matches!(
                            self.words[i].trigger,
                            Trigger::After { every: true, .. }
                        ) {
                            every_fired.push(i);
                            State::Waiting
                        } else {
                            State::Fired(tick)
                        };
                        changed = true;
                    }
                    Err(reason) => {
                        lines.push(format!(
                            "LIVE WORD FAILED: {} `{}` at tick {tick}: {reason}",
                            w.flag, w.text
                        ));
                        self.words[i].state = State::Failed { tick, reason };
                        changed = true;
                    }
                }
            }
            moved |= changed;
            if !changed {
                break;
            }
        }
        if self.failed_at.is_none() && lines.iter().any(|l| l.starts_with("LIVE WORD FAILED")) {
            self.failed_at = Some(tick);
        }
        if moved
            || self
                .words
                .iter()
                .any(|w| !w.stands() && matches!(w.state, State::Armed { .. }))
        {
            self.last_progress = tick;
        }
        for l in lines {
            self.say(&l);
        }
        out
    }

    /// The settings of a `fight=` word.
    fn fight_spec(&self, i: usize) -> Option<FightSpec> {
        if let Trigger::After { fight: Some(f), .. } = &self.words[i].trigger {
            return Some(**f);
        }
        let CoreCommand::Attack { target, .. } = &self.words[i].command else {
            return None;
        };
        let word = self.pending.word(*target)?;
        FightSpec::parse(word.trim().strip_prefix("fight=")?)
    }

    /// The settings of a `patch=` word: the percentage and the medpacs to keep.
    fn patch_spec(&self, i: usize) -> Option<(i32, u32, bool)> {
        let CoreCommand::Attack { target, .. } = &self.words[i].command else {
            return None;
        };
        let word = self.pending.word(*target)?;
        let mut parts = word.trim().strip_prefix("patch=")?.split(',');
        let percent = parts.next()?.trim().parse().ok()?;
        let mut keep = 0;
        let mut only_player = false;
        for p in parts {
            if p.trim() == "player=1" {
                only_player = true;
            } else {
                keep = p.trim().strip_prefix("keep=")?.parse().ok()?;
            }
        }
        Some((percent, keep, only_player))
    }

    /// `outfit=act` (true) or `outfit=report` (false).
    fn outfit_spec(&self, i: usize) -> Option<bool> {
        let CoreCommand::Attack { target, .. } = &self.words[i].command else {
            return None;
        };
        match self
            .pending
            .word(*target)?
            .trim()
            .strip_prefix("outfit=")?
            .trim()
        {
            "act" => Some(true),
            "report" => Some(false),
            _ => None,
        }
    }

    /// One tick of an `outfit=` word: once no conversation runs and no hostile is in sight, the
    /// plan is printed and (`act`) its equip commands are sent; the word is then done.
    fn outfit_tick(
        &mut self,
        i: usize,
        tick: u64,
        world: &World,
        act: bool,
        out: &mut Vec<CoreCommand>,
        lines: &mut Vec<String>,
    ) {
        let Some(leader) = world.control().leader().filter(|l| !world.is_dead(*l)) else {
            return;
        };
        if world.dialogue_view().is_some() || !fight_targets(world, leader, 30_000).is_empty() {
            // Never hold the story up: after a short wait the word gives up (the next outfit
            // word catches up), so a conversation that ends meanwhile is not missed by the
            // words after it.
            let started = match self.words[i].state {
                State::Fighting { started, .. } => started,
                _ => tick,
            };
            if tick >= started + OUTFIT_PATIENCE {
                lines.push(format!(
                    "live word: {} `{}` done at tick {tick}: skipped (a conversation or a hostile)",
                    self.words[i].flag, self.words[i].text
                ));
                self.words[i].state = State::Fired(tick);
            }
            return;
        }
        // What a word still waiting sells or equips is the chain's own choice: left alone.
        let reserved: Vec<String> = self
            .words
            .iter()
            .filter(|w| matches!(w.state, State::Waiting))
            .filter_map(|w| match &w.command {
                CoreCommand::Sell { item, .. } | CoreCommand::Equip { item, .. } => {
                    self.pending.item_name(*item)
                }
                _ => None,
            })
            .map(|n| n.split('/').next().unwrap_or(n).to_ascii_lowercase())
            .collect();
        let changes = crate::live_outfit::plan(world, &reserved);
        lines.extend(crate::live_outfit::render(&changes));
        let installs = crate::live_outfit::upgrade_plan(world);
        lines.extend(crate::live_outfit::render_installs(&installs));
        if act {
            for u in &installs {
                self.fight_orders += 1;
                out.push(CoreCommand::InstallUpgrade {
                    actor: leader,
                    host: u.host,
                    slot: u.slot,
                    upgrade: u.upgrade,
                });
            }
            for c in &changes {
                self.fight_orders += 1;
                out.push(CoreCommand::Equip {
                    actor: c.member,
                    item: c.item,
                    slot: c.slot,
                });
            }
        }
        lines.push(format!(
            "live word: {} `{}` done at tick {tick}: {} changes",
            self.words[i].flag,
            self.words[i].text,
            changes.len()
        ));
        self.words[i].state = State::Fired(tick);
    }

    fn loot_spec(&self, i: usize) -> Option<u64> {
        let CoreCommand::Attack { target, .. } = &self.words[i].command else {
            return None;
        };
        let word = self.pending.word(*target)?;
        word.trim()
            .strip_prefix("loot=")?
            .trim()
            .parse::<u64>()
            .ok()
            .map(|m| m * 1000)
    }

    /// One tick of a `loot=` word: the leader goes to each body and container in reach of the
    /// radius that it has not been to, and takes what it holds; the word is done when none is
    /// left. Nothing is looted while a conversation runs or a hostile is in sight.
    fn loot_tick(
        &mut self,
        i: usize,
        tick: u64,
        world: &World,
        radius_mm: u64,
        out: &mut Vec<CoreCommand>,
        lines: &mut Vec<String>,
    ) {
        let State::Fighting {
            started,
            last_order,
            ..
        } = self.words[i].state
        else {
            return;
        };
        let Some(leader) = world.control().leader().filter(|l| !world.is_dead(*l)) else {
            return;
        };
        let text = self.words[i].text.clone();
        let opened_key = format!("{text}#opened");
        let opened = self.engaged.get(&opened_key).cloned().unwrap_or_default();
        let visited = self.engaged.get(&text).cloned().unwrap_or_default();
        let hostile_near = !fight_targets(world, leader, 30_000).is_empty();
        let next = world
            .affordances(leader)
            .into_iter()
            .filter(|a| {
                a.action == Some(cotoroid_protocol::DefaultAction::OpenContainer)
                    && a.unavailable.is_none()
                    && a.locked != Some(true)
                    && a.distance_mm <= radius_mm
                    && !visited.contains(&a.target)
            })
            .min_by_key(|a| (a.distance_mm, a.target));
        let Some(next) = next.filter(|_| tick < started + LOOT_MAX && !hostile_near) else {
            lines.push(format!(
                "live word: {} `{}` done at tick {tick}: {} looted",
                self.words[i].flag,
                self.words[i].text,
                visited.len()
            ));
            self.words[i].state = State::Fired(tick);
            return;
        };
        if world.dialogue_view().is_some()
            || (!world.is_idle(leader) && tick < last_order + LOOT_STEP_MAX)
            || tick < last_order + PATCH_STEP
        {
            return;
        }
        if next.in_range && opened.contains(&next.target) {
            self.engaged.entry(text).or_default().insert(next.target);
            self.fight_orders += 1;
            out.push(CoreCommand::TakeAll {
                actor: leader,
                container: next.target,
            });
        } else {
            let tries = self.engaged.entry(opened_key).or_default();
            if !tries.insert(next.target) {
                // Sent there before and not beside it: not reachable.
                self.engaged.entry(text).or_default().insert(next.target);
            } else {
                self.fight_orders += 1;
                out.push(CoreCommand::Interact {
                    actor: leader,
                    target: next.target,
                    queue: cotoroid_protocol::QueueMode::Replace,
                });
            }
        }
        if let State::Fighting { last_order, .. } = &mut self.words[i].state {
            *last_order = tick;
        }
    }

    /// The percent of a `rest=P` word.
    fn rest_spec(&self, i: usize) -> Option<i32> {
        let CoreCommand::Attack { target, .. } = &self.words[i].command else {
            return None;
        };
        let word = self.pending.word(*target)?;
        word.trim().strip_prefix("rest=")?.trim().parse().ok()
    }

    /// One tick of a `rest=` word: out of a fight, while a member is below P percent, a member who
    /// knows Cure waits for the Force points, takes the lead and casts it. The player leads at the
    /// end. It fails if nobody knows Cure, or when `REST_MAX` runs out.
    fn rest_tick(
        &mut self,
        i: usize,
        tick: u64,
        world: &World,
        percent: i32,
        out: &mut Vec<CoreCommand>,
        lines: &mut Vec<String>,
    ) {
        let State::Fighting {
            started,
            last_order,
            ..
        } = self.words[i].state
        else {
            return;
        };
        let Some(leader) = world.control().leader() else {
            return;
        };
        let party: Vec<EntityId> = world.control().party().to_vec();
        if world.is_dead(leader) {
            // A fall in the fight before left the lead on the body.
            if let Some(m) = party.iter().copied().find(|m| !world.is_dead(*m)) {
                out.push(CoreCommand::SetLeader { actor: m });
            }
            return;
        }
        if world.dialogue_view().is_some() || tick < last_order + PATCH_STEP {
            return;
        }
        let near = fight_targets(world, leader, 30_000);
        if !near.is_empty() {
            // A rest never begins with a hostile in reach: say so rather than
            // wait for ever (a fight word before the rest is the fix).
            if tick >= started.saturating_add(REST_HOSTILE_PATIENCE) {
                let names: Vec<String> = near.iter().map(|e| format!("#{}", e.index)).collect();
                let reason = format!(
                    "the rest cannot begin: hostiles within 30 m of the leader for {} ticks: {}",
                    tick - started,
                    names.join(" ")
                );
                lines.push(format!(
                    "LIVE WORD FAILED: {} `{}` at tick {tick}: {reason}",
                    self.words[i].flag, self.words[i].text
                ));
                self.words[i].state = State::Failed { tick, reason };
            }
            return;
        }
        if !world.is_idle(leader) {
            return;
        }
        let below = |m: &EntityId| !world.is_dead(*m) && below_percent(world, *m, percent);
        // Cure does not heal a droid: a hurt droid uses a repair kit on itself (it takes the
        // lead for it), and one without a kit is left as it is rather than waited on.
        let droid_kit = party
            .iter()
            .copied()
            .filter(|m| below(m) && world.is_droid(*m))
            .find_map(|m| heal_item(world, m).map(|item| (m, item)));
        if let Some((m, item)) = droid_kit {
            out.push(if m == leader {
                CoreCommand::UseItem {
                    actor: m,
                    item,
                    target: m,
                    queue: cotoroid_protocol::QueueMode::Replace,
                }
            } else {
                CoreCommand::SetLeader { actor: m }
            });
            if let State::Fighting { last_order, .. } = &mut self.words[i].state {
                *last_order = tick;
            }
            return;
        }
        let hurt = party.iter().any(|m| below(m) && !world.is_droid(*m));
        let fail = |reason: String, lines: &mut Vec<String>, flag: &str, text: &str| {
            lines.push(format!(
                "LIVE WORD FAILED: {flag} `{text}` at tick {tick}: {reason}"
            ));
            State::Failed { tick, reason }
        };
        if !hurt {
            match world
                .player()
                .filter(|p| *p != leader && !world.is_dead(*p))
            {
                Some(p) => out.push(CoreCommand::SetLeader { actor: p }),
                None => {
                    lines.push(format!(
                        "live word: {} `{}` done at tick {tick}",
                        self.words[i].flag, self.words[i].text
                    ));
                    self.words[i].state = State::Fired(tick);
                    return;
                }
            }
        } else if tick > started + REST_MAX {
            let reason = format!("still hurt after {REST_MAX} ticks");
            let (flag, text) = (self.words[i].flag, self.words[i].text.clone());
            self.words[i].state = fail(reason, lines, flag, &text);
            return;
        } else {
            let knows: Vec<EntityId> = party
                .iter()
                .copied()
                .filter(|m| !world.is_dead(*m) && world.knows_power(*m, POWER_CURE))
                .collect();
            if knows.is_empty() {
                let (flag, text) = (self.words[i].flag, self.words[i].text.clone());
                self.words[i].state =
                    fail("nobody here knows Cure".to_string(), lines, flag, &text);
                return;
            }
            let ready = knows.into_iter().find(|m| {
                let cost = world.power_for(*m, POWER_CURE).map_or(i32::MAX, |r| r.cost);
                world.sheet(*m).is_some_and(|s| s.force_points >= cost)
            });
            match ready {
                Some(m) if m != leader => out.push(CoreCommand::SetLeader { actor: m }),
                Some(m) => out.push(CoreCommand::CastPower {
                    actor: m,
                    power: POWER_CURE,
                    target: m,
                    queue: cotoroid_protocol::QueueMode::Replace,
                }),
                None => {}
            }
        }
        if let State::Fighting { last_order, .. } = &mut self.words[i].state {
            *last_order = tick;
        }
    }

    /// One tick of a `patch=` word.
    #[allow(clippy::too_many_arguments)]
    fn patch_tick(
        &mut self,
        i: usize,
        tick: u64,
        world: &World,
        percent: i32,
        keep: u32,
        only_player: bool,
        out: &mut Vec<CoreCommand>,
        lines: &mut Vec<String>,
    ) {
        let State::Fighting {
            started,
            last_busy,
            last_order,
            last_heal,
            thrown,
            stunned,
            last_throw,
            ..
        } = self.words[i].state
        else {
            return;
        };
        let Some(leader) = world.control().leader() else {
            return;
        };
        let down = world.control().party().iter().any(|m| world.is_dead(*m));
        if world.dialogue_view().is_some()
            || (down && tick < started + PATCH_WAIT_DOWN)
            || tick < last_order + PATCH_STEP
            || !world.is_idle(leader)
        {
            return;
        }
        let packs = |name: &str| -> u32 {
            let mut units = 0;
            for m in world.control().party() {
                for it in world.inventory_view(*m) {
                    if it.tag.eq_ignore_ascii_case(name) {
                        units += it.stack;
                    }
                }
            }
            units
        };
        let medpacs: u32 = MEDPACS.iter().map(|m| packs(m)).sum();
        let want = world.control().party().iter().copied().find_map(|m| {
            if world.is_dead(m) || (only_player && world.player() != Some(m)) {
                return None;
            }
            // (ADR-0030 amendment 10) Only an item the member's body can use:
            // medpacs are not for droids.
            let fits = |name: &str| {
                resolve_item_name(world, name, ItemPlace::Pack(m))
                    .is_some_and(|id| world.use_body_refusal(m, id).is_none())
            };
            let poisoned = world.is_poisoned(m);
            if poisoned && packs(ANTIDOTE) > 0 && fits(ANTIDOTE) {
                return Some((m, ANTIDOTE));
            }
            let hurt = below_percent(world, m, percent);
            if hurt && world.is_droid(m) {
                // A droid uses a repair kit on itself; `keep` counts medpacs only.
                let item = REPAIR_KITS.iter().find(|n| packs(n) > 0 && fits(n))?;
                return Some((m, *item));
            }
            if hurt && medpacs > keep {
                let item = MEDPACS.iter().find(|n| packs(n) > 0 && fits(n))?;
                return Some((m, *item));
            }
            None
        });
        let mut next = State::Fighting {
            started,
            last_busy,
            last_order: tick,
            last_heal,
            thrown,
            stunned,
            last_throw,
            cast: 0,
            last_mode: 0,
            stimmed: 0,
            shielded: 0,
        };
        match want {
            Some((m, _)) if m != leader => {
                self.fight_orders += 1;
                out.push(CoreCommand::SetLeader { actor: m });
            }
            Some((m, name)) => {
                if let Some(item) = resolve_item_name(world, name, ItemPlace::Pack(m)) {
                    self.fight_orders += 1;
                    out.push(CoreCommand::UseItem {
                        actor: m,
                        item,
                        target: m,
                        queue: cotoroid_protocol::QueueMode::Replace,
                    });
                }
            }
            None => {
                if let Some(p) = world.player()
                    && p != leader
                    && !world.is_dead(p)
                {
                    self.fight_orders += 1;
                    out.push(CoreCommand::SetLeader { actor: p });
                }
                lines.push(format!(
                    "live word: {} `{}` done at tick {tick}",
                    self.words[i].flag, self.words[i].text
                ));
                next = State::Fired(tick);
            }
        }
        self.words[i].state = next;
    }

    /// One tick of a `fight=` word.
    #[allow(clippy::too_many_arguments)]
    fn fight_tick(
        &mut self,
        i: usize,
        tick: u64,
        world: &World,
        any_combat: bool,
        seen: &[Seen],
        out: &mut Vec<CoreCommand>,
        lines: &mut Vec<String>,
    ) {
        if let Some((percent, keep, only_player)) = self.patch_spec(i) {
            self.patch_tick(i, tick, world, percent, keep, only_player, out, lines);
            return;
        }
        if let Some(percent) = self.rest_spec(i) {
            self.rest_tick(i, tick, world, percent, out, lines);
            return;
        }
        if let Some(radius) = self.loot_spec(i) {
            self.loot_tick(i, tick, world, radius, out, lines);
            return;
        }
        if let Some(act) = self.outfit_spec(i) {
            self.outfit_tick(i, tick, world, act, out, lines);
            return;
        }
        let Some(spec) = self.fight_spec(i) else {
            return;
        };
        let goal = matches!(self.words[i].trigger, Trigger::After { fight: Some(_), .. });
        let until = match &self.words[i].trigger {
            Trigger::After { until, .. } => until.clone(),
            Trigger::AtTick(_) => None,
        };
        let mut command = self.words[i].command.clone();
        let raw_actor = match &command {
            CoreCommand::Attack { actor, .. } => *actor,
            _ => entity_slots(&mut command).first().map_or_else(
                || world.control().leader().unwrap_or(EntityId::new(0, 0)),
                |e| **e,
            ),
        };
        let queue = cotoroid_protocol::QueueMode::Replace;
        // The actor of a goal is the leader: only a leader takes orders.
        let actor = if goal {
            world.control().leader()
        } else if is_placeholder(raw_actor) {
            self.pending
                .word(raw_actor)
                .and_then(|w| resolve_at(world, w))
        } else {
            Some(raw_actor)
        };
        if goal {
            let resolved = resolve_command(world, &self.pending, &self.words[i].command).ok();
            // An object used up by its use (a pickup) has no name any more.
            let gone =
                resolved.is_none() && matches!(self.words[i].command, CoreCommand::Interact { .. });
            let done = gone
                || seen.iter().any(|s| match (s, &resolved) {
                    (Seen::Module(..), _) => true,
                    (Seen::ConversationEndOf(_, d), _) if until.as_ref() == Some(d) => true,
                    _ if spec.go => false,
                    (
                        Seen::Used(_, e) | Seen::Opened(_, e),
                        Some(CoreCommand::Interact { target, .. }),
                    )
                    | (
                        Seen::Unlocked(e),
                        Some(
                            CoreCommand::UseSkill { target, .. }
                            | CoreCommand::Security { target, .. }
                            | CoreCommand::AttachMine { target, .. }
                            | CoreCommand::Bash { target, .. },
                        ),
                    )
                    // A bashed door breaks open.
                    | (
                        Seen::Used(_, e) | Seen::Opened(_, e),
                        Some(CoreCommand::Bash { target, .. }),
                    ) => e == target,
                    (Seen::Arrived(_, e), Some(CoreCommand::MoveIntent { .. })) => {
                        Some(*e) == actor
                    }
                    _ => false,
                });
            if done {
                lines.push(format!(
                    "live word: {} `{}` done at tick {tick}",
                    self.words[i].flag, self.words[i].text
                ));
                // The event that ends the goal counts for the next word too.
                self.words[i].state = State::Fired(tick.saturating_sub(1));
                return;
            }
        }
        let State::Fighting {
            mut started,
            mut last_busy,
            mut last_order,
            mut last_heal,
            mut thrown,
            mut stunned,
            mut last_throw,
            mut cast,
            mut last_mode,
            mut stimmed,
            mut shielded,
        } = self.words[i].state
        else {
            return;
        };
        let mut targets = actor.map_or_else(Vec::new, |a| {
            let own = fight_targets(world, a, spec.radius_mm);
            if !spec.assist {
                return own;
            }
            // `assist=1`: a member under fire out of the lead's reach, the lead takes the
            // members' foes when it has none of its own.
            let others = world
                .control()
                .party()
                .iter()
                .filter(|m| **m != a && !world.is_dead(**m))
                .map(|m| fight_targets(world, *m, spec.radius_mm))
                .collect::<Vec<_>>();
            with_party_foes(own, others)
        });
        if let Some(prefix) = spec.ignore_prefix() {
            targets.retain(|t| !crate::live_names::has_tag_prefix(world, *t, prefix));
        }
        if spec.weak {
            // Stable: equal hit points keep the nearest first.
            weakest_first(&mut targets, |t| world.sheet(t).map(|s| s.hit_points));
        } else if spec.strong {
            strongest_first(&mut targets, |t| world.sheet(t).map(|s| s.hit_points));
        }
        if let Some(tag) = spec.focus_tag() {
            // `focus=!TAG`: that tag last (a boss that cannot fall until its guards do).
            match tag.strip_prefix('!') {
                Some(last) => focus_first(&mut targets, |t| !has_tag(world, t, last)),
                None => focus_first(&mut targets, |t| has_tag(world, t, tag)),
            }
        }
        if (any_combat && !spec.seen) || !targets.is_empty() || world.dialogue_view().is_some() {
            last_busy = tick;
        }
        if !goal {
            let text = self.words[i].text.clone();
            self.engaged
                .entry(text)
                .or_default()
                .extend(targets.iter().copied());
        }
        if !goal && tick > last_busy + spec.quiet {
            let left = self.left_standing(i, world);
            if left.len() <= spec.left as usize {
                let note = if left.is_empty() {
                    String::new()
                } else {
                    format!(", leaving {}", left.join(", "))
                };
                lines.push(format!(
                    "live word: {} `{}` ended its fight at tick {tick}{note}",
                    self.words[i].flag, self.words[i].text
                ));
                self.words[i].state = State::Fired(tick);
            } else {
                let reason = format!("the fight went quiet with {} standing", left.join(", "));
                lines.push(format!(
                    "LIVE WORD FAILED: {} `{}` at tick {tick}: {reason}",
                    self.words[i].flag, self.words[i].text
                ));
                self.words[i].state = State::Failed { tick, reason };
            }
            return;
        }
        if !goal && spec.flee > 0 && !targets.is_empty() && world.dialogue_view().is_none() {
            let (hp, max) = world
                .control()
                .party()
                .iter()
                .filter_map(|m| Some((world.sheet(*m)?.hit_points, world.max_vitality(*m)?.0)))
                .fold((0, 0), |(h, x), (hp, max)| (h + hp.max(0), x + max));
            if hp * 100 < i32::from(spec.flee) * max {
                lines.push(format!(
                    "live word: {} `{}` breaks off its fight at tick {tick} with the party at {hp} of {max} hit points",
                    self.words[i].flag, self.words[i].text
                ));
                self.words[i].state = State::Fired(tick);
                return;
            }
        }
        // A conversation on the way is not the fight lasting.
        if world.dialogue_view().is_some() {
            started += 1;
            self.refused_row.0 = 0;
        }
        if ((goal && targets.is_empty()) || spec.mode.is_some())
            && self.refused_row.0 >= GOAL_REFUSED_LIMIT
        {
            let reason = format!(
                "its order was refused {} times in a row: {}",
                self.refused_row.0,
                self.refused_row.1.as_deref().unwrap_or("unknown")
            );
            self.refused_row.0 = 0;
            lines.push(format!(
                "LIVE WORD FAILED: {} `{}` at tick {tick}: {reason}",
                self.words[i].flag, self.words[i].text
            ));
            self.words[i].state = State::Failed { tick, reason };
            return;
        }
        if tick > started + spec.max {
            let reason = format!("the fight lasted over {} ticks", spec.max);
            lines.push(format!(
                "LIVE WORD FAILED: {} `{}` at tick {tick}: {reason}",
                self.words[i].flag, self.words[i].text
            ));
            self.words[i].state = State::Failed { tick, reason };
            return;
        }
        let mut skipped: Vec<(EntityId, i32, EntityId)> = Vec::new();
        if let (Some(a), None) = (actor, world.dialogue_view())
            && !world.control().party().is_empty()
            && world.control().leader() == Some(a)
        {
            let hurt = below_percent(world, a, spec.heal);
            // Poison first: it takes more than a medpac gives while it lasts.
            // (ADR-0030 amendment 10) Only items the actor's body can use.
            let fits = |id: &ItemId| world.use_body_refusal(a, *id).is_none();
            let antidote = world
                .is_poisoned(a)
                .then(|| resolve_item_name(world, ANTIDOTE, ItemPlace::Pack(a)))
                .flatten()
                .filter(fits);
            let hurt = hurt || antidote.is_some();
            // A medpac, or a repair kit when the actor is a droid.
            let medpac = antidote.or_else(|| fight_heal_item(world, a, spec.keep, spec.lskeep));
            let throwing = if spec.auto {
                tick < self.busy_until.get(&a).copied().unwrap_or(0)
            } else {
                tick < last_throw + FIGHT_THROW_TAKES
            };
            let grenade = (thrown < spec.frags && !throwing)
                .then(|| {
                    let item = GRENADES
                        .iter()
                        .filter(|m| !spec.fire || **m == FIRE_GRENADE)
                        .find_map(|m| resolve_item_name(world, m, ItemPlace::Pack(a)))?;
                    let t = if spec.aside {
                        targets.first().copied()?
                    } else {
                        grenade_target(world, &targets, spec.close, spec.finish)?
                    };
                    Some((item, t))
                })
                .flatten()
                .filter(|(item, t)| !act_wasted(world, &spec, a, *t, *item));
            // A stun or ion grenade goes at a target clear of the party; with `aside=1` one
            // already in melee takes it at a floor point beside it that spares the party. A
            // target already held (stunned, paralysed and the like) is not thrown at again.
            let free: Vec<EntityId> = targets
                .iter()
                .copied()
                .filter(|t| !held(world, *t))
                .collect();
            let stun = (stunned < spec.stun && !throwing)
                .then(|| {
                    let item = resolve_item_name(world, STUN, ItemPlace::Pack(a))?;
                    if let Some(t) = strongest_clear(world, &free) {
                        return Some((item, t, None));
                    }
                    spec.aside
                        .then(|| strongest_beside(world, a, &free))
                        .flatten()
                        .map(|(t, p)| (item, t, Some(p)))
                })
                .flatten()
                .filter(|(item, t, _)| !act_wasted(world, &spec, a, *t, *item));
            let ion = (stunned < spec.ion && !throwing)
                .then(|| {
                    let item = resolve_item_name(world, ION, ItemPlace::Pack(a))?;
                    let droids: Vec<EntityId> = free
                        .iter()
                        .copied()
                        .filter(|t| world.sheet(*t).is_some_and(|s| s.race == RACE_DROID))
                        .collect();
                    if let Some(t) = droids.iter().copied().find(|t| {
                        world
                            .entity_position(*t)
                            .is_some_and(|p| clear_of_party(world, p))
                    }) {
                        return Some((item, t, None));
                    }
                    spec.aside
                        .then(|| strongest_beside(world, a, &droids))
                        .flatten()
                        .map(|(t, p)| (item, t, Some(p)))
                })
                .flatten()
                .filter(|(item, t, _)| !act_wasted(world, &spec, a, *t, *item));
            // A shield first (the leader's, else another member's, who takes the lead), then
            // stims, while there is something to fight.
            let shield_of = |m: EntityId| {
                (!world.is_dead(m) && !has_shield_on(world, m))
                    .then(|| {
                        SHIELDS
                            .iter()
                            .find_map(|n| resolve_item_name(world, n, ItemPlace::Worn(m)))
                    })
                    .flatten()
            };
            let shield_lead = (!throwing
                && !targets.is_empty()
                && shielded < u32::from(spec.shield)
                && shield_of(a).is_none())
            .then(|| {
                world
                    .control()
                    .party()
                    .iter()
                    .copied()
                    .find(|m| *m != a && shield_of(*m).is_some())
            })
            .flatten();
            // A stim or a shield is a free item too: it waits for nothing in the air.
            let boost = (!targets.is_empty())
                .then(|| {
                    let shield = (shielded < u32::from(spec.shield))
                        .then(|| shield_of(a))
                        .flatten()
                        .map(|item| (item, true));
                    shield.or_else(|| {
                        (stimmed < u32::from(spec.stims)
                            && party_units(world, &STIMS) > u32::from(spec.stimkeep))
                        .then(|| {
                            STIMS
                                .iter()
                                .find_map(|m| resolve_item_name(world, m, ItemPlace::Pack(a)))
                        })
                        .flatten()
                        .map(|item| (item, false))
                    })
                })
                .flatten();
            // (ADR-0047 section 2) Medpacs, antidotes, stims and shields are free items: one a
            // round for each member, taking effect at once and leaving the attack or power that
            // is running untouched. A healing item heals its user, so each member heals itself.
            let mut used_free = false;
            if free_item_ready(world, a) {
                let free = if let (true, Some(item), true) = (
                    hurt,
                    medpac,
                    world.in_combat(a) || tick >= last_heal + FIGHT_HEAL_EVERY,
                ) {
                    last_heal = tick;
                    Some(item)
                } else if let Some((item, is_shield)) =
                    boost.filter(|_| shield_lead.is_none() || boost.is_some_and(|(_, sh)| sh))
                {
                    if is_shield {
                        shielded += 1;
                    } else {
                        stimmed += 1;
                    }
                    Some(item)
                } else {
                    None
                };
                if let Some(item) = free {
                    used_free = true;
                    self.fight_orders += 1;
                    out.push(CoreCommand::UseItem {
                        actor: a,
                        item,
                        target: a,
                        queue: cotoroid_protocol::QueueMode::Free,
                    });
                }
            }
            // A hurt member with its free item unspent takes the lead to heal, also while a throw
            // is in the air: a leader switch does not touch the throw.
            // (`power=auto`) Every member casts on its own clock: the pick may be a member other
            // than a busy leader, who then hands over the lead.
            let auto_pick = (spec.auto
                && !targets.is_empty()
                && spec.casts.is_none_or(|n| cast < n)
                && !(spec.first && (ion.is_some() || stun.is_some() || grenade.is_some())))
            .then(|| {
                let ready = |m: EntityId| tick >= self.busy_until.get(&m).copied().unwrap_or(0);
                let heal_ok = tick >= self.power_heal_at + AUTO_HEAL_GAP;
                fight_power_auto(world, &spec, a, &targets, &ready, heal_ok, &mut skipped)
            })
            .flatten();
            // (`COTOROID_FIGHT_TRACE=1`) Once a second: what the `power=auto` picker saw.
            if spec.auto
                && tick.is_multiple_of(60)
                && std::env::var_os("COTOROID_FIGHT_TRACE").is_some()
            {
                let members: Vec<String> = world
                    .control()
                    .party()
                    .iter()
                    .map(|m| {
                        let (hp, max) = world.max_vitality(*m).map_or((0, 0), |v| {
                            (world.sheet(*m).map_or(0, |s| s.hit_points), v.0)
                        });
                        format!(
                            "#{} hp {hp}/{max} fp {} busy {} foes {}",
                            m.index,
                            world.sheet(*m).map_or(0, |s| s.force_points),
                            self.busy_until
                                .get(m)
                                .copied()
                                .unwrap_or(0)
                                .saturating_sub(tick),
                            fight_targets(world, *m, spec.radius_mm).len()
                        )
                    })
                    .collect();
                eprintln!(
                    "fight-trace {tick}: lead #{} targets {} throwing {throwing} used_free {used_free} pick {:?} | {}",
                    a.index,
                    targets.len(),
                    auto_pick.map(|(m, r, t)| (m.index, r, t.index)),
                    members.join(" | ")
                );
            }
            let team_heal = (spec.team
                && !used_free
                && (world.in_combat(a) || tick >= last_heal + FIGHT_HEAL_EVERY))
                .then(|| {
                    world.control().party().iter().copied().find(|m| {
                        *m != a
                            && !world.is_dead(*m)
                            && below_percent(world, *m, spec.heal)
                            && free_item_ready(world, *m)
                            && fight_heal_item(world, *m, spec.keep, spec.lskeep).is_some()
                    })
                })
                .flatten();
            if let Some(m) = team_heal {
                // Only a leader acts: the medpac comes on the next tick, as the leader's.
                self.fight_orders += 1;
                out.push(CoreCommand::SetLeader { actor: m });
            } else if throwing && !auto_pick.is_some_and(|(m, ..)| m != a) {
                // The power or throw in the air is not replaced. (`power=auto`) Another member
                // with a power ready takes the lead meanwhile: the player's order stays on the
                // member who leaves the lead (ADR-0022 amendment 31), so all cast at once.
            } else if let Some(home) = (spec.auto && !used_free && auto_pick.is_none())
                .then(|| world.player())
                .flatten()
                .filter(|h| *h != a && !world.is_dead(*h))
            {
                // (`power=auto`) A member who took the lead to cast hands it back once no member
                // has a power to cast: the fight's own orders (targets, stims, shields) are the
                // player's.
                self.fight_orders += 1;
                out.push(CoreCommand::SetLeader { actor: home });
            } else if let Some(m) =
                shield_lead.filter(|_| !used_free && !boost.is_some_and(|(_, sh)| sh))
            {
                // Only a leader acts: the shield comes on the next tick, as the leader's.
                self.fight_orders += 1;
                out.push(CoreCommand::SetLeader { actor: m });
            } else if let Some((m, row, t)) = if spec.auto {
                auto_pick
            } else {
                (spec.casts.is_none_or(|n| cast < n)
                    && !(spec.first && (ion.is_some() || stun.is_some() || grenade.is_some())))
                .then(|| fight_power(world, &spec, a, &targets, &mut skipped))
                .flatten()
                .filter(|_| !targets.is_empty())
            } {
                self.fight_orders += 1;
                if world.power_for(m, row).is_some_and(|p| p.hostile) {
                    self.hint_report(i, world, m, t, HintAttack::Power { power: row }, lines);
                }
                if m == a {
                    cast += 1;
                    last_throw = tick;
                    if spec.auto {
                        let takes = world.power_for(a, row).map_or(FIGHT_THROW_TAKES, |p| {
                            (p.conjure_ticks + p.cast_ticks + p.catch_ticks).max(AUTO_CAST_MIN)
                                + AUTO_CAST_SLACK
                        });
                        self.busy_until.insert(a, tick + takes);
                        if HEAL_POWERS.contains(&row) {
                            self.power_heal_at = tick;
                        }
                    }
                    out.push(CoreCommand::CastPower {
                        actor: a,
                        power: row,
                        target: t,
                        queue,
                    });
                } else {
                    // Only a leader acts: the cast comes on the next tick.
                    out.push(CoreCommand::SetLeader { actor: m });
                }
            } else if let Some((item, t, beside)) = ion.or(stun) {
                stunned += 1;
                last_throw = tick;
                self.busy_until.insert(a, tick + FIGHT_THROW_TAKES);
                self.fight_orders += 1;
                self.hint_report(i, world, a, t, HintAttack::Item { item }, lines);
                out.push(match beside {
                    Some(point) => CoreCommand::UseItemAt {
                        actor: a,
                        item,
                        point,
                        queue,
                    },
                    None => CoreCommand::UseItem {
                        actor: a,
                        item,
                        target: t,
                        queue,
                    },
                });
            } else if let Some((item, point)) = grenade
                .filter(|_| spec.aside)
                .and_then(|(item, t)| Some((item, aside_point(world, a, t)?)))
            {
                // Beside the target, so that the blast misses the party.
                thrown += 1;
                last_throw = tick;
                self.busy_until.insert(a, tick + FIGHT_THROW_TAKES);
                self.fight_orders += 1;
                if let Some((_, t)) = grenade {
                    self.hint_report(i, world, a, t, HintAttack::Item { item }, lines);
                }
                out.push(CoreCommand::UseItemAt {
                    actor: a,
                    item,
                    point,
                    queue,
                });
            } else if let Some((item, t)) = grenade.and_then(|(item, t)| {
                // Nothing to throw beside: a target clear of the party takes it directly.
                if spec.aside {
                    Some((item, grenade_target(world, &targets, false, spec.finish)?))
                } else {
                    Some((item, t))
                }
            }) {
                thrown += 1;
                last_throw = tick;
                self.busy_until.insert(a, tick + FIGHT_THROW_TAKES);
                self.fight_orders += 1;
                self.hint_report(i, world, a, t, HintAttack::Item { item }, lines);
                out.push(CoreCommand::UseItem {
                    actor: a,
                    item,
                    target: t,
                    queue,
                });
            } else if (world.is_idle(a)
                || world
                    .attempted_attack_target(a)
                    .is_some_and(|t| world.is_dead(t))
                || (goal && !targets.is_empty() && world.attempted_attack_target(a).is_none()))
                && tick >= last_order + FIGHT_ORDER_EVERY
                && let Some(t) = targets.first()
            {
                last_order = tick;
                self.fight_orders += 1;
                let attack = HintAttack::Weapon { mode: spec.mode };
                self.hint_report(i, world, a, *t, attack, lines);
                let mut t = *t;
                let mut mode = spec.mode;
                if spec.hints == HintMode::Act {
                    let first = world.attack_effectiveness(a, t, attack).ok();
                    let others: Vec<(EntityId, HintVerdict)> = targets
                        .iter()
                        .skip(1)
                        .filter_map(|o| {
                            Some((*o, world.attack_effectiveness(a, *o, attack).ok()?.verdict))
                        })
                        .collect();
                    match weapon_choice(first.as_ref(), &others) {
                        WeaponChoice::Keep => {}
                        WeaponChoice::Equip(item) => {
                            // The order of an `--equip` word; the old weapon's mode may not fit
                            // the new one, so this round is a plain attack.
                            let did = format!("equipped {item:?}");
                            self.hint_act(i, a, t, "weapon", &did, lines);
                            out.push(CoreCommand::Equip {
                                actor: a,
                                item,
                                slot: cotoroid_core::items::slots::RIGHT_WEAPON,
                            });
                            mode = None;
                        }
                        WeaponChoice::Retarget(o) => {
                            let did = format!("aimed at {o:?} instead");
                            self.hint_act(i, a, t, "weapon", &did, lines);
                            t = o;
                        }
                    }
                }
                out.push(match mode {
                    Some(mode) => CoreCommand::ModeAttack {
                        actor: a,
                        target: t,
                        mode,
                        queue,
                    },
                    None => CoreCommand::Attack {
                        actor: a,
                        target: t,
                        queue,
                    },
                });
            } else if let (Some(mode), Some(t)) = (spec.mode, targets.first())
                && tick >= last_mode + FIGHT_MODE_EVERY
                && world.attempted_attack_target(a) == Some(*t)
                && !world.is_dead(*t)
            {
                // A mode lasts a round: the next round's comes as an order, as a player's click.
                last_mode = tick;
                self.fight_orders += 1;
                out.push(CoreCommand::ModeAttack {
                    actor: a,
                    target: *t,
                    mode,
                    queue: cotoroid_protocol::QueueMode::Order,
                });
            } else if goal
                && targets.is_empty()
                && world.is_idle(a)
                && tick >= last_order + FIGHT_ORDER_EVERY
                && let Ok(mut c) = resolve_command(world, &self.pending, &self.words[i].command)
            {
                last_order = tick;
                self.fight_orders += 1;
                if let Some(p) = world.player()
                    && p != a
                    && !world.is_dead(p)
                    && matches!(
                        c,
                        CoreCommand::Interact { .. } | CoreCommand::MoveIntent { .. }
                    )
                {
                    // A fall handed the lead on: the player takes it back to carry on.
                    out.push(CoreCommand::SetLeader { actor: p });
                } else {
                    // Whoever leads carries the order out.
                    if matches!(
                        c,
                        CoreCommand::Interact { .. } | CoreCommand::MoveIntent { .. }
                    ) && let Some(slot) = entity_slots(&mut c).into_iter().next()
                    {
                        *slot = a;
                    }
                    out.push(c);
                }
            }
        }
        for (m, row, t) in skipped {
            self.hint_act(
                i,
                m,
                t,
                &format!("power {row}"),
                "skipped, wasted there",
                lines,
            );
        }
        self.words[i].state = State::Fighting {
            started,
            last_busy,
            last_order,
            last_heal,
            thrown,
            stunned,
            last_throw,
            cast,
            last_mode,
            stimmed,
            shielded,
        };
    }

    /// The hinter's word on `attack` of `member` at `target`, once per fight word: a `HINT:` line
    /// and a count when it is not a full hit. Orders nothing; a refusal says nothing.
    fn hint_report(
        &mut self,
        i: usize,
        world: &World,
        member: EntityId,
        target: EntityId,
        attack: HintAttack,
        lines: &mut Vec<String>,
    ) {
        let Ok(view) = world.attack_effectiveness(member, target, attack) else {
            return;
        };
        if view.verdict == HintVerdict::Full {
            return;
        }
        if self
            .hinted
            .insert((i, member, target, format!("{attack:?}")))
        {
            self.hints += 1;
            lines.push(hint_line(&view));
        }
    }

    /// A `HINT ACT:` line, once per fight word and (member, target, what, did).
    fn hint_act(
        &mut self,
        i: usize,
        member: EntityId,
        target: EntityId,
        what: &str,
        did: &str,
        lines: &mut Vec<String>,
    ) {
        if self
            .hinted
            .insert((i, member, target, format!("act {what} {did}")))
        {
            lines.push(format!("HINT ACT: {member:?} {what} vs {target:?}: {did}"));
        }
    }

    /// What a fight word fought and did not finish: those of its targets still alive and still
    /// hostile to the party, or the party itself when all of it has fallen.
    fn left_standing(&self, i: usize, world: &World) -> Vec<String> {
        let Some(leader) = world.control().leader().filter(|l| !world.is_dead(*l)) else {
            return vec!["nobody of the party".to_owned()];
        };
        let mut left = Vec::new();
        let engaged = self.engaged.get(&self.words[i].text);
        for e in engaged.into_iter().flatten() {
            if !world.is_dead(*e) && world.validate_attack(leader, *e).is_ok() {
                let hp = world.sheet(*e).map_or(String::new(), |s| {
                    format!(
                        " {}/{}",
                        s.hit_points,
                        world.max_vitality(*e).map_or(s.max_hit_points, |v| v.0)
                    )
                });
                left.push(format!("#{}{hp}", e.index));
            }
        }
        left
    }

    /// Words that never fired, by text.
    #[must_use]
    pub fn never_fired(&self) -> Vec<&Word> {
        self.words
            .iter()
            .filter(|w| {
                matches!(
                    w.state,
                    State::Waiting | State::Armed { .. } | State::Fighting { .. }
                )
            })
            .filter(|w| !matches!(w.trigger, Trigger::After { every: true, .. }))
            .collect()
    }

    /// The `--choose` rules that never answered a prompt.
    #[must_use]
    pub fn unused_rules(&self) -> Vec<String> {
        self.rules
            .iter()
            .map(ChooseRule::key)
            .chain(self.skips.iter().map(|d| format!("{d}:skip")))
            .filter(|k| !self.keyed.used.contains(k) && !self.foreign.contains(k))
            .collect()
    }

    /// Words that failed.
    #[must_use]
    pub fn failed(&self) -> Vec<&Word> {
        self.words
            .iter()
            .filter(|w| matches!(w.state, State::Failed { .. }))
            .collect()
    }
}

/// Medpacs, the best first (a `fight=` word's `heal`): life support packs, advanced medpacs,
/// medpacs. Content has two templates each of the first two kinds (`03`/`07`, `02`/`06`); `04`
/// is the antidote kit and `05` has no use.
const MEDPACS: [&str; 5] = [
    "g_i_medeqpmnt07",
    "g_i_medeqpmnt03",
    "g_i_medeqpmnt06",
    "g_i_medeqpmnt02",
    "g_i_medeqpmnt01",
];
/// Droid repair kits, the best first: a droid's medpac, used by the droid on itself (ADR-0030
/// amendment 10).
const REPAIR_KITS: [&str; 3] = ["g_i_drdrepeqp003", "g_i_drdrepeqp002", "g_i_drdrepeqp001"];

/// Whether `m` has fewer than `percent` per cent of its maximum hit points: the derived maximum
/// (Toughness and the like included), the one healing stops at, not the stored base.
fn below_percent(world: &World, m: EntityId, percent: i32) -> bool {
    match (world.sheet(m), world.max_vitality(m)) {
        (Some(s), Some((max, _))) => s.hit_points * 100 < percent * max,
        _ => false,
    }
}

/// Whether `m` may use a free item now (ADR-0047 section 2): always out of combat, once a round
/// in it.
fn free_item_ready(world: &World, m: EntityId) -> bool {
    world
        .combat_status_view()
        .iter()
        .find(|v| v.member == m)
        .is_none_or(|v| v.next_free_item.is_none())
}

/// Life support packs: the first two of [`MEDPACS`].
const LIFE_SUPPORT: [&str; 2] = ["g_i_medeqpmnt07", "g_i_medeqpmnt03"];

/// The best healing item `m` can use on itself from the party's packs: a repair kit for a droid,
/// else a medpac; only one its body can use.
fn heal_item(world: &World, m: EntityId) -> Option<ItemId> {
    heal_item_from(world, m, false)
}

/// As [`heal_item`]; `skip_life_support` passes over life support packs (`lskeep=`).
fn heal_item_from(world: &World, m: EntityId, skip_life_support: bool) -> Option<ItemId> {
    let names: &[&str] = if world.is_droid(m) {
        &REPAIR_KITS
    } else if skip_life_support {
        &MEDPACS[LIFE_SUPPORT.len()..]
    } else {
        &MEDPACS
    };
    names.iter().find_map(|n| {
        resolve_item_name(world, n, ItemPlace::Pack(m))
            .filter(|id| world.use_body_refusal(m, *id).is_none())
    })
}
/// The units of the items tagged `names` in the party's packs.
fn party_units(world: &World, names: &[&str]) -> u32 {
    let mut units = 0;
    for m in world.control().party() {
        for it in world.inventory_view(*m) {
            if names.iter().any(|n| it.tag.eq_ignore_ascii_case(n)) {
                units += it.stack;
            }
        }
    }
    units
}

/// The healing item of a `fight=` word for `m`: as [`heal_item`], but a medpac only while the
/// party holds more than `keep` of them (`keep=N`), and a life support pack only while it
/// holds more than `lskeep` of those (`lskeep=N`); a droid's repair kits are not counted.
fn fight_heal_item(world: &World, m: EntityId, keep: u16, lskeep: u16) -> Option<ItemId> {
    if world.is_droid(m) {
        return heal_item(world, m);
    }
    if party_units(world, &MEDPACS) <= u32::from(keep) {
        return None;
    }
    heal_item_from(
        world,
        m,
        party_units(world, &LIFE_SUPPORT) <= u32::from(lskeep),
    )
}

/// Stims a `fight=` word's `stims` takes, best first: battle stims, then adrenals.
const STIMS: [&str; 9] = [
    "g_i_cmbtshot003",
    "g_i_cmbtshot002",
    "g_i_cmbtshot001",
    "g_i_adrnaline006",
    "g_i_adrnaline005",
    "g_i_adrnaline004",
    "g_i_adrnaline003",
    "g_i_adrnaline002",
    "g_i_adrnaline001",
];
/// Energy shields a `fight=` word's `shield=1` switches on when worn.
const SHIELDS: [&str; 9] = [
    "g_i_frarmbnds09",
    "g_i_frarmbnds08",
    "g_i_frarmbnds07",
    "g_i_frarmbnds06",
    "g_i_frarmbnds05",
    "g_i_frarmbnds04",
    "g_i_frarmbnds03",
    "g_i_frarmbnds02",
    "g_i_frarmbnds01",
];
/// The antidote kit.
const ANTIDOTE: &str = "g_i_medeqpmnt04";
/// How long a `rest=` word waits for Force points.
const REST_MAX: u64 = 200_000;
/// `spells.2da` row of Cure: the party heals itself out of a fight for nothing but time.
const POWER_CURE: i32 = 10;
/// Healing powers a `power=` list casts only while a member is below `heal=` (Cure, Heal).
const HEAL_POWERS: [i32; 2] = [POWER_CURE, 28];
/// How long an `outfit=` word waits for a conversation to end or a hostile to leave.
const OUTFIT_PATIENCE: u64 = 300;

/// How long a `loot=` word goes on.
const LOOT_MAX: u64 = 12_000;
/// Ticks a container is waited for before the next order goes anyway.
const LOOT_STEP_MAX: u64 = 900;
/// How long a `patch=` word waits for a downed member to get up.
const PATCH_WAIT_DOWN: u64 = 900;
/// Ticks between two steps of a `patch=` word.
const PATCH_STEP: u64 = 30;

/// How long a `rest=` word waits for hostiles in reach to go before it fails: 60 s.
const REST_HOSTILE_PATIENCE: u64 = 3600;
/// How long a grenade takes from the order to the blast.
const FIGHT_THROW_TAKES: u64 = 220;
/// The grenade a `fight=` word with `fire=1` throws.
const FIRE_GRENADE: &str = "g_w_firegren001";
/// Grenades a `fight=` word's `frags` throws, in this order.
const GRENADES: [&str; 6] = [
    "g_w_fraggren01",
    "g_w_firegren001",
    "g_w_sonicgren01",
    "g_w_thermldet01",
    "g_w_cryobgren01",
    "g_w_cryobgren001",
];
/// A `fight=` word's stun grenade.
const STUN: &str = "g_w_stungren01";
/// A `fight=` word's ion grenade.
const ION: &str = "g_w_iongren01";
/// `racialtypes.2da`: droid.
const RACE_DROID: i32 = 5;
/// No grenade lands closer than this to a party member.
const GRENADE_CLEAR_MM: i64 = 5_000;
/// A member with these hit points or fewer is not risked in a close blast.
const CLOSE_BLAST_HP: i32 = 22;
/// Creatures this close together share a blast.
const GRENADE_BLAST_MM: i64 = 4_000;
/// An `aside` grenade waits until its target is this close to a member of the party.
const ASIDE_ONLY_WITHIN_MM: i64 = 4_000;
/// How far beside its target an `aside` grenade is aimed.
const ASIDE_MM: i64 = 3_500;
/// The eight directions an `aside` grenade is tried in, in thousandths.
const ASIDE_DIRECTIONS: [(i64, i64); 8] = [
    (1000, 0),
    (707, 707),
    (0, 1000),
    (-707, 707),
    (-1000, 0),
    (-707, -707),
    (0, -1000),
    (707, -707),
];
/// The target of an `aside` grenade stays this close to the point (the blast is 4 m).
const GRENADE_REACH_MM: i64 = 3_800;
/// A member of the party stays at least this far from the point of an `aside` grenade.
const GRENADE_MISS_MM: i64 = 4_300;
/// Ticks between two medpacs of a `fight=` word.
const FIGHT_HEAL_EVERY: u64 = 180;
/// Refusals in a row that end a goal (it repeats its order about twice a second).
const GOAL_REFUSED_LIMIT: u32 = 60;
/// Ticks between two attack orders of a `fight=` word while the actor has none running.
const FIGHT_ORDER_EVERY: u64 = 30;
/// How often a `mode=` word orders the next round's mode (a round is 180 ticks).
const FIGHT_MODE_EVERY: u64 = 180;
/// How many powers a `power=` option names at most.
const FIGHT_POWERS: usize = 4;
/// The longest tag a `focus=` option names (tags are at most 32 characters).
const FOCUS_TAG_MAX: usize = 32;

impl FightSpec {
    /// The `focus=` tag, if one is set.
    fn focus_tag(&self) -> Option<&str> {
        padded_tag(&self.focus)
    }

    /// The `ignore=` tag prefix, if one is set.
    fn ignore_prefix(&self) -> Option<&str> {
        padded_tag(&self.ignore)
    }
}

/// A zero-padded tag option, if set.
fn padded_tag(bytes: &[u8; FOCUS_TAG_MAX]) -> Option<&str> {
    let n = bytes.iter().position(|b| *b == 0).unwrap_or(FOCUS_TAG_MAX);
    (n > 0)
        .then(|| std::str::from_utf8(&bytes[..n]).ok())
        .flatten()
}

/// `focus=TAG`: the targets for which `is_focus` holds first, each group keeping its order.
fn focus_first(targets: &mut [EntityId], is_focus: impl Fn(EntityId) -> bool) {
    targets.sort_by_key(|t| !is_focus(*t));
}

/// What a fight word does with the combat hinter (`hints=`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum HintMode {
    /// Print a `HINT:` line for an attack judged wasted or reduced; change no order.
    #[default]
    Report,
    /// Also act on it: equip the better weapon, aim elsewhere, skip a wasted power or grenade.
    Act,
}

impl HintMode {
    fn parse(word: &str) -> Option<Self> {
        match word {
            "report" => Some(Self::Report),
            "act" => Some(Self::Act),
            _ => None,
        }
    }
}

/// What a `fight=` word says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FightSpec {
    radius_mm: i64,
    heal: i32,
    quiet: u64,
    max: u64,
    frags: u32,
    stun: u32,
    ion: u32,
    close: bool,
    /// Throw at the floor beside the target, the party outside the blast.
    #[serde(default)]
    aside: bool,
    /// `left=N`: this fight knowingly leaves up to N of its targets standing; without it, a fight
    /// that goes quiet with one standing fails.
    #[serde(default)]
    left: u32,
    /// Grenades also at a lone target too hurt to be worth one otherwise.
    #[serde(default)]
    finish: bool,
    /// `go=1`: a goal that ends only when the module changes (a door opens first).
    #[serde(default)]
    go: bool,
    /// `seen=1`: only what the party sees keeps the fight going, not any blow (scene blasts).
    #[serde(default)]
    seen: bool,
    /// `fire=1`: fire grenades only (the others are kept for a later fight).
    #[serde(default)]
    fire: bool,
    /// `weak=1`: the foe with the fewest hit points is the target first (nearest among equals),
    /// so that helpers fall before a strong leader.
    #[serde(default)]
    weak: bool,
    /// `strong=1`: the foe with the most hit points is the target first (nearest among equals),
    /// so that a dangerous leader is stunned and fought before its helpers (`weak` wins when both
    /// are set).
    #[serde(default)]
    strong: bool,
    /// `focus=TAG`: the foes with this tag are the targets first, before the `weak`/`strong`
    /// order of the rest (a boss whose helpers have more hit points); `focus=!TAG`: last (a boss
    /// whose surrender waits for its guards). Zero-padded bytes.
    #[serde(default)]
    focus: [u8; FOCUS_TAG_MAX],
    /// `assist=1`: with no foe of its own, the lead fights the ones its members see.
    #[serde(default)]
    assist: bool,
    /// `ignore=PREFIX`: foes whose tag starts with this are no targets of the fight and do not
    /// keep it going (turrets a console switches off). Zero-padded bytes.
    #[serde(default)]
    ignore: [u8; FOCUS_TAG_MAX],
    /// `team=1`: a hurt follower takes the lead for its medpac, as `heal` does for the leader.
    #[serde(default)]
    team: bool,
    /// `power=ROW[/ROW..]`: Force powers (rows of `spells.2da`) ordered in this order, by the
    /// first living member who knows one and can pay for it; a hostile power at the nearest target,
    /// any other on the caster while its effect is not on it.
    #[serde(default)]
    powers: [i32; FIGHT_POWERS],
    /// `casts=N`: at most N powers in this fight (default: as many as there are points for).
    #[serde(default)]
    casts: Option<u32>,
    /// `mode=flurry|rapid|power|critical|sniper|blast`: the leader's attack mode, every round.
    #[serde(default)]
    mode: Option<cotoroid_protocol::AttackMode>,
    /// `stims=N`: the leader takes up to N stims (best first) once the fight has a target.
    #[serde(default)]
    stims: u8,
    /// `keep=N`: medpacs are used only while the party holds more than N (repair kits always).
    #[serde(default)]
    keep: u16,
    /// `stimkeep=N`: stims are taken only while the party holds more than N.
    #[serde(default)]
    stimkeep: u16,
    /// `lskeep=N`: life support packs are used only while the party holds more than N of them;
    /// below that the fight heals with the next best medpac (saving them for a later fight).
    #[serde(default)]
    lskeep: u16,
    /// `shield=N`: up to N times in the fight, a member who wears an energy shield and has no
    /// shield on takes the lead and switches it on, once the fight has a target.
    #[serde(default)]
    shield: u8,
    /// `flee=P`: the fight breaks off, done, when the party's hit points fall below P percent of
    /// their maximum (the fallen count as none), so that the next word can walk away.
    #[serde(default)]
    flee: u8,
    /// `hints=report|act`: what the fight does with the combat hinter (default: report only).
    #[serde(default)]
    hints: HintMode,
    /// `first=1`: grenades (stun, ion, then the others) are thrown before any Force power, while
    /// any are left to throw; by default a power that can be cast comes first.
    #[serde(default)]
    first: bool,
    /// `healer=1`: a healing power is cast by the living member with the most Force points who
    /// knows it and can pay, not the leader first (the leader keeps fighting while a consular
    /// heals).
    #[serde(default)]
    healer: bool,
    /// `power=auto`: every member picks its own power from all it knows (light and neutral
    /// only), on its own clock: a Heal or Cure while someone is below `heal` percent, control
    /// (Stasis, Stun, the droid powers) on the most dangerous foe not yet held, the speed, valor
    /// and armour buffs not yet on, then Force Wave at a crowd and the single-target attacks. The
    /// member with the most Force points who knows a healing power keeps enough for one heal.
    #[serde(default)]
    auto: bool,
    /// `reserve=P` (with `power=auto`): the healer keeps P percent of its Force points for
    /// healing powers (default 25).
    #[serde(default)]
    reserve: Option<u8>,
}

impl FightSpec {
    /// `R[,heal=P][,quiet=N][,max=N]`; `None` when malformed.
    fn parse(word: &str) -> Option<Self> {
        let mut parts = word.trim().split(',');
        let mut spec = Self {
            radius_mm: parts.next()?.trim().parse::<i64>().ok()? * 1000,
            heal: 0,
            quiet: 240,
            max: 8_000,
            frags: 0,
            stun: 0,
            ion: 0,
            close: false,
            aside: false,
            left: 0,
            finish: false,
            go: false,
            seen: false,
            fire: false,
            team: false,
            weak: false,
            strong: false,
            focus: [0; FOCUS_TAG_MAX],
            ignore: [0; FOCUS_TAG_MAX],
            assist: false,
            first: false,
            healer: false,
            auto: false,
            reserve: None,
            powers: [0; FIGHT_POWERS],
            casts: None,
            mode: None,
            stims: 0,
            keep: 0,
            stimkeep: 0,
            lskeep: 0,
            shield: 0,
            flee: 0,
            hints: HintMode::Report,
        };
        for p in parts {
            let (k, v) = p.split_once('=')?;
            match k.trim() {
                "heal" => spec.heal = v.trim().parse().ok()?,
                "quiet" => spec.quiet = v.trim().parse().ok()?,
                "max" => spec.max = v.trim().parse().ok()?,
                "frags" => spec.frags = v.trim().parse().ok()?,
                "stun" => spec.stun = v.trim().parse().ok()?,
                "ion" => spec.ion = v.trim().parse().ok()?,
                "close" => spec.close = v.trim() == "1",
                "aside" => spec.aside = v.trim() == "1",
                "finish" => spec.finish = v.trim() == "1",
                "left" => spec.left = v.trim().parse().ok()?,
                "go" => spec.go = v.trim() == "1",
                "seen" => spec.seen = v.trim() == "1",
                "fire" => spec.fire = v.trim() == "1",
                "team" => spec.team = v.trim() == "1",
                "healer" => spec.healer = v.trim() == "1",
                "reserve" => {
                    spec.reserve = Some(v.trim().parse::<u8>().ok().filter(|p| *p <= 100)?)
                }
                "weak" => spec.weak = v.trim() == "1",
                "strong" => spec.strong = v.trim() == "1",
                "focus" => {
                    let t = v.trim().as_bytes();
                    if t.is_empty() || t.len() > FOCUS_TAG_MAX {
                        return None;
                    }
                    spec.focus[..t.len()].copy_from_slice(t);
                }
                "ignore" => {
                    let t = v.trim().as_bytes();
                    if t.is_empty() || t.len() > FOCUS_TAG_MAX {
                        return None;
                    }
                    spec.ignore[..t.len()].copy_from_slice(t);
                }
                "assist" => spec.assist = v.trim() == "1",
                "first" => spec.first = v.trim() == "1",
                "power" if v.trim() == "auto" => spec.auto = true,
                "power" => {
                    let rows = v
                        .split('/')
                        .map(|r| r.trim().parse().ok())
                        .collect::<Option<Vec<i32>>>()?;
                    if rows.len() > FIGHT_POWERS || rows.iter().any(|r| *r <= 0) {
                        return None;
                    }
                    for (slot, row) in spec.powers.iter_mut().zip(rows) {
                        *slot = row;
                    }
                }
                "casts" => spec.casts = Some(v.trim().parse().ok()?),
                "mode" => spec.mode = Some(attack_mode(v.trim())?),
                "stims" => spec.stims = v.trim().parse().ok()?,
                "keep" => spec.keep = v.trim().parse().ok()?,
                "stimkeep" => spec.stimkeep = v.trim().parse().ok()?,
                "lskeep" => spec.lskeep = v.trim().parse().ok()?,
                "shield" => spec.shield = v.trim().parse().ok()?,
                "flee" => spec.flee = v.trim().parse().ok()?,
                "hints" => spec.hints = HintMode::parse(v.trim())?,
                _ => return None,
            }
        }
        Some(spec)
    }
}

/// Whether an energy shield's effect is on `id`.
/// Whether a state effect holds `id` (stunned, paralysed, asleep and the like).
fn held(world: &World, id: EntityId) -> bool {
    world
        .effects_of(id)
        .iter()
        .any(cotoroid_core::Effect::is_state)
}

fn has_shield_on(world: &World, id: EntityId) -> bool {
    world
        .effects_of(id)
        .iter()
        .any(|e| matches!(e.kind, cotoroid_core::EffectKind::ForceShield { .. }))
}

/// The attack mode a `mode=` option names.
fn attack_mode(word: &str) -> Option<cotoroid_protocol::AttackMode> {
    use cotoroid_protocol::AttackMode as M;
    Some(match word {
        "flurry" => M::Flurry,
        "rapid" => M::RapidShot,
        "power" => M::PowerAttack,
        "critical" => M::CriticalStrike,
        "sniper" => M::SniperShot,
        "blast" => M::PowerBlast,
        _ => return None,
    })
}

/// The next Force power of a fight word: who casts which row at what. The leader goes first.
fn fight_power(
    world: &World,
    spec: &FightSpec,
    leader: EntityId,
    targets: &[EntityId],
    skipped: &mut Vec<(EntityId, i32, EntityId)>,
) -> Option<(EntityId, i32, EntityId)> {
    let mut members = vec![leader];
    members.extend(
        world
            .control()
            .party()
            .iter()
            .copied()
            .filter(|m| *m != leader),
    );
    for row in spec.powers.iter().filter(|r| **r > 0) {
        // (`healer=1`) Healing from the fullest Force pool first; a stable sort keeps the leader
        // first among equals.
        let mut order = members.clone();
        if spec.healer && HEAL_POWERS.contains(row) {
            order.sort_by_key(|m| std::cmp::Reverse(world.sheet(*m).map_or(0, |s| s.force_points)));
        }
        for m in &order {
            if world.is_dead(*m) || !world.knows_power(*m, *row) || !world.can_afford(*m, *row) {
                continue;
            }
            let Some(power) = world.power_for(*m, *row) else {
                continue;
            };
            if power.hostile {
                // Not again on a target that still has an effect of this power (a stun on the
                // stunned): the next target, or the points are kept.
                let open = targets
                    .iter()
                    .filter(|t| !world.effects_of(**t).iter().any(|e| e.spell_id == *row));
                // (hints=act) Not at a target the power is wasted on: the next one.
                let pick = if spec.hints == HintMode::Act {
                    open.copied().find(|t| {
                        let wasted = is_wasted(world, *m, *t, HintAttack::Power { power: *row });
                        if wasted {
                            skipped.push((*m, *row, *t));
                        }
                        !wasted
                    })
                } else {
                    open.copied().next()
                };
                if let Some(t) = pick {
                    return Some((*m, *row, t));
                }
            } else if HEAL_POWERS.contains(row) {
                // A healing power leaves no lasting effect to wait out: only while someone is hurt.
                if members
                    .iter()
                    .any(|p| !world.is_dead(*p) && below_percent(world, *p, spec.heal))
                {
                    return Some((*m, *row, *m));
                }
            } else if !world.effects_of(*m).iter().any(|e| e.spell_id == *row) {
                return Some((*m, *row, *m));
            }
        }
    }
    None
}

/// (`power=auto`) A cast keeps its caster busy at least this long, plus the slack below.
const AUTO_CAST_MIN: u64 = 90;
/// (`power=auto`) Ticks added to a cast's own time before its caster is free again.
const AUTO_CAST_SLACK: u64 = 30;
/// (`power=auto`) Ticks between two healing powers (one heals the whole party).
const AUTO_HEAL_GAP: u64 = 240;
/// (`power=auto`) Mass Stasis.
const MASS_STASIS: i32 = 44;
/// (`power=auto`) Single-target control, best first: Stasis, Stun.
const AUTO_CONTROL: [i32; 2] = [29, 46];
/// (`power=auto`) Droid powers, best first: Destroy Droid, Disable Droid, Droid Stun.
const AUTO_DROID: [i32; 3] = [13, 12, 47];
/// (`power=auto`) Buff lines, each best first (speed, valor, armour, Force immunity, resist energy); one of a
/// line on the member is enough.
const AUTO_BUFFS: [&[i32]; 5] = [
    &[37, 34, 8],
    &[36, 33, 22],
    &[17, 24, 18],
    &[20, 41],
    &[40, 42],
];
/// (`power=auto`) Force Wave, at a crowd.
const AUTO_WAVE: i32 = 26;
/// (`power=auto`) Single-target attacks, best first: Advanced Throw Lightsaber, Throw
/// Lightsaber, Whirlwind, Push.
const AUTO_STRIKE: [i32; 4] = [4, 49, 27, 23];
/// (`power=auto`) Foes this close to the caster count as a crowd for Force Wave.
const AUTO_WAVE_MM: i64 = 8_000;
/// (`power=auto`) The share of its Force points the healer keeps for healing powers.
const AUTO_HEAL_RESERVE_PERCENT: u8 = 25;
/// (`power=auto`) A member out of reach of every foe heals only in a fight whose `quiet` is
/// at least this long (a shorter one would end while it leads).
const AUTO_HEAL_QUIET: u64 = 600;
/// (`power=auto`) A control power is cast only at a foe it lands on at least this often.
const AUTO_CONTROL_CHANCE: f64 = 0.45;

/// (`power=auto`) How often `row` of `caster` gets past `target`'s Will save and Force
/// resistance: the d20 against the caster's save DC (`World::spell_save_dc`), times what the
/// hinter says resistance leaves. The odds are the core's
/// (`cotoroid_core::ai::tactics::will_odds`, ADR-0056 phase 2); the chain keeps its own
/// floor and ceiling of 5 and 95 per cent on the save (the core's saves have no natural rule),
/// so its picks are what they were.
fn land_chance(world: &World, caster: EntityId, target: EntityId, row: i32) -> f64 {
    let odds = cotoroid_core::ai::tactics::will_odds(world, caster, target, row);
    let fail = (f64::from(odds.save_fail_faces) / 20.0).clamp(0.05, 0.95);
    let kept = 1.0 - f64::from(odds.removed_percent.min(100)) / 100.0;
    fail * kept
}

/// (`power=auto`) A foe with fewer hit points than this is not worth a control power.
const AUTO_CONTROL_HP: i32 = 25;

/// `power=auto`: the next power of the fight, each member on its own clock (`ready`). The leader
/// first, then the others in party order; each member takes the first of: a healing power
/// (someone below `heal` percent and `heal_ok`; cast by the member with the most Force points),
/// a missing lasting buff, Mass Stasis at three
/// foes likely to fail their save, droid powers at a droid, Stasis or Stun at the strongest foe
/// likely to fail its save, Force Wave at a crowd, a single-target attack. Dark-side rows are
/// never cast. The member with the most Force points who knows a healing power keeps a share of
/// them for heals; any other who knows one keeps enough for one.
fn fight_power_auto(
    world: &World,
    spec: &FightSpec,
    leader: EntityId,
    targets: &[EntityId],
    ready: &dyn Fn(EntityId) -> bool,
    heal_ok: bool,
    skipped: &mut Vec<(EntityId, i32, EntityId)>,
) -> Option<(EntityId, i32, EntityId)> {
    let mut members = vec![leader];
    members.extend(
        world
            .control()
            .party()
            .iter()
            .copied()
            .filter(|m| *m != leader),
    );
    members.retain(|m| !world.is_dead(*m));
    let fp = |m: EntityId| world.sheet(m).map_or(0, |s| s.force_points);
    let heal_cost = |m: EntityId| {
        HEAL_POWERS
            .iter()
            .filter(|r| world.knows_power(m, **r))
            .filter_map(|r| world.power_for(m, *r).map(|p| p.cost))
            .min()
    };
    let healer = members
        .iter()
        .copied()
        .filter(|m| heal_cost(*m).is_some())
        .max_by_key(|m| (fp(*m), std::cmp::Reverse(*m)));
    let usable = |m: EntityId, row: i32, reserve: bool| -> bool {
        let Some(p) = world.power_for(m, row) else {
            return false;
        };
        if !world.knows_power(m, row)
            || p.side == cotoroid_core::alignment::PowerSide::Dark
            || !world.can_afford(m, row)
        {
            return false;
        }
        // The healer keeps a share of its pool for heals, any other member who knows a
        // healing power enough for one.
        let keep = match (reserve, heal_cost(m)) {
            (true, Some(c)) if Some(m) == healer => {
                let max = world.max_vitality(m).map_or(0, |v| v.1);
                c.max(max * i32::from(spec.reserve.unwrap_or(AUTO_HEAL_RESERVE_PERCENT)) / 100)
            }
            (true, Some(c)) => c,
            _ => 0,
        };
        fp(m) - p.cost.max(0) >= keep
    };
    let has_spell = |id: EntityId, row: i32| world.effects_of(id).iter().any(|e| e.spell_id == row);
    let hp = |id: EntityId| world.sheet(id).map_or(0, |s| s.hit_points);
    let is_droid = |id: EntityId| world.sheet(id).is_some_and(|s| s.race == RACE_DROID);
    let hurt = members.iter().any(|p| below_percent(world, *p, spec.heal));
    let free: Vec<EntityId> = targets
        .iter()
        .copied()
        .filter(|t| !held(world, *t) && !world.is_dead(*t))
        .collect();
    let mut strongest = free.clone();
    strongest.sort_by_key(|t| std::cmp::Reverse(hp(*t)));
    // Heals first, from the fullest Force pool (the leader first among equals), so that the
    // healer heals and the others keep their points for the fight. A heal needs no target; a
    // member with none in reach takes the lead for it only when the fight is slow to go quiet.
    if hurt && heal_ok {
        let mut healers: Vec<EntityId> = members.iter().copied().filter(|m| ready(*m)).collect();
        healers.sort_by_key(|m| std::cmp::Reverse(fp(*m)));
        for m in healers {
            let reach = m == leader
                || spec.quiet >= AUTO_HEAL_QUIET
                || !fight_targets(world, m, spec.radius_mm).is_empty();
            if let Some(row) = HEAL_POWERS
                .iter()
                .rev()
                .copied()
                .find(|r| reach && usable(m, *r, false))
            {
                return Some((m, row, m));
            }
        }
    }
    for m in members.iter().copied().filter(|m| ready(*m)) {
        // A member who takes the lead fights on with its own targets: one with none in reach
        // would end the fight as quiet, so it is passed over.
        let theirs = if m == leader {
            targets.to_vec()
        } else {
            fight_targets(world, m, spec.radius_mm)
        };
        if theirs.is_empty() {
            continue;
        }
        // The first open target of a hostile row, in `order`; a wasted one is passed over.
        let mut aim = |row: i32, order: &[EntityId]| -> Option<EntityId> {
            order.iter().copied().find(|t| {
                if has_spell(*t, row) || !theirs.contains(t) {
                    return false;
                }
                let wasted = is_wasted(world, m, *t, HintAttack::Power { power: row });
                if wasted {
                    skipped.push((m, row, *t));
                }
                !wasted
            })
        };
        // Lasting buffs first: they pay for themselves over the whole fight.
        for line in AUTO_BUFFS {
            if line.iter().any(|r| has_spell(m, *r)) {
                continue;
            }
            if let Some(row) = line.iter().copied().find(|r| usable(m, *r, true)) {
                return Some((m, row, m));
            }
        }
        let lands = |t: EntityId| land_chance(world, m, t, MASS_STASIS) >= AUTO_CONTROL_CHANCE;
        if free.iter().filter(|t| lands(**t)).count() >= 3
            && usable(m, MASS_STASIS, true)
            && let Some(t) = aim(MASS_STASIS, &strongest)
        {
            return Some((m, MASS_STASIS, t));
        }
        let worth: Vec<EntityId> = strongest
            .iter()
            .copied()
            .filter(|t| hp(*t) >= AUTO_CONTROL_HP)
            .collect();
        let droids: Vec<EntityId> = worth.iter().copied().filter(|t| is_droid(*t)).collect();
        for row in AUTO_DROID {
            if usable(m, row, true)
                && let Some(t) = aim(row, &droids)
            {
                return Some((m, row, t));
            }
        }
        let living: Vec<EntityId> = worth.iter().copied().filter(|t| !is_droid(*t)).collect();
        for row in AUTO_CONTROL {
            // Only at a foe likely to fail its save: a resisted control power is lost points.
            let likely: Vec<EntityId> = living
                .iter()
                .copied()
                .filter(|t| land_chance(world, m, *t, row) >= AUTO_CONTROL_CHANCE)
                .collect();
            if usable(m, row, true)
                && let Some(t) = aim(row, &likely)
            {
                return Some((m, row, t));
            }
        }
        let crowd = world.entity_position(m).map_or(0, |p| {
            targets
                .iter()
                .filter(|t| {
                    world
                        .entity_position(**t)
                        .is_some_and(|q| near(p, q, AUTO_WAVE_MM))
                })
                .count()
        });
        if crowd >= 2
            && usable(m, AUTO_WAVE, true)
            && let Some(t) = aim(AUTO_WAVE, targets)
        {
            return Some((m, AUTO_WAVE, t));
        }
        for row in AUTO_STRIKE {
            if usable(m, row, true)
                && let Some(t) = aim(row, &strongest)
            {
                return Some((m, row, t));
            }
        }
    }
    None
}

/// `weak=1`: the targets with the fewest hit points first; a stable sort, so equals keep their
/// nearest-first order, and one without a sheet goes last.
fn weakest_first(targets: &mut [EntityId], hp: impl Fn(EntityId) -> Option<i32>) {
    targets.sort_by_key(|t| hp(*t).unwrap_or(i32::MAX));
}

/// `strong=1`: the targets with the most hit points first; a stable sort, so equals keep their
/// nearest-first order, and one without a sheet goes last.
fn strongest_first(targets: &mut [EntityId], hp: impl Fn(EntityId) -> Option<i32>) {
    targets.sort_by_key(|t| std::cmp::Reverse(hp(*t).unwrap_or(i32::MIN)));
}

/// Whether the hinter judges `attack` of `member` at `target` wasted (a refusal is not).
fn is_wasted(world: &World, member: EntityId, target: EntityId, attack: HintAttack) -> bool {
    world
        .attack_effectiveness(member, target, attack)
        .is_ok_and(|v| v.verdict == HintVerdict::Wasted)
}

/// `hints=act`: whether a throw of `item` at `target` is left out for being wasted.
fn act_wasted(
    world: &World,
    spec: &FightSpec,
    a: EntityId,
    target: EntityId,
    item: ItemId,
) -> bool {
    spec.hints == HintMode::Act && is_wasted(world, a, target, HintAttack::Item { item })
}

/// What `hints=act` does about a weapon attack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WeaponChoice {
    /// Attack as ordered.
    Keep,
    /// Equip this weapon (as an `--equip` word does), then attack.
    Equip(ItemId),
    /// Attack this target instead, one the weapon can hurt.
    Retarget(EntityId),
}

/// The choice for a weapon attack judged `first` at the first target, with the verdicts of the
/// other targets for the same weapon, nearest first. Only a wasted attack changes: to a better
/// weapon, else to a target the weapon hurts, else it goes ahead.
fn weapon_choice(
    first: Option<&EffectivenessView>,
    others: &[(EntityId, HintVerdict)],
) -> WeaponChoice {
    let Some(first) = first.filter(|v| v.verdict == HintVerdict::Wasted) else {
        return WeaponChoice::Keep;
    };
    if let Some(HintAlternative::Weapon { item }) = first.better {
        return WeaponChoice::Equip(item);
    }
    others
        .iter()
        .find(|(_, v)| *v != HintVerdict::Wasted)
        .map_or(WeaponChoice::Keep, |(t, _)| WeaponChoice::Retarget(*t))
}

/// The `HINT:` line of a judgement that is not a full hit.
fn hint_line(v: &EffectivenessView) -> String {
    let attack = match v.attack {
        HintAttack::Weapon { mode: None } => "weapon".to_owned(),
        HintAttack::Weapon { mode: Some(m) } => format!("weapon {m:?}"),
        HintAttack::Power { power } => format!("power {power}"),
        HintAttack::Item { item } => format!("item {item:?}"),
        other => format!("{other:?}"),
    };
    let reasons: Vec<String> = v.reasons.iter().map(|r| format!("{r:?}")).collect();
    let better = match v.better {
        Some(HintAlternative::Weapon { item }) => format!(", better weapon {item:?}"),
        Some(HintAlternative::Power { power }) => format!(", better power {power}"),
        Some(HintAlternative::Item { item }) => format!(", better item {item:?}"),
        _ => String::new(),
    };
    format!(
        "HINT: {:?} {attack} vs {:?}: {:?} ({}){better}",
        v.actor,
        v.target,
        v.verdict,
        reasons.join(", ")
    )
}

fn near(a: cotoroid_protocol::Position, b: cotoroid_protocol::Position, mm: i64) -> bool {
    let (dx, dy) = (i128::from(a.x_mm - b.x_mm), i128::from(a.y_mm - b.y_mm));
    dx * dx + dy * dy <= i128::from(mm) * i128::from(mm)
}

/// Whether a blast at `p` would touch the party.
fn clear_of_party(world: &World, p: cotoroid_protocol::Position) -> bool {
    world.control().party().iter().all(|m| {
        world.is_dead(*m)
            || world
                .entity_position(*m)
                .is_none_or(|q| !near(p, q, GRENADE_CLEAR_MM))
    })
}

/// The target with the most other targets in its blast, clear of the party; needs two
/// creatures, or one strong enough to be worth it.
fn grenade_target(
    world: &World,
    targets: &[EntityId],
    close: bool,
    finish: bool,
) -> Option<EntityId> {
    let at: Vec<(EntityId, cotoroid_protocol::Position)> = targets
        .iter()
        .filter_map(|t| world.entity_position(*t).map(|p| (*t, p)))
        .collect();
    let mut best: Option<(usize, EntityId)> = None;
    for (t, p) in &at {
        // A blast near the party only when it cannot fell a member.
        let safe = close
            && world.control().party().iter().all(|m| {
                world.is_dead(*m)
                    || world
                        .entity_position(*m)
                        .is_none_or(|q| !near(*p, q, GRENADE_CLEAR_MM))
                    || world
                        .sheet(*m)
                        .is_some_and(|s| s.hit_points > CLOSE_BLAST_HP)
            });
        if !safe && !clear_of_party(world, *p) {
            continue;
        }
        let n = at
            .iter()
            .filter(|(_, q)| near(*p, *q, GRENADE_BLAST_MM))
            .count();
        let worth = finish || n >= 2 || world.sheet(*t).is_some_and(|s| s.hit_points >= 30);
        if worth && best.is_none_or(|(m, _)| n > m) {
            best = Some((n, *t));
        }
    }
    best.map(|(_, t)| t)
}

/// A floor point whose blast takes in `target` and no living member of the party (the
/// actor alone when no point spares them all); the one furthest from them, `None` when
/// there is none.
fn aside_point(
    world: &World,
    actor: EntityId,
    target: EntityId,
) -> Option<cotoroid_protocol::Position> {
    let t = world.entity_position(target)?;
    let party: Vec<cotoroid_protocol::Position> = world
        .control()
        .party()
        .iter()
        .filter(|m| !world.is_dead(**m))
        .filter_map(|m| world.entity_position(*m))
        .collect();
    // Only at a target that has come to fight someone: one still on its way is not there at
    // the blast.
    if !party.iter().any(|m| near(t, *m, ASIDE_ONLY_WITHIN_MM)) {
        return None;
    }
    aside_among(world, t, &party)
        .or_else(|| aside_among(world, t, &[world.entity_position(actor)?]))
}

/// The point for `aside_point`, clear of `party`.
fn aside_among(
    world: &World,
    t: cotoroid_protocol::Position,
    party: &[cotoroid_protocol::Position],
) -> Option<cotoroid_protocol::Position> {
    let mut best: Option<(i128, cotoroid_protocol::Position)> = None;
    for (dx, dy) in ASIDE_DIRECTIONS {
        let at = cotoroid_protocol::Position {
            x_mm: t.x_mm + dx * ASIDE_MM / 1000,
            y_mm: t.y_mm + dy * ASIDE_MM / 1000,
            ..t
        };
        let Some(p) = world.throw_point(at) else {
            continue;
        };
        if !near(p, t, GRENADE_REACH_MM) || party.iter().any(|m| near(p, *m, GRENADE_MISS_MM)) {
            continue;
        }
        let clearance = party
            .iter()
            .map(|m| {
                let (x, y) = (i128::from(p.x_mm - m.x_mm), i128::from(p.y_mm - m.y_mm));
                x * x + y * y
            })
            .min()
            .unwrap_or(0);
        if best.is_none_or(|(c, _)| clearance > c) {
            best = Some((clearance, p));
        }
    }
    best.map(|(_, p)| p)
}

/// The target with the most hit points that is in melee with the party and has a floor point
/// beside it whose blast spares the party (`aside_point`), with that point.
fn strongest_beside(
    world: &World,
    actor: EntityId,
    targets: &[EntityId],
) -> Option<(EntityId, cotoroid_protocol::Position)> {
    targets
        .iter()
        .filter_map(|t| aside_point(world, actor, *t).map(|p| (*t, p)))
        .max_by_key(|(t, _)| (world.sheet(*t).map_or(0, |s| s.hit_points), *t))
}

/// The target with the most hit points, clear of the party.
fn strongest_clear(world: &World, targets: &[EntityId]) -> Option<EntityId> {
    targets
        .iter()
        .filter(|t| {
            world
                .entity_position(**t)
                .is_some_and(|p| clear_of_party(world, p))
        })
        .max_by_key(|t| (world.sheet(**t).map_or(0, |s| s.hit_points), **t))
        .copied()
}

/// What the actor may attack: the hostiles the party sees within `radius_mm`, nearest first.
/// The lead's own foes; when it has none, the foes its members see, each once, in member order.
fn with_party_foes(own: Vec<EntityId>, members: Vec<Vec<EntityId>>) -> Vec<EntityId> {
    if !own.is_empty() {
        return own;
    }
    let mut v: Vec<EntityId> = Vec::new();
    for e in members.into_iter().flatten() {
        if !v.contains(&e) {
            v.push(e);
        }
    }
    v
}

fn fight_targets(world: &World, actor: EntityId, radius_mm: i64) -> Vec<EntityId> {
    let seen = world.hostiles_seen_by_party();
    let from = world.entity_position(actor);
    // The attack checks are a command's: only the leader passes them. A follower's foes are
    // the ones the leader could attack, within the radius of the follower.
    let checker = world.control().leader().unwrap_or(actor);
    let mut v: Vec<(i128, EntityId)> = seen
        .into_iter()
        .filter_map(|(e, p)| {
            let f = from?;
            let (dx, dy) = (i128::from(p.x_mm - f.x_mm), i128::from(p.y_mm - f.y_mm));
            let d = dx * dx + dy * dy;
            (d <= i128::from(radius_mm) * i128::from(radius_mm)
                && world.validate_attack(checker, e).is_ok())
            .then_some((d, e))
        })
        .collect();
    v.sort();
    v.into_iter().map(|(_, e)| e).collect()
}

/// The tick the word may start listening from: `Some(floor)` when every word
/// before it in the sequence is done (0 for a word with no sequence), `None`
/// while one is not.
fn gate_of(words: &[Word], i: usize, floor: u64) -> Option<u64> {
    let Trigger::After {
        seq: Some(mine), ..
    } = &words[i].trigger
    else {
        return Some(0);
    };
    let mut floor = floor;
    for (j, w) in words.iter().enumerate() {
        let Trigger::After { seq: Some(s), .. } = &w.trigger else {
            continue;
        };
        if j == i || s >= mine || w.stands() {
            continue;
        }
        match &w.state {
            State::Fired(t) => floor = floor.max(*t),
            State::Failed { tick, .. } => floor = floor.max(*tick),
            State::Skipped => {}
            State::Waiting | State::Armed { .. } | State::Fighting { .. } => return None,
        }
    }
    Some(floor)
}

/// The `NAME` lines for one scripted command.
fn report_command(world: &World, c: &ScheduledCommand, lines: &mut Vec<String>) {
    let flag = flag_of(&c.command);
    let mut cmd = c.command.clone();
    for slot in entity_slots(&mut cmd) {
        if let Some(name) = crate::live_names::name_entity(world, *slot) {
            lines.push(format!("NAME	{}	{flag}	E	{}	{name}", c.tick, slot.index));
        }
    }
    if let Some((item, place)) = item_slot(&mut cmd)
        && let Some(name) = crate::live_names::name_item(world, *item, place)
    {
        lines.push(format!("NAME	{}	{flag}	I	{}	{name}", c.tick, item.0));
    }
}

fn item_slot(command: &mut CoreCommand) -> Option<(&mut ItemId, ItemPlace)> {
    match command {
        CoreCommand::UseItem { actor, item, .. }
        | CoreCommand::UseItemAt { actor, item, .. }
        | CoreCommand::Equip { actor, item, .. }
        | CoreCommand::PutItem { actor, item, .. }
        | CoreCommand::Sell { actor, item, .. } => {
            let a = *actor;
            Some((item, ItemPlace::Pack(a)))
        }
        CoreCommand::Unequip { actor, item } => {
            let a = *actor;
            Some((item, ItemPlace::Worn(a)))
        }
        CoreCommand::TakeItem {
            container, item, ..
        } => {
            let c = *container;
            Some((item, ItemPlace::Container(c)))
        }
        CoreCommand::Buy { store, item, .. } => {
            let s = *store;
            Some((item, ItemPlace::Store(s)))
        }
        _ => None,
    }
}

/// Replaces the placeholders of a live command by what they name in `world`.
///
/// # Errors
///
/// What names nothing now.
pub fn resolve_command(
    world: &World,
    pending: &Pending,
    command: &CoreCommand,
) -> Result<CoreCommand, String> {
    let mut c = command.clone();
    for slot in entity_slots(&mut c) {
        if is_placeholder(*slot) {
            let word = pending.word(*slot).unwrap_or_default();
            match resolve_at(world, word) {
                Some(id) => *slot = id,
                None => return Err(format!("`{word}` names no entity now")),
            }
        }
    }
    let wearer = match &c {
        CoreCommand::UseItem { actor, .. } => Some(*actor),
        _ => None,
    };
    if let Some((item, place)) = item_slot(&mut c)
        && let Some(name) = pending.item_name(*item)
    {
        // What is used may be worn (an energy shield), not only in a pack.
        let found = resolve_item_name(world, name, place)
            .or_else(|| wearer.and_then(|a| resolve_item_name(world, name, ItemPlace::Worn(a))));
        match found {
            Some(id) => *item = id,
            None => return Err(format!("no item `{name}` in {place:?}")),
        }
    }
    // `--install-upgrade`: the upgrade from the packs, into the first empty slot that fits it.
    if let CoreCommand::InstallUpgrade {
        actor,
        host,
        slot,
        upgrade,
    } = &mut c
        && *slot == crate::module_stores::AUTO_SLOT
    {
        let name = pending
            .item_name(*upgrade)
            .ok_or("an upgrade is named `item=NAME`")?;
        let leader = world.control().leader().ok_or("no leader")?;
        let up = resolve_item_name(world, name, ItemPlace::Pack(leader))
            .ok_or_else(|| format!("no upgrade `{name}` in the packs"))?;
        let screen = world
            .upgrade_screen_view()
            .ok_or("no upgrade bench is open")?;
        let (h, s) = screen
            .hosts
            .iter()
            .filter_map(|h| world.upgrade_item_view(h.item.item))
            .find_map(|v| {
                let s = v
                    .slots
                    .iter()
                    .find(|s| s.installed.is_none() && s.fits.iter().any(|f| f.item.item == up))?;
                Some((v.item.item, s.slot))
            })
            .ok_or_else(|| format!("no empty slot fits `{name}`"))?;
        *actor = leader;
        *host = h;
        *slot = s;
        *upgrade = up;
    }
    // `--remove-upgrade`: the first installed upgrade of that tag, worn items first.
    if let CoreCommand::RemoveUpgrade { actor, host, slot } = &mut c
        && *slot == crate::module_stores::AUTO_SLOT
    {
        let name = pending
            .item_name(*host)
            .ok_or("an upgrade is named `item=NAME`")?
            .to_owned();
        let leader = world.control().leader().ok_or("no leader")?;
        let screen = world
            .upgrade_screen_view()
            .ok_or("no upgrade bench is open")?;
        let (h, s) = screen
            .hosts
            .iter()
            .filter_map(|h| world.upgrade_item_view(h.item.item))
            .find_map(|v| {
                let s = v.slots.iter().find(|s| {
                    s.installed
                        .as_ref()
                        .is_some_and(|i| i.tag.eq_ignore_ascii_case(&name))
                })?;
                Some((v.item.item, s.slot))
            })
            .ok_or_else(|| format!("no slot holds `{name}`"))?;
        *actor = leader;
        *host = h;
        *slot = s;
    }
    // `--buy ...:max`: as many as the credits buy and the stock holds.
    if let CoreCommand::Buy {
        store, item, count, ..
    } = &mut c
        && *count == u32::MAX
    {
        let view = world.store_view(*store).ok_or("no store to buy from")?;
        let stock = view
            .stock
            .iter()
            .find(|s| s.item.item == *item)
            .ok_or("the store does not hold that item")?;
        let afford = view.credits / stock.price.max(1);
        let afford = if stock.infinite {
            afford
        } else {
            afford.min(stock.item.stack)
        };
        if afford == 0 {
            return Err(format!(
                "{} credits buy none at {} each",
                view.credits, stock.price
            ));
        }
        *count = afford;
    }
    // Only a leader takes: a live take is the leader's, whoever that is by then.
    if let CoreCommand::TakeAll { actor, .. } | CoreCommand::TakeItem { actor, .. } = &mut c
        && let Some(leader) = world.control().leader()
    {
        *actor = leader;
    }
    Ok(c)
}

/// One stock entry or pack stack a trade may draw on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Lot {
    item: ItemId,
    /// Units held; `None` when the store never runs out.
    units: Option<u32>,
    /// Credits per unit (0 for a sale, which is not limited by credits).
    price: u32,
    /// Units one trade command may move (an unlimited entry sells a stack at a time).
    per_trade: Option<u32>,
}

/// Spreads a trade of `want` units (`u32::MAX`: as many as possible) over `lots` in order, within
/// `credits` (`None`: no limit). Returns the `(item, units)` to send and the units still missing
/// (always 0 for `max`).
fn plan_trade(lots: &[Lot], want: u32, credits: Option<u32>) -> (Vec<(ItemId, u32)>, u32) {
    let max = want == u32::MAX;
    let mut left = want;
    let mut purse = credits.map_or(u64::MAX, u64::from);
    let mut plan = Vec::new();
    for lot in lots {
        if left == 0 {
            break;
        }
        // `:max` of a free, unlimited lot has no bound: it is left out (a
        // word that wants such an item names a count).
        if max && lot.units.is_none() && lot.price == 0 {
            continue;
        }
        let mut take = lot.units.map_or(left, |u| u.min(left));
        if lot.price > 0 {
            let afford = purse / u64::from(lot.price);
            take = take.min(u32::try_from(afford).unwrap_or(u32::MAX));
        }
        if take == 0 {
            continue;
        }
        purse = purse.saturating_sub(u64::from(take) * u64::from(lot.price));
        left -= take;
        // An unlimited entry trades at most a stack per command.
        let chunk = lot.per_trade.unwrap_or(take).max(1);
        let mut rest = take;
        while rest > 0 {
            let n = rest.min(chunk);
            plan.push((lot.item, n));
            rest -= n;
        }
    }
    (plan, if max { 0 } else { left })
}

/// Like [`resolve_command`], but a `--buy` or `--sell` that names its item by tag or template
/// (no `/N` rank) draws on every stock entry or pack stack of that name, in order, so several
/// one-unit entries make up a larger count. The words fail unless the whole count can be traded.
///
/// # Errors
///
/// What names nothing now, or a count that stock, packs or credits cannot make up.
pub fn resolve_commands(
    world: &World,
    pending: &Pending,
    command: &CoreCommand,
) -> Result<Vec<CoreCommand>, String> {
    let (item, want, buying) = match command {
        CoreCommand::Buy { item, count, .. } => (*item, *count, true),
        CoreCommand::Sell { item, count, .. } => (*item, *count, false),
        _ => return resolve_command(world, pending, command).map(|c| vec![c]),
    };
    let Some(name) = pending.item_name(item) else {
        return resolve_command(world, pending, command).map(|c| vec![c]);
    };
    // The store, the seller and the first match are found as for a single command.
    let mut probe = command.clone();
    if let CoreCommand::Buy { count, .. } | CoreCommand::Sell { count, .. } = &mut probe {
        *count = 1;
    }
    let first = resolve_command(world, pending, &probe)?;
    let (store, actor) = match &first {
        CoreCommand::Buy { store, actor, .. } | CoreCommand::Sell { store, actor, .. } => {
            (*store, *actor)
        }
        _ => return Ok(vec![first]),
    };
    let place = if buying {
        ItemPlace::Store(store)
    } else {
        ItemPlace::Pack(actor)
    };
    let Some(matches) = crate::live_names::resolve_item_matches(world, name, place) else {
        return resolve_command(world, pending, command).map(|c| vec![c]);
    };
    let (lots, credits) = if buying {
        let view = world.store_view(store).ok_or("no store to buy from")?;
        let lots: Vec<Lot> = view
            .stock
            .iter()
            .filter(|s| matches.contains(&s.item.item))
            .map(|s| Lot {
                item: s.item.item,
                units: (!s.infinite).then_some(s.item.stack),
                price: s.price,
                per_trade: s
                    .infinite
                    .then(|| world.max_stack_for(s.item.base_item).max(1)),
            })
            .collect();
        (lots, Some(view.credits))
    } else {
        let lots: Vec<Lot> = matches
            .iter()
            .filter_map(|id| world.item(*id).map(|i| (*id, i)))
            // `max` leaves out what cannot be sold at all (plot items).
            .filter(|(_, i)| want != u32::MAX || !i.plot)
            .map(|(id, i)| Lot {
                item: id,
                units: Some(i.stack_size),
                price: 0,
                per_trade: None,
            })
            .collect();
        (lots, None)
    };
    let (plan, missing) = plan_trade(&lots, want, credits);
    let verb = if buying { "buy" } else { "sell" };
    if plan.is_empty() {
        return Err(format!(
            "nothing to {verb}: `{name}` has no units to trade{}",
            if buying {
                " the credits can pay for"
            } else {
                ""
            }
        ));
    }
    if missing > 0 {
        let done = want - missing;
        return Err(format!(
            "only {done} of {want} units of `{name}` can be traded ({verb}): {} entries, {} credits",
            lots.len(),
            credits.map_or_else(|| "no credit limit".to_owned(), |c| c.to_string()),
        ));
    }
    Ok(plan
        .into_iter()
        .map(|(item, count)| match &first {
            CoreCommand::Buy { actor, store, .. } => CoreCommand::Buy {
                actor: *actor,
                store: *store,
                item,
                count,
            },
            CoreCommand::Sell { actor, store, .. } => CoreCommand::Sell {
                actor: *actor,
                store: *store,
                item,
                count,
            },
            other => other.clone(),
        })
        .collect())
}

/// The end-of-run account of every word.
#[derive(Debug, Default)]
pub struct Summary {
    /// The text to print.
    pub text: String,
    /// Words that did not do what they were for: rejected, superseded, failed.
    /// These always fail the run.
    pub bad: usize,
    /// Live words still waiting at the end and `--choose` rules that answered
    /// nothing. These fail the run unless it says it is short (`--partial`).
    pub unfinished: usize,
}

impl Summary {
    /// Whether the run fails: strict word checking is the only mode of `module run`.
    /// `refused` counts the deferred words refused; `partial` is the flag of that name.
    #[must_use]
    pub fn fails(&self, refused: usize, partial: bool) -> bool {
        self.bad > 0 || refused > 0 || (self.unfinished > 0 && !partial)
    }
}

/// Counts what became of the scripted words (`script`), the words the live
/// engine sent (matched in `driven` by tick and command) and the live words
/// that did not get sent. `events` are the run's events.
#[must_use]
pub fn summarize(
    script: &[ScheduledCommand],
    driven: &[ScheduledCommand],
    engine: Option<&Engine>,
    events: &[CoreEvent],
    last_tick: u64,
) -> Summary {
    use std::collections::BTreeMap;
    let mut outcome: BTreeMap<u64, CommandOutcome> = BTreeMap::new();
    for e in events {
        if let CoreEvent::CommandResult { id, outcome: o, .. } = e {
            outcome.insert(id.0, *o);
        }
    }
    let mut accepted = 0_usize;
    let mut rejected: Vec<String> = Vec::new();
    let mut superseded: Vec<String> = Vec::new();
    let mut not_reached = 0_usize;
    let mut judge = |flag: &str, tick: u64, id: CommandId, live: bool| match outcome.get(&id.0) {
        Some(CommandOutcome::Accepted { .. }) => accepted += 1,
        Some(CommandOutcome::Rejected(r)) => rejected.push(format!(
            "rejected: {flag} at tick {tick} (command {}{}): {}",
            id.0,
            if live { ", live" } else { "" },
            reject_name(r)
        )),
        Some(CommandOutcome::Superseded) => superseded.push(format!(
            "superseded: {flag} at tick {tick} (command {})",
            id.0
        )),
        _ => not_reached += 1,
    };
    for c in script {
        judge(flag_of(&c.command), c.tick, c.id, false);
    }
    let mut live_sent = 0_usize;
    let mut unmatched = 0_usize;
    if let Some(e) = engine {
        for (_, tick, cmd) in &e.emitted {
            live_sent += 1;
            if let Some(d) = driven.iter().find(|d| d.tick == *tick && d.command == *cmd) {
                judge(flag_of(cmd), *tick, d.id, true);
            } else {
                unmatched += 1;
            }
        }
    }
    let failed: Vec<String> = engine
        .map(|e| {
            e.failed()
                .iter()
                .map(|w| {
                    let State::Failed { tick, reason } = &w.state else {
                        return String::new();
                    };
                    format!("failed: {} `{}` at tick {tick}: {reason}", w.flag, w.text)
                })
                .collect()
        })
        .unwrap_or_default();
    let waiting: Vec<String> = engine
        .map(|e| {
            e.never_fired()
                .iter()
                .map(|w| {
                    format!(
                        "never sent: {} `{}` (run ended at tick {last_tick})",
                        w.flag, w.text
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let unused = engine.map(Engine::unused_rules).unwrap_or_default();
    let bad = rejected.len() + superseded.len() + failed.len();
    let unfinished = waiting.len() + unused.len();
    let stalled = engine.and_then(|e| {
        e.never_fired()
            .iter()
            .filter_map(|w| match &w.trigger {
                Trigger::After { seq: Some(s), .. } => Some((*s, w.text.clone())),
                _ => None,
            })
            .min_by_key(|x| x.0)
    });
    let mut text = String::new();
    for l in rejected
        .iter()
        .chain(&superseded)
        .chain(&failed)
        .chain(&waiting)
        .filter(|l| !l.starts_with("never sent"))
        .take(60)
    {
        text.push_str(l);
        text.push('\n');
    }
    for rule in unused.iter().take(60) {
        text.push_str(&format!(
            "reply rule never used: --choose {rule}
"
        ));
    }
    if let Some((_, word)) = stalled {
        text.push_str(&format!("next word in the sequence: {word}\n"));
    }
    text.push_str(&format!(
        "words: {} scripted, {} live ({} sent); accepted {accepted}, rejected {}, superseded {}, live failed {}, live never sent {}, not reached {}, hints {}\n",
        script.len(),
        engine.map_or(0, |e| e.words.len()),
        live_sent,
        rejected.len(),
        superseded.len(),
        failed.len(),
        waiting.len(),
        not_reached + unmatched,
        engine.map_or(0, |e| e.hints),
    ));
    text.push_str(&format!(
        "reply rules never used: {}
",
        unused.len()
    ));
    Summary {
        text,
        bad,
        unfinished,
    }
}

fn reject_name(r: &RejectReason) -> String {
    format!("{r:?}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A conversation the save left open is named for `--choose` and `:skip` (it sent no
    /// start event in this run); a name the sidecar already holds is kept.
    #[test]
    fn an_open_conversation_from_the_save_is_named_for_keyed_replies() {
        let mut e = Engine::new(&[], &[], crate::module_deferred::Pending::default())
            .expect("an empty engine");
        e.seed_open_conversation(7, "KOR38B_JorakUln");
        assert_eq!(
            e.keyed.dialogues.get(&7).map(String::as_str),
            Some("kor38b_jorakuln")
        );
        e.seed_open_conversation(7, "other");
        assert_eq!(
            e.keyed.dialogues.get(&7).map(String::as_str),
            Some("kor38b_jorakuln")
        );
    }

    #[test]
    fn a_lead_without_foes_takes_the_ones_its_members_see() {
        let e = |i| EntityId::new(i, 0);
        // The lead's own foes win.
        assert_eq!(with_party_foes(vec![e(5)], vec![vec![e(7)]]), vec![e(5)]);
        // None of its own: the members' foes, each once, in member order.
        assert_eq!(
            with_party_foes(vec![], vec![vec![e(7), e(8)], vec![e(8), e(9)]]),
            vec![e(7), e(8), e(9)]
        );
        assert!(with_party_foes(vec![], vec![vec![], vec![]]).is_empty());
    }

    fn view(verdict: HintVerdict, better: Option<HintAlternative>) -> EffectivenessView {
        EffectivenessView {
            actor: EntityId::new(1, 0),
            target: EntityId::new(2, 0),
            attack: HintAttack::Weapon { mode: None },
            verdict,
            reasons: vec![cotoroid_protocol::HintReason::Shield { damage_type: 8 }],
            removed_percent: 100,
            incoming: Some(7),
            expected: Some(0),
            better,
        }
    }

    #[test]
    fn healer_is_off_unless_asked() {
        assert!(!FightSpec::parse("25,power=28/10").unwrap().healer);
        assert!(FightSpec::parse("25,power=28/10,healer=1").unwrap().healer);
    }

    #[test]
    fn keep_and_stimkeep_default_to_none_kept() {
        let spec = FightSpec::parse("25,heal=60,stims=2").unwrap();
        assert_eq!((spec.keep, spec.stimkeep), (0, 0));
        let spec = FightSpec::parse("25,heal=60,stims=2,keep=10,stimkeep=11").unwrap();
        assert_eq!((spec.keep, spec.stimkeep), (10, 11));
        assert!(FightSpec::parse("25,keep=x").is_none());
    }

    #[test]
    fn power_auto_parses_and_rows_still_parse() {
        let auto = FightSpec::parse("30,heal=50,power=auto").expect("parses");
        assert!(auto.auto);
        assert_eq!(auto.powers, [0; FIGHT_POWERS]);
        let rows = FightSpec::parse("30,power=29/34").expect("parses");
        assert!(!rows.auto);
        assert_eq!(rows.powers[..2], [29, 34]);
        assert!(FightSpec::parse("30,power=auto/29").is_none());
        assert_eq!(auto.reserve, None);
        let kept = FightSpec::parse("30,power=auto,reserve=60").expect("parses");
        assert_eq!(kept.reserve, Some(60));
        assert!(FightSpec::parse("30,power=auto,reserve=101").is_none());
    }

    #[test]
    fn power_auto_picks_nothing_in_an_empty_world() {
        let world = World::new(0);
        let mut skipped = Vec::new();
        let spec = FightSpec::parse("30,heal=50,power=auto").expect("parses");
        let nobody = EntityId::new(1, 0);
        let pick = fight_power_auto(&world, &spec, nobody, &[], &|_| true, true, &mut skipped);
        assert!(pick.is_none());
        assert!(skipped.is_empty());
    }

    #[test]
    fn lskeep_defaults_to_none_kept_and_names_the_life_support_packs() {
        assert_eq!(FightSpec::parse("25,heal=60").unwrap().lskeep, 0);
        assert_eq!(FightSpec::parse("25,heal=60,lskeep=4").unwrap().lskeep, 4);
        assert!(FightSpec::parse("25,lskeep=x").is_none());
        // The skipped names are exactly the life support packs, at the head of the best-first list.
        assert_eq!(&MEDPACS[..LIFE_SUPPORT.len()], &LIFE_SUPPORT);
    }

    #[test]
    fn weak_puts_the_fewest_hit_points_first_and_keeps_distance_order_among_equals() {
        assert!(!FightSpec::parse("25").unwrap().weak);
        assert!(FightSpec::parse("25,weak=1,power=22/10").unwrap().weak);
        let (a, b, c, d) = (
            EntityId::new(1, 0),
            EntityId::new(2, 0),
            EntityId::new(3, 0),
            EntityId::new(4, 0),
        );
        // Nearest first: a (180 hp), b (60), c (60), d (no sheet).
        let mut v = vec![a, b, c, d];
        let hp = |e: EntityId| match e.index {
            1 => Some(180),
            2 | 3 => Some(60),
            _ => None,
        };
        weakest_first(&mut v, hp);
        assert_eq!(v, vec![b, c, a, d]);
        // strong=1: the most hit points first, equals in distance order, no sheet last.
        let mut w = vec![b, d, a, c];
        strongest_first(&mut w, hp);
        assert_eq!(w, vec![a, b, c, d]);
        assert!(FightSpec::parse("25,strong=1").unwrap().strong);
        // focus=TAG: the tagged foes first, the rest keep their order.
        let mut f = vec![a, b, c, d];
        focus_first(&mut f, |e| e == c);
        assert_eq!(f, vec![c, a, b, d]);
        let spec = FightSpec::parse("25,strong=1,focus=BossTag01").unwrap();
        assert_eq!(spec.focus_tag(), Some("BossTag01"));
        assert_eq!(FightSpec::parse("25").unwrap().focus_tag(), None);
        assert_eq!(
            FightSpec::parse("25,focus=!BossTag01").unwrap().focus_tag(),
            Some("!BossTag01")
        );
        let mut g = vec![c, a, b, d];
        focus_first(&mut g, |e| e != c);
        assert_eq!(g, vec![a, b, d, c]);
        assert!(FightSpec::parse(&format!("25,focus={}", "x".repeat(33))).is_none());
        // ignore=PREFIX: foes left out of the fight (turrets a console switches off).
        assert_eq!(
            FightSpec::parse("25,ignore=sta_turret")
                .unwrap()
                .ignore_prefix(),
            Some("sta_turret")
        );
        assert_eq!(FightSpec::parse("25").unwrap().ignore_prefix(), None);
        assert!(FightSpec::parse("25,ignore=").is_none());
        assert!(!FightSpec::parse("25").unwrap().assist);
        assert!(FightSpec::parse("25,assist=1").unwrap().assist);
        assert!(!FightSpec::parse("25").unwrap().strong);
        assert!(HEAL_POWERS.contains(&POWER_CURE) && HEAL_POWERS.contains(&28));
    }

    #[test]
    fn hints_option_parses_and_defaults_to_report() {
        assert_eq!(FightSpec::parse("25").unwrap().hints, HintMode::Report);
        assert_eq!(
            FightSpec::parse("25,hints=report").unwrap().hints,
            HintMode::Report
        );
        assert_eq!(
            FightSpec::parse("25,heal=50,hints=act,power=8")
                .unwrap()
                .hints,
            HintMode::Act
        );
        assert!(FightSpec::parse("25,hints=maybe").is_none());
        assert!(FightSpec::parse("25,hints=").is_none());
        assert!(parse_after("after:prev@fight=30,hints=act:#1").is_ok());
        assert!(parse_after("after:prev@fight=30,hints=nope:#1").is_err());
    }

    #[test]
    fn act_equips_the_better_weapon_of_a_wasted_attack_else_aims_elsewhere() {
        let (t1, t2) = (EntityId::new(2, 0), EntityId::new(3, 0));
        let better = Some(HintAlternative::Weapon { item: ItemId(9) });
        let wasted = view(HintVerdict::Wasted, better);
        assert_eq!(
            weapon_choice(Some(&wasted), &[(t2, HintVerdict::Full)]),
            WeaponChoice::Equip(ItemId(9)),
            "a better weapon comes before another target"
        );
        let no_better = view(HintVerdict::Wasted, None);
        assert_eq!(
            weapon_choice(
                Some(&no_better),
                &[(t1, HintVerdict::Wasted), (t2, HintVerdict::Reduced)]
            ),
            WeaponChoice::Retarget(t2)
        );
        assert_eq!(
            weapon_choice(Some(&no_better), &[(t2, HintVerdict::Wasted)]),
            WeaponChoice::Keep,
            "nothing better: the attack goes ahead"
        );
        for v in [HintVerdict::Full, HintVerdict::Reduced] {
            assert_eq!(
                weapon_choice(Some(&view(v, better)), &[(t2, HintVerdict::Full)]),
                WeaponChoice::Keep
            );
        }
        assert_eq!(weapon_choice(None, &[]), WeaponChoice::Keep);
    }

    #[test]
    fn the_hint_line_names_the_verdict_the_reasons_and_the_better_option() {
        let line = hint_line(&view(
            HintVerdict::Wasted,
            Some(HintAlternative::Weapon { item: ItemId(9) }),
        ));
        assert!(line.starts_with("HINT: "), "{line}");
        assert!(line.contains("Wasted"), "{line}");
        assert!(line.contains("Shield"), "{line}");
        assert!(line.contains("better weapon"), "{line}");
        let plain = hint_line(&view(HintVerdict::Reduced, None));
        assert!(!plain.contains("better"), "{plain}");
    }
    #[test]
    fn wait_specs_parse() {
        let (t, rest) = parse_after("after:conversation-end:#1:#2").unwrap();
        assert!(matches!(
            t,
            Trigger::After {
                kind: Kind::ConversationEnd,
                ..
            }
        ));
        assert_eq!(rest, "#1:#2");
        let (t, rest) = parse_after("after:conversation-end:tag=X:#2").unwrap();
        assert!(matches!(
            t,
            Trigger::After {
                kind: Kind::ConversationEnd,
                ..
            }
        ));
        assert_eq!(rest, "tag=X:#2");
        for word in [
            "after:prev@every:#1",
            "after:level-pending:#1@every@upto=6:#1",
            "after:opened:tag=X:#1",
            "after:used:tag=X:#1",
            "after:container:tag=X:#1",
            "after:talk:d_x:#1",
            "after:node:d_x/3:#1",
            "after:party-select:#1",
            "after:upgrade-opened:#1",
            "after:joined:#1",
            "after:prev@fight=30,heal=50,frags=2,stun=1,ion=1,close=1,go=1,seen=1,fire=1,aside=1,quiet=9,max=9:#1",
        ] {
            assert!(parse_after(word).is_ok(), "{word}");
        }
        assert!(parse_after("after:prev@fight=30,nonsense=1:#1").is_err());
        let (t, rest) = parse_after("after:conversation-end+30:#1:#2").unwrap();
        assert_eq!(
            t,
            Trigger::After {
                kind: Kind::ConversationEnd,
                plus: 30,
                from: 0,
                timeout: 0,
                seq: None,
                every: false,
                until_seam: false,
                upto: None,
                atleast: None,
                until: None,
                fight: None
            }
        );
        assert_eq!(rest, "#1:#2");
        let (t, rest) =
            parse_after("after:arrived:role=leader+5@from=100@timeout=900:tag=x").unwrap();
        assert_eq!(
            t,
            Trigger::After {
                kind: Kind::Arrived("role=leader".into()),
                plus: 5,
                from: 100,
                timeout: 900,
                seq: None,
                every: false,
                until_seam: false,
                upto: None,
                atleast: None,
                until: None,
                fight: None
            }
        );
        assert_eq!(rest, "tag=x");
        let (t, rest) = parse_after("after:module:Tar_M05aa+60").unwrap();
        assert!(matches!(
            t,
            Trigger::After { kind: Kind::Module(ref m), plus: 60, .. } if m == "tar_m05aa"
        ));
        assert_eq!(rest, "");
        assert!(parse_after("after:soon").is_err());
        assert!(parse_after("after:arrived").is_err());
        assert!(parse_after("after:combat-end+x").is_err());
        assert!(parse_after("after:combat-end!").is_err());
    }

    #[test]
    fn the_level_death_and_journal_waits_parse() {
        let (t, rest) = parse_after("after:level-pending+3@o=5:x.json").unwrap();
        assert!(matches!(
            t,
            Trigger::After {
                kind: Kind::LevelPending(None),
                plus: 3,
                seq: Some(5),
                ..
            }
        ));
        assert_eq!(rest, "x.json");
        let (t, rest) = parse_after("after:level-pending:role=follower/1+3:x.json").unwrap();
        assert!(
            matches!(t, Trigger::After { kind: Kind::LevelPending(Some(ref w)), .. } if w == "role=follower/1")
        );
        assert_eq!(rest, "x.json");
        let (t, rest) = parse_after("after:died:tag=Boss/2+9:#0:#1").unwrap();
        assert!(
            matches!(t, Trigger::After { kind: Kind::Died(ref w), plus: 9, .. } if w == "tag=Boss/2")
        );
        assert_eq!(rest, "#0:#1");
        let (t, _) = parse_after("after:journal:Tar_Quest/20").unwrap();
        assert!(
            matches!(t, Trigger::After { kind: Kind::Journal(ref q, Some(20)), .. } if q == "tar_quest")
        );
        let (t, _) = parse_after("after:journal:tar_quest").unwrap();
        assert!(matches!(
            t,
            Trigger::After {
                kind: Kind::Journal(_, None),
                ..
            }
        ));
        assert!(parse_after("after:died").is_err());
        assert!(parse_after("after:journal:q/x").is_err());
        assert!(parse_after("after:level-pending:").is_err());
        let (t, rest) = parse_after("after:store-opened+5@o=2:tag=s:item=x").unwrap();
        assert!(matches!(
            t,
            Trigger::After {
                kind: Kind::StoreOpened,
                plus: 5,
                seq: Some(2),
                ..
            }
        ));
        assert_eq!(rest, "tag=s:item=x");
    }

    #[test]
    fn the_rewriter_makes_placeholders_only_for_live_words() {
        let mut rw = Rewriter::default();
        assert_eq!(rw.word("544610:#160:#841").unwrap(), "544610:#160:#841");
        let a = rw.word("after:combat-end+10:#0:#9").unwrap();
        assert_eq!(a, format!("{}:#0:#9", LIVE_BASE));
        let b = rw.word("700:#0:item=medpac/2").unwrap();
        assert_eq!(b, format!("{}:#0:item=medpac/2", LIVE_BASE + 1));
        let c = rw.word("after:combat-end").unwrap();
        assert_eq!(c, format!("{}", LIVE_BASE + 2));
        assert_eq!(rw.specs.len(), 3);
        assert_eq!(rw.specs[1].0, Trigger::AtTick(700));
        assert!(rw.word("x:#0:tag=a").is_err());
    }

    fn lot(item: u32, units: Option<u32>, price: u32) -> Lot {
        Lot {
            item: ItemId(item),
            units,
            price,
            per_trade: None,
        }
    }

    #[test]
    fn a_max_buy_of_unlimited_stock_goes_a_stack_per_command() {
        // A merchant's unlimited medpacs, stacks of 10: 1,389 credits at 50 each buy 27.
        let mut l = lot(7, None, 50);
        l.per_trade = Some(10);
        let (plan, missing) = plan_trade(&[l], u32::MAX, Some(1_389));
        assert_eq!(plan, vec![(ItemId(7), 10), (ItemId(7), 10), (ItemId(7), 7)]);
        assert_eq!(missing, 0);
    }

    #[test]
    fn a_trade_is_spread_over_the_lots_in_order() {
        // Five one-unit entries, as a merchant lists the same item.
        let five: Vec<Lot> = (1..=5).map(|i| lot(i, Some(1), 100)).collect();
        let (plan, missing) = plan_trade(&five, 4, Some(10_000));
        assert_eq!(missing, 0);
        assert_eq!(
            plan,
            vec![
                (ItemId(1), 1),
                (ItemId(2), 1),
                (ItemId(3), 1),
                (ItemId(4), 1)
            ]
        );
        // `max`: all the stock when the credits cover it, else what they buy.
        let (plan, missing) = plan_trade(&five, u32::MAX, Some(10_000));
        assert_eq!((plan.len(), missing), (5, 0));
        let (plan, missing) = plan_trade(&five, u32::MAX, Some(250));
        assert_eq!((plan.len(), missing), (2, 0));
        // A count the stock or the credits cannot make up is reported as missing.
        assert_eq!(plan_trade(&five, 7, Some(10_000)).1, 2);
        assert_eq!(plan_trade(&five, 4, Some(250)).1, 2);
    }

    #[test]
    fn an_infinite_lot_is_unlimited_and_stacks_come_whole() {
        let lots = [lot(1, Some(2), 10), lot(2, None, 10), lot(3, Some(9), 10)];
        let (plan, missing) = plan_trade(&lots, 6, Some(1000));
        assert_eq!((plan, missing), (vec![(ItemId(1), 2), (ItemId(2), 4)], 0));
        // `max` on an infinite lot is bounded by the credits alone.
        let (plan, _) = plan_trade(&lots[1..2], u32::MAX, Some(70));
        assert_eq!(plan, vec![(ItemId(2), 7)]);
        // A sale has no price and no credit limit.
        let packs = [lot(1, Some(3), 0), lot(2, Some(1), 0)];
        assert_eq!(plan_trade(&packs, 4, None).0.len(), 2);
        assert_eq!(plan_trade(&packs, 5, None).1, 1);
        assert!(plan_trade(&[], 1, None).0.is_empty());
        // `max` of a free, unlimited lot is left out; a count is still served.
        let free = [lot(4, None, 0)];
        assert!(plan_trade(&free, u32::MAX, None).0.is_empty());
        assert_eq!(plan_trade(&free, 3, None).0, vec![(ItemId(4), 3)]);
    }

    #[test]
    fn until_seam_parses_with_every_only() {
        let (t, rest) = parse_after("after:level-pending:role=player@every@until-seam:x").unwrap();
        assert!(matches!(
            t,
            Trigger::After {
                every: true,
                until_seam: true,
                ..
            }
        ));
        assert_eq!(rest, "x");
        let (t, _) = parse_after("after:level-pending:role=player@every:x").unwrap();
        assert!(matches!(
            t,
            Trigger::After {
                every: true,
                until_seam: false,
                ..
            }
        ));
        assert!(parse_after("after:level-pending:role=player@until-seam:x").is_err());
    }
}
