// SPDX-License-Identifier: GPL-3.0-or-later

//! The goal plan of a whole-campaign run (policy route-v21).
//!
//! A goal plan is a private data file: an ordered list of milestones, each
//! with checks the bot can read from the protocol (module entered, journal
//! state, party join, item held, level, class, game end) and hints on how it
//! is reached (where, whom to talk to, what to use, kill or keep). The engine
//! and the policy stay generic: the plan supplies goals and their order, the
//! policy's general machinery reaches them, and the runner measures a run by
//! the milestones it reached.
//!
//! The format is line based; `#` starts a comment:
//!
//! ```text
//! planet <name>
//! lean dark|light
//! hold <item tag>:<n> [...]
//! main <id> <check> [<check> ...] [@hint ...]
//! side <id> <check> [<check> ...] [@hint ...]
//! ```
//!
//! Checks: `module:<resref>`, `journal:<tag>`, `journal:<tag>=<s>[,<s>...]`,
//! `journal:<tag>>=<n>`, `npc:<n>`, `item:<tag>`, `item:<tag>>=<n>` (so
//! many held at once; route-v75), `level>=<n>`,
//! `class:<row>[,<row>...]`, `planet:<gui tag>`, `store:<module>` (a store
//! was opened in this module; route-v86), `said:<dlg>:<entry>[,<entry>...]`
//! (one of these lines of the conversation was spoken; route-v86), `gameend`. All checks of a
//! line must hold. Hints: `@at:<module>`, `@direct:<module>` (as `@at`, by a
//! road known to be open; route-v71), `@loot:<container tag>` (route-v71),
//! `@talk:<tag>`, `@use:<tag>`,
//! `@kill:<tag>`, `@get:<item tag>`, `@keep:<item tag>`,
//! `@reply:<dlg>:<entry>:<reply>`, `@nowear:<item tag>`, `@needs:<word>`,
//! `@go:<trigger tag or module it leads to[/n]>` (route-v24, v117), `@cutter:<item tag>` (route-v85),
//! `@fly:<planet label>` (route-v99), `@sweep:<module or *>` (route-v127),
//! `@clear:<module>` (route-v153), `@force:<percent>` (route-v185).
//!
//! (route-v185) `hold` keeps the last `n` of an item for the steps that say
//! `@needs:reserve`; it holds for the whole plan.

use std::collections::{BTreeMap, BTreeSet};

use cotoroid_protocol::{
    CoreEvent, EntityDescriptor, EntityId, GameEndKind, ModuleView, Query, QueryResult,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Whether a milestone is on the critical path or a side quest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MilestoneKind {
    /// On the critical path, in order.
    Main,
    /// A side quest attempted before the next main milestone, given up on
    /// when its budget runs out.
    Side,
}

/// One check of a milestone, read from the protocol.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GoalCheck {
    /// The party entered this module at least once.
    Module(String),
    /// The quest is in the journal (any state).
    JournalAny(String),
    /// The quest has had one of these states.
    JournalIn(String, Vec<i32>),
    /// The quest has had a state of at least this.
    JournalAtLeast(String, i32),
    /// This party-table slot has joined.
    Npc(i32),
    /// The leader has held an item with this tag.
    Item(String),
    /// (route-v75) The leader has held at least this many items with this tag
    /// at once.
    ItemAtLeast(String, u32),
    /// The leader's character level is at least this.
    LevelAtLeast(u32),
    /// The leader has one of these classes (`classes.2da` rows).
    Class(Vec<i32>),
    /// The galaxy map offers this planet (gui tag, lowercase).
    Planet(String),
    /// The game ended.
    GameEnd,
    /// (route-v31) A creature with this tag was seen to die.
    Dead(String),
    /// (route-v86) A store was opened in this module.
    Store(String),
    /// (route-v86) One of these entries of the conversation was spoken (a
    /// step that leaves nothing in the journal).
    Said(String, Vec<u32>),
}

/// (route-v37) The entry of a `@reply:dlg:*:reply` word: any entry.
pub const ANY_ENTRY: u32 = u32::MAX;

/// A hint on how a milestone is reached.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GoalHint {
    /// The module where the work happens.
    At(String),
    /// (route-v71) As `@at`, with a road known to be open: the bot goes
    /// straight there and stops for nothing on the way.
    Direct(String),
    /// Talk to the creature with this tag.
    Talk(String),
    /// Interact with the placeable or door with this tag.
    Use(String),
    /// The creature with this tag must die. (route-v41) A trailing `*`
    /// names every tag that starts with the rest; the nearest living one is
    /// gone for, and a hostile one is attacked out of a fight.
    Kill(String),
    /// The item with this tag is needed.
    Get(String),
    /// (route-v71) Empty every container with this tag in the module the
    /// leader is in, also on a `@direct` road (the lockers that hold what was
    /// taken from the party).
    Loot(String),
    /// The item with this tag must never be sold.
    Keep(String),
    /// A reply known to move a scene on: conversation, entry, offered index.
    /// (route-v37) An entry of `*` ([`ANY_ENTRY`]) names the reply from
    /// whichever entry offers it (a conversation that starts elsewhere once
    /// it was had).
    Reply { dlg: String, entry: u32, reply: u32 },
    /// (route-v39) A reply the bot never takes while anything else is
    /// offered (a terminal reply that kills its user). `*` names any entry.
    NoReply { dlg: String, entry: u32, reply: u32 },
    /// The leader must not wear the item with this tag while the milestone is
    /// worked on (a script that tests what is worn takes another branch).
    NoWear(String),
    /// A free word: a skill or a companion the step needs.
    ///
    /// Three other words: `easy` (the difficulty goes down for the step),
    /// `reserve` (route-v185: the step may use what `hold` keeps) and
    /// `crew` (route-v123: everyone aboard is talked to before the galaxy
    /// map).
    Needs(String),
    /// (route-v24) Walk into the trigger with this tag before the hints after
    /// it act (a trigger that creates the creature the next hint talks to).
    Go(String),
    /// (route-v28) Open the container with this tag and put these items into
    /// it from the pack, in order (a scene that wants an item laid down, such
    /// as bait in a pile). It acts once the first item is held; the others
    /// are put if held.
    Put {
        container: String,
        items: Vec<String>,
    },
    /// (route-v28) Never attack the creature with this tag while the milestone
    /// is worked on: a foe the party cannot beat in a fight and that waits
    /// until it is attacked (one the plan kills another way).
    Spare(String),
    /// (route-v29) The hints after it wait until a script with this name has
    /// run (a terminal reply whose skill check can fail: the lift waits for
    /// the script that unlocks it, not for the reply).
    Ran(String),
    /// (route-v30) From this milestone on, the explorer and the door rules
    /// leave the object with this tag alone (a gate whose scene sets three
    /// rakghouls on the party before the quest that wants it is ready). A
    /// later `@use` or `@talk` of the same tag still acts.
    Avoid(String),
    /// (route-v31) From this milestone on, at a store the bot opens, this
    /// item is bought (after healing) until the pack holds the count:
    /// `@buy:TAG:N`.
    Buy { tag: String, count: u32 },
    /// (route-v31) The item with this tag is never sold (it is not sought
    /// out either, unlike `@keep`): computer spikes a later terminal counts.
    NoSell(String),
    /// (route-v136) The item with this tag is sold at every store that takes
    /// it, whatever a rule would keep it for (droid gear in a plan without
    /// droids). A trailing `*` names every tag that starts with the rest.
    /// The word holds for the whole plan.
    Sell(String),
    /// (route-v37) The party wants this many credits for the milestone (a
    /// sale its conversation checks): while it holds fewer, the bot sells
    /// what nothing needs at a store and spends nothing below it:
    /// `@credits:N`.
    Credits(u32),
    /// (route-v41) Out of a fight while this milestone is worked on, the
    /// party is healed up to N percent of its hit points (items, powers):
    /// `@heal:N`. Before a known hard fight (the Dantooine grove). With a
    /// module, `@heal:N:module`, only while the leader is in that module (the
    /// one before the fight: a top-up before a fight on the way is spent there).
    Heal {
        percent: u32,
        module: Option<String>,
    },
    /// (route-v41) Out of a fight while this milestone is worked on, with no
    /// hostile near, the party stands still while the content's regeneration
    /// brings everyone up to N percent, and uses no medpac to top up:
    /// `@wait:N`, or `@wait:N:module` for one module (the waits the canon
    /// chain makes in the Dantooine grove).
    Wait {
        percent: u32,
        module: Option<String>,
    },
    /// (route-v41) Out of a fight while this milestone is worked on, the
    /// leader wields the pack item with this tag in the main hand; the plan
    /// never sells it (`@wield:TAG`: the saber the Dantooine council gives,
    /// which the weapon comparison only looks at against a tough foe). A
    /// trailing `*` matches every tag that starts with the rest.
    Wield(String),
    /// (route-v85) The pack item with this tag cuts doors: against a door
    /// whose hardness takes every blow the leader puts it in the main hand,
    /// and the former weapon back once the door is open or the try is over.
    /// It holds for the whole plan, which never sells it (`@cutter:TAG`).
    Cutter(String),
    /// (route-v127) The containers of this module (`*`: of every module) are
    /// emptied also on a `@direct` road through it. It holds for the whole
    /// plan. The enemies of a module stand by its containers: a road that
    /// passes them by leaves the experience, the credits and the medpacs.
    Sweep(String),
    /// (route-v153) Finish this module: empty its containers, talk to its
    /// people, walk into its zones and hunt what is hostile there, and leave it
    /// only when nothing is left to do or the time is up. The bot heads for
    /// the module as with `@at`. For a `side` step whose check nothing meets.
    Clear(String),
    /// (route-v185) Out of a fight while this milestone is worked on, with no
    /// hostile near, the leader stands still until it has N percent of its
    /// Force points: `@force:N`.
    Force(u32),
    /// (route-v99) The row of the galaxy map (its `planetary.2da` label) to
    /// fly to while this milestone is worked on, when the destination's own
    /// planet is not open: a place the map lists by another name than its
    /// modules (`@fly:LABEL`; KotOR II's Citadel Station beside a closed
    /// Telos).
    Fly(String),
}

/// One milestone of the plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Milestone {
    /// Unique id.
    pub id: String,
    /// The planet section it is in.
    pub planet: String,
    /// Main or side.
    pub kind: MilestoneKind,
    /// All must hold.
    pub checks: Vec<GoalCheck>,
    /// How it is reached.
    pub hints: Vec<GoalHint>,
}

impl Milestone {
    /// The module the bot heads for: the `@at` hint, else the first module
    /// check.
    #[must_use]
    pub fn target_module(&self) -> Option<&str> {
        self.hints
            .iter()
            .find_map(|h| match h {
                GoalHint::At(m) | GoalHint::Direct(m) | GoalHint::Clear(m) => Some(m.as_str()),
                _ => None,
            })
            .or_else(|| {
                self.checks.iter().find_map(|c| match c {
                    GoalCheck::Module(m) => Some(m.as_str()),
                    _ => None,
                })
            })
    }

    /// The tags named by hints of one kind.
    pub fn hint_tags(&self, want: fn(&GoalHint) -> Option<&str>) -> impl Iterator<Item = &str> {
        self.hints.iter().filter_map(want)
    }
}

/// A parsed goal plan. It keeps its source text, so a recording carries the
/// plan it was run with and a replay needs no file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoalPlan {
    source: String,
    milestones: Vec<Milestone>,
    lean: Option<AlignmentLean>,
    /// Item tag (lowercase) and how many are held back.
    holds: BTreeMap<String, u32>,
}

/// The side a plan leans to (a line `lean dark` or `lean light`,
/// route-v149): among replies that are otherwise alike, the bot takes the one
/// that moves the alignment that way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlignmentLean {
    /// Towards the dark side.
    Dark,
    /// Towards the light side.
    Light,
}

impl Serialize for GoalPlan {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.source)
    }
}

impl<'de> Deserialize<'de> for GoalPlan {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        Self::parse(&text).map_err(serde::de::Error::custom)
    }
}

/// Lowercase word with the characters an identifier may hold.
fn ident(word: &str, line: usize, what: &str) -> Result<String, String> {
    if word.is_empty()
        || !word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
    {
        return Err(format!("line {line}: `{word}` is not a valid {what}"));
    }
    Ok(word.to_ascii_lowercase())
}

fn number<T: std::str::FromStr>(word: &str, line: usize, what: &str) -> Result<T, String> {
    word.parse()
        .map_err(|_| format!("line {line}: `{word}` is not a {what}"))
}

fn parse_check(word: &str, line: usize) -> Result<GoalCheck, String> {
    if word.eq_ignore_ascii_case("gameend") {
        return Ok(GoalCheck::GameEnd);
    }
    if let Some(n) = word.strip_prefix("level>=") {
        return Ok(GoalCheck::LevelAtLeast(number(n, line, "level")?));
    }
    let (kind, value) = word
        .split_once(':')
        .ok_or_else(|| format!("line {line}: `{word}` is not a check"))?;
    match kind.to_ascii_lowercase().as_str() {
        "module" => Ok(GoalCheck::Module(ident(value, line, "module")?)),
        "item" => match value.split_once(">=") {
            Some((tag, n)) => Ok(GoalCheck::ItemAtLeast(
                ident(tag, line, "item tag")?,
                number(n, line, "item count")?,
            )),
            None => Ok(GoalCheck::Item(ident(value, line, "item tag")?)),
        },
        "planet" => Ok(GoalCheck::Planet(ident(value, line, "planet tag")?)),
        "npc" => Ok(GoalCheck::Npc(number(value, line, "party slot")?)),
        "dead" => Ok(GoalCheck::Dead(ident(value, line, "creature tag")?)),
        "store" => Ok(GoalCheck::Store(ident(value, line, "module")?)),
        "said" => {
            let (dlg, entries) = value
                .split_once(':')
                .ok_or_else(|| format!("line {line}: `{word}` names no entry"))?;
            Ok(GoalCheck::Said(
                ident(dlg, line, "conversation")?,
                entries
                    .split(',')
                    .map(|e| number(e, line, "dialogue entry"))
                    .collect::<Result<_, _>>()?,
            ))
        }
        "class" => Ok(GoalCheck::Class(
            value
                .split(',')
                .map(|r| number(r, line, "class row"))
                .collect::<Result<_, _>>()?,
        )),
        "journal" => {
            if let Some((tag, n)) = value.split_once(">=") {
                Ok(GoalCheck::JournalAtLeast(
                    ident(tag, line, "journal tag")?,
                    number(n, line, "journal state")?,
                ))
            } else if let Some((tag, states)) = value.split_once('=') {
                Ok(GoalCheck::JournalIn(
                    ident(tag, line, "journal tag")?,
                    states
                        .split(',')
                        .map(|s| number(s, line, "journal state"))
                        .collect::<Result<_, _>>()?,
                ))
            } else {
                Ok(GoalCheck::JournalAny(ident(value, line, "journal tag")?))
            }
        }
        _ => Err(format!("line {line}: unknown check `{word}`")),
    }
}

fn parse_hint(word: &str, line: usize) -> Result<GoalHint, String> {
    let (kind, value) = word
        .split_once(':')
        .ok_or_else(|| format!("line {line}: `@{word}` is not a hint"))?;
    match kind.to_ascii_lowercase().as_str() {
        "at" => Ok(GoalHint::At(ident(value, line, "module")?)),
        "direct" => Ok(GoalHint::Direct(ident(value, line, "module")?)),
        "talk" => Ok(GoalHint::Talk(ident(value, line, "tag")?)),
        "use" => Ok(GoalHint::Use(ident(value, line, "tag")?)),
        "kill" => {
            // (route-v41) A trailing `*` names every tag that starts with the rest.
            let (stem, star) = value.strip_suffix('*').map_or((value, ""), |s| (s, "*"));
            Ok(GoalHint::Kill(format!(
                "{}{star}",
                ident(stem, line, "tag")?
            )))
        }
        "loot" => Ok(GoalHint::Loot(ident(value, line, "container tag")?)),
        "get" => Ok(GoalHint::Get(ident(value, line, "item tag")?)),
        "keep" => Ok(GoalHint::Keep(ident(value, line, "item tag")?)),
        "needs" => Ok(GoalHint::Needs(ident(value, line, "word")?)),
        "force" => Ok(GoalHint::Force(number(value, line, "percent")?)),
        "credits" => Ok(GoalHint::Credits(number(value, line, "credit count")?)),
        "heal" | "wait" => {
            let (percent, module) = match value.split_once(':') {
                Some((p, m)) => (p, Some(ident(m, line, "module")?)),
                None => (value, None),
            };
            let percent = number(percent, line, "percent")?;
            Ok(if kind.eq_ignore_ascii_case("heal") {
                GoalHint::Heal { percent, module }
            } else {
                GoalHint::Wait { percent, module }
            })
        }
        "wield" => {
            // A trailing `*` makes the tag a prefix (the colour of the
            // player's own saber follows the class picked).
            let (stem, star) = value.strip_suffix('*').map_or((value, ""), |s| (s, "*"));
            Ok(GoalHint::Wield(format!(
                "{}{star}",
                ident(stem, line, "item tag")?
            )))
        }
        "cutter" => Ok(GoalHint::Cutter(ident(value, line, "item tag")?)),
        "fly" => Ok(GoalHint::Fly(ident(value, line, "planet label")?)),
        "nowear" => Ok(GoalHint::NoWear(ident(value, line, "item tag")?)),
        "go" => {
            // (route-v117) `module/n`: the n-th trigger that leads there.
            let (place, nth) = match value.split_once('/') {
                Some((place, n)) => (place, Some(number::<usize>(n, line, "count")?)),
                None => (value, None),
            };
            let place = ident(place, line, "trigger tag")?;
            Ok(GoalHint::Go(match nth {
                Some(n) => format!("{place}/{n}"),
                None => place,
            }))
        }
        "spare" => Ok(GoalHint::Spare(ident(value, line, "creature tag")?)),
        "ran" => Ok(GoalHint::Ran(ident(value, line, "script")?)),
        "avoid" => Ok(GoalHint::Avoid(ident(value, line, "tag")?)),
        "nosell" => Ok(GoalHint::NoSell(ident(value, line, "item tag")?)),
        "sell" => {
            let (stem, star) = value.strip_suffix('*').map_or((value, ""), |s| (s, "*"));
            Ok(GoalHint::Sell(format!(
                "{}{star}",
                ident(stem, line, "item tag")?
            )))
        }
        "sweep" if value == "*" => Ok(GoalHint::Sweep(value.to_string())),
        "sweep" => Ok(GoalHint::Sweep(ident(value, line, "module")?)),
        "clear" => Ok(GoalHint::Clear(ident(value, line, "module")?)),
        "buy" => {
            let (tag, count) = value
                .split_once(':')
                .ok_or_else(|| format!("line {line}: `@{word}` wants item:count"))?;
            let count = count
                .parse::<u32>()
                .map_err(|_| format!("line {line}: `@{word}`: bad count"))?;
            Ok(GoalHint::Buy {
                tag: ident(tag, line, "item tag")?,
                count,
            })
        }
        "put" => {
            let (container, items) = value
                .split_once(':')
                .ok_or_else(|| format!("line {line}: `@{word}` wants container:item[,item]"))?;
            let items = items
                .split(',')
                .map(|i| ident(i, line, "item tag"))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(GoalHint::Put {
                container: ident(container, line, "container tag")?,
                items,
            })
        }
        "reply" | "noreply" => {
            let mut parts = value.split(':');
            let (Some(dlg), Some(entry), Some(reply), None) =
                (parts.next(), parts.next(), parts.next(), parts.next())
            else {
                return Err(format!("line {line}: `@{word}` wants dlg:entry:reply"));
            };
            let dlg = ident(dlg, line, "conversation")?;
            let entry = if entry.trim() == "*" {
                ANY_ENTRY
            } else {
                number(entry, line, "entry")?
            };
            let reply = number(reply, line, "reply")?;
            Ok(if kind.eq_ignore_ascii_case("noreply") {
                GoalHint::NoReply { dlg, entry, reply }
            } else {
                GoalHint::Reply { dlg, entry, reply }
            })
        }
        _ => Err(format!("line {line}: unknown hint `@{word}`")),
    }
}

impl GoalPlan {
    /// Read a plan.
    ///
    /// # Errors
    /// A message naming the first line that is not understood, a repeated
    /// id, a milestone without a check, or a plan without milestones.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut milestones: Vec<Milestone> = Vec::new();
        let mut ids = BTreeSet::new();
        let mut planet = String::new();
        let mut lean = None;
        let mut holds = BTreeMap::new();
        for (i, raw) in text.lines().enumerate() {
            let line = i + 1;
            let content = raw.split_once('#').map_or(raw, |(c, _)| c).trim();
            if content.is_empty() {
                continue;
            }
            let mut words = content.split_whitespace();
            let Some(head) = words.next() else { continue };
            let kind = match head.to_ascii_lowercase().as_str() {
                "planet" => {
                    let name = words
                        .next()
                        .ok_or_else(|| format!("line {line}: `planet` wants a name"))?;
                    planet = ident(name, line, "planet name")?;
                    continue;
                }
                "lean" => {
                    lean = Some(match words.next() {
                        Some("dark") => AlignmentLean::Dark,
                        Some("light") => AlignmentLean::Light,
                        _ => return Err(format!("line {line}: `lean` wants dark or light")),
                    });
                    continue;
                }
                "hold" => {
                    for word in words {
                        let (tag, n) = word.split_once(':').ok_or_else(|| {
                            format!("line {line}: `hold` wants item:count, not `{word}`")
                        })?;
                        holds.insert(
                            ident(tag, line, "item tag")?,
                            number(n, line, "item count")?,
                        );
                    }
                    continue;
                }
                "main" => MilestoneKind::Main,
                "side" => MilestoneKind::Side,
                other => return Err(format!("line {line}: unknown line kind `{other}`")),
            };
            let id = ident(
                words
                    .next()
                    .ok_or_else(|| format!("line {line}: a milestone wants an id"))?,
                line,
                "milestone id",
            )?;
            if !ids.insert(id.clone()) {
                return Err(format!("line {line}: milestone `{id}` is named twice"));
            }
            let mut checks = Vec::new();
            let mut hints = Vec::new();
            for word in words {
                if let Some(h) = word.strip_prefix('@') {
                    hints.push(parse_hint(h, line)?);
                } else {
                    checks.push(parse_check(word, line)?);
                }
            }
            if checks.is_empty() {
                return Err(format!("line {line}: milestone `{id}` has no check"));
            }
            milestones.push(Milestone {
                id,
                planet: planet.clone(),
                kind,
                checks,
                hints,
            });
        }
        if milestones.is_empty() {
            return Err("the goal plan has no milestones".to_string());
        }
        Ok(Self {
            source: text.to_string(),
            milestones,
            lean,
            holds,
        })
    }

    /// The side the plan leans to, if it names one.
    #[must_use]
    pub fn lean(&self) -> Option<AlignmentLean> {
        self.lean
    }

    /// (route-v185) How many of the items with this tag are held back.
    #[must_use]
    pub fn hold(&self, tag: &str) -> Option<u32> {
        self.holds.get(&tag.to_ascii_lowercase()).copied()
    }

    /// The milestones, in plan order.
    #[must_use]
    pub fn milestones(&self) -> &[Milestone] {
        &self.milestones
    }

    /// Of the source text, hex.
    #[must_use]
    pub fn sha256(&self) -> String {
        let digest = Sha256::digest(self.source.as_bytes());
        digest.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Main milestones in the plan.
    #[must_use]
    pub fn main_count(&self) -> usize {
        self.milestones
            .iter()
            .filter(|m| m.kind == MilestoneKind::Main)
            .count()
    }

    /// (route-v31) Item tags never to be sold: every `@nosell`, `@wield`,
    /// `@cutter`, `@buy` and `hold` tag of the plan.
    #[must_use]
    pub fn unsold_items(&self) -> BTreeSet<String> {
        self.milestones
            .iter()
            .flat_map(|m| m.hints.iter())
            .filter_map(|h| match h {
                GoalHint::NoSell(t)
                | GoalHint::Wield(t)
                | GoalHint::Cutter(t)
                | GoalHint::Buy { tag: t, .. } => Some(t.clone()),
                _ => None,
            })
            .chain(self.holds.keys().cloned())
            .collect()
    }

    /// (route-v127) Whether the plan has this module's containers emptied on
    /// a direct road (`@sweep`).
    #[must_use]
    pub fn sweeps(&self, module: &str) -> bool {
        self.milestones
            .iter()
            .flat_map(|m| m.hints.iter())
            .any(|h| matches!(h, GoalHint::Sweep(m) if m == "*" || m.eq_ignore_ascii_case(module)))
    }

    /// (route-v136) Whether the plan has this item sold (`@sell`).
    #[must_use]
    pub fn sells(&self, tag: &str) -> bool {
        self.milestones
            .iter()
            .flat_map(|m| m.hints.iter())
            .any(|h| matches!(h, GoalHint::Sell(t) if tag_matches(t, tag)))
    }

    /// (route-v85) Item tags of the plan's door cutters (`@cutter`).
    #[must_use]
    pub fn cutters(&self) -> BTreeSet<String> {
        self.milestones
            .iter()
            .flat_map(|m| m.hints.iter())
            .filter_map(|h| match h {
                GoalHint::Cutter(t) => Some(t.clone()),
                _ => None,
            })
            .collect()
    }

    /// Item tags the plan says must never be sold or dropped: every `@keep`
    /// and `@get` tag and every `item:` check.
    #[must_use]
    pub fn kept_items(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for m in &self.milestones {
            for h in &m.hints {
                // A `@put` item is not one: kept items are also sought out
                // across the route (route-v28: a frag grenade sent the bot
                // after every holder of one from the start of Taris).
                if let GoalHint::Keep(t) | GoalHint::Get(t) = h {
                    out.insert(t.clone());
                }
            }
            for c in &m.checks {
                // (route-v75) Nor is a supply bought by the count.
                if let GoalCheck::Item(t) = c {
                    out.insert(t.clone());
                }
            }
        }
        out
    }
}

/// (route-v41) Whether an item tag matches a plan tag: equal ignoring case,
/// or, for a plan tag ending in `*`, starting with the rest.
#[must_use]
pub fn tag_matches(pattern: &str, tag: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(stem) => tag
            .get(..stem.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(stem)),
        None => pattern.eq_ignore_ascii_case(tag),
    }
}

/// What a run has shown so far, from which milestones are judged. Facts only
/// accumulate: a milestone once reached stays reached.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GoalFacts {
    pub modules: BTreeSet<String>,
    /// Every state each quest has had.
    pub journal: BTreeMap<String, BTreeSet<i32>>,
    pub npcs: BTreeSet<i32>,
    pub items: BTreeSet<String>,
    /// (route-v75) The most items of each tag held at once.
    pub item_counts: BTreeMap<String, u32>,
    pub level: u32,
    pub classes: BTreeSet<i32>,
    pub planets: BTreeSet<String>,
    pub game_ended: bool,
    /// (route-v31) Tags of creatures seen to die (lowercase).
    pub dead: BTreeSet<String>,
    /// (route-v86) Modules a store was opened in.
    pub stores: BTreeSet<String>,
    /// (route-v86) Lines spoken that a plan's `said:` checks name.
    pub said: BTreeSet<(String, u32)>,
    /// The conversation that runs, for its lines.
    talk: Option<String>,
}

impl GoalFacts {
    pub fn note_module(&mut self, module: &str) -> bool {
        self.modules.insert(module.to_ascii_lowercase())
    }

    pub fn note_journal(&mut self, tag: &str, state: i32) -> bool {
        self.journal
            .entry(tag.to_ascii_lowercase())
            .or_default()
            .insert(state)
    }

    pub fn note_npc(&mut self, npc: i32) -> bool {
        self.npcs.insert(npc)
    }

    pub fn note_item(&mut self, tag: &str) -> bool {
        self.items.insert(tag.to_ascii_lowercase())
    }

    /// (route-v75) Notes how many items of each tag the pack holds now.
    fn note_item_counts<'a>(&mut self, held: impl Iterator<Item = (&'a str, u32)>) -> bool {
        let mut now: BTreeMap<String, u32> = BTreeMap::new();
        for (tag, n) in held {
            let sum = now.entry(tag.to_ascii_lowercase()).or_default();
            *sum = sum.saturating_add(n);
        }
        let mut raised = false;
        for (tag, n) in now {
            let most = self.item_counts.entry(tag).or_default();
            raised |= n > *most;
            *most = n.max(*most);
        }
        raised
    }

    pub fn note_level(&mut self, level: u32) -> bool {
        let raised = level > self.level;
        self.level = self.level.max(level);
        raised
    }

    pub fn note_class(&mut self, row: i32) -> bool {
        self.classes.insert(row)
    }

    pub fn note_dead(&mut self, tag: &str) -> bool {
        self.dead.insert(tag.to_ascii_lowercase())
    }

    pub fn note_planet(&mut self, tag: &str) -> bool {
        self.planets.insert(tag.to_ascii_lowercase())
    }

    /// A count that grows with every new fact (for "has anything changed").
    #[must_use]
    pub fn size(&self) -> u64 {
        let states: usize = self.journal.values().map(BTreeSet::len).sum();
        (self.modules.len()
            + states
            + self.npcs.len()
            + self.items.len()
            + self.classes.len()
            + self.planets.len()
            + self.dead.len()
            + self.stores.len()
            + self.said.len()) as u64
            + u64::from(self.level)
            + u64::from(self.game_ended)
    }

    pub fn note_game_end(&mut self) -> bool {
        let new = !self.game_ended;
        self.game_ended = true;
        new
    }

    /// Whether one check holds.
    #[must_use]
    pub fn holds(&self, check: &GoalCheck) -> bool {
        match check {
            GoalCheck::Module(m) => self.modules.contains(m),
            GoalCheck::JournalAny(t) => self.journal.contains_key(t),
            GoalCheck::JournalIn(t, states) => self
                .journal
                .get(t)
                .is_some_and(|seen| states.iter().any(|s| seen.contains(s))),
            GoalCheck::JournalAtLeast(t, n) => self
                .journal
                .get(t)
                .is_some_and(|seen| seen.last().is_some_and(|max| max >= n)),
            GoalCheck::Npc(n) => self.npcs.contains(n),
            GoalCheck::Item(t) => self.items.contains(t),
            GoalCheck::ItemAtLeast(t, n) => self.item_counts.get(t).is_some_and(|held| held >= n),
            GoalCheck::LevelAtLeast(n) => self.level >= *n,
            GoalCheck::Class(rows) => rows.iter().any(|r| self.classes.contains(r)),
            GoalCheck::Planet(t) => self.planets.contains(t),
            GoalCheck::GameEnd => self.game_ended,
            GoalCheck::Dead(t) => self.dead.contains(t),
            GoalCheck::Store(m) => self.stores.contains(m),
            GoalCheck::Said(dlg, entries) => entries
                .iter()
                .any(|e| self.said.contains(&(dlg.clone(), *e))),
        }
    }

    /// Whether every check of a milestone holds.
    #[must_use]
    pub fn reached(&self, milestone: &Milestone) -> bool {
        milestone.checks.iter().all(|c| self.holds(c))
    }
}

impl GoalFacts {
    /// Reads a step's events: journal states and the campaign's end. Returns
    /// whether anything new was learnt.
    pub fn note_events(&mut self, events: &[CoreEvent]) -> bool {
        let mut new = false;
        for e in events {
            match e {
                CoreEvent::JournalUpdated { quest, state, .. } if *state != 0 => {
                    new |= self.note_journal(quest, *state);
                }
                CoreEvent::GameEnded {
                    kind: GameEndKind::Credits,
                    ..
                } => new |= self.note_game_end(),
                _ => {}
            }
        }
        new
    }

    /// (route-v86) Reads the lines spoken this step that a check of `plan`
    /// names. Returns whether one is new.
    pub fn note_lines(&mut self, events: &[CoreEvent], plan: &GoalPlan) -> bool {
        let mut new = false;
        for e in events {
            match e {
                CoreEvent::DialogueStarted { dialogue, .. } => {
                    self.talk = Some(dialogue.to_ascii_lowercase());
                }
                CoreEvent::DialogueNodeEntered { entry, .. } => {
                    let Some(talk) = &self.talk else {
                        continue;
                    };
                    let named = plan
                        .milestones()
                        .iter()
                        .flat_map(|m| m.checks.iter())
                        .any(|c| {
                            matches!(c, GoalCheck::Said(dlg, entries)
                                if dlg == talk && entries.contains(entry))
                        });
                    if named {
                        new |= self.said.insert((talk.clone(), *entry));
                    }
                }
                _ => {}
            }
        }
        new
    }

    /// (route-v86) Reads whether a store was opened in `module` this step.
    /// Returns whether it is the first one there.
    pub fn note_stores(&mut self, events: &[CoreEvent], module: &str) -> bool {
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::StoreOpened { .. }))
            && self.stores.insert(module.to_ascii_lowercase())
    }

    /// Reads a step's deaths by the dead creature's tag in `module`, for
    /// `dead:` checks (route-v37: the runner's record reads them too, not
    /// only the policy). Returns whether a new tag died.
    pub fn note_deaths(&mut self, events: &[CoreEvent], module: &ModuleView) -> bool {
        self.note_deaths_of(events, &module.entities.iter().collect::<Vec<_>>())
    }

    /// [`Self::note_deaths`] over a list of descriptors (route-v38: the
    /// policy adds what scripts created).
    pub fn note_deaths_of(&mut self, events: &[CoreEvent], entities: &[&EntityDescriptor]) -> bool {
        let mut new = false;
        for e in events {
            if let CoreEvent::Died { entity, .. } = e
                && let Some(tag) = entities
                    .iter()
                    .find(|d| d.id == *entity)
                    .and_then(|d| d.tag.as_deref())
            {
                new |= self.note_dead(tag);
            }
        }
        new
    }

    /// Reads query answers: the journal, the party table (joined slots), the
    /// packs and worn items, the sheet of `player` (level and classes) and the
    /// galaxy map. Returns whether anything new was learnt.
    pub fn note_answers(&mut self, answers: &[QueryResult], player: EntityId) -> bool {
        let mut new = false;
        for a in answers {
            match a {
                QueryResult::Journal(entries) => {
                    for j in entries.iter().filter(|j| j.state != 0) {
                        new |= self.note_journal(&j.tag, j.state);
                    }
                }
                QueryResult::Party(p) => {
                    for n in p.available.iter().filter(|n| n.selectable || n.in_party) {
                        new |= self.note_npc(n.npc);
                    }
                }
                QueryResult::Inventory(items) => {
                    for i in items {
                        new |= self.note_item(&i.tag);
                    }
                    new |= self
                        .note_item_counts(items.iter().map(|i| (i.tag.as_str(), i.stack.max(1))));
                }
                QueryResult::Equipment(worn) => {
                    for w in worn {
                        new |= self.note_item(&w.item.tag);
                    }
                }
                QueryResult::CharacterSheet(Some(sheet)) if sheet.actor == player => {
                    new |= self.note_level(sheet.level);
                    for c in &sheet.classes {
                        new |= self.note_class(c.class.row);
                    }
                }
                QueryResult::GalaxyMap(Some(map)) => {
                    for p in map.planets.iter().filter(|p| p.available) {
                        new |= self.note_planet(&p.gui_tag);
                    }
                }
                _ => {}
            }
        }
        new
    }

    /// The queries [`Self::note_answers`] reads, for the player and the
    /// leader.
    #[must_use]
    pub fn queries(player: EntityId, leader: EntityId) -> Vec<Query> {
        let mut q = vec![
            Query::Journal,
            Query::Party,
            Query::Inventory { owner: player },
            Query::Equipment { owner: player },
            Query::CharacterSheet { actor: player },
            Query::GalaxyMap,
        ];
        if leader != player {
            q.push(Query::Inventory { owner: leader });
        }
        q
    }
}

/// `final.json`'s goal part: how far a run with a plan got.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoalSummary {
    /// Of the plan's text.
    pub plan_sha256: String,
    /// Milestones in the plan, and how many are main.
    pub total: usize,
    pub main_total: usize,
    /// Milestones reached, and how many are main.
    pub reached: usize,
    pub main_reached: usize,
    /// The furthest main milestone reached, by plan order, and its planet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_main: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_main_planet: Option<String>,
    /// Its index in the plan (for sorting runs by reach).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_main_index: Option<usize>,
    /// The next main milestone when the run ended (the runner does not see
    /// which side milestones the policy gave up on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub working_on: Option<String>,
}

impl GoalProgress {
    /// The summary for `final.json`.
    #[must_use]
    pub fn summary(&self, plan: &GoalPlan) -> GoalSummary {
        let last = self.furthest_main(plan);
        let ms = plan.milestones();
        GoalSummary {
            plan_sha256: plan.sha256(),
            total: ms.len(),
            main_total: plan.main_count(),
            reached: self.reached_count(),
            main_reached: self.main_reached(plan),
            last_main: last.map(|i| ms[i].id.clone()),
            last_main_planet: last.map(|i| ms[i].planet.clone()),
            last_main_index: last,
            working_on: (last.map_or(0, |i| i + 1)..ms.len())
                .find(|&i| ms[i].kind == MilestoneKind::Main && !self.is_reached(i))
                .map(|i| ms[i].id.clone()),
        }
    }
}

/// One milestone reached, as the runner records it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoalReached {
    pub id: String,
    pub planet: String,
    pub kind: MilestoneKind,
    /// Index in the plan.
    pub index: usize,
    pub tick: u64,
    pub module: String,
}

/// Which milestones a run has reached, and when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoalProgress {
    pub facts: GoalFacts,
    reached: BTreeMap<usize, u64>,
}

impl Default for GoalProgress {
    fn default() -> Self {
        Self::new()
    }
}

impl GoalProgress {
    #[must_use]
    pub fn new() -> Self {
        Self {
            facts: GoalFacts::default(),
            reached: BTreeMap::new(),
        }
    }

    /// Judge the plan against the facts; return the milestones newly reached
    /// at `tick` in `module`.
    pub fn update(&mut self, plan: &GoalPlan, tick: u64, module: &str) -> Vec<GoalReached> {
        let mut out = Vec::new();
        for (index, m) in plan.milestones().iter().enumerate() {
            if self.reached.contains_key(&index) || !self.facts.reached(m) {
                continue;
            }
            self.reached.insert(index, tick);
            out.push(GoalReached {
                id: m.id.clone(),
                planet: m.planet.clone(),
                kind: m.kind,
                index,
                tick,
                module: module.to_string(),
            });
        }
        out
    }

    /// Whether this milestone (by plan index) is reached.
    #[must_use]
    pub fn is_reached(&self, index: usize) -> bool {
        self.reached.contains_key(&index)
    }

    /// Milestones reached.
    #[must_use]
    pub fn reached_count(&self) -> usize {
        self.reached.len()
    }

    /// Main milestones reached.
    #[must_use]
    pub fn main_reached(&self, plan: &GoalPlan) -> usize {
        self.reached
            .keys()
            .filter(|&&i| plan.milestones()[i].kind == MilestoneKind::Main)
            .count()
    }

    /// The furthest main milestone reached in plan order (its index), if any.
    #[must_use]
    pub fn furthest_main(&self, plan: &GoalPlan) -> Option<usize> {
        self.reached
            .keys()
            .copied()
            .filter(|&i| plan.milestones()[i].kind == MilestoneKind::Main)
            .max()
    }

    /// Whether the plan is done: its last main milestone is reached (the
    /// route's end; a main milestone passed by another branch does not hold
    /// it up).
    #[must_use]
    pub fn complete(&self, plan: &GoalPlan) -> bool {
        let ms = plan.milestones();
        (0..ms.len())
            .rev()
            .find(|&i| ms[i].kind == MilestoneKind::Main)
            .is_some_and(|i| self.is_reached(i))
    }

    /// The milestone to work on: the first unreached main milestone after the
    /// furthest main milestone reached (plan order is the route: a main
    /// milestone passed by another branch is not gone back for), or a side
    /// milestone before it that is unreached and not given up (`skipped`).
    /// Side milestones are attempted from the last reached main milestone
    /// on, so a side quest of a planet left behind is not chased.
    #[must_use]
    pub fn current(&self, plan: &GoalPlan, skipped: &BTreeSet<usize>) -> Option<usize> {
        let ms = plan.milestones();
        let start = self.furthest_main(plan).map_or(0, |i| i + 1);
        let next_main = (start..ms.len())
            .find(|&i| ms[i].kind == MilestoneKind::Main && !self.is_reached(i))?;
        let from = (0..next_main)
            .rev()
            .find(|&i| ms[i].kind == MilestoneKind::Main)
            .map_or(0, |i| i + 1);
        (from..next_main)
            .find(|&i| {
                ms[i].kind == MilestoneKind::Side && !self.is_reached(i) && !skipped.contains(&i)
            })
            .or(Some(next_main))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAN: &str = "\
# a synthetic plan
planet one
main start module:syn_m01
side errand journal:syn_errand>=20 @at:syn_m01 @talk:syn_npc
main second module:syn_m02 @use:syn_door   # trailing comment
main quest journal:syn_q=10,30 npc:3 @at:syn_m02 @kill:syn_boss @keep:syn_key
planet two
main jedi class:3,4,5 level>=6 item:syn_key @reply:syn_dlg:4:1
main end gameend
";

    #[test]
    fn a_dead_check_holds_once_the_tagged_creature_died() {
        let plan = GoalPlan::parse("planet one\nmain a dead:SYN_Boss @kill:syn_boss\n").unwrap();
        let check = &plan.milestones()[0].checks[0];
        assert_eq!(*check, GoalCheck::Dead("syn_boss".to_string()));
        let mut f = GoalFacts::default();
        assert!(!f.holds(check));
        assert!(f.note_dead("Syn_Boss"));
        assert!(f.holds(check));
        assert!(!f.note_dead("syn_boss"));
    }

    #[test]
    fn a_said_check_holds_once_the_line_was_spoken() {
        use cotoroid_protocol::{DialogueKind, DialogueStartSource, ScriptObject, Tick};
        let plan = GoalPlan::parse("planet one\nmain a said:Syn_Talk:3,5 @talk:x\n").unwrap();
        let check = &plan.milestones()[0].checks[0];
        assert_eq!(*check, GoalCheck::Said("syn_talk".to_string(), vec![3, 5]));
        assert!(GoalPlan::parse("planet one\nmain a said:syn_talk @talk:x\n").is_err());
        let started = |dialogue: &str| CoreEvent::DialogueStarted {
            tick: Tick(1),
            conversation: cotoroid_protocol::ConversationId(1),
            dialogue: dialogue.to_string(),
            owner: ScriptObject::Entity(EntityId::new(9, 0)),
            listener: None,
            kind: DialogueKind::Cinematic,
            source: DialogueStartSource::Action {
                caller: ScriptObject::Entity(EntityId::new(1, 0)),
            },
        };
        let line = |entry: u32| CoreEvent::DialogueNodeEntered {
            tick: Tick(2),
            conversation: cotoroid_protocol::ConversationId(1),
            node: cotoroid_protocol::DialogueNodeId(1),
            entry,
            speaker: None,
            voice_resref: None,
            lip_resrefs: Vec::new(),
            listener: None,
            text: cotoroid_protocol::DialogueText::default(),
            tokens: Vec::new(),
            replies: Vec::new(),
            ticks: 60,
            timing: cotoroid_protocol::NodeTiming::Default,
        };
        let mut f = GoalFacts::default();
        // The same entry of another conversation, and another entry of this
        // one, are no such line.
        assert!(!f.note_lines(&[started("other"), line(3)], &plan));
        assert!(!f.note_lines(&[started("syn_talk"), line(4)], &plan));
        assert!(!f.holds(check));
        // The conversation goes on over several steps.
        assert!(f.note_lines(&[line(5)], &plan));
        assert!(f.holds(check));
        assert!(!f.note_lines(&[line(5)], &plan));
    }

    #[test]
    fn a_store_check_holds_once_a_store_was_opened_in_the_module() {
        let plan = GoalPlan::parse("planet one\nmain a store:Syn_M01 @talk:seller\n").unwrap();
        let check = &plan.milestones()[0].checks[0];
        assert_eq!(*check, GoalCheck::Store("syn_m01".to_string()));
        let opened = CoreEvent::StoreOpened {
            tick: cotoroid_protocol::Tick(1),
            store: EntityId::new(9, 0),
            customer: EntityId::new(1, 0),
            credits: 10,
            buys: true,
            sells: true,
            stock: Vec::new(),
        };
        let mut f = GoalFacts::default();
        assert!(!f.note_stores(&[], "syn_m01"));
        assert!(f.note_stores(std::slice::from_ref(&opened), "other"));
        assert!(!f.holds(check));
        assert!(f.note_stores(std::slice::from_ref(&opened), "SYN_M01"));
        assert!(f.holds(check));
        assert!(!f.note_stores(&[opened], "syn_m01"), "the first one only");
    }

    #[test]
    fn a_death_in_the_events_is_read_by_the_dead_creatures_tag() {
        use cotoroid_protocol::{DeathCause, EntityDescriptor, EntityKind, Tick};
        let boss = EntityId::new(1, 0);
        let mut view = crate::runner::synthetic_module_view("syn_m01");
        view.entities.push(EntityDescriptor {
            id: boss,
            kind: EntityKind::Creature,
            tag: Some("SYN_Boss".to_string()),
            template: None,
            model: None,
            head: None,
            git_index: None,
            sound_audio: None,
        });
        let died = |entity| CoreEvent::Died {
            tick: Tick(5),
            entity,
            killer: None,
            cause: DeathCause::Damage,
        };
        let mut f = GoalFacts::default();
        assert!(!f.note_deaths(&[died(EntityId::new(9, 0))], &view));
        assert!(f.note_deaths(&[died(boss)], &view));
        assert!(f.holds(&GoalCheck::Dead("syn_boss".to_string())));
    }

    #[test]
    fn a_buy_word_reads_an_item_tag_and_a_count() {
        let plan = GoalPlan::parse("planet one\nmain a module:syn_m01 @buy:SYN_Spike:7\n").unwrap();
        assert_eq!(
            plan.milestones()[0].hints,
            vec![GoalHint::Buy {
                tag: "syn_spike".to_string(),
                count: 7
            }]
        );
        assert!(GoalPlan::parse("planet one\nmain a module:syn_m01 @buy:syn_spike\n").is_err());
        let plan = GoalPlan::parse(
            "planet one\nmain a module:syn_m01\nmain b module:syn_m02 @nosell:SYN_Part @buy:syn_spike:2\n",
        )
        .unwrap();
        assert_eq!(
            plan.unsold_items().into_iter().collect::<Vec<_>>(),
            vec!["syn_part".to_string(), "syn_spike".to_string()]
        );
        assert!(plan.kept_items().is_empty());
        assert!(GoalPlan::parse("planet one\nmain a module:syn_m01 @buy:syn_spike:x\n").is_err());
    }

    #[test]
    fn a_reply_word_may_name_any_entry() {
        let plan =
            GoalPlan::parse("planet one\nmain a module:syn_m01 @reply:syn_dlg:*:7\n").unwrap();
        assert_eq!(
            plan.milestones()[0].hints,
            vec![GoalHint::Reply {
                dlg: "syn_dlg".to_string(),
                entry: ANY_ENTRY,
                reply: 7
            }]
        );
        assert!(GoalPlan::parse("planet one\nmain a module:syn_m01 @reply:syn_dlg:x:7\n").is_err());
    }

    #[test]
    fn a_noreply_word_reads_like_a_reply_word() {
        let plan =
            GoalPlan::parse("planet one\nmain a module:syn_m01 @noreply:syn_dlg:5:5\n").unwrap();
        assert_eq!(
            plan.milestones()[0].hints,
            vec![GoalHint::NoReply {
                dlg: "syn_dlg".to_string(),
                entry: 5,
                reply: 5
            }]
        );
    }

    #[test]
    fn a_credits_word_reads_a_count() {
        let plan = GoalPlan::parse("planet one\nmain a module:syn_m01 @credits:2000\n").unwrap();
        assert_eq!(plan.milestones()[0].hints, vec![GoalHint::Credits(2000)]);
        assert!(GoalPlan::parse("planet one\nmain a module:syn_m01 @credits:lots\n").is_err());
    }

    #[test]
    fn a_plan_reads_its_sections_checks_and_hints() {
        let plan = GoalPlan::parse(PLAN).unwrap();
        let ms = plan.milestones();
        assert_eq!(ms.len(), 6);
        assert_eq!(plan.main_count(), 5);
        assert_eq!(ms[1].kind, MilestoneKind::Side);
        assert_eq!(ms[1].planet, "one");
        assert_eq!(ms[4].planet, "two");
        assert_eq!(
            ms[3].checks,
            vec![
                GoalCheck::JournalIn("syn_q".into(), vec![10, 30]),
                GoalCheck::Npc(3)
            ]
        );
        assert_eq!(ms[3].target_module(), Some("syn_m02"));
        assert_eq!(ms[2].target_module(), Some("syn_m02"));
        assert_eq!(
            ms[4].hints,
            vec![GoalHint::Reply {
                dlg: "syn_dlg".into(),
                entry: 4,
                reply: 1
            }]
        );
        assert_eq!(ms[5].checks, vec![GoalCheck::GameEnd]);
        assert!(plan.kept_items().contains("syn_key"));
    }

    #[test]
    fn a_bad_plan_names_its_line() {
        for (text, needle) in [
            ("main a", "has no check"),
            ("main a module:x\nmain a module:y", "named twice"),
            ("main a jornal:x", "unknown check"),
            ("main a module:x @where:y", "unknown hint"),
            ("rule a module:x", "unknown line kind"),
            ("main a journal:t=x", "not a journal state"),
            ("# nothing", "no milestones"),
            ("main a module:x @reply:d:1", "dlg:entry:reply"),
        ] {
            let err = GoalPlan::parse(text).unwrap_err();
            assert!(err.contains(needle), "{text}: {err}");
        }
    }

    #[test]
    fn a_plan_round_trips_through_its_source_text() {
        let plan = GoalPlan::parse(PLAN).unwrap();
        let json = serde_json::to_string(&plan).unwrap();
        let back: GoalPlan = serde_json::from_str(&json).unwrap();
        assert_eq!(back, plan);
        assert_eq!(back.sha256(), plan.sha256());
    }

    #[test]
    fn facts_judge_each_check_kind() {
        let mut f = GoalFacts::default();
        assert!(!f.holds(&GoalCheck::JournalAtLeast("q".into(), 20)));
        f.note_journal("Q", 10);
        assert!(f.holds(&GoalCheck::JournalAny("q".into())));
        assert!(!f.holds(&GoalCheck::JournalAtLeast("q".into(), 20)));
        f.note_journal("q", 30);
        // A state once had stays had, even if the quest later moves on.
        assert!(f.holds(&GoalCheck::JournalIn("q".into(), vec![10])));
        assert!(f.holds(&GoalCheck::JournalAtLeast("q".into(), 20)));
        f.note_level(5);
        f.note_level(3);
        assert!(f.holds(&GoalCheck::LevelAtLeast(5)));
        assert!(!f.holds(&GoalCheck::LevelAtLeast(6)));
        f.note_class(4);
        assert!(f.holds(&GoalCheck::Class(vec![3, 4, 5])));
        f.note_item("Key");
        assert!(f.holds(&GoalCheck::Item("key".into())));
        assert!(!f.holds(&GoalCheck::GameEnd));
        f.note_game_end();
        assert!(f.holds(&GoalCheck::GameEnd));
    }

    #[test]
    fn progress_reaches_milestones_once_and_picks_the_current_one() {
        let plan = GoalPlan::parse(PLAN).unwrap();
        let mut p = GoalProgress::new();
        let none = BTreeSet::new();
        assert_eq!(p.current(&plan, &none), Some(0));
        p.facts.note_module("syn_m01");
        let got = p.update(&plan, 10, "syn_m01");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].id, "start");
        assert!(p.update(&plan, 11, "syn_m01").is_empty());
        // The side quest comes before the next main milestone ...
        assert_eq!(p.current(&plan, &none), Some(1));
        // ... unless it was given up on.
        let skipped: BTreeSet<usize> = [1].into();
        assert_eq!(p.current(&plan, &skipped), Some(2));
        // A side quest behind a reached main milestone is not chased.
        p.facts.note_module("syn_m02");
        p.update(&plan, 20, "syn_m02");
        assert_eq!(p.current(&plan, &none), Some(3));
        assert_eq!(p.furthest_main(&plan), Some(2));
        assert!(!p.complete(&plan));
        for f in [
            |f: &mut GoalFacts| {
                f.note_journal("syn_q", 30);
            },
            |f: &mut GoalFacts| {
                f.note_npc(3);
            },
        ] {
            f(&mut p.facts);
        }
        p.facts.note_class(3);
        p.facts.note_level(6);
        p.facts.note_item("syn_key");
        p.facts.note_game_end();
        let got = p.update(&plan, 30, "syn_m02");
        assert_eq!(got.len(), 3);
        assert!(p.complete(&plan));
        assert_eq!(p.current(&plan, &none), None);
        assert_eq!(p.main_reached(&plan), 5);
    }

    fn sheet_of(
        actor: EntityId,
        level: u32,
        class_rows: &[i32],
    ) -> cotoroid_protocol::CharacterSheetView {
        let a = serde_json::json!({"base": 10, "effective": 10, "modifier": 0});
        let classes: Vec<_> = class_rows
            .iter()
            .map(|r| serde_json::json!({"class": {"row": r, "label": "", "name_ref": null, "name": null}, "level": 1}))
            .collect();
        let json = serde_json::json!({
            "actor": actor, "name_refs": [null, null], "name": null,
            "classes": classes, "level": level, "experience": 0,
            "next_level_experience": null, "pending_level": null,
            "abilities": [a, a, a, a, a, a], "hit_points": 1, "max_hit_points": 1,
            "force_points": 0, "max_force_points": 0, "defence": 10,
            "base_attack_bonus": 0, "melee_attack_bonus": 0, "ranged_attack_bonus": 0,
            "saves": [0, 0, 0], "skills": [], "feats": [], "powers": [],
            "alignment": 50, "mastery": null,
        });
        serde_json::from_value(json).expect("a sheet")
    }

    fn item_view(tag: &str) -> cotoroid_protocol::ItemView {
        cotoroid_protocol::ItemView {
            item: cotoroid_protocol::ItemId(1),
            base_item: 7,
            stack: 1,
            tag: tag.to_string(),
            equip_slots: 0,
            usable: false,
            text: cotoroid_protocol::ItemText::default(),
        }
    }

    #[test]
    fn the_current_milestone_is_after_the_furthest_main_reached() {
        let plan = GoalPlan::parse(
            "main a module:m1\nmain b module:m2\nmain c module:m3\nmain d module:m4\n",
        )
        .unwrap();
        let none = BTreeSet::new();
        let mut p = GoalProgress::new();
        p.facts.note_module("m1");
        p.facts.note_module("m3");
        p.update(&plan, 5, "m3");
        // b was passed by another branch: it is not gone back for.
        assert_eq!(p.furthest_main(&plan), Some(2));
        assert_eq!(p.current(&plan, &none), Some(3));
        assert!(!p.complete(&plan));
        // The last main milestone ends the plan though b never was reached.
        p.facts.note_module("m4");
        p.update(&plan, 9, "m4");
        assert!(!p.is_reached(1));
        assert!(p.complete(&plan));
        assert_eq!(p.current(&plan, &none), None);
        assert_eq!(p.main_reached(&plan), 3);
    }

    #[test]
    fn answers_are_read_into_facts() {
        use cotoroid_protocol::{AvailableNpcView, EquippedView, PartyView};
        let player = EntityId::new(1, 0);
        let other = EntityId::new(2, 0);
        let mut f = GoalFacts::default();
        let party = QueryResult::Party(PartyView {
            leader: Some(player),
            members: vec![player],
            max_members: 3,
            solo: false,
            available: vec![
                AvailableNpcView {
                    npc: 2,
                    selectable: true,
                    entity: None,
                    in_party: false,
                },
                AvailableNpcView {
                    npc: 3,
                    selectable: false,
                    entity: None,
                    in_party: true,
                },
                AvailableNpcView {
                    npc: 4,
                    selectable: false,
                    entity: None,
                    in_party: false,
                },
            ],
        });
        assert!(f.note_answers(&[party], player));
        assert_eq!(f.npcs, BTreeSet::from([2, 3]));

        let inv = QueryResult::Inventory(vec![item_view("Syn_Key")]);
        let eq = QueryResult::Equipment(vec![EquippedView {
            slot: 4,
            item: item_view("syn_blade"),
        }]);
        assert!(f.note_answers(&[inv, eq], player));
        assert!(f.holds(&GoalCheck::Item("syn_key".into())));
        assert!(f.holds(&GoalCheck::Item("syn_blade".into())));

        // (route-v75) A count holds once the pack held so many at once.
        let check = |w: &str| GoalPlan::parse(&format!("planet one\nmain a {w}\n"));
        let plan = check("item:syn_pack>=3").unwrap();
        let three = &plan.milestones()[0].checks[0];
        assert_eq!(*three, GoalCheck::ItemAtLeast("syn_pack".into(), 3));
        let pack = |n: u32| {
            let mut i = item_view("Syn_Pack");
            i.stack = n;
            i
        };
        f.note_answers(&[QueryResult::Inventory(vec![pack(2)])], player);
        assert!(!f.holds(three), "two held");
        let both = QueryResult::Inventory(vec![pack(2), pack(1)]);
        assert!(f.note_answers(&[both], player));
        assert!(f.holds(three));
        assert!(check("item:syn_pack>=x").is_err());

        // Another actor's sheet is ignored.
        let foreign = QueryResult::CharacterSheet(Some(sheet_of(other, 9, &[4])));
        assert!(!f.note_answers(&[foreign], player));
        assert_eq!(f.level, 0);
        assert!(f.classes.is_empty());
        let own = QueryResult::CharacterSheet(Some(sheet_of(player, 3, &[0, 3])));
        assert!(f.note_answers(&[own], player));
        assert_eq!(f.level, 3);
        assert!(f.holds(&GoalCheck::Class(vec![3])));
        assert!(!f.holds(&GoalCheck::Class(vec![4])));
        // Nothing new the second time.
        let again = QueryResult::CharacterSheet(Some(sheet_of(player, 3, &[0, 3])));
        assert!(!f.note_answers(&[again], player));
    }

    #[test]
    fn events_count_the_credits_but_not_a_lost_game_or_a_removed_quest() {
        use cotoroid_protocol::{JournalSource, Tick};
        let journal = |state: i32| CoreEvent::JournalUpdated {
            tick: Tick(1),
            quest: "Syn_Q".to_string(),
            state,
            previous: None,
            source: JournalSource::Script,
        };
        let ended = |kind| CoreEvent::GameEnded {
            tick: Tick(2),
            show_gui: true,
            kind,
        };
        let mut f = GoalFacts::default();
        assert!(!f.note_events(&[journal(0), ended(GameEndKind::Over)]));
        assert!(f.journal.is_empty());
        assert!(!f.game_ended);
        assert!(f.note_events(&[journal(10)]));
        assert!(f.holds(&GoalCheck::JournalIn("syn_q".into(), vec![10])));
        assert!(f.note_events(&[ended(GameEndKind::Credits)]));
        assert!(f.game_ended);
        assert!(!f.note_events(&[ended(GameEndKind::Credits)]));
    }

    #[test]
    fn a_nowear_hint_parses_to_a_lowercase_tag() {
        let plan = GoalPlan::parse("main a module:x @nowear:Syn_Mask\n").unwrap();
        assert_eq!(
            plan.milestones()[0].hints,
            vec![GoalHint::NoWear("syn_mask".to_string())]
        );
    }

    #[test]
    fn a_go_hint_parses_to_a_lowercase_trigger_tag() {
        let plan = GoalPlan::parse(
            "main a module:x @go:Syn_Spawn
",
        )
        .unwrap();
        assert_eq!(
            plan.milestones()[0].hints,
            vec![GoalHint::Go("syn_spawn".to_string())]
        );
    }

    #[test]
    fn a_put_hint_parses_its_container_and_items_and_is_not_sought() {
        let plan = GoalPlan::parse(
            "main a module:x @put:Syn_Pile:Syn_Bait,syn_bomb
",
        )
        .unwrap();
        assert_eq!(
            plan.milestones()[0].hints,
            vec![GoalHint::Put {
                container: "syn_pile".to_string(),
                items: vec!["syn_bait".to_string(), "syn_bomb".to_string()],
            }]
        );
        assert!(plan.kept_items().is_empty());
        assert!(
            GoalPlan::parse(
                "main a module:x @put:syn_pile
"
            )
            .is_err()
        );
    }

    #[test]
    fn facts_size_grows_only_with_new_facts() {
        let mut f = GoalFacts::default();
        let mut size = f.size();
        let mut grew = |f: &GoalFacts, what: &str| {
            let now = f.size();
            assert!(now > size, "{what}: {size} -> {now}");
            size = now;
        };
        f.note_module("m1");
        grew(&f, "module");
        f.note_journal("q", 10);
        grew(&f, "journal state");
        f.note_journal("q", 20);
        grew(&f, "second journal state");
        f.note_npc(2);
        grew(&f, "npc");
        f.note_item("key");
        grew(&f, "item");
        f.note_class(3);
        grew(&f, "class");
        f.note_planet("tar");
        grew(&f, "planet");
        f.note_level(2);
        grew(&f, "level raise");
        f.note_game_end();
        grew(&f, "game end");

        // Repeats, a lower level and a case variant change nothing.
        let before = f.size();
        f.note_module("M1");
        f.note_journal("Q", 10);
        f.note_npc(2);
        f.note_item("KEY");
        f.note_class(3);
        f.note_planet("TAR");
        f.note_level(1);
        f.note_level(2);
        f.note_game_end();
        assert_eq!(f.size(), before);
    }
}
